//! Files read at a commit with plain `git cat-file`, for the in-session queries (RFC-12 §1).

use std::path::{Path, PathBuf};
use std::time::Instant;

use garita_core::ObjectId;

use super::object::{self, Entry, unexpected};
use super::tree::cat_objects;
use super::{GitError, command, path_line, run_until_codes};

/// The largest commit or tree read: a directory of about 300,000 entries.
const OBJECT_MAX: u64 = 16 * 1024 * 1024;
/// The largest file read; the one read is the policy.
pub(super) const FILE_MAX: u64 = 1024 * 1024;

/// The top of the work tree holding `dir`; `None` when `dir` is in no work tree.
pub fn top_level(dir: &Path, deadline: Instant) -> Result<Option<PathBuf>, GitError> {
    let mut cmd = command(dir);
    cmd.args(["rev-parse", "--show-toplevel"]);
    let out = run_until_codes(cmd, deadline, &[0, 128])?;
    let top = path_line(&out);
    Ok((!top.as_os_str().is_empty()).then_some(top))
}

/// The objects of the repository whose work tree is `root`.
#[derive(Debug, Clone)]
pub struct Objects {
    root: PathBuf,
}

impl Objects {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
        }
    }

    /// The commit `rev` names; `None` when it names none here. `rev` must not start with `-`,
    /// since `--end-of-options` would need git 2.30.
    pub fn commit(&self, rev: &str, deadline: Instant) -> Result<Option<ObjectId>, GitError> {
        if rev.starts_with('-') {
            return Err(unexpected("rev-parse", format!("{rev} starts with -")));
        }
        // git would read a tag that holds the whole name when the ref itself is not here.
        if rev.starts_with("refs/") {
            let mut cmd = command(&self.root);
            cmd.args(["show-ref", "--verify", "--hash", rev]);
            if super::trimmed(&run_until_codes(cmd, deadline, &[0, 1, 128])?).is_empty() {
                return Ok(None);
            }
        }
        let spec = format!("{rev}^{{commit}}");
        let mut cmd = command(&self.root);
        cmd.args(["rev-parse", "--verify", "--quiet", &spec]);
        let out = run_until_codes(cmd, deadline, &[0, 1])?;
        if super::trimmed(&out).is_empty() {
            return Ok(None);
        }
        super::object_id("rev-parse", &out).map(Some)
    }

    /// The text of the file at `path` in `commit`; `None` when there is none. Any entry there
    /// but a file is [`GitError::WrongKind`], and a missing object is another error.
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
            Some(Entry::File(oid)) => Ok(Some(self.object(&oid, "blob", FILE_MAX, deadline)?)),
            Some(_) => Err(GitError::WrongKind(format!("{path} is not a file"))),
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

    /// The entry at `path` in `commit`; `None` when a segment is missing, and
    /// [`GitError::WrongKind`] when one before the last is not a tree.
    fn walk(
        &self,
        commit: &ObjectId,
        path: &str,
        deadline: Instant,
    ) -> Result<Option<Entry>, GitError> {
        let body = self.object(commit.as_str(), "commit", OBJECT_MAX, deadline)?;
        let mut tree = object::commit_tree(commit.as_str(), &body)?;
        let segments: Vec<&str> = path.split('/').collect();
        for (i, segment) in segments.iter().enumerate() {
            let body = self.object(&tree, "tree", OBJECT_MAX, deadline)?;
            let entry = object::tree_entry(&tree, &body, segment)?;
            match entry {
                Some(Entry::Tree(next)) if i + 1 < segments.len() => tree = next,
                None => return Ok(None),
                Some(found) if i + 1 == segments.len() => return Ok(Some(found)),
                Some(_) => {
                    let at = segments[..=i].join("/");
                    return Err(GitError::WrongKind(format!("{at} is not a directory")));
                }
            }
        }
        Err(unexpected("cat-file", "an empty path".to_string()))
    }

    fn object(
        &self,
        oid: &str,
        kind: &str,
        max: u64,
        deadline: Instant,
    ) -> Result<Vec<u8>, GitError> {
        capped(&self.root, oid, kind, max, deadline)
    }
}

/// The body of the object `oid`, which must be of `kind` and no larger than `max`. The store is
/// writable in session, so git's size line is checked before the body is held.
pub(super) fn capped(
    root: &Path,
    oid: &str,
    kind: &str,
    max: u64,
    deadline: Instant,
) -> Result<Vec<u8>, GitError> {
    let mut body = Vec::new();
    let mut keep = |_: usize, bytes: &[u8]| {
        body = bytes.to_vec();
        Ok(())
    };
    cat_objects(root, kind, &[oid], max, deadline, &mut keep).map_err(|e| match e {
        GitError::TooLarge { size, .. } => GitError::ObjectTooLarge {
            object: format!("{kind} {oid}"),
            size,
            max,
        },
        e => e,
    })?;
    Ok(body)
}
