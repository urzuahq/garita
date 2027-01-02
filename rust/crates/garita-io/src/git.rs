//! Repository facts, read by running `git` with an explicit `-C <root>`.

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use crate::shown::{shown, without_root};
use garita_core::ObjectId;
use garita_core::risk::Touched;
use thiserror::Error;

mod isolated;
mod object;
mod objects;
mod tree;

pub use isolated::{Isolated, autocrlf, object_format, objects_dir, version};
pub use objects::{Objects, top_level};
pub use tree::{EntryKind, TreeEntry, cat_blobs, diff_files, ls_modes, ls_tree};

const NULL_DEVICE: &str = if cfg!(windows) { "NUL" } else { "/dev/null" };

#[derive(Debug, Error)]
pub enum GitError {
    #[error("`git` is not installed or not on PATH")]
    GitMissing,
    #[error("could not run `git`: {0}")]
    Spawn(io::Error),
    #[error("the current directory is not inside a git repository")]
    NotARepository,
    #[error("`{0}` does not name a commit in this repository")]
    RefNotFound(String),
    /// A bare name several ref namespaces hold at once, such as a pushed tag and a remote-tracking
    /// branch of the same name: git would read the tag, so it is refused rather than resolved.
    #[error(
        "`{name}` is ambiguous; it names {refs}. Name the full ref, such as refs/remotes/origin/main"
    )]
    Ambiguous { name: String, refs: String },
    /// A tag or local branch has the name of a branch of a remote that is not here under that name.
    #[error(
        "`{name}` is only `{found}` here, which can't stand in for a remote's branch; fetch the branch and name it, such as refs/remotes/origin/main, or name `{found}` itself"
    )]
    StandIn { name: String, found: String },
    #[error("this is a shallow clone, so the merge base with `{0}` is not here")]
    Shallow(String),
    #[error("`{0}` shares no history with HEAD")]
    NoMergeBase(String),
    /// HEAD and the base share more than one merge base (a criss-cross history), so no single
    /// commit the change was cut from can be read; refused rather than resolved to one.
    #[error(
        "HEAD and `{0}` have more than one merge base, so which commits the change added cannot be read; merge `{0}` into the branch, or rebase the branch on it, and run again"
    )]
    ManyMergeBases(String),
    #[error("`git {args}` failed ({status}): {stderr}")]
    Failed {
        args: String,
        status: String,
        stderr: String,
    },
    #[error("`git {args}` printed something unexpected: {output}")]
    Unexpected { args: String, output: String },
    /// A path at a commit holds an entry of another kind than the one asked for: a symlink,
    /// directory or submodule where a file was asked for, or a non-tree where a directory was.
    #[error("{0}")]
    WrongKind(String),
    #[error("`git {0}` ran past its deadline and was killed")]
    TimedOut(String),
    #[error("{0}")]
    Sink(String),
    #[error("blob {index} of the request is {size} bytes, over the limit")]
    TooLarge { index: usize, size: u64 },
    #[error("{object} is {size} bytes, over the {max} garita reads")]
    ObjectTooLarge { object: String, size: u64, max: u64 },
    #[error("could not use the temporary index {path}: {source}")]
    TempIndex { path: String, source: io::Error },
    #[error("could not make the temporary git directory {path}: {source}")]
    TempDir { path: String, source: io::Error },
}

/// A `git` command that ignores user settings that would change its output, and never prompts.
fn command(root: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.arg("-C")
        .arg(root)
        .args([
            "--no-pager",
            "--no-optional-locks",
            "-c",
            "core.quotepath=off",
            "-c",
            "color.ui=never",
            "-c",
            "diff.noprefix=false",
            "-c",
            "diff.relative=false",
            "-c",
            "status.relativePaths=false",
        ])
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ASKPASS", "true")
        .env("LC_ALL", "C")
        .stdin(Stdio::null());
    cmd
}

/// Runs git, returning how to describe the call alongside its output.
fn output(mut cmd: Command) -> Result<(String, Output), GitError> {
    let desc = describe(&cmd);
    let root = cmd.get_args().nth(1).map(PathBuf::from);
    let mut out = cmd.output().map_err(|e| match e.kind() {
        io::ErrorKind::NotFound => GitError::GitMissing,
        _ => GitError::Spawn(e),
    })?;
    if let Some(root) = root {
        let stderr = String::from_utf8_lossy(&out.stderr);
        out.stderr = without_root(&root, &stderr).into_bytes();
    }
    Ok((desc, out))
}

fn describe(cmd: &Command) -> String {
    let args: Vec<String> = cmd
        .get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let skip = args.iter().position(|a| a == "status.relativePaths=false");
    args.get(skip.map_or(0, |i| i + 1)..)
        .unwrap_or_default()
        .join(" ")
}

fn failed(desc: String, out: &Output) -> GitError {
    GitError::Failed {
        args: desc,
        status: out.status.to_string(),
        stderr: String::from_utf8_lossy(&out.stderr).trim().to_string(),
    }
}

/// Runs git and returns stdout, failing on any non-zero exit.
fn run<I, S>(root: &Path, args: I) -> Result<Vec<u8>, GitError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let mut cmd = command(root);
    cmd.args(args);
    run_cmd(cmd)
}

