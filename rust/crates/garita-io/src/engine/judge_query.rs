//! `garita judge`: one verdict for a proposed edit (RFC-13 Phase 1).

use std::collections::BTreeSet;
use std::fmt;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Weak, mpsc};
use std::time::{Duration, Instant};

use garita_core::ObjectId;
use garita_core::config::Config;
use garita_core::judge::{
    self, Asked, MAX_DOCUMENT_BYTES, MAX_PATH_BYTES, MAX_TOTAL_BYTES, Raw, RunRead, SessionCheck,
    Side,
};
use garita_core::policy::{self as core_policy, Facts, PathAnswer};
use garita_core::query::{self, QueryKind};
use garita_core::report::{Report, RunContext, RunError, Severity};
use garita_core::verdict::{Cause, Kind};
use sha2::Digest;

use super::finding::finding;
use super::policy::{self, FlagPins, PolicyRequest, Read, one_pin, read_within, timed_out};
use crate::config_file;
use crate::git::{GitError, Objects};

/// What `garita judge` was asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JudgeRequest {
    pub git_dir: PathBuf,
    pub work_tree: PathBuf,
    /// The work tree root's `<st_dev>:<st_ino>`, as the harness pinned it.
    pub root_id: String,
    /// The target branch's tip, as a full commit id.
    pub base: String,
    /// The forge login of the person attached to the session, echoed in the verdict.
    pub person: Option<String>,
    /// Each path and the full bytes the write would leave.
    pub paths: Vec<(String, Vec<u8>)>,
    /// The ceiling for the whole call.
    pub timeout: Duration,
}

/// One run of a session check on one path's proposed bytes.
#[derive(Debug, Clone)]
pub struct SessionJob {
    pub check: SessionCheck,
    pub path: String,
    pub content: Arc<[u8]>,
    /// The commit whose configuration the tool is to read.
    pub commit: ObjectId,
    pub work_tree: PathBuf,
    pub timeout: Duration,
    pub files: CommitFiles,
}

/// The repository's hash-checked objects, from which a runner reads a file at a job's commit.
/// The call owns them, so their private git directory goes when it answers, even while a runner
/// thread it left behind still holds a job.
#[derive(Clone, Default)]
pub struct CommitFiles(Weak<Objects>);

impl fmt::Debug for CommitFiles {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CommitFiles")
    }
}

impl CommitFiles {
    /// The objects, while the call that owns them has not answered.
    #[doc(hidden)]
    pub fn held(&self) -> Option<Arc<Objects>> {
        self.0.upgrade()
    }

    /// The bytes of the file at `path` in `commit`; `None` when there is none.
    pub fn bytes(
        &self,
        commit: &ObjectId,
        path: &str,
        deadline: Instant,
    ) -> Result<Option<Vec<u8>>, String> {
        let objects = self
            .0
            .upgrade()
            .ok_or("the repository's objects are gone: the call has answered")?;
        objects
            .bytes(commit, path, deadline)
            .map_err(|e| e.to_string())
    }
}

/// Runs a session check on proposed bytes: the adapter input of RFC-13 §2.
pub trait SessionRunner: Send + Sync + 'static {
    fn run(&self, job: &SessionJob) -> Raw;
}

/// How long past its own timeout garita waits for a runner that did not stop its tool.
const GRACE: Duration = Duration::from_millis(200);

/// Answers the judge query document read from `input` (agent-cli-kit RFC-7 §3).
pub(crate) fn from_document(
    input: impl io::Read + Send + 'static,
    pins: FlagPins,
    timeout: Duration,
    runner: Arc<dyn SessionRunner>,
) -> Report {
    let started = Instant::now();
    let request = read_within(input, timeout, MAX_DOCUMENT_BYTES).and_then(|bytes| {
        request_from_document(bytes, pins, timeout.saturating_sub(started.elapsed()))
    });
    match request {
        Ok(request) => judge(&request, runner),
        Err(error) => Report::not_run(RunContext::default(), error),
    }
}

