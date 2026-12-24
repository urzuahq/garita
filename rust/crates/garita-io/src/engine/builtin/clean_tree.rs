//! `clean-tree`: every working path is as the tree being judged holds it, and nothing that is
//! not ignored lies beside it (RFC-1 §10).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use garita_core::adapter::ToolFinding;
use garita_core::clean_tree::{self, CONTROL, DIRTY, Unclean, git_supported, listed, unclean};
use garita_core::report::{RunError, Severity, rerun_argv};

use super::{Found, Job, Stop};
use crate::engine::regenerate::{bytes_of, refused_path, shown, under};
use crate::git::{self, EntryKind, Isolated};

/// garita's own directory, which it writes during the run and the tree must not hold.
const RECEIPTS: &str = ".garita/receipts";

pub(super) fn run(job: &Job<'_>, deadline: Instant) -> Result<Found, Stop> {
    let version = git::version().map_err(|e| Stop::git(e, "read git's version"))?;
    git_supported(&version).map_err(Stop::environment)?;
    let autocrlf = autocrlf(job.autocrlf)?;
    let objects =
        git::objects_dir(job.root).map_err(|e| Stop::git(e, "find the object directory"))?;
    let format =
        git::object_format(job.root).map_err(|e| Stop::git(e, "read the object format"))?;
    let top = Tree {
        worktree: job.root.to_path_buf(),
        prefix: Vec::new(),
        objects,
        oid: job.tree.as_str().to_string(),
    };
    let mut judged = Judged::default();
    let how = How {
        format: &format,
        autocrlf: &autocrlf,
        deadline,
    };
    judge(&top, &how, &mut judged)?;
    let repro = rerun_argv(Some(job.trigger), &[&job.check.name], &[]);
    let findings = judged
        .dirty
        .into_iter()
        .map(|u| {
            let file = shown(&u.path);
            let message = format!(
                "`{file}` {}, so it is not the tree being judged",
                u.how.describe()
            );
            let mut f = ToolFinding {
                severity: Severity::Error,
                rule: DIRTY.to_string(),
                file: Some(file),
                line: None,
                column: None,
                message,
                fix: None,
            }
            .into_finding(&job.check.name);
            f.repro_argv = Some(repro.clone());
            f
        })
        .collect();
    let no_op = (judged.examined == 0).then(|| {
        format!(
            "{} compared nothing: the tree being judged holds no path",
            job.check.name
        )
    });
    Ok(Found {
        findings,
        examined: Some(judged.examined),
        no_op,
        ..Found::default()
    })
}

/// A tree to judge and the working directory that should hold it.
struct Tree {
    worktree: PathBuf,
    /// The repository-relative path of `worktree` with a trailing `/`; empty at the top.
    prefix: Vec<u8>,
    objects: PathBuf,
    oid: String,
}

/// How every tree of the run is read.
struct How<'a> {
    format: &'a str,
    autocrlf: &'a str,
    deadline: Instant,
}

/// The repository's `core.autocrlf` as the run started, read before any check could set it.
fn autocrlf(found: &Result<Option<String>, String>) -> Result<String, Stop> {
    const VALUES: [&str; 9] = ["true", "false", "input", "yes", "no", "on", "off", "1", "0"];
    match found {
        Ok(None) => Ok("false".to_string()),
        Ok(Some(value)) if VALUES.contains(&value.to_ascii_lowercase().as_str()) => {
            Ok(value.to_ascii_lowercase())
        }
        Ok(Some(value)) => Err(Stop::environment(format!(
            "core.autocrlf is `{value}`, which garita does not read"
        ))),
        Err(e) => Err(Stop::environment(format!(
            "could not read core.autocrlf: {e}"
        ))),
    }
}

#[derive(Default)]
struct Judged {
    dirty: Vec<Unclean>,
    examined: u64,
}

