//! A git directory of garita's own, outside the repository, from which a working tree is read
//! against a tree: no config, attribute file, exclude file, index or hook of the repository's
//! is read, so nothing written into its `.git` can change what git reports, and no filter runs.

use std::collections::HashSet;
use std::fs;
use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::Instant;

use garita_core::ObjectId;

use super::object::{self, Entry, unexpected};
use super::tree::{TreeEntry, entries};
use super::{GitError, NULL_DEVICE, absolute, command, path_line, run, run_until, run_until_fed};

/// Variables that would point git back at the repository's own directories or settings.
const CLEARED: [&str; 11] = [
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_CONFIG",
    "GIT_CONFIG_PARAMETERS",
    "GIT_CONFIG_COUNT",
    "GIT_NAMESPACE",
    "GIT_GRAFT_FILE",
    "GIT_SHALLOW_FILE",
    "GIT_REPLACE_REF_BASE",
    "GIT_QUARANTINE_PATH",
];

/// Settings that would let a stat cache, a monitor, case or normalization folding, a sparse
/// pattern or a conversion stand in for the bytes on disk.
const SETTINGS: [&str; 11] = [
    "core.fsmonitor=false",
    "core.untrackedCache=false",
    "core.ignoreStat=false",
    "core.ignorecase=false",
    "core.precomposeunicode=false",
    "core.sparseCheckout=false",
    "core.splitIndex=false",
    "core.fileMode=true",
    "core.symlinks=true",
    "index.sparse=false",
    "status.renames=false",
];

