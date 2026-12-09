//! Files read at a commit with plain `git cat-file`, for the in-session queries (RFC-12 §1).

use std::path::{Path, PathBuf};
use std::time::Instant;

use garita_core::ObjectId;

use super::object::{self, Entry, unexpected};
use super::{GitError, command, path_line, run_until_codes, run_until_fed};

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
            Some(Entry::File(oid)) => Ok(Some(self.object(&oid, "blob", deadline)?)),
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
                    return Err(GitError::WrongKind(format!("{at} is not a directory")));
                }
            }
        }
        Err(unexpected("cat-file", "an empty path".to_string()))
    }

    /// The body of the object `oid`, which must be of `kind`.
    fn object(&self, oid: &str, kind: &str, deadline: Instant) -> Result<Vec<u8>, GitError> {
        let mut cmd = command(&self.root);
        cmd.args(["cat-file", "--batch"]);
        let out = run_until_fed(cmd, deadline, &[0], format!("{oid}\n").into_bytes())?;
        let (found, body) = object::parse_batch(oid, &out)?;
        if found != kind {
            return Err(unexpected(
                "cat-file",
                format!("{oid} is a {found}, not a {kind}"),
            ));
        }
        Ok(body)
    }
}