fn run_cmd(cmd: Command) -> Result<Vec<u8>, GitError> {
    let (desc, out) = output(cmd)?;
    if out.status.success() {
        Ok(out.stdout)
    } else {
        Err(failed(desc, &out))
    }
}

fn trimmed(bytes: &[u8]) -> &[u8] {
    let end = bytes
        .iter()
        .rposition(|b| *b != b'\n' && *b != b'\r')
        .map_or(0, |i| i + 1);
    bytes.get(..end).unwrap_or_default()
}

fn line(bytes: &[u8]) -> String {
    String::from_utf8_lossy(trimmed(bytes)).into_owned()
}

fn path_line(bytes: &[u8]) -> PathBuf {
    path_from_bytes(trimmed(bytes))
}

fn object_id(args: &str, bytes: &[u8]) -> Result<ObjectId, GitError> {
    let text = line(bytes);
    text.parse().map_err(|_| GitError::Unexpected {
        args: args.to_string(),
        output: text,
    })
}

#[cfg(unix)]
fn path_from_bytes(bytes: &[u8]) -> PathBuf {
    use std::os::unix::ffi::OsStrExt;
    PathBuf::from(OsStr::from_bytes(bytes))
}

#[cfg(not(unix))]
fn path_from_bytes(bytes: &[u8]) -> PathBuf {
    PathBuf::from(String::from_utf8_lossy(bytes).into_owned())
}

/// Splits NUL-terminated output into paths, dropping duplicates while keeping order.
fn paths(bytes: &[u8]) -> Vec<PathBuf> {
    let mut seen = std::collections::BTreeSet::new();
    bytes
        .split(|b| *b == 0)
        .filter(|p| !p.is_empty())
        .filter(|p| seen.insert(p.to_vec()))
        .map(path_from_bytes)
        .collect()
}

fn absolute(root: &Path, path: PathBuf) -> PathBuf {
    if path.is_absolute() {
        path
    } else {
        root.join(path)
    }
}

/// The top of the working tree that contains `dir`.
pub fn root(dir: &Path) -> Result<PathBuf, GitError> {
    let mut cmd = command(dir);
    cmd.args(["rev-parse", "--show-toplevel"]);
    let (_, out) = output(cmd)?;
    if !out.status.success() {
        return Err(GitError::NotARepository);
    }
    Ok(path_line(&out.stdout))
}

/// HEAD's commit, or `None` in a repository with no commits yet.
pub fn head_commit(root: &Path) -> Result<Option<ObjectId>, GitError> {
    let mut cmd = command(root);
    cmd.args(["rev-parse", "--verify", "--quiet", "HEAD^{commit}"]);
    let (desc, out) = output(cmd)?;
    match out.status.code() {
        Some(0) => object_id("rev-parse HEAD", &out.stdout).map(Some),
        Some(1) => Ok(None),
        _ => Err(failed(desc, &out)),
    }
}

/// Files added, copied, modified or renamed in the index, by their new path.
pub fn staged_files(root: &Path) -> Result<Vec<PathBuf>, GitError> {
    staged(root, "--diff-filter=ACMR")
}

/// The paths the index deletes against HEAD or changes in type, neither of which gives a check
/// input (RFC-3 §3).
pub fn staged_removals(root: &Path) -> Result<Vec<PathBuf>, GitError> {
    staged(root, "--diff-filter=DT")
}

fn staged(root: &Path, filter: &str) -> Result<Vec<PathBuf>, GitError> {
    run(
        root,
        [
            "diff",
            "--cached",
            "--name-only",
            "-z",
            "--no-renames",
            "--no-ext-diff",
            "--ignore-submodules=none",
            filter,
        ],
    )
    .map(|b| paths(&b))
}

/// Staged files whose working copy also differs from the index.
pub fn partly_staged(root: &Path) -> Result<Vec<PathBuf>, GitError> {
    let staged = staged_files(root)?;
    let unstaged = paths(&run(
        root,
        [
            "diff",
            "--name-only",
            "-z",
            "--no-renames",
            "--no-ext-diff",
            "--ignore-submodules=none",
        ],
    )?);
    Ok(staged
        .into_iter()
        .filter(|p| unstaged.contains(p))
        .collect())
}

/// Files that HEAD adds, copies, modifies or renames since its merge base with `base`.
pub fn changed_files(root: &Path, base: &str) -> Result<Vec<PathBuf>, GitError> {
    let merge_base = merge_base(root, base)?;
    files_since(root, &merge_base)
}

/// Files that HEAD adds, copies, modifies or renames since `merge_base`.
pub fn files_since(root: &Path, merge_base: &ObjectId) -> Result<Vec<PathBuf>, GitError> {
    diff_since(root, merge_base, "--diff-filter=ACMR")
}

/// Files that HEAD deletes since `merge_base`.
pub fn deleted_since(root: &Path, merge_base: &ObjectId) -> Result<Vec<PathBuf>, GitError> {
    diff_since(root, merge_base, "--diff-filter=D")
}