/// Every working path under `tree.worktree` that is not as `tree` holds it, each submodule
/// read the same way against the commit the tree records for it.
fn judge(tree: &Tree, how: &How<'_>, out: &mut Judged) -> Result<(), Stop> {
    let deadline = how.deadline;
    let top = tree.prefix.is_empty();
    let git = Isolated::new(
        &tree.worktree,
        &tree.objects,
        how.format,
        &tree.oid,
        how.autocrlf,
    )
    .map_err(|e| Stop::git(e, "make a git directory to read the working tree from"))?;
    let entries = git
        .ls_tree(deadline)
        .map_err(|e| Stop::git(e, "read the tree"))?;
    if let Some(e) = entries.iter().find(|e| top && in_receipts(&e.path)) {
        return Err(Stop::environment(format!(
            "the tree holds `{}`, inside {RECEIPTS}, which garita writes during the run",
            shown(&e.path)
        )));
    }
    out.examined = out
        .examined
        .saturating_add(u64::try_from(entries.len()).unwrap_or(u64::MAX));
    refuse_lfs(&git, &entries, &tree.prefix, deadline)?;
    git.read_tree(deadline)
        .map_err(|e| Stop::git(e, "read the tree"))?;
    let exclude: &[&str] = if top { &[RECEIPTS] } else { &[] };
    let status = git
        .status(exclude, deadline)
        .map_err(|e| Stop::git(e, "read the working tree"))?;
    let mut dirty = unclean(&status).map_err(RunError::environment)?;
    let listed = listed(&status).map_err(RunError::environment)?;
    let dirs = read_dirs(&entries, &listed);
    let held: BTreeSet<&[u8]> = entries.iter().map(|e| e.path.as_slice()).collect();
    for path in unheld_controls(&tree.worktree, &dirs, &held)? {
        if !dirty
            .iter()
            .any(|u| u.path == path || same_file(&tree.worktree, &u.path, &path))
        {
            dirty.push(Unclean {
                path,
                how: clean_tree::How::UnlistedControl,
            });
        }
    }
    if dirty.is_empty() {
        let paths: Vec<&[u8]> = entries.iter().map(|e| e.path.as_slice()).collect();
        kept_as_named(&tree.worktree, &paths).map_err(|e| prefixed(e, &tree.prefix))?;
    }
    out.dirty.extend(dirty.into_iter().map(|u| Unclean {
        path: [tree.prefix.as_slice(), &u.path].concat(),
        how: u.how,
    }));
    for e in entries.iter().filter(|e| e.kind == EntryKind::Gitlink) {
        let path = [tree.prefix.as_slice(), &e.path].concat();
        let worktree = under(&tree.worktree, &e.path)?;
        let sub = Tree {
            objects: submodule_objects(&worktree, &path)?,
            worktree,
            prefix: [path.as_slice(), b"/"].concat(),
            oid: e.oid.clone(),
        };
        judge(&sub, how, out)?;
    }
    Ok(())
}

/// The directories git reads a `.gitignore` in: the root, every directory the tree holds a
/// path under, and the parent of every path status listed.
fn read_dirs(entries: &[git::TreeEntry], listed: &[Vec<u8>]) -> BTreeSet<Vec<u8>> {
    let mut dirs: BTreeSet<Vec<u8>> = [Vec::new()].into();
    let paths = entries
        .iter()
        .map(|e| e.path.as_slice())
        .chain(listed.iter().map(|p| p.strip_suffix(b"/").unwrap_or(p)));
    for path in paths {
        for (i, _) in path.iter().enumerate().filter(|(_, b)| **b == b'/') {
            dirs.insert(path.get(..i).unwrap_or_default().to_vec());
        }
    }
    dirs
}

/// Each `.gitignore` or `.gitattributes` that git would open in one of `dirs` and that the
/// tree does not hold under that exact path. The lookup goes through the filesystem, as git's
/// does, so a name the filesystem folds onto it, in case or otherwise, is found too.
fn unheld_controls(
    worktree: &Path,
    dirs: &BTreeSet<Vec<u8>>,
    held: &BTreeSet<&[u8]>,
) -> Result<Vec<Vec<u8>>, RunError> {
    let mut found = Vec::new();
    for dir in dirs {
        for name in CONTROL {
            let path = if dir.is_empty() {
                name.as_bytes().to_vec()
            } else {
                [dir.as_slice(), b"/", name.as_bytes()].concat()
            };
            if held.contains(path.as_slice()) {
                continue;
            }
            match fs::symlink_metadata(under(worktree, &path)?) {
                Ok(_) => found.push(path),
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                    ) => {}
                Err(e) => {
                    return Err(RunError::environment(format!(
                        "could not look for `{}` in the working tree: {e}",
                        shown(&path)
                    )));
                }
            }
        }
    }
    Ok(found)
}

