//! A git directory of garita's own, outside the repository, from which a working tree is read
//! against a tree: no config, attribute file, exclude file, index or hook of the repository's
//! is read, so nothing written into its `.git` can change what git reports, and no filter runs.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use super::tree::{TreeEntry, entries};
use super::{GitError, NULL_DEVICE, absolute, command, path_line, run, run_until};

/// Variables that would point git back at the repository's own directories or settings.
const CLEARED: [&str; 12] = [
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_CONFIG",
    "GIT_CONFIG_PARAMETERS",
    "GIT_CONFIG_COUNT",
    "GIT_NAMESPACE",
    "GIT_ATTR_SOURCE",
    "GIT_GRAFT_FILE",
    "GIT_SHALLOW_FILE",
    "GIT_REPLACE_REF_BASE",
    "GIT_QUARANTINE_PATH",
];

/// Settings that would let a stat cache, a monitor, case or normalization folding, a sparse
/// pattern or a conversion stand in for the bytes on disk.
const SETTINGS: [&str; 12] = [
    "core.fsmonitor=false",
    "core.untrackedCache=false",
    "core.ignoreStat=false",
    "core.ignorecase=false",
    "core.precomposeunicode=false",
    "core.sparseCheckout=false",
    "core.splitIndex=false",
    "core.autocrlf=false",
    "core.fileMode=true",
    "core.symlinks=true",
    "index.sparse=false",
    "status.renames=false",
];

/// The repository's object directory, absolute.
pub fn objects_dir(root: &Path) -> Result<PathBuf, GitError> {
    let out = run(root, ["rev-parse", "--git-path", "objects"])?;
    Ok(absolute(root, path_line(&out)))
}

/// `sha1` or `sha256`.
pub fn object_format(root: &Path) -> Result<String, GitError> {
    let out = run(root, ["rev-parse", "--show-object-format"])?;
    Ok(String::from_utf8_lossy(&out).trim().to_string())
}

/// A temporary git directory reading `objects` through an alternate, removed when dropped.
pub struct Isolated {
    dir: PathBuf,
    worktree: PathBuf,
}

impl Isolated {
    pub fn new(worktree: &Path, objects: &Path, format: &str) -> Result<Self, GitError> {
        let dir = std::env::temp_dir().join(format!("garita-git-{}", ulid::Ulid::generate()));
        let made = Self {
            dir,
            worktree: worktree.to_path_buf(),
        };
        made.create(objects, format)
            .map_err(|source| GitError::TempDir {
                path: made.dir.display().to_string(),
                source,
            })?;
        Ok(made)
    }

    fn create(&self, objects: &Path, format: &str) -> std::io::Result<()> {
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(&self.dir)?;
        for sub in ["objects/info", "refs/heads", "refs/tags"] {
            fs::create_dir_all(self.dir.join(sub))?;
        }
        let path = objects.as_os_str().as_encoded_bytes();
        if path.contains(&b'\n') {
            return Err(std::io::Error::other(
                "the object directory's path holds a newline",
            ));
        }
        let mut alternates = path.to_vec();
        alternates.push(b'\n');
        fs::write(self.dir.join("objects/info/alternates"), alternates)?;
        fs::write(self.dir.join("HEAD"), "ref: refs/heads/garita\n")?;
        let config = match format {
            "sha1" => "[core]\n\trepositoryformatversion = 0\n\tbare = false\n".to_string(),
            other => format!(
                "[core]\n\trepositoryformatversion = 1\n\tbare = false\n[extensions]\n\tobjectformat = {other}\n"
            ),
        };
        fs::write(self.dir.join("config"), config)
    }

    fn command(&self) -> Command {
        let mut cmd = command(&self.worktree);
        for name in CLEARED {
            cmd.env_remove(name);
        }
        cmd.env("GIT_DIR", &self.dir)
            .env("GIT_WORK_TREE", &self.worktree)
            .env("GIT_INDEX_FILE", self.dir.join("index"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", NULL_DEVICE)
            .env("GIT_ATTR_NOSYSTEM", "1")
            .env("GIT_NO_REPLACE_OBJECTS", "1");
        let files = [
            format!("core.attributesFile={NULL_DEVICE}"),
            format!("core.excludesFile={NULL_DEVICE}"),
        ];
        for setting in files.iter().map(String::as_str).chain(SETTINGS) {
            cmd.args(["-c", setting]);
        }
        cmd
    }

    pub fn ls_tree(&self, tree: &str, deadline: Instant) -> Result<Vec<TreeEntry>, GitError> {
        let mut cmd = self.command();
        cmd.args(["ls-tree", "-r", "-z", "--full-tree", tree]);
        entries(&run_until(cmd, deadline)?)
    }

    /// Reads `tree` into this directory's own index.
    pub fn read_tree(&self, tree: &str, deadline: Instant) -> Result<(), GitError> {
        let mut cmd = self.command();
        cmd.args(["read-tree", tree]);
        run_until(cmd, deadline).map(|_| ())
    }

    /// `git status --porcelain=v1 -z` of the working tree against the index, leaving out
    /// submodules, which are read on their own, and the paths `exclude` names.
    pub fn status(&self, exclude: &[&str], deadline: Instant) -> Result<Vec<u8>, GitError> {
        let mut cmd = self.command();
        cmd.args([
            "status",
            "--porcelain=v1",
            "-z",
            "--no-renames",
            "--untracked-files=normal",
            "--ignore-submodules=all",
            "--",
            ".",
        ]);
        cmd.args(exclude.iter().map(|p| format!(":(exclude,literal){p}")));
        run_until(cmd, deadline)
    }
}

impl Drop for Isolated {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}