/// Files that HEAD deletes since `merge_base` or changes in type, neither of which gives a check
/// input (RFC-3 §3).
pub fn removed_since(root: &Path, merge_base: &ObjectId) -> Result<Vec<PathBuf>, GitError> {
    diff_since(root, merge_base, "--diff-filter=DT")
}

fn diff_since(root: &Path, merge_base: &ObjectId, filter: &str) -> Result<Vec<PathBuf>, GitError> {
    run(
        root,
        [
            "diff",
            "--name-only",
            "-z",
            "--no-renames",
            "--no-ext-diff",
            "--ignore-submodules=none",
            filter,
            merge_base.as_str(),
            "HEAD",
            "--",
        ],
    )
    .map(|b| paths(&b))
}

/// Every path that differs from `merge_base`, a rename naming its old path too: in the index
/// when `staged`, else in HEAD.
pub fn touched_since(
    root: &Path,
    merge_base: &ObjectId,
    staged: bool,
) -> Result<Vec<Touched>, GitError> {
    let mut cmd = command(root);
    cmd.args([
        "diff",
        "--name-status",
        "-z",
        "-M",
        "--no-ext-diff",
        "--ignore-submodules=none",
    ]);
    if staged {
        cmd.arg("--cached");
    }
    cmd.arg(merge_base.as_str());
    if !staged {
        cmd.arg("HEAD");
    }
    cmd.arg("--");
    let out = run_cmd(cmd)?;
    let mut fields = out
        .split(|b| *b == 0)
        .map(|f| String::from_utf8_lossy(f).into_owned());
    let mut touched = Vec::new();
    while let Some(status) = fields.next().filter(|s| !s.is_empty()) {
        let unexpected = || GitError::Unexpected {
            args: "diff --name-status".into(),
            output: status.clone(),
        };
        let first = fields.next().ok_or_else(unexpected)?;
        touched.push(if status.starts_with('R') {
            Touched::renamed(&first, &fields.next().ok_or_else(unexpected)?)
        } else if status.starts_with('C') {
            Touched::path(&fields.next().ok_or_else(unexpected)?)
        } else {
            Touched::path(&first)
        });
    }
    Ok(touched)
}

/// A `git diff` of HEAD, or the index when `staged`, against `merge_base`, that no diff driver,
/// text conversion, submodule setting or filesystem monitor configured in the repository can change,
/// and that never fetches a missing object from a promisor remote.
fn plain_diff(root: &Path, merge_base: &ObjectId, staged: bool, args: &[&str]) -> Command {
    let mut cmd = command(root);
    // A lazy fetch can start a process that calls setsid and so outlives the deadline's group kill.
    cmd.env("GIT_NO_LAZY_FETCH", "1");
    cmd.args([
        "-c",
        "core.fsmonitor=false",
        "diff",
        "--no-renames",
        "--no-ext-diff",
        "--no-textconv",
        "--ignore-submodules=none",
    ])
    .args(args);
    if staged {
        cmd.arg("--cached");
    }
    cmd.arg(merge_base.as_str());
    if !staged {
        cmd.arg("HEAD");
    }
    cmd.arg("--");
    cmd
}

fn literal(path: &[u8]) -> OsString {
    let mut spec = OsString::from(":(literal)");
    spec.push(path_from_bytes(path).into_os_string());
    spec
}

/// A path that differs from the merge base, as git's bytes and as text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffPath {
    pub bytes: Vec<u8>,
    pub name: String,
    /// A submodule's commit on either side.
    pub gitlink: bool,
}

/// Every path that differs from `merge_base`, with no rename detection.
pub fn raw_changes(
    root: &Path,
    merge_base: &ObjectId,
    staged: bool,
    deadline: Instant,
) -> Result<Vec<DiffPath>, GitError> {
    let out = run_until(
        plain_diff(root, merge_base, staged, &["--raw", "-z"]),
        deadline,
    )?;
    let mut fields = out.split(|b| *b == 0).filter(|f| !f.is_empty());
    let mut changed = Vec::new();
    while let Some(meta) = fields.next() {
        let meta = String::from_utf8_lossy(meta).into_owned();
        let modes: Vec<&str> = meta.trim_start_matches(':').split(' ').take(2).collect();
        let path = fields.next().ok_or_else(|| GitError::Unexpected {
            args: "diff --raw".into(),
            output: meta.clone(),
        })?;
        changed.push(DiffPath {
            bytes: path.to_vec(),
            name: String::from_utf8_lossy(path).into_owned(),
            gitlink: modes.contains(&"160000"),
        });
    }
    Ok(changed)
}