/// What `git --version` prints.
pub fn version() -> Result<String, GitError> {
    let mut cmd = Command::new("git");
    cmd.arg("--version").env("LC_ALL", "C");
    let (desc, out) = super::output(cmd)?;
    if !out.status.success() {
        return Err(super::failed(desc, &out));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// The repository's `core.autocrlf`, or `None` when it is unset.
pub fn autocrlf(root: &Path) -> Result<Option<String>, GitError> {
    let mut cmd = command(root);
    cmd.args(["config", "--get", "core.autocrlf"]);
    let (desc, out) = super::output(cmd)?;
    match out.status.code() {
        Some(0) => Ok(Some(
            String::from_utf8_lossy(&out.stdout).trim().to_string(),
        )),
        Some(1) => Ok(None),
        _ => Err(super::failed(desc, &out)),
    }
}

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
    /// The tree whose `.gitattributes` alone decide every attribute.
    tree: String,
    autocrlf: String,
}

impl Isolated {
    /// `tree` is the one judged; `autocrlf` is the repository's value as the run started.
    pub fn new(
        worktree: &Path,
        objects: &Path,
        format: &str,
        tree: &str,
        autocrlf: &str,
    ) -> Result<Self, GitError> {
        let made = Self {
            dir: temp_git_dir(),
            worktree: worktree.to_path_buf(),
            tree: tree.to_string(),
            autocrlf: autocrlf.to_string(),
        };
        create(&made.dir, objects, format)?;
        Ok(made)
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
            .env("GIT_NO_REPLACE_OBJECTS", "1")
            .env("GIT_ATTR_SOURCE", &self.tree);
        let files = [
            format!("core.attributesFile={NULL_DEVICE}"),
            format!("core.excludesFile={NULL_DEVICE}"),
            format!("core.autocrlf={}", self.autocrlf),
        ];
        for setting in files.iter().map(String::as_str).chain(SETTINGS) {
            cmd.args(["-c", setting]);
        }
        cmd
    }

    pub fn ls_tree(&self, deadline: Instant) -> Result<Vec<TreeEntry>, GitError> {
        let mut cmd = self.command();
        cmd.args(["ls-tree", "-r", "-z", "--full-tree", &self.tree]);
        entries(&run_until(cmd, deadline)?)
    }

    /// Reads the tree into this directory's own index.
    pub fn read_tree(&self, deadline: Instant) -> Result<(), GitError> {
        let mut cmd = self.command();
        cmd.args(["read-tree", &self.tree]);
        run_until(cmd, deadline).map(|_| ())
    }

    /// The paths among `paths` whose `filter` attribute, read from the tree, is `lfs`.
    pub fn lfs_paths(&self, paths: &[&[u8]], deadline: Instant) -> Result<Vec<Vec<u8>>, GitError> {
        if paths.is_empty() {
            return Ok(Vec::new());
        }
        let mut cmd = self.command();
        cmd.args(["check-attr", "--stdin", "-z", "filter"]);
        let input: Vec<u8> = paths
            .iter()
            .flat_map(|p| p.iter().copied().chain([0]))
            .collect();
        let out = run_until_fed(cmd, deadline, &[0], input)?;
        let fields: Vec<&[u8]> = out.split(|b| *b == 0).collect();
        Ok(fields
            .chunks(3)
            .filter(|c| c.len() == 3 && c.get(2) == Some(&&b"lfs"[..]))
            .filter_map(|c| c.first().map(|p| p.to_vec()))
            .collect())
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
            "--ignored=matching",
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

fn temp_git_dir() -> PathBuf {
    std::env::temp_dir().join(format!("garita-git-{}", ulid::Ulid::generate()))
}

/// Makes `dir` a git directory whose only objects are `objects`, through an alternate.
fn create(dir: &Path, objects: &Path, format: &str) -> Result<(), GitError> {
    write_git_dir(dir, objects, format).map_err(|source| GitError::TempDir {
        path: dir.display().to_string(),
        source,
    })
}

fn write_git_dir(dir: &Path, objects: &Path, format: &str) -> std::io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)?;
    for sub in ["objects/info", "refs/heads", "refs/tags"] {
        fs::create_dir_all(dir.join(sub))?;
    }
    let path = objects.as_os_str().as_encoded_bytes();
    if path.contains(&b'\n') {
        return Err(std::io::Error::other(
            "the object directory's path holds a newline",
        ));
    }
    let mut alternates = path.to_vec();
    alternates.push(b'\n');
    fs::write(dir.join("objects/info/alternates"), alternates)?;
    fs::write(dir.join("HEAD"), "ref: refs/heads/garita\n")?;
    let config = match format {
        "sha1" => "[core]\n\trepositoryformatversion = 0\n\tbare = false\n".to_string(),
        other => format!(
            "[core]\n\trepositoryformatversion = 1\n\tbare = false\n[extensions]\n\tobjectformat = {other}\n"
        ),
    };
    fs::write(dir.join("config"), config)
}

/// A temporary git directory that reads a repository's objects and nothing else of it: no
/// config, ref, replace ref, graft, shallow file or commit graph, and no object is fetched.
pub struct Objects {
    dir: PathBuf,
    format: String,
}

impl Objects {
    pub fn new(objects: &Path, format: &str) -> Result<Self, GitError> {
        let made = Self {
            dir: temp_git_dir(),
            format: format.to_string(),
        };
        create(&made.dir, objects, format)?;
        Ok(made)
    }

    /// The private git directory.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Removes the private git directory whoever still holds these objects; a read after it
    /// fails. A git process still reading may leave an entry behind, so it is tried again.
    pub fn remove(&self) {
        for _ in 0..3 {
            match fs::remove_dir_all(&self.dir) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {}
                _ => return,
            }
        }
    }

    fn command(&self) -> Command {
        let mut cmd = command(&self.dir);
        for name in CLEARED.iter().chain(&["GIT_WORK_TREE", "GIT_INDEX_FILE"]) {
            cmd.env_remove(name);
        }
        cmd.env("GIT_DIR", &self.dir)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", NULL_DEVICE)
            .env("GIT_NO_REPLACE_OBJECTS", "1")
            .env("GIT_NO_LAZY_FETCH", "1")
            .args(["-c", "core.commitGraph=false"]);
        cmd
    }

    /// The merge base of two commits; `None` when they share no history.
    pub fn merge_base(
        &self,
        a: &ObjectId,
        b: &ObjectId,
        deadline: Instant,
    ) -> Result<Option<ObjectId>, GitError> {
        let mut cmd = self.command();
        cmd.args(["merge-base", "--end-of-options", a.as_str(), b.as_str()]);
        let out = super::run_until_codes(cmd, deadline, &[0, 1])?;
        if super::trimmed(&out).is_empty() {
            return Ok(None);
        }
        let found = super::object_id("merge-base", &out)?;
        self.reachable(b, &found, deadline)?;
        Ok(Some(found))
    }

    /// Errs unless `target` is `from` or an ancestor of it through hash-checked commits, since
    /// `git merge-base` walks parents it never hashes. One `cat-file` process serves the walk,
    /// asked for a whole generation of commits at a time.
    fn reachable(
        &self,
        from: &ObjectId,
        target: &ObjectId,
        deadline: Instant,
    ) -> Result<(), GitError> {
        let mut batch: Option<Batch> = None;
        let mut seen = HashSet::from([from.as_str().to_string()]);
        let mut frontier = vec![from.as_str().to_string()];
        while !frontier.is_empty() {
            if frontier.iter().any(|oid| oid == target.as_str()) {
                return Ok(());
            }
            let session = match batch.as_mut() {
                Some(session) => session,
                None => batch.insert(Batch::start(self.command(), &self.format, deadline)?),
            };
            let bodies = session.objects(&frontier, "commit", deadline)?;
            let mut next = Vec::new();
            for (oid, body) in frontier.iter().zip(&bodies) {
                for parent in object::commit_parents(oid, body)? {
                    if seen.insert(parent.clone()) {
                        next.push(parent);
                    }
                }
            }
            frontier = next;
        }
        Err(unexpected(
            "merge-base",
            format!(
                "{} is not reachable from {} through checked commits",
                target.as_str(),
                from.as_str()
            ),
        ))
    }

    /// The text of the file at `path` in `commit`; `None` when there is none. Any entry there
    /// but a file, a missing object, or one whose hash is not its id, is an error.
    pub fn file(
        &self,
        commit: &ObjectId,
        path: &str,
        deadline: Instant,
    ) -> Result<Option<String>, GitError> {
        Ok(self
            .bytes(commit, path, deadline)?
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned()))
    }

    /// [`Objects::file`]'s bytes, as they are.
    pub fn bytes(
        &self,
        commit: &ObjectId,
        path: &str,
        deadline: Instant,
    ) -> Result<Option<Vec<u8>>, GitError> {
        match self.walk(commit, path, deadline)? {
            None => Ok(None),
            Some(Entry::File(oid)) => Ok(Some(self.object(&oid, "blob", deadline)?)),
            Some(_) => Err(unexpected("cat-file", format!("{path} is not a file"))),
        }
    }

    /// Whether `commit` records a submodule at `path`.
    pub fn gitlink(
        &self,
        commit: &ObjectId,
        path: &str,
        deadline: Instant,
    ) -> Result<bool, GitError> {
        Ok(self.walk(commit, path, deadline)? == Some(Entry::Gitlink))
    }

    /// The entry at `path` in `commit`, following each tree by its id and checking every
    /// object's hash; `None` when a segment is missing, an error when one is not a tree.
    fn walk(
        &self,
        commit: &ObjectId,
        path: &str,
        deadline: Instant,
    ) -> Result<Option<Entry>, GitError> {
        let body = self.object(commit.as_str(), "commit", deadline)?;
        let mut tree = object::commit_tree(commit.as_str(), &body)?;
        let segments: Vec<&str> = path.split('/').collect();
        for (i, segment) in segments.iter().enumerate() {
            let body = self.object(&tree, "tree", deadline)?;
            let entry = object::tree_entry(&tree, &body, segment)?;
            match entry {
                Some(Entry::Tree(next)) if i + 1 < segments.len() => tree = next,
                None => return Ok(None),
                Some(found) if i + 1 == segments.len() => return Ok(Some(found)),
                Some(_) => {
                    let at = segments[..=i].join("/");
                    return Err(unexpected("cat-file", format!("{at} is not a tree")));
                }
            }
        }
        Err(unexpected("cat-file", "an empty path".to_string()))
    }

    /// The body of the object `oid`, which must be of `kind` and hash to `oid`.
    fn object(&self, oid: &str, kind: &str, deadline: Instant) -> Result<Vec<u8>, GitError> {
        let mut cmd = self.command();
        cmd.args(["cat-file", "--batch"]);
        let out = run_until_fed(cmd, deadline, &[0], format!("{oid}\n").into_bytes())?;
        checked(&self.format, oid, kind, &out)
    }
}