fn request_from_document(
    bytes: Vec<u8>,
    pins: FlagPins,
    timeout: Duration,
) -> Result<JudgeRequest, RunError> {
    if bytes.len() as u64 > MAX_DOCUMENT_BYTES {
        return Err(RunError::usage(format!(
            "the query document is over {MAX_DOCUMENT_BYTES} bytes"
        )));
    }
    let text = String::from_utf8(bytes)
        .map_err(|_| RunError::usage("stdin is not a query document: it is not UTF-8"))?;
    let document = query::parse(&text)?;
    if document.query != QueryKind::Judge {
        return Err(RunError::usage(format!(
            "`garita judge` answers the judge query, not the {} query",
            document.query.as_str()
        )));
    }
    let git_dir = one_pin(
        "git_dir",
        document.pins.git_dir.map(PathBuf::from),
        pins.git_dir,
    )?;
    let work_tree = one_pin(
        "work_tree",
        document.pins.work_tree.map(PathBuf::from),
        pins.work_tree,
    )?;
    let root_id = one_pin("root_id", document.pins.root_id, pins.root_id)?;
    Ok(JudgeRequest {
        git_dir,
        work_tree,
        root_id,
        base: document.base.as_str().to_string(),
        person: document.person,
        paths: document
            .paths
            .into_iter()
            .map(|p| (p.path, p.content.unwrap_or_default()))
            .collect(),
        timeout,
    })
}

/// A path given twice is a usage error, as RFC-7 §3 says of the document.
pub(crate) fn twice(paths: &[(String, Vec<u8>)]) -> Option<&str> {
    let mut seen = BTreeSet::new();
    paths
        .iter()
        .map(|(p, _)| p.as_str())
        .find(|p| !seen.insert(*p))
}

pub(crate) fn judge(request: &JudgeRequest, runner: Arc<dyn SessionRunner>) -> Report {
    let deadline = Instant::now() + request.timeout;
    match answer(request, runner, deadline) {
        Ok(report) => report,
        Err(error) => Report::not_run(RunContext::default(), error),
    }
}

fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", sha2::Sha256::digest(bytes))
}

fn cause(rule: &str, path: Option<&str>, message: String) -> Cause {
    Cause {
        rule: format!("{}/{rule}", judge::SOURCE),
        path: path.map(String::from),
        message,
    }
}

fn bad_input(paths: &[(String, Vec<u8>)]) -> Option<Cause> {
    if let Some((path, _)) = paths.iter().find(|(_, c)| c.len() as u64 > MAX_PATH_BYTES) {
        return Some(cause(
            "bad-input",
            None,
            format!("the content of {path} is over {MAX_PATH_BYTES} bytes"),
        ));
    }
    let total: u64 = paths.iter().map(|(_, c)| c.len() as u64).sum();
    (total > MAX_TOTAL_BYTES).then(|| {
        cause(
            "bad-input",
            None,
            format!("the content of every path is {total} bytes, over {MAX_TOTAL_BYTES}"),
        )
    })
}

