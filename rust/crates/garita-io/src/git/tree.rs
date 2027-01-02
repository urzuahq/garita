//! A tree's entries and blobs read from git objects, as stored, with no attribute applied.

use std::io::{self, BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use garita_core::ObjectId;

use super::{GitError, command, describe, run_until};

/// Takes each blob's index in the request and its bytes; an `Err` stops the read.
pub type BlobSink<'a> = dyn FnMut(usize, &[u8]) -> Result<(), String> + 'a;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    File {
        executable: bool,
    },
    Symlink,
    /// A submodule's commit.
    Gitlink,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeEntry {
    pub kind: EntryKind,
    pub oid: String,
    /// Repository-relative, as git stores it.
    pub path: Vec<u8>,
}

/// Every entry of `tree`, recursively, with a mode garita does not know refused.
pub fn ls_tree(
    root: &Path,
    tree: &ObjectId,
    deadline: Instant,
) -> Result<Vec<TreeEntry>, GitError> {
    let mut cmd = command(root);
    cmd.args(["ls-tree", "-r", "-z", "--full-tree", tree.as_str()]);
    entries(&run_until(cmd, deadline)?)
}

/// Every entry of `tree`, recursively: its mode as git writes it, its object and its path.
pub fn ls_modes(
    root: &Path,
    tree: &ObjectId,
    deadline: Instant,
) -> Result<Vec<(String, String, Vec<u8>)>, GitError> {
    let mut cmd = command(root);
    cmd.args(["ls-tree", "-r", "-z", "--full-tree", tree.as_str()]);
    run_until(cmd, deadline)?
        .split(|b| *b == 0)
        .filter(|line| !line.is_empty())
        .map(fields)
        .collect()
}

/// The entries `git ls-tree -r -z` printed.
pub(super) fn entries(out: &[u8]) -> Result<Vec<TreeEntry>, GitError> {
    out.split(|b| *b == 0)
        .filter(|line| !line.is_empty())
        .map(entry)
        .collect()
}

fn unexpected(line: &[u8]) -> GitError {
    GitError::Unexpected {
        args: "ls-tree".to_string(),
        output: String::from_utf8_lossy(line).into_owned(),
    }
}

fn fields(line: &[u8]) -> Result<(String, String, Vec<u8>), GitError> {
    let unexpected = || unexpected(line);
    let tab = line
        .iter()
        .position(|b| *b == b'\t')
        .ok_or_else(unexpected)?;
    let (head, path) = line.split_at(tab);
    let path = path.get(1..).unwrap_or_default();
    let head = std::str::from_utf8(head).map_err(|_| unexpected())?;
    let mut words = head.split(' ');
    let (Some(mode), Some(_), Some(oid), None) =
        (words.next(), words.next(), words.next(), words.next())
    else {
        return Err(unexpected());
    };
    if path.is_empty() || oid.parse::<ObjectId>().is_err() {
        return Err(unexpected());
    }
    Ok((mode.to_string(), oid.to_string(), path.to_vec()))
}

fn entry(line: &[u8]) -> Result<TreeEntry, GitError> {
    let (mode, oid, path) = fields(line)?;
    let kind = match mode.as_str() {
        "100644" => EntryKind::File { executable: false },
        "100755" => EntryKind::File { executable: true },
        "120000" => EntryKind::Symlink,
        "160000" => EntryKind::Gitlink,
        _ => return Err(unexpected(line)),
    };
    Ok(TreeEntry { kind, oid, path })
}

/// Streams each blob in `oids` to `sink` in order, killing git once `deadline` passes. A blob
/// over `max` bytes stops the read before any of it is held.
pub fn cat_blobs(
    root: &Path,
    oids: &[&str],
    max: u64,
    deadline: Instant,
    sink: &mut BlobSink<'_>,
) -> Result<(), GitError> {
    cat_objects(root, "blob", oids, max, deadline, sink)
}

/// [`cat_blobs`] for objects of `kind`.
pub(super) fn cat_objects(
    root: &Path,
    kind: &str,
    oids: &[&str],
    max: u64,
    deadline: Instant,
    sink: &mut BlobSink<'_>,
) -> Result<(), GitError> {
    let mut cmd = command(root);
    cmd.args(["cat-file", "--batch"]);
    let desc = describe(&cmd);
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    let mut child = cmd.spawn().map_err(|e| match e.kind() {
        io::ErrorKind::NotFound => GitError::GitMissing,
        _ => GitError::Spawn(e),
    })?;
    let stdin = child.stdin.take();
    let stdout = child.stdout.take();
    let child = Arc::new(Mutex::new(child));
    let done = Arc::new(AtomicBool::new(false));
    let killed = Arc::new(AtomicBool::new(false));
    let watchdog = watch(&child, &done, &killed, deadline);
    let list: Vec<u8> = oids
        .iter()
        .flat_map(|o| format!("{o}\n").into_bytes())
        .collect();
    let writer = thread::spawn(move || {
        if let Some(mut stdin) = stdin {
            let _ = stdin.write_all(&list);
        }
    });
    let read = match stdout {
        Some(stdout) => read_batch(BufReader::new(stdout), kind, oids, max, sink),
        None => Err(Batch::Io(io::Error::other("no stdout"))),
    };
    if read.is_err() {
        // git may still be inflating an object no one will read.
        let mut child = lock(&child);
        crate::process::kill_group(child.id());
        let _ = child.kill();
    }
    done.store(true, Ordering::Relaxed);
    let _ = watchdog.join();
    let _ = writer.join();
    let status = lock(&child).wait();
    if killed.load(Ordering::Relaxed) {
        return Err(GitError::TimedOut(desc));
    }
    match read {
        Err(Batch::Sink(message)) => Err(GitError::Sink(message)),
        Err(Batch::TooLarge { index, size }) => Err(GitError::TooLarge { index, size }),
        Err(Batch::Io(e)) => Err(GitError::Unexpected {
            args: desc,
            output: e.to_string(),
        }),
        Ok(()) => match status {
            Ok(s) if s.success() => Ok(()),
            Ok(s) => Err(GitError::Failed {
                args: desc,
                status: s.to_string(),
                stderr: String::new(),
            }),
            Err(e) => Err(GitError::Spawn(e)),
        },
    }
}

fn lock(child: &Mutex<Child>) -> std::sync::MutexGuard<'_, Child> {
    child
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn watch(
    child: &Arc<Mutex<Child>>,
    done: &Arc<AtomicBool>,
    killed: &Arc<AtomicBool>,
    deadline: Instant,
) -> thread::JoinHandle<()> {
    let (child, done, killed) = (Arc::clone(child), Arc::clone(done), Arc::clone(killed));
    thread::spawn(move || {
        while !done.load(Ordering::Relaxed) {
            if Instant::now() >= deadline {
                killed.store(true, Ordering::Relaxed);
                let mut child = lock(&child);
                crate::process::kill_group(child.id());
                let _ = child.kill();
                return;
            }
            thread::sleep(Duration::from_millis(5));
        }
    })
}

/// Longer than any `<oid> <kind> <size>` line.
const HEADER_MAX: u64 = 256;

enum Batch {
    Io(io::Error),
    Sink(String),
    TooLarge { index: usize, size: u64 },
}

fn read_batch(
    mut out: impl BufRead,
    kind: &str,
    oids: &[&str],
    max: u64,
    sink: &mut BlobSink<'_>,
) -> Result<(), Batch> {
    let bad = |what: String| Batch::Io(io::Error::new(io::ErrorKind::InvalidData, what));
    for (i, oid) in oids.iter().enumerate() {
        let mut header = Vec::new();
        io::Read::take(&mut out, HEADER_MAX)
            .read_until(b'\n', &mut header)
            .map_err(Batch::Io)?;
        let header = String::from_utf8_lossy(&header);
        let mut words = header.trim_end().split(' ');
        let size = match (words.next(), words.next(), words.next()) {
            (Some(got), Some(found), Some(size)) if got == *oid && found == kind => {
                size.parse::<u64>()
            }
            _ => {
                return Err(bad(format!(
                    "`{oid}` is not a {kind}: {}",
                    header.trim_end()
                )));
            }
        }
        .map_err(|e| bad(e.to_string()))?;
        if size > max {
            return Err(Batch::TooLarge { index: i, size });
        }
        let size = usize::try_from(size).map_err(|e| bad(e.to_string()))?;
        let mut body = vec![0; size];
        out.read_exact(&mut body).map_err(Batch::Io)?;
        let mut newline = [0u8; 1];
        out.read_exact(&mut newline).map_err(Batch::Io)?;
        sink(i, &body).map_err(Batch::Sink)?;
    }
    Ok(())
}

/// The unified diff of two files outside any repository, and the most lines either side
/// changed; no user, system or repository configuration, attribute or driver is read.
pub fn diff_files(
    dir: &Path,
    ceiling: &Path,
    a: &str,
    b: &str,
    deadline: Instant,
) -> Result<(u64, String), GitError> {
    let mut cmd = Command::new("git");
    cmd.current_dir(dir)
        .args([
            "--no-pager",
            "-c",
            "core.quotepath=off",
            "diff",
            "--no-index",
        ])
        .args(["--no-color", "--no-ext-diff", "--no-textconv", "--text"])
        .args(["--numstat", "--patch", "--", a, b])
        .env_clear()
        .envs(std::env::var_os("PATH").map(|p| ("PATH", p)))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", super::NULL_DEVICE)
        .env("GIT_CEILING_DIRECTORIES", ceiling)
        .env("LC_ALL", "C")
        .stdin(Stdio::null());
    let out = super::run_until_codes(cmd, deadline, &[0, 1])?;
    let text = String::from_utf8_lossy(&out).into_owned();
    let changed = text
        .lines()
        .next()
        .map(|line| {
            line.split('\t')
                .take(2)
                .filter_map(|n| n.parse::<u64>().ok())
                .max()
                .unwrap_or(0)
        })
        .unwrap_or(0);
    let patch = text.split_once("\n\n").map_or(text.as_str(), |(_, p)| p);
    Ok((changed, patch.to_string()))
}