/// Whether two working paths are one file, as when a filesystem folds the name git opens onto the
/// name the file has.
#[cfg(unix)]
fn same_file(worktree: &Path, a: &[u8], b: &[u8]) -> bool {
    use std::os::unix::fs::MetadataExt;
    let id = |path: &[u8]| {
        let meta = fs::symlink_metadata(under(worktree, path).ok()?).ok()?;
        Some((meta.dev(), meta.ino()))
    };
    id(a).is_some_and(|found| id(b) == Some(found))
}

#[cfg(not(unix))]
fn same_file(_: &Path, _: &[u8], _: &[u8]) -> bool {
    false
}

/// `not-run` when the tree sends any file through Git LFS, whose filter garita does not run,
/// so the working file and the committed pointer can never be compared.
fn refuse_lfs(
    git: &Isolated,
    entries: &[git::TreeEntry],
    prefix: &[u8],
    deadline: Instant,
) -> Result<(), Stop> {
    let blobs: Vec<&[u8]> = entries
        .iter()
        .filter(|e| e.kind != EntryKind::Gitlink)
        .map(|e| e.path.as_slice())
        .collect();
    let lfs = git
        .lfs_paths(&blobs, deadline)
        .map_err(|e| Stop::git(e, "read the tree's attributes"))?;
    if lfs.is_empty() {
        return Ok(());
    }
    let named: Vec<String> = lfs
        .iter()
        .take(5)
        .map(|p| format!("`{}`", shown(&[prefix, p].concat())))
        .collect();
    let more = match lfs.len().saturating_sub(named.len()) {
        0 => String::new(),
        n => format!(" and {n} more"),
    };
    Err(Stop::environment(format!(
        "the tree sets `filter=lfs` on {}{more}; garita runs no filter, so those files cannot be compared with the tree",
        named.join(", ")
    )))
}

fn in_receipts(path: &[u8]) -> bool {
    let dir = RECEIPTS.as_bytes();
    path == dir
        || path
            .strip_prefix(dir)
            .is_some_and(|rest| rest.starts_with(b"/"))
}

fn prefixed(e: RunError, prefix: &[u8]) -> RunError {
    if prefix.is_empty() {
        return e;
    }
    let message = format!(
        "in the submodule `{}`: {}",
        shown(prefix.strip_suffix(b"/").unwrap_or(prefix)),
        e.message
    );
    e.with_message(message)
}

/// The object directory of the submodule checked out at `dir`; one that is not checked out
/// cannot be judged.
fn submodule_objects(dir: &Path, path: &[u8]) -> Result<PathBuf, Stop> {
    let unjudged = |why: String| {
        Stop::environment(format!(
            "the submodule `{}` {why}, so its working tree cannot be judged",
            shown(path)
        ))
    };
    let dot = dir.join(".git");
    let meta = fs::symlink_metadata(&dot).map_err(|_| unjudged("is not checked out".into()))?;
    let mut gitdir = if meta.is_dir() {
        dot
    } else if meta.is_file() {
        let text = fs::read_to_string(&dot)
            .map_err(|e| unjudged(format!("has a `.git` file garita cannot read: {e}")))?;
        let target = text
            .strip_prefix("gitdir: ")
            .map(str::trim_end)
            .ok_or_else(|| unjudged("has a `.git` file that names no git directory".into()))?;
        dir.join(target)
    } else {
        return Err(unjudged(
            "has a `.git` that is neither a directory nor a file".into(),
        ));
    };
    if let Ok(common) = fs::read_to_string(gitdir.join("commondir")) {
        gitdir = gitdir.join(common.trim_end());
    }
    let objects = gitdir.join("objects");
    if !objects.is_dir() {
        return Err(unjudged("has no object directory".into()));
    }
    Ok(objects)
}