fn answer(
    request: &JudgeRequest,
    runner: Arc<dyn SessionRunner>,
    deadline: Instant,
) -> Result<Report, RunError> {
    if let Some(path) = twice(&request.paths) {
        return Err(RunError::usage(format!("`{path}` is asked twice")));
    }
    let policy_request = PolicyRequest {
        git_dir: request.git_dir.clone(),
        work_tree: request.work_tree.clone(),
        root_id: request.root_id.clone(),
        base: request.base.clone(),
        person: request.person.clone(),
        paths: request.paths.iter().map(|(p, _)| p.clone()).collect(),
        timeout: request.timeout,
    };
    let (policy, _, read) = policy::answer(&policy_request, deadline)?;
    let _removed = Removed(read.objects.clone());
    let tip: ObjectId = request
        .base
        .parse()
        .map_err(|_| RunError::usage("--base is a full commit id"))?;
    let mut causes = Vec::new();
    let mut findings = Vec::new();
    let mut entries = Vec::new();
    match bad_input(&request.paths) {
        Some(bad) => causes.push(bad),
        None => {
            let checks = match session_checks(&read, &tip, deadline)? {
                Ok(checks) => checks,
                Err(why) => {
                    causes.push(why);
                    Vec::new()
                }
            };
            if checks.iter().any(SessionCheck::is_urzua) {
                if !urzua_config_refused(&read) {
                    causes.push(judge::urzua_config_cause());
                }
                for p in policy.paths.iter().filter(|p| {
                    p.kind != Kind::Refuse && judge::matches_folded(".urzua/**", &p.path)
                }) {
                    causes.push(judge::urzua_config_path_cause(&p.path));
                }
            }
            for check in checks.iter().filter(|c| c.is_urzua()) {
                for p in policy.paths.iter().filter(|p| check.owns(&p.path)) {
                    causes.push(judge::record_cause(check, &p.path));
                }
            }
            let merge_base = read.merge_base.clone().unwrap_or_else(|| tip.clone());
            let ran = run_checks(
                request,
                &checks,
                &policy.paths,
                (&merge_base, &tip),
                (
                    runner,
                    CommitFiles(
                        read.objects
                            .as_ref()
                            .map(Arc::downgrade)
                            .unwrap_or_default(),
                    ),
                ),
                deadline,
            )?;
            let asked: Vec<&str> = request.paths.iter().map(|(p, _)| p.as_str()).collect();
            for (check, given, reads, took) in ran {
                for (path, read) in &reads {
                    causes.extend(judge::causes_of(check, path, read, &asked));
                    match read {
                        Ok(read) => {
                            for f in &read.findings {
                                if !findings.contains(f) {
                                    findings.push(f.clone());
                                }
                            }
                        }
                        Err((failure, message)) => {
                            let mut f = finding(
                                &check.label,
                                Severity::Error,
                                failure.rule(),
                                message.clone(),
                            );
                            f.file = Some(path.clone());
                            if !findings.contains(&f) {
                                findings.push(f);
                            }
                        }
                    }
                }
                if given.is_empty() {
                    let message = format!("{} owns none of the paths asked", check.label);
                    findings.push(finding(&check.label, Severity::Info, "no-input", message));
                }
                let reads: Vec<RunRead> = reads.into_iter().map(|(_, r)| r).collect();
                entries.push(judge::entry(check, &given, &reads, took));
            }
        }
    }
    let asked: Vec<Asked> = request
        .paths
        .iter()
        .zip(policy.paths)
        .map(|((_, content), policy)| Asked {
            sha256: sha256(content),
            policy,
        })
        .collect();
    let (verdict, paths) = judge::decide(&tip, request.person.clone(), &asked, causes);
    let detail = judge::JudgeAnswer {
        tip: tip.as_str().to_string(),
        merge_base: read.merge_base.as_ref().map(|m| m.as_str().to_string()),
        paths,
    };
    Ok(judge::into_report(verdict, detail, entries, findings))
}

/// Removes the call's private git directory when the call ends, on every path out of it,
/// though a runner thread left behind still holds the objects.
struct Removed(Option<Arc<Objects>>);

impl Drop for Removed {
    fn drop(&mut self) {
        if let Some(objects) = &self.0 {
            objects.remove();
        }
    }
}