/// The body in one `cat-file --batch` reply, which must name `oid`, be of `kind` and hash to `oid`.
fn checked(format: &str, oid: &str, kind: &str, reply: &[u8]) -> Result<Vec<u8>, GitError> {
    let (found, body) = object::parse_batch(oid, reply)?;
    if found != kind {
        return Err(unexpected(
            "cat-file",
            format!("{oid} is a {found}, not a {kind}"),
        ));
    }
    let hashed = object::hash(format, &found, &body)?;
    if hashed != oid {
        return Err(unexpected(
            "cat-file",
            format!("{oid} holds an object whose hash is {hashed}"),
        ));
    }
    Ok(body)
}

/// One `git cat-file --batch` process asked for many objects, its replies read as they come.
struct Batch {
    child: Child,
    desc: String,
    format: String,
    requests: Option<Sender<Vec<u8>>>,
    replies: Receiver<Vec<u8>>,
}

impl Batch {
    fn start(mut cmd: Command, format: &str, deadline: Instant) -> Result<Self, GitError> {
        cmd.args(["cat-file", "--batch"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let desc = super::describe(&cmd);
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
        if Instant::now() >= deadline {
            return Err(GitError::TimedOut(desc));
        }
        let mut child = cmd.spawn().map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => GitError::GitMissing,
            _ => GitError::Spawn(e),
        })?;
        let (requests, queued) = mpsc::channel::<Vec<u8>>();
        let (sent, replies) = mpsc::channel();
        if let Some(mut stdin) = child.stdin.take() {
            thread::spawn(move || {
                for request in queued {
                    if stdin.write_all(&request).is_err() {
                        break;
                    }
                }
            });
        }
        if let Some(stdout) = child.stdout.take() {
            thread::spawn(move || {
                let mut stream = BufReader::new(stdout);
                while let Ok(Some(frame)) = object::read_frame(&mut stream) {
                    if sent.send(frame).is_err() {
                        break;
                    }
                }
            });
        }
        Ok(Self {
            child,
            desc,
            format: format.to_string(),
            requests: Some(requests),
            replies,
        })
    }