/// Each of `paths` that differs from `merge_base`, and whether git reports it as binary.
pub fn numstat(
    root: &Path,
    merge_base: &ObjectId,
    staged: bool,
    paths: &[&[u8]],
    deadline: Instant,
) -> Result<Vec<(Vec<u8>, bool)>, GitError> {
    let mut cmd = plain_diff(root, merge_base, staged, &["--numstat", "-z"]);
    cmd.args(paths.iter().map(|p| literal(p)));
    let out = run_until(cmd, deadline)?;
    let mut changed = Vec::new();
    for record in out.split(|b| *b == 0).filter(|r| !r.is_empty()) {
        let mut fields = record.splitn(3, |b| *b == b'\t');
        let (Some(added), Some(_), Some(path)) = (fields.next(), fields.next(), fields.next())
        else {
            return Err(GitError::Unexpected {
                args: "diff --numstat".into(),
                output: String::from_utf8_lossy(record).into_owned(),
            });
        };
        changed.push((path.to_vec(), added == b"-"));
    }
    Ok(changed)
}

/// The `-U0` patch of one path against `merge_base`, read as text whatever its attributes say.
pub fn patch(
    root: &Path,
    merge_base: &ObjectId,
    staged: bool,
    path: &[u8],
    deadline: Instant,
) -> Result<String, GitError> {
    let args = ["--text", "-U0", "--no-color"];
    let mut cmd = plain_diff(root, merge_base, staged, &args);
    cmd.arg(literal(path));
    run_until(cmd, deadline).map(|b| String::from_utf8_lossy(&b).into_owned())
}

/// Runs git like [`run_cmd`], killing it once `deadline` passes.
fn run_until(cmd: Command, deadline: Instant) -> Result<Vec<u8>, GitError> {
    run_until_codes(cmd, deadline, &[0])
}

/// [`run_until`], taking any exit code in `ok` as success.
fn run_until_codes(cmd: Command, deadline: Instant, ok: &[i32]) -> Result<Vec<u8>, GitError> {
    run_until_fed(cmd, deadline, ok, Vec::new())
}

/// [`run_until_codes`], writing `input` to git's standard input.
fn run_until_fed(
    mut cmd: Command,
    deadline: Instant,
    ok: &[i32],
    input: Vec<u8>,
) -> Result<Vec<u8>, GitError> {
    let desc = describe(&cmd);
    let root = cmd.get_args().nth(1).map(PathBuf::from);
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    if !input.is_empty() {
        cmd.stdin(Stdio::piped());
    }
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    let mut child = cmd.spawn().map_err(|e| match e.kind() {
        io::ErrorKind::NotFound => GitError::GitMissing,
        _ => GitError::Spawn(e),
    })?;
    if let Some(mut stdin) = child.stdin.take() {
        thread::spawn(move || {
            use std::io::Write;
            let _ = stdin.write_all(&input);
        });
    }
    let drain = |stream: Option<Box<dyn io::Read + Send>>| {
        thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(mut stream) = stream {
                let _ = stream.read_to_end(&mut bytes);
            }
            bytes
        })
    };
    let stdout = drain(
        child
            .stdout
            .take()
            .map(|s| Box::new(s) as Box<dyn io::Read + Send>),
    );
    let stderr = drain(
        child
            .stderr
            .take()
            .map(|s| Box::new(s) as Box<dyn io::Read + Send>),
    );
    let status = loop {
        if Instant::now() >= deadline {
            crate::process::kill_group(child.id());
            let _ = child.kill();
            let _ = child.wait();
            return Err(GitError::TimedOut(desc));
        }
        match child.try_wait().map_err(GitError::Spawn)? {
            Some(status) => break status,
            None => thread::sleep(Duration::from_millis(5)),
        }
    };
    let stdout = stdout.join().unwrap_or_default();
    let stderr = stderr.join().unwrap_or_default();
    if status.code().is_some_and(|c| ok.contains(&c)) {
        return Ok(stdout);
    }
    let stderr = String::from_utf8_lossy(&stderr);
    let stderr = match root {
        Some(root) => without_root(&root, &stderr),
        None => stderr.into_owned(),
    };
    Err(GitError::Failed {
        args: desc,
        status: status.to_string(),
        stderr: stderr.trim().to_string(),
    })
}

const SHOW_TIMEOUT: Duration = Duration::from_secs(60);

/// The text of `path` in commit `rev`, or `None` when the commit has no such file. A file over
/// 1 MiB is an error.
pub fn show_file(root: &Path, rev: &str, path: &str) -> Result<Option<String>, GitError> {
    let spec = format!("{rev}:{path}");
    let mut cmd = command(root);
    cmd.args([
        "rev-parse",
        "--verify",
        "--quiet",
        "--end-of-options",
        &spec,
    ]);
    let (desc, out) = output(cmd)?;
    let blob = match out.status.code() {
        Some(0) => object_id("rev-parse", &out.stdout)?,
        Some(1 | 128) => return Ok(None),
        _ => return Err(failed(desc, &out)),
    };
    let deadline = Instant::now() + SHOW_TIMEOUT;
    let bytes = objects::capped(root, blob.as_str(), "blob", objects::FILE_MAX, deadline)?;
    Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
}

/// The merge base of HEAD and `base`.
pub fn merge_base(root: &Path, base: &str) -> Result<ObjectId, GitError> {
    tip_and_merge_base(root, base).map(|(_, merge_base)| merge_base)
}

/// Whether a single ref holds `full` (a fully-qualified `refs/...` name).
fn ref_exists(root: &Path, full: &str) -> Result<bool, GitError> {
    let mut cmd = command(root);
    cmd.args(["show-ref", "--verify", "--quiet", full]);
    let (desc, out) = output(cmd)?;
    match out.status.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err(failed(desc, &out)),
    }
}