/// The session checks from the config at the merge base and the tip, or why they cannot be read.
fn session_checks(
    read: &Read,
    tip: &ObjectId,
    deadline: Instant,
) -> Result<Result<Vec<SessionCheck>, Cause>, RunError> {
    let (Some(objects), Some(merge_base)) = (&read.objects, &read.merge_base) else {
        return Ok(Ok(Vec::new()));
    };
    let at = |commit: &ObjectId| -> Result<Result<Option<Config>, Cause>, RunError> {
        let text = match objects.file(commit, config_file::PATH, deadline) {
            Ok(text) => text,
            Err(GitError::TimedOut(_)) => return Err(timed_out()),
            Err(e) => {
                return Ok(Err(config_cause(commit, &e.to_string())));
            }
        };
        Ok(match text.map(|t| Config::parse(&t)) {
            None => Ok(None),
            Some(Ok(config)) => Ok(Some(config)),
            Some(Err(e)) => Err(config_cause(commit, &e.to_string())),
        })
    };
    let base = match at(merge_base)? {
        Ok(c) => c,
        Err(c) => return Ok(Err(c)),
    };
    let tip = if tip == merge_base {
        None
    } else {
        match at(tip)? {
            Ok(c) => c,
            Err(c) => return Ok(Err(c)),
        }
    };
    Ok(Ok(judge::combine(base.as_ref(), tip.as_ref())))
}

fn config_cause(commit: &ObjectId, why: &str) -> Cause {
    cause(
        "config-unreadable",
        None,
        format!(
            "the session checks cannot be read from {} at {}: {why}",
            config_file::PATH,
            commit.as_str()
        ),
    )
}

/// Whether RFC-12 refuses every write under `.urzua/`: a protected pattern covers it at either
/// commit, and the class it gets is refused.
fn urzua_config_refused(read: &Read) -> bool {
    const PROBE: &str = ".urzua/config.yaml";
    let answer = core_policy::answer(
        PROBE,
        Facts {
            canonical: true,
            git_dir: false,
        },
        read.judge(PROBE),
    );
    answer.kind == Kind::Refuse && read.protects_all_of(".urzua")
}

type Ran<'a> = (
    &'a SessionCheck,
    Vec<String>,
    Vec<(String, RunRead)>,
    Duration,
);

/// The commits a check runs under: its own side's, or both when both sides define it alike.
fn commits_of(check: &SessionCheck, merge_base: &ObjectId, tip: &ObjectId) -> Vec<ObjectId> {
    match check.side {
        Side::MergeBase => vec![merge_base.clone()],
        Side::Tip => vec![tip.clone()],
        Side::Both if merge_base == tip => vec![tip.clone()],
        Side::Both => vec![merge_base.clone(), tip.clone()],
    }
}

