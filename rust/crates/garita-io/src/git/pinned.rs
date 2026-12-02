//! A pinned git dir read as files, so none of its config, hooks or replace refs reach garita.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use garita_core::ObjectId;

/// What `garita policy` needs from a pinned git dir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pinned {
    /// The object directory of the repository's common dir.
    pub objects: PathBuf,
    /// The commit HEAD names; `None` on an unborn branch.
    pub head: Option<ObjectId>,
}

/// Reads HEAD and the object directory from `git_dir`, a linked worktree's included.
pub fn pinned(git_dir: &Path) -> Result<Pinned, String> {
    let common = common_dir(git_dir)?;
    if common.join("reftable").exists() {
        return Err("the repository keeps its refs in a reftable, which garita cannot read".into());
    }
    let head =
        read(&git_dir.join("HEAD"))?.ok_or_else(|| format!("{} has no HEAD", git_dir.display()))?;
    Ok(Pinned {
        objects: common.join("objects"),
        head: resolve(git_dir, &common, head.trim_end_matches('\n'), 0)?,
    })
}

fn common_dir(git_dir: &Path) -> Result<PathBuf, String> {
    match read(&git_dir.join("commondir"))? {
        Some(text) => Ok(git_dir.join(text.trim_end_matches('\n'))),
        None => Ok(git_dir.to_path_buf()),
    }
}

fn resolve(
    git_dir: &Path,
    common: &Path,
    value: &str,
    depth: u8,
) -> Result<Option<ObjectId>, String> {
    let Some(name) = value.strip_prefix("ref: ") else {
        return value.parse().map(Some).map_err(|e| format!("HEAD: {e}"));
    };
    let safe = name.starts_with("refs/")
        && name
            .split('/')
            .all(|s| !s.is_empty() && s != "." && s != "..");
    if !safe || depth > 4 {
        return Err(format!("HEAD names `{name}`, which garita does not follow"));
    }
    for dir in [git_dir, common] {
        if let Some(text) = read(&dir.join(name))? {
            return resolve(git_dir, common, text.trim_end_matches('\n'), depth + 1);
        }
    }
    let packed = read(&common.join("packed-refs"))?.unwrap_or_default();
    let found = packed
        .lines()
        .filter_map(|line| line.split_once(' '))
        .find(|(_, at)| *at == name);
    if let Some((oid, _)) = found {
        return oid
            .parse()
            .map(Some)
            .map_err(|e| format!("packed-refs: {e}"));
    }
    Ok(None)
}

fn read(path: &Path) -> Result<Option<String>, String> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("could not read {}: {e}", path.display())),
    }
}