/// The full refs a name resolves to, in git's own precedence order. A name already under `refs/`
/// is checked as the one ref it is. For any other name, every namespace git would try is checked,
/// so a bare name several hold at once (a tag and a remote-tracking branch, say) yields more than
/// one. A name no ref holds, such as a raw object id, yields none.
pub fn matching_refs(root: &Path, name: &str) -> Result<Vec<String>, GitError> {
    if name.starts_with("refs/") {
        return Ok(if ref_exists(root, name)? {
            vec![name.to_string()]
        } else {
            Vec::new()
        });
    }
    let candidates = [
        format!("refs/{name}"),
        format!("refs/tags/{name}"),
        format!("refs/heads/{name}"),
        format!("refs/remotes/{name}"),
        format!("refs/remotes/{name}/HEAD"),
    ];
    let mut args = vec!["for-each-ref", "--format=%(refname)", "--"];
    args.extend(candidates.iter().map(String::as_str));
    let out = run(root, args)?;
    let held: HashSet<String> = String::from_utf8_lossy(&out)
        .lines()
        .map(str::to_string)
        .collect();
    Ok(candidates
        .into_iter()
        .filter(|c| held.contains(c))
        .collect())
}

/// `rev` with the name it starts from replaced by the one full ref that holds it, so git can't
/// read another: `None` when it is a full ref that isn't here. A name several refs hold, and a tag
/// or local branch that has the place of a remote's branch, are refused.
fn exact(root: &Path, rev: &str) -> Result<Option<String>, GitError> {
    let end = [rev.find(['^', '~', ':']), rev.find("@{")]
        .into_iter()
        .flatten()
        .min()
        .unwrap_or(rev.len());
    let (name, suffix) = rev.split_at(end);
    let as_written = || Ok(Some(rev.to_string()));
    if name.is_empty() || matches!(name, "@" | "HEAD") || name.parse::<ObjectId>().is_ok() {
        return as_written();
    }
    let refs = matching_refs(root, name)?;
    let ambiguous = |refs: String| GitError::Ambiguous {
        name: name.to_string(),
        refs,
    };
    let one = match refs.as_slice() {
        [] if name.starts_with("refs/") => return Ok(None),
        [] => return as_written(),
        [one] => one,
        many => return Err(ambiguous(many.join(", "))),
    };
    if name.starts_with("refs/") {
        return as_written();
    }
    if !one.starts_with("refs/remotes/") && takes_a_branchs_place(root, name, one)? {
        return Err(GitError::StandIn {
            name: name.to_string(),
            found: one.clone(),
        });
    }
    let hex = (4..40).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_hexdigit());
    if hex && !run(root, ["rev-parse", &format!("--disambiguate={name}")])?.is_empty() {
        return Err(ambiguous(format!("{one} and the short id of an object")));
    }
    // git reads `@{upstream}` and its like only after a branch's short name.
    let dated = suffix.strip_prefix("@{").and_then(|s| s.chars().next());
    if dated.is_some_and(|c| !c.is_ascii_digit()) {
        return as_written();
    }
    Ok(Some(format!("{one}{suffix}")))
}

