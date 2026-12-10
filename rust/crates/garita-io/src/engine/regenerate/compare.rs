//! What the generator wrote against what is committed: byte for byte under `paths`, and every
//! other file of the tree for the `outside-paths` note.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Read, Write};
use std::path::Path;
use std::time::Instant;

use garita_core::regenerate::{MAX_FILE_BYTES, Rule};
use garita_core::report::Finding;
use sha2::Digest;

use super::workspace::{Node, Workspace, shown, under, walk};
use super::{
    Blob, Extracted, Halt, Job, Stop, Sum, file_finding, generated, rule_finding, too_large,
};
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
    extracted: &Extracted,
    deadline: Instant,
    log: &Path,
) -> Result<Compared, Halt> {
    let committed = &extracted.committed;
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
    findings.extend(outside(
        job,
        ws,
        entries,
        &extracted.sums,
        &written,
        deadline,
    )?);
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

fn unreadable(path: &[u8], e: &io::Error) -> Stop {
    Stop::environment(format!(
        "could not read `{}` after the generator ran: {e}",
        shown(path)
    ))
}

/// The bytes at a path the walk found under `paths`: a file's content or a symlink's target.
fn bytes_at(job: &Job<'_>, ws: &Workspace, path: &[u8], node: &Node) -> Result<Vec<u8>, Halt> {
    match node {
        Node::Symlink(target) => Ok(target.clone()),
        Node::File { .. } => {
            let at = under(&ws.tree(), path)?;
            let file = fs::File::open(&at).map_err(|e| unreadable(path, &e))?;
            let len = file.metadata().map_err(|e| unreadable(path, &e))?.len();
            if len > MAX_FILE_BYTES {
                return Err(too_large(job, path, len));
            }
            let mut bytes = Vec::new();
            file.take(MAX_FILE_BYTES + 1)
                .read_to_end(&mut bytes)
                .map_err(|e| unreadable(path, &e))?;
            if bytes.len() as u64 > MAX_FILE_BYTES {
                return Err(too_large(job, path, bytes.len() as u64));
            }
            Ok(bytes)
        }
        Node::Other => Ok(Vec::new()),
    }
}

/// Whether what the walk found at `path` holds other bytes than `sum`, read in a stream and only
/// when the lengths agree.
fn differs_from(
    ws: &Workspace,
    path: &[u8],
    node: &Node,
    sum: &Sum,
    deadline: Instant,
) -> Result<bool, Stop> {
    match node {
        Node::Symlink(target) => Ok(Sum::of(target) != *sum),
        Node::File { .. } => {
            let at = under(&ws.tree(), path)?;
            let file = fs::File::open(&at).map_err(|e| unreadable(path, &e))?;
            let len = file.metadata().map_err(|e| unreadable(path, &e))?.len();
            if len != sum.len {
                return Ok(true);
            }
            let mut bounded = file.take(sum.len.saturating_add(1));
            let mut hasher = sha2::Sha256::new();
            let mut buf = vec![0; 64 * 1024];
            let mut read = 0u64;
            loop {
                if Instant::now() >= deadline {
                    return Err(Stop::TimedOut);
                }
                let n = bounded.read(&mut buf).map_err(|e| unreadable(path, &e))?;
                if n == 0 {
                    break;
                }
                hasher.update(&buf[..n]);
                read += n as u64;
            }
            let found: [u8; 32] = hasher.finalize().into();
            Ok(read != sum.len || found != sum.sha256)
        }
        Node::Other => Ok(true),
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
) -> Result<Option<Finding>, Halt> {
    let at = &job.tree.as_str()[..7.min(job.tree.as_str().len())];
    let Some(kind) = node_kind(node) else {
        let message = format!(
            "differs from what the generator writes at {at}: it writes something that is neither a file nor a symlink"
        );
        return Ok(Some(file_finding(job, Rule::Differs, path, message)));
    };
    let bytes = bytes_at(job, ws, path, node)?;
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
/// deleted, each blob compared by length and SHA-256 with what is on disk.
fn outside(
    job: &Job<'_>,
    ws: &Workspace,
    entries: &[TreeEntry],
    sums: &BTreeMap<Vec<u8>, Sum>,
    written: &BTreeMap<Vec<u8>, Node>,
    deadline: Instant,
) -> Result<Option<Finding>, Stop> {
    let mut created = Vec::new();
    let mut changed = Vec::new();
    let mut deleted = Vec::new();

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
            Some(node) => {
                if Instant::now() >= deadline {
                    return Err(Stop::TimedOut);
                }
                let differs = match sums.get(&e.path) {
                    Some(sum) => differs_from(ws, &e.path, node, sum, deadline)?,
                    None => true,
                };
                if differs {
                    changed.push(shown(&e.path));
                }
            }
        }
    }
    for path in written.keys() {
        if !tracked.contains(path.as_slice()) && !generated(job.spec, path) {
            created.push(shown(path));
        }
    }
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