    /// The body of each of `oids`, in order, each of `kind` and hashing to its id.
    fn objects(
        &mut self,
        oids: &[String],
        kind: &str,
        deadline: Instant,
    ) -> Result<Vec<Vec<u8>>, GitError> {
        let request: Vec<u8> = oids
            .iter()
            .flat_map(|oid| oid.bytes().chain([b'\n']))
            .collect();
        let sent = self.requests.as_ref().map(|tx| tx.send(request));
        if !matches!(sent, Some(Ok(()))) {
            return Err(self.ended());
        }
        let mut bodies = Vec::with_capacity(oids.len());
        for oid in oids {
            let wait = deadline.saturating_duration_since(Instant::now());
            let reply = match self.replies.recv_timeout(wait) {
                Ok(reply) => reply,
                Err(RecvTimeoutError::Timeout) => {
                    return Err(GitError::TimedOut(self.desc.clone()));
                }
                Err(RecvTimeoutError::Disconnected) => return Err(self.ended()),
            };
            bodies.push(checked(&self.format, oid, kind, &reply)?);
        }
        Ok(bodies)
    }

    fn ended(&self) -> GitError {
        unexpected(
            "cat-file --batch",
            "the process ended before it answered every object".to_string(),
        )
    }
}

impl Drop for Batch {
    fn drop(&mut self) {
        self.requests = None;
        crate::process::kill_group(self.child.id());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Objects {
    fn drop(&mut self) {
        self.remove();
    }
}
