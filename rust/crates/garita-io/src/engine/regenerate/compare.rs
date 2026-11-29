//! What the generator wrote against what is committed: byte for byte under `paths`, and every
//! other file of the tree for the `outside-paths` note.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::Path;
use std::time::Instant;

use garita_core::regenerate::Rule;
use garita_core::report::Finding;

use super::workspace::{Node, Workspace, shown, under, walk};
use super::{Blob, Job, Stop, file_finding, generated, rule_finding};
use crate::git::{self, EntryKind, TreeEntry};

const LISTED: usize = 10;

pub struct Compared {
    pub findings: Vec<Finding>,
    pub examined: u64,
}

pub fn compare(
    job: &Job<'_>,
    ws: &Workspace,
    entries: &[TreeEntry],
    committed: &BTreeMap<Vec<u8>, Blob>,
    deadline: Instant,
    log: &Path,
) -> Result<Compared, Stop> {
    let written = walk(&ws.tree())?;
    let mut paths: BTreeSet<&Vec<u8>> = committed.keys().collect();
    paths.extend(written.keys().filter(|p| generated(job.spec, p)));
    let mut findings = Vec::new();
    for path in &paths {
        let found = match (committed.get(*path), written.get(*path)) {
            (Some(blob), Some(node)) => differs(job, ws, path, blob, node, deadline, log)?,
            (None, Some(_)) => Some(file_finding(
                job,
                Rule::Missing,
                path,
                "the generator writes this file and it is not committed".to_string(),
            )),
            (Some(_), None) => Some(file_finding(
                job,
                Rule::Extra,
                path,
                "this file is committed and the generator does not write it".to_string(),
            )),
            (None, None) => None,
        };
        findings.extend(found);
    }
    findings.extend(outside(job, ws, entries, &written, deadline)?);
    Ok(Compared {
        findings,
        examined: u64::try_from(paths.len()).unwrap_or(u64::MAX),
    })
}

fn kind_word(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::File { executable: false } => "a file",
        EntryKind::File { executable: true } => "an executable file",
        EntryKind::Symlink => "a symlink",
        EntryKind::Gitlink => "a submodule",
    }
}

fn node_kind(node: &Node) -> Option<EntryKind> {
    match node {
        Node::File { executable } => Some(EntryKind::File {
            executable: *executable,
        }),
        Node::Symlink(_) => Some(EntryKind::Symlink),
        Node::Other => None,
    }
}

/// The bytes at a path the walk found: a file's content or a symlink's target.
fn bytes_at(ws: &Workspace, path: &[u8], node: &Node) -> Result<Vec<u8>, Stop> {
    match node {
        Node::Symlink(target) => Ok(target.clone()),
        Node::File { .. } => fs::read(under(&ws.tree(), path)?).map_err(|e| {
            Stop::environment(format!(
                "could not read `{}` after the generator ran: {e}",
                shown(path)
            ))
        }),
        Node::Other => Ok(Vec::new()),
    }
}

fn differs(
    job: &Job<'_>,
    ws: &Workspace,
    path: &[u8],
    blob: &Blob,
    node: &Node,
    deadline: Instant,
    log: &Path,
) -> Result<Option<Finding>, Stop> {
    let at = &job.tree.as_str()[..7.min(job.tree.as_str().len())];
    let Some(kind) = node_kind(node) else {
        let message = format!(
            "differs from what the generator writes at {at}: it writes something that is neither a file nor a symlink"
        );
        return Ok(Some(file_finding(job, Rule::Differs, path, message)));
    };
    let bytes = bytes_at(ws, path, node)?;
    if kind == blob.kind && bytes == blob.bytes {
        return Ok(None);
    }
    let changed = diff(ws, path, &blob.bytes, &bytes, deadline, log)?;
    let how = if kind != blob.kind {
        format!(
            "committed as {}, written as {}",
            kind_word(blob.kind),
            kind_word(kind)
        )
    } else {
        match changed {
            0 => "its bytes differ".to_string(),
            1 => "1 line changed".to_string(),
            n => format!("{n} lines changed"),
        }
    };
    let message = format!("differs from what the generator writes at {at}: {how}");
    Ok(Some(file_finding(job, Rule::Differs, path, message)))
}