/// Whether `name`, held by the tag or local branch `one` alone, is how a remote's branch or a
/// local one is named.
fn takes_a_branchs_place(root: &Path, name: &str, one: &str) -> Result<bool, GitError> {
    let first = name.split_once('/').map(|(first, _)| first);
    let remotes = remotes(root)?;
    if first.is_some_and(|f| remotes.iter().any(|r| r == f)) {
        return Ok(true);
    }
    if !one.starts_with("refs/tags/") || first == Some("tags") {
        return Ok(false);
    }
    if matches!(first, Some("heads" | "remotes")) {
        return Ok(true);
    }
    for remote in &remotes {
        if ref_exists(root, &format!("refs/remotes/{remote}/{name}"))? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The commit `base` names and its merge base with HEAD, both from one reading of `base`.
pub fn tip_and_merge_base(root: &Path, base: &str) -> Result<(ObjectId, ObjectId), GitError> {
    let tip = match resolve_commit(root, base) {
        Ok(Some(tip)) => tip,
        Ok(None) | Err(GitError::Failed { .. }) => {
            return Err(GitError::RefNotFound(base.to_string()));
        }
        Err(e) => return Err(e),
    };
    let mut cmd = command(root);
    cmd.args([
        "merge-base",
        "--all",
        "HEAD",
        "--end-of-options",
        tip.as_str(),
    ]);
    let (desc, out) = output(cmd)?;
    if !out.status.success() {
        if is_shallow(root)? {
            return Err(GitError::Shallow(base.to_string()));
        }
        return match out.status.code() {
            Some(1) => Err(GitError::NoMergeBase(base.to_string())),
            _ => Err(failed(desc, &out)),
        };
    }
    // More than one merge base (a criss-cross history) leaves no single commit the change was cut
    // from, so which paths it added cannot be read reliably: refuse rather than pick one of them.
    let stdout = String::from_utf8_lossy(&out.stdout);
    let mut bases = stdout.lines().filter(|l| !l.trim().is_empty());
    let first = bases
        .next()
        .ok_or_else(|| GitError::NoMergeBase(base.to_string()))?;
    if bases.next().is_some() {
        return Err(GitError::ManyMergeBases(base.to_string()));
    }
    Ok((tip, object_id("merge-base", first.as_bytes())?))
}

/// A worktree at a commit with nothing checked out, so its HEAD names the commit and no file of
/// it is on disk; removed when dropped.
pub struct Unchecked {
    root: PathBuf,
    pub dir: PathBuf,
}

impl Unchecked {
    pub fn add(root: &Path, commit: &ObjectId) -> Result<Self, GitError> {
        let dir = std::env::temp_dir().join(format!("garita-head-{}", ulid::Ulid::generate()));
        run(
            root,
            [
                OsStr::new("-c"),
                OsStr::new(&format!("core.hooksPath={NULL_DEVICE}")),
                OsStr::new("worktree"),
                OsStr::new("add"),
                OsStr::new("--quiet"),
                OsStr::new("--detach"),
                OsStr::new("--no-checkout"),
                dir.as_os_str(),
                OsStr::new(commit.as_str()),
            ],
        )?;
        Ok(Self {
            root: root.to_path_buf(),
            dir,
        })
    }
}

impl Drop for Unchecked {
    fn drop(&mut self) {
        let removed = run(
            &self.root,
            [
                OsStr::new("worktree"),
                OsStr::new("remove"),
                OsStr::new("--force"),
                self.dir.as_os_str(),
            ],
        );
        if removed.is_err() {
            let _ = fs::remove_dir_all(&self.dir);
            let _ = run(&self.root, ["worktree", "prune"]);
        }
    }
}

/// The commit `rev` names, or `None` when it names none. A full ref is that ref or nothing, and a
/// short name only the one ref that holds it.
pub fn resolve_commit(root: &Path, rev: &str) -> Result<Option<ObjectId>, GitError> {
    let Some(rev) = exact(root, rev)? else {
        return Ok(None);
    };
    let spec = format!("{rev}^{{commit}}");
    let mut cmd = command(root);
    cmd.args([
        "rev-parse",
        "--verify",
        "--quiet",
        "--end-of-options",
        &spec,
    ]);
    let (desc, out) = output(cmd)?;
    match out.status.code() {
        Some(0) => object_id("rev-parse", &out.stdout).map(Some),
        Some(1) => Ok(None),
        _ => Err(failed(desc, &out)),
    }
}

/// Whether `id` is the id of a tree in this repository, not merely something that peels to one.
pub fn is_tree(root: &Path, id: &str) -> Result<bool, GitError> {
    let spec = format!("{id}^{{tree}}");
    let mut cmd = command(root);
    cmd.args([
        "rev-parse",
        "--verify",
        "--quiet",
        "--end-of-options",
        &spec,
    ]);
    let (desc, out) = output(cmd)?;
    match out.status.code() {
        Some(0) => Ok(object_id("rev-parse", &out.stdout)?.as_str() == id),
        Some(1) => Ok(false),
        _ => Err(failed(desc, &out)),
    }
}

/// The short name of the checked-out branch, or `None` on a detached HEAD.
pub fn current_branch(root: &Path) -> Result<Option<String>, GitError> {
    let mut cmd = command(root);
    cmd.args(["symbolic-ref", "--quiet", "--short", "HEAD"]);
    let (desc, out) = output(cmd)?;
    match out.status.code() {
        Some(0) => Ok(Some(line(&out.stdout))),
        Some(1) => Ok(None),
        _ => Err(failed(desc, &out)),
    }
}

/// The full ref the symbolic ref `name` points at; `None` when there is no such symbolic ref.
pub fn symbolic_ref(root: &Path, name: &str) -> Result<Option<String>, GitError> {
    let mut cmd = command(root);
    cmd.args(["symbolic-ref", "--quiet", name]);
    let (desc, out) = output(cmd)?;
    match out.status.code() {
        Some(0) => Ok(Some(line(&out.stdout))),
        Some(1) => Ok(None),
        _ => Err(failed(desc, &out)),
    }
}

pub fn all_files(root: &Path) -> Result<Vec<PathBuf>, GitError> {
    run(root, ["ls-files", "-z", "--cached"]).map(|b| paths(&b))
}

/// Whether any ref or HEAD reaches a commit; false only in a repository with no history at all.
pub fn has_commits(root: &Path) -> Result<bool, GitError> {
    run(root, ["rev-list", "-n", "1", "--all"]).map(|out| !trimmed(&out).is_empty())
}

pub fn is_shallow(root: &Path) -> Result<bool, GitError> {
    let out = run(root, ["rev-parse", "--is-shallow-repository"])?;
    match line(&out).as_str() {
        "true" => Ok(true),
        "false" => Ok(false),
        other => Err(GitError::Unexpected {
            args: "rev-parse --is-shallow-repository".into(),
            output: other.into(),
        }),
    }
}

/// The tree of a commit-ish.
pub fn tree_of_commit(root: &Path, commit: &str) -> Result<ObjectId, GitError> {
    let spec = format!("{commit}^{{tree}}");
    let mut cmd = command(root);
    cmd.args([
        "rev-parse",
        "--verify",
        "--quiet",
        "--end-of-options",
        &spec,
    ]);
    let (_, out) = output(cmd)?;
    if !out.status.success() {
        return Err(GitError::RefNotFound(commit.to_string()));
    }
    object_id("rev-parse", &out.stdout)
}

/// A copy of the repository's index that is deleted when dropped.
struct TempIndex {
    path: PathBuf,
}

impl TempIndex {
    /// A path for an index that does not exist yet, in the repository's git directory.
    fn fresh(root: &Path) -> Result<Self, GitError> {
        let name = format!("garita-index-{}", ulid::Ulid::generate());
        let path = absolute(
            root,
            path_line(&run(root, ["rev-parse", "--git-path", &name])?),
        );
        Ok(Self { path })
    }

    fn seeded(root: &Path) -> Result<Self, GitError> {
        let real = absolute(
            root,
            path_line(&run(root, ["rev-parse", "--git-path", "index"])?),
        );
        let temp = Self::fresh(root)?;
        let copied = match fs::copy(&real, &temp.path) {
            Ok(_) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(source) => Err(source),
        };
        copied.map_err(|source| GitError::TempIndex {
            path: shown(root, &temp.path),
            source,
        })?;
        Ok(temp)
    }

    fn command(&self, root: &Path) -> Command {
        let mut cmd = command(root);
        cmd.env("GIT_INDEX_FILE", &self.path);
        cmd
    }
}

impl Drop for TempIndex {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
        let mut lock = self.path.clone().into_os_string();
        lock.push(".lock");
        let _ = fs::remove_file(lock);
    }
}

/// The index's tree. `git write-tree` can rewrite the index to store its cache tree, so it
/// runs against a copy and the repository's own index is never written.
pub fn tree_of_index(root: &Path) -> Result<ObjectId, GitError> {
    let temp = TempIndex::seeded(root)?;
    let mut cmd = temp.command(root);
    cmd.arg("write-tree");
    object_id("write-tree", &run_cmd(cmd)?)
}

/// A tree of the working files as they are: tracked files with their current content plus
/// untracked files that are not ignored. Neither the index nor the working tree is touched.
///
/// It does write to the object database: git stores a loose object for each changed or untracked
/// file it hashes, and runs that file's clean filter. Uncommitted changes inside a submodule are
/// not seen, since a submodule is recorded by its commit.
pub fn worktree_tree(root: &Path) -> Result<ObjectId, GitError> {
    let temp = TempIndex::seeded(root)?;
    let mut add = temp.command(root);
    add.args(["add", "-A", "--", "."]);
    // Naming an ignored path, even to exclude it, makes `git add` fail.
    if !is_ignored(root, Path::new(".garita/receipts/"))? {
        add.arg(":(exclude).garita/receipts");
    }
    run_cmd(add)?;
    let mut write = temp.command(root);
    write.arg("write-tree");
    object_id("write-tree", &run_cmd(write)?)
}

/// Whether the working files differ from `tree`.
pub fn dirty(root: &Path, tree: &ObjectId) -> Result<bool, GitError> {
    Ok(worktree_tree(root)? != *tree)
}

/// Where git looks for hooks. A set `core.hooksPath` wins: `~` is expanded as git does, and a
/// relative value is relative to the working tree's root. Unset, it is `--git-path hooks`,
/// which in a linked worktree is the main repository's shared hooks directory.
pub fn hooks_dir(root: &Path) -> Result<PathBuf, GitError> {
    let mut cmd = command(root);
    cmd.args(["config", "--path", "--get", "core.hooksPath"]);
    let (desc, out) = output(cmd)?;
    match out.status.code() {
        Some(0) => {
            let value = trimmed(&out.stdout);
            if !value.is_empty() {
                return Ok(absolute(root, path_from_bytes(value)));
            }
        }
        Some(1) => {}
        _ => return Err(failed(desc, &out)),
    }
    let hooks = run(root, ["rev-parse", "--git-path", "hooks"])?;
    Ok(absolute(root, path_line(&hooks)))
}

/// The worktree's own git directory and the repository's common one (the same outside a
/// linked worktree), both absolute.
pub fn git_dirs(root: &Path) -> Result<[PathBuf; 2], GitError> {
    let own = path_line(&run(root, ["rev-parse", "--absolute-git-dir"])?);
    let common = path_line(&run(root, ["rev-parse", "--git-common-dir"])?);
    let common = absolute(root, common);
    Ok([own, common.canonicalize().unwrap_or(common)])
}

/// Whether `core.hooksPath` is set to a non-empty value.
pub fn hooks_path_set(root: &Path) -> Result<bool, GitError> {
    let mut cmd = command(root);
    cmd.args(["config", "--get", "core.hooksPath"]);
    let (desc, out) = output(cmd)?;
    match out.status.code() {
        Some(0) => Ok(!trimmed(&out.stdout).is_empty()),
        Some(1) => Ok(false),
        _ => Err(failed(desc, &out)),
    }
}

/// The blob hash git gives a file's bytes, with no clean filters applied.
pub fn hash_object(root: &Path, file: &Path) -> Result<ObjectId, GitError> {
    let mut cmd = command(root);
    cmd.args(["hash-object", "--no-filters", "--"]).arg(file);
    object_id("hash-object", &run_cmd(cmd)?)
}

/// Whether the index holds `dir` (relative to `root`) or anything under it, matched ignoring case,
/// as a case-insensitive filesystem reads a differently cased path from the same place.
pub fn tracks_any_under(root: &Path, dir: &str) -> Result<bool, GitError> {
    let spec = format!(":(literal,icase){dir}");
    let out = run(root, ["ls-files", "-z", "--cached", "--", &spec])?;
    Ok(!out.is_empty())
}

/// Whether `ancestor` is `descendant` or one of its ancestors.
pub fn is_ancestor(root: &Path, ancestor: &str, descendant: &str) -> Result<bool, GitError> {
    let mut cmd = command(root);
    cmd.args([
        "merge-base",
        "--is-ancestor",
        "--end-of-options",
        ancestor,
        descendant,
    ]);
    let (desc, out) = output(cmd)?;
    match out.status.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err(failed(desc, &out)),
    }
}