/// Fails unless every component of every tree path is in its directory's listing under exactly
/// its own bytes, so a filesystem that folds case or Unicode normalization cannot make two
/// tree paths one file, or a renamed one look unchanged.
fn kept_as_named(root: &Path, paths: &[&[u8]]) -> Result<(), RunError> {
    let mut dirs: BTreeMap<&[u8], BTreeSet<&[u8]>> = BTreeMap::new();
    for path in paths {
        if let Some(why) = refused_path(path) {
            return Err(RunError::environment(why));
        }
        let mut start: usize = 0;
        for (i, _) in path.iter().enumerate().filter(|(_, b)| **b == b'/') {
            let (parent, name) = (
                path.get(..start.saturating_sub(1)).unwrap_or_default(),
                path.get(start..i).unwrap_or_default(),
            );
            dirs.entry(parent).or_default().insert(name);
            start = i + 1;
        }
        let parent = path.get(..start.saturating_sub(1)).unwrap_or_default();
        dirs.entry(parent)
            .or_default()
            .insert(path.get(start..).unwrap_or_default());
    }
    for (dir, names) in dirs {
        let unreadable = |e: std::io::Error| {
            RunError::environment(format!(
                "could not list `{}` in the working tree: {e}",
                shown(dir)
            ))
        };
        let listed: BTreeSet<Vec<u8>> = fs::read_dir(under(root, dir)?)
            .map_err(unreadable)?
            .map(|entry| entry.map(|e| bytes_of(e.file_name())))
            .collect::<Result<_, _>>()
            .map_err(unreadable)?;
        if let Some(name) = names.into_iter().find(|n| !listed.contains(*n)) {
            let mut path = dir.to_vec();
            if !path.is_empty() {
                path.push(b'/');
            }
            path.extend_from_slice(name);
            return Err(RunError::environment(format!(
                "the filesystem does not hold `{}` under the name the tree gives it, so another path of the tree may share its file or a rename may be hidden; the working tree cannot be judged",
                shown(&path)
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_control_file_on_disk_the_tree_lacks_is_found_by_the_name_git_opens() {
        let dir = std::env::temp_dir().join(format!("garita-probe-{}", ulid::Ulid::generate()));
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(dir.join("src/.gitignore"), "*\n").unwrap();
        fs::write(dir.join(".gitattributes"), "").unwrap();
        let dirs: BTreeSet<Vec<u8>> = [b"".to_vec(), b"src".to_vec(), b"gone".to_vec()].into();
        let held: BTreeSet<&[u8]> = [&b".gitattributes"[..]].into();
        assert_eq!(
            unheld_controls(&dir, &dirs, &held).unwrap(),
            [b"src/.gitignore".to_vec()]
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn two_names_of_one_file_are_the_same_file() {
        let dir = std::env::temp_dir().join(format!("garita-same-{}", ulid::Ulid::generate()));
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(dir.join("src/.GITIGNORE"), "*\n").unwrap();
        if !dir.join("src/.gitignore").exists() {
            fs::hard_link(dir.join("src/.GITIGNORE"), dir.join("src/.gitignore")).unwrap();
        }
        fs::write(dir.join(".gitignore"), "*\n").unwrap();
        assert!(same_file(&dir, b"src/.GITIGNORE", b"src/.gitignore"));
        assert!(!same_file(&dir, b".gitignore", b"src/.gitignore"));
        assert!(!same_file(&dir, b"gone", b"gone"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_name_the_listing_lacks_is_refused() {
        let dir = std::env::temp_dir().join(format!("garita-kept-{}", ulid::Ulid::generate()));
        fs::create_dir_all(dir.join("d")).unwrap();
        fs::write(dir.join("d/x.txt"), "").unwrap();
        assert!(kept_as_named(&dir, &[b"d/x.txt"]).is_ok());
        let missing = kept_as_named(&dir, &[b"d/x.txt", b"d/y.txt"]).unwrap_err();
        assert!(missing.message.contains("`d/y.txt`"), "{}", missing.message);
        let parent = kept_as_named(&dir, &[b"e/x.txt"]).unwrap_err();
        assert!(parent.message.contains("`e`"), "{}", parent.message);
        fs::remove_dir_all(&dir).unwrap();
    }
}