/// Runs every check on every path it is given, under each commit it runs at, all at once; each
/// run stops at its own timeout and the whole at `deadline`.
fn run_checks<'a>(
    request: &JudgeRequest,
    checks: &'a [SessionCheck],
    paths: &[PathAnswer],
    (merge_base, tip): (&ObjectId, &ObjectId),
    (runner, files): (Arc<dyn SessionRunner>, CommitFiles),
    deadline: Instant,
) -> Result<Vec<Ran<'a>>, RunError> {
    let routes = judge::route(checks, paths);
    let started = Instant::now();
    let (sender, receiver) = mpsc::channel();
    let mut units: Vec<(usize, String)> = Vec::new();
    for (i, (check, given)) in checks.iter().zip(&routes).enumerate() {
        for commit in commits_of(check, merge_base, tip) {
            for path in given {
                let content: Arc<[u8]> = request
                    .paths
                    .iter()
                    .find(|(p, _)| p == path)
                    .map(|(_, c)| Arc::from(c.as_slice()))
                    .unwrap_or_else(|| Arc::from(&[][..]));
                let job = SessionJob {
                    check: check.clone(),
                    path: path.clone(),
                    content,
                    commit: commit.clone(),
                    work_tree: request.work_tree.clone(),
                    timeout: check.timeout,
                    files: files.clone(),
                };
                let unit = units.len();
                units.push((i, path.clone()));
                let sender = sender.clone();
                let runner = Arc::clone(&runner);
                // A runner that overstays is left behind; its answer is dropped.
                std::thread::spawn(move || {
                    let raw = runner.run(&job);
                    let _ = sender.send((unit, raw, started.elapsed()));
                });
            }
        }
    }
    drop(sender);
    let mut answers: Vec<Option<Raw>> = vec![None; units.len()];
    let mut took: Vec<Duration> = vec![Duration::ZERO; checks.len()];
    let until = |i: usize| started + checks[i].timeout + GRACE;
    let mut left = units.len();
    while left > 0 {
        let now = Instant::now();
        if now >= deadline {
            return Err(over_ceiling(request.timeout));
        }
        let last = units
            .iter()
            .zip(&answers)
            .filter(|(_, a)| a.is_none())
            .map(|((i, _), _)| until(*i))
            .max()
            .unwrap_or(now);
        if now >= last {
            break;
        }
        match receiver.recv_timeout(last.min(deadline) - now) {
            Ok((unit, raw, at)) => {
                let i = units[unit].0;
                let limit = checks[i].timeout + GRACE;
                answers[unit] = Some(if at > limit { Raw::TimedOut } else { raw });
                took[i] = took[i].max(at);
                left -= 1;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    if Instant::now() >= deadline && left > 0 {
        return Err(over_ceiling(request.timeout));
    }
    let mut reads: Vec<Vec<(String, RunRead)>> = vec![Vec::new(); checks.len()];
    for ((i, path), raw) in units.into_iter().zip(answers) {
        let read = judge::read_run(&checks[i], 1, raw.unwrap_or(Raw::TimedOut));
        reads[i].push((path, read));
    }
    Ok(checks
        .iter()
        .zip(routes)
        .zip(reads)
        .enumerate()
        .map(|(i, ((check, given), reads))| {
            let duration = if took[i].is_zero() && !given.is_empty() {
                check.timeout
            } else {
                took[i]
            };
            (check, given, reads, duration)
        })
        .collect())
}

fn over_ceiling(timeout: Duration) -> RunError {
    RunError::environment(format!(
        "the call ran past its {} ms ceiling",
        timeout.as_millis()
    ))
}

/// Reads each `--content`: a file, or `-` for `stdin`, which at most one path may use. Each is
/// read to one byte past the per-path limit, so an oversized one is refused, not read whole, and
/// all of them within `timeout`, so a file that never opens or closes ends the call.
pub(crate) fn read_contents(
    pairs: Vec<(String, String)>,
    stdin: impl io::Read + Send + 'static,
    timeout: Duration,
) -> Result<Vec<(String, Vec<u8>)>, RunError> {
    if pairs.iter().filter(|(_, c)| c == "-").count() > 1 {
        return Err(RunError::usage("at most one --content is `-`, for stdin"));
    }
    let deadline = Instant::now() + timeout;
    let mut stdin = Some(stdin);
    let mut out = Vec::with_capacity(pairs.len());
    let mut total: u64 = 0;
    for (path, content) in pairs {
        if total > MAX_TOTAL_BYTES {
            // Past the cap the call is refused as `bad-input`, so the rest are never opened.
            out.push((path, Vec::new()));
            continue;
        }
        let limit = MAX_PATH_BYTES.min(MAX_TOTAL_BYTES - total);
        let left = deadline.saturating_duration_since(Instant::now());
        let read = if content == "-" {
            let input = stdin.take().expect("one `-` at most");
            read_within(input, left, limit)
        } else {
            read_within(Opened::new(&content), left, limit)
        };
        let bytes = read.map_err(|e| {
            let message = format!("the --content for {path} cannot be read: {}", e.message);
            e.with_message(message)
        })?;
        total += bytes.len() as u64;
        out.push((path, bytes));
    }
    Ok(out)
}

/// A file opened on its first read, so opening one that blocks, such as a FIFO with no writer,
/// happens inside `read_within`'s deadline.
struct Opened {
    path: PathBuf,
    file: Option<std::fs::File>,
}

impl Opened {
    fn new(path: &str) -> Self {
        Self {
            path: PathBuf::from(path),
            file: None,
        }
    }
}

impl io::Read for Opened {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.file.is_none() {
            self.file = Some(std::fs::File::open(&self.path)?);
        }
        self.file.as_mut().map_or(Ok(0), |f| f.read(buf))
    }
}