/// The ids on the first-parent line of `tip`: each merge's own side, without what it brought in.
pub fn first_parents(root: &Path, tip: &str) -> Result<HashSet<String>, GitError> {
    let mut cmd = command(root);
    cmd.args(["rev-list", "--first-parent", "--end-of-options", tip]);
    let (desc, out) = output(cmd)?;
    if !out.status.success() {
        return Err(failed(desc, &out));
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::to_string)
        .collect())
}

/// Whether git ignores `path` (relative to `root`).
pub fn is_ignored(root: &Path, path: &Path) -> Result<bool, GitError> {
    let mut cmd = command(root);
    cmd.args(["check-ignore", "-q", "--"]).arg(path);
    let (desc, out) = output(cmd)?;
    match out.status.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err(failed(desc, &out)),
    }
}

/// The names of the repository's remotes.
pub fn remotes(root: &Path) -> Result<Vec<String>, GitError> {
    let out = run(root, ["remote"])?;
    Ok(String::from_utf8_lossy(&out)
        .lines()
        .map(str::to_string)
        .filter(|l| !l.is_empty())
        .collect())
}

/// The fetch URL of the remote `name`, or `None` when it has none.
pub fn remote_url(root: &Path, name: &str) -> Result<Option<String>, GitError> {
    let mut cmd = command(root);
    cmd.args(["config", "--get", &format!("remote.{name}.url")]);
    let (desc, out) = output(cmd)?;
    match out.status.code() {
        Some(0) => Ok(Some(
            String::from_utf8_lossy(&out.stdout).trim().to_string(),
        )),
        Some(1) => Ok(None),
        _ => Err(failed(desc, &out)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_past_its_deadline_is_killed() {
        let (reader, writer) = io::pipe().unwrap();
        let mut cmd = command(Path::new("."));
        cmd.args(["hash-object", "--stdin"]).stdin(reader);
        let (tx, rx) = std::sync::mpsc::channel();
        let started = Instant::now();
        thread::spawn(move || {
            let _ = tx.send(run_until(cmd, started + Duration::from_millis(200)));
        });
        let got = rx.recv_timeout(Duration::from_secs(3));
        drop(writer);
        let got = got.expect("git outlived its deadline by seconds");
        assert!(matches!(got, Err(GitError::TimedOut(_))), "{got:?}");
        assert!(started.elapsed() >= Duration::from_millis(200));
    }

    #[test]
    fn a_command_within_its_deadline_returns_its_output() {
        let mut cmd = command(Path::new("."));
        cmd.arg("--version");
        let later = Instant::now() + Duration::from_secs(600);
        let out = run_until(cmd, later).unwrap();
        assert!(String::from_utf8_lossy(&out).starts_with("git version"));
    }

    #[cfg(unix)]
    #[test]
    fn a_command_past_its_deadline_is_killed_with_every_process_it_started() {
        let dir = std::env::temp_dir().join(format!("garita-group-{}", ulid::Ulid::generate()));
        fs::create_dir_all(&dir).unwrap();
        let pid_file = dir.join("pid");
        let mut cmd = Command::new("sh");
        cmd.arg("-c").arg(format!(
            "sleep 30 >/dev/null 2>&1 & echo $! > '{}'; wait",
            pid_file.display()
        ));
        let got = run_until(cmd, Instant::now() + Duration::from_millis(300));
        assert!(matches!(got, Err(GitError::TimedOut(_))), "{got:?}");
        let pid = fs::read_to_string(&pid_file).unwrap();
        thread::sleep(Duration::from_millis(100));
        let alive = Command::new("kill")
            .args(["-0", pid.trim()])
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success();
        assert!(!alive, "the grandchild outlived the deadline");
        fs::remove_dir_all(&dir).unwrap();
    }
}
