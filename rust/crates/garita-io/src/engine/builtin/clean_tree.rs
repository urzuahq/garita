//! `clean-tree`: every working path is as the tree being judged holds it, and nothing that is
//! not ignored lies beside it (RFC-1 §10).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::time::Instant;

use garita_core::adapter::ToolFinding;
use garita_core::clean_tree::{DIRTY, unclean};
use garita_core::report::{RunError, Severity, rerun_argv};

use super::{Found, Job, Stop};
use crate::engine::regenerate::{bytes_of, refused_path, shown, under};
use crate::git;

pub(super) fn run(job: &Job<'_>, deadline: Instant) -> Result<Found, Stop> {
    let status = git::worktree_status(job.root, job.tree, deadline)
        .map_err(|e| Stop::git(e, "read the working tree"))?;
    let dirty = unclean(&status).map_err(RunError::environment)?;
    let entries =
        git::ls_tree(job.root, job.tree, deadline).map_err(|e| Stop::git(e, "read the tree"))?;
    let examined = u64::try_from(entries.len()).unwrap_or(u64::MAX);
    if dirty.is_empty() {
        let paths: Vec<&[u8]> = entries.iter().map(|e| e.path.as_slice()).collect();
        kept_as_named(job.root, &paths)?;
    }
    let repro = rerun_argv(Some(job.trigger), &[&job.check.name], &[]);
    let findings = dirty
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
    Ok(Found {
        findings,
        examined: Some(examined),
        ..Found::default()
    })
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
