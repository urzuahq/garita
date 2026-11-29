//! The temporary directory a generator runs in, outside the repository and removed when dropped.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use garita_core::report::RunError;

pub struct Workspace {
    base: PathBuf,
}

impl Workspace {
    pub fn create(root: &Path) -> Result<Self, RunError> {
        let parent = std::env::temp_dir();
        let base = parent.join(format!("garita-regenerated-{}", ulid::Ulid::generate()));
        let failed = |e: io::Error| {
            RunError::environment(format!("could not make a temporary directory: {e}"))
        };
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(&base).map_err(failed)?;
        let ws = Self { base };
        for dir in [ws.tree(), ws.home(), ws.diff()] {
            fs::create_dir(&dir).map_err(failed)?;
        }
        let real = fs::canonicalize(&ws.base).map_err(failed)?;
        let repo = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        if real.starts_with(&repo) {
            return Err(RunError::environment(
                "the temporary directory lies inside the repository, so the tree cannot be extracted outside it; set TMPDIR elsewhere",
            ));
        }
        Ok(ws)
    }

    pub fn base(&self) -> &Path {
        &self.base
    }

    pub fn tree(&self) -> PathBuf {
        self.base.join("tree")
    }

    pub fn home(&self) -> PathBuf {
        self.base.join("home")
    }

    pub fn diff(&self) -> PathBuf {
        self.base.join("diff")
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        if fs::remove_dir_all(&self.base).is_err() {
            unlock(&self.base);
            let _ = fs::remove_dir_all(&self.base);
        }
    }
}

/// Makes every real directory under `dir` writable again, so a generator that locked one
/// cannot keep its directory from being removed.
fn unlock(dir: &Path) {
    let Ok(meta) = fs::symlink_metadata(dir) else {
        return;
    };
    if !meta.is_dir() {
        return;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
    }
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            unlock(&entry.path());
        }
    }
}

/// What is at a path in the extracted tree, read without following a symlink.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Node {
    File {
        executable: bool,
    },
    Symlink(Vec<u8>),
    /// A FIFO, socket or device, which is never read.
    Other,
}

/// Every non-directory under `dir`, keyed by its path relative to `dir` as bytes.
pub fn walk(dir: &Path) -> Result<BTreeMap<Vec<u8>, Node>, RunError> {
    let mut out = BTreeMap::new();
    walk_into(dir, &mut Vec::new(), &mut out)?;
    Ok(out)
}

fn walk_into(
    dir: &Path,
    rel: &mut Vec<u8>,
    out: &mut BTreeMap<Vec<u8>, Node>,
) -> Result<(), RunError> {
    let unreadable = |rel: &[u8], e: io::Error| {
        RunError::environment(format!(
            "could not read `{}` in the extracted tree after the generator ran: {e}",
            shown(rel)
        ))
    };
    let entries = fs::read_dir(dir).map_err(|e| unreadable(rel, e))?;
    for entry in entries {
        let entry = entry.map_err(|e| unreadable(rel, e))?;
        let start = rel.len();
        if !rel.is_empty() {
            rel.push(b'/');
        }
        rel.extend(bytes_of(entry.file_name()));
        let path = entry.path();
        let meta = fs::symlink_metadata(&path).map_err(|e| unreadable(rel, e))?;
        let kind = meta.file_type();
        if kind.is_dir() {
            walk_into(&path, rel, out)?;
        } else if kind.is_symlink() {
            let target = fs::read_link(&path).map_err(|e| unreadable(rel, e))?;
            out.insert(
                rel.clone(),
                Node::Symlink(bytes_of(target.into_os_string())),
            );
        } else if kind.is_file() {
            out.insert(
                rel.clone(),
                Node::File {
                    executable: executable(&meta),
                },
            );
        } else {
            out.insert(rel.clone(), Node::Other);
        }
        rel.truncate(start);
    }
    Ok(())
}

#[cfg(unix)]
fn executable(meta: &fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o100 != 0
}

#[cfg(not(unix))]
fn executable(_meta: &fs::Metadata) -> bool {
    false
}

#[cfg(unix)]
pub fn bytes_of(name: OsString) -> Vec<u8> {
    std::os::unix::ffi::OsStringExt::into_vec(name)
}

#[cfg(not(unix))]
pub fn bytes_of(name: OsString) -> Vec<u8> {
    name.to_string_lossy().replace('\\', "/").into_bytes()
}

/// A repository-relative path as bytes, as a path under `dir`.
#[cfg(unix)]
pub fn under(dir: &Path, rel: &[u8]) -> Result<PathBuf, RunError> {
    use std::os::unix::ffi::OsStrExt;
    Ok(dir.join(std::ffi::OsStr::from_bytes(rel)))
}

#[cfg(not(unix))]
pub fn under(dir: &Path, rel: &[u8]) -> Result<PathBuf, RunError> {
    std::str::from_utf8(rel).map(|s| dir.join(s)).map_err(|_| {
        RunError::environment(format!(
            "`{}` is not UTF-8, which garita writes only on unix",
            shown(rel)
        ))
    })
}

/// A path as text, with bytes that are not UTF-8 replaced.
pub fn shown(rel: &[u8]) -> String {
    String::from_utf8_lossy(rel).into_owned()
}

/// Why garita will not write `path` from a tree, when it will not: a component that is empty,
/// `.`, `..` or `.git` in any case would leave the directory or reach a repository.
pub fn refused_path(path: &[u8]) -> Option<String> {
    let bad = path
        .split(|b| *b == b'/')
        .find(|c| c.is_empty() || *c == b"." || *c == b".." || c.eq_ignore_ascii_case(b".git"))?;
    Some(format!(
        "the tree holds `{}`, whose component `{}` garita will not write",
        shown(path),
        shown(bad)
    ))
}

pub fn write_file(path: &Path, bytes: &[u8], executable: bool) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, if executable { 0o755 } else { 0o644 });
    #[cfg(not(unix))]
    let _ = executable;
    io::Write::write_all(&mut options.open(path)?, bytes)
}

#[cfg(unix)]
pub fn write_link(path: &Path, target: &[u8]) -> io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    std::os::unix::fs::symlink(std::ffi::OsStr::from_bytes(target), path)
}

#[cfg(not(unix))]
pub fn write_link(_path: &Path, _target: &[u8]) -> io::Result<()> {
    Err(io::Error::other("garita writes a symlink only on unix"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_that_leaves_the_directory_or_reaches_git_is_refused() {
        for bad in [
            &b"../x"[..],
            b"a/../b",
            b".git/config",
            b"a/.GIT/x",
            b"a//b",
            b"./a",
            b"a/",
        ] {
            assert!(refused_path(bad).is_some(), "{}", shown(bad));
        }
        for good in [&b"a/b.txt"[..], b".gitignore", b"a/.github/x", b"\xff/x"] {
            assert_eq!(refused_path(good), None, "{}", shown(good));
        }
    }
}