/// Appends the unified diff of the two sides to the check's output and returns how many lines
/// changed.
fn diff(
    ws: &Workspace,
    path: &[u8],
    committed: &[u8],
    written: &[u8],
    deadline: Instant,
    log: &Path,
) -> Result<u64, Stop> {
    let dir = ws.diff();
    let io =
        |e: std::io::Error| Stop::environment(format!("could not diff `{}`: {e}", shown(path)));
    fs::write(dir.join("committed"), committed).map_err(io)?;
    fs::write(dir.join("generated"), written).map_err(io)?;
    let (changed, patch) = git::diff_files(&dir, ws.base(), "committed", "generated", deadline)
        .map_err(|e| Stop::git(e, "diff the generated file"))?;
    let mut out = fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(log)
        .map_err(io)?;
    writeln!(out, "==> {} <==\n{patch}", shown(path)).map_err(io)?;
    Ok(changed)
}

/// The `outside-paths` note: files outside `paths` that the generator created, changed or
/// deleted, each blob compared byte for byte with what is on disk.
fn outside(
    job: &Job<'_>,
    ws: &Workspace,
    entries: &[TreeEntry],
    written: &BTreeMap<Vec<u8>, Node>,
    deadline: Instant,
) -> Result<Option<Finding>, Stop> {
    let mut created = Vec::new();
    let mut changed = Vec::new();
    let mut deleted = Vec::new();
    let mut same_kind: Vec<&TreeEntry> = Vec::new();
    let tracked: BTreeSet<&[u8]> = entries
        .iter()
        .filter(|e| e.kind != EntryKind::Gitlink)
        .map(|e| e.path.as_slice())
        .collect();
    for e in entries.iter().filter(|e| e.kind != EntryKind::Gitlink) {
        if generated(job.spec, &e.path) {
            continue;
        }
        match written.get(&e.path) {
            None => deleted.push(shown(&e.path)),
            Some(node) if node_kind(node) != Some(e.kind) => changed.push(shown(&e.path)),
            Some(_) => same_kind.push(e),
        }
    }
    for path in written.keys() {
        if !tracked.contains(path.as_slice()) && !generated(job.spec, path) {
            created.push(shown(path));
        }
    }
    changed.extend(changed_content(job, ws, &same_kind, written, deadline)?);
    changed.sort();
    let parts: Vec<String> = [
        ("created", created),
        ("changed", changed),
        ("deleted", deleted),
    ]
    .into_iter()
    .filter(|(_, list)| !list.is_empty())
    .map(|(verb, list)| format!("{verb} {}", listed(&list)))
    .collect();
    if parts.is_empty() {
        return Ok(None);
    }
    let message = format!(
        "the generator wrote outside `paths`: it {}",
        parts.join("; ")
    );
    Ok(Some(rule_finding(job, Rule::OutsidePaths, None, message)))
}

fn changed_content(
    job: &Job<'_>,
    ws: &Workspace,
    entries: &[&TreeEntry],
    written: &BTreeMap<Vec<u8>, Node>,
    deadline: Instant,
) -> Result<Vec<String>, Stop> {
    let oids: Vec<&str> = entries.iter().map(|e| e.oid.as_str()).collect();
    let mut changed = Vec::new();
    let mut failure = None;
    let mut sink = |i: usize, body: &[u8]| -> Result<(), String> {
        let Some((e, node)) = entries
            .get(i)
            .and_then(|e| Some((e, written.get(&e.path)?)))
        else {
            return Err("git returned more blobs than asked for".to_string());
        };
        match bytes_at(ws, &e.path, node) {
            Ok(bytes) if bytes != body => changed.push(shown(&e.path)),
            Ok(_) => {}
            Err(stop) => {
                failure = Some(stop);
                return Err(String::new());
            }
        }
        Ok(())
    };
    let read = git::cat_blobs(job.root, &oids, deadline, &mut sink);
    if let Some(stop) = failure {
        return Err(stop);
    }
    read.map_err(|e| Stop::git(e, "read the tree"))?;
    Ok(changed)
}

fn listed(names: &[String]) -> String {
    let shown: Vec<String> = names
        .iter()
        .take(LISTED)
        .map(|n| format!("`{n}`"))
        .collect();
    match names.len().saturating_sub(LISTED) {
        0 => shown.join(", "),
        more => format!("{} and {more} more", shown.join(", ")),
    }
}
