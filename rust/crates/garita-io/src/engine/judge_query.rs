//! `garita judge`: one verdict for a proposed edit (RFC-13 Phase 1).

use std::collections::BTreeSet;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use garita_core::ObjectId;
use garita_core::judge::{
    self, Asked, MAX_DOCUMENT_BYTES, MAX_PATH_BYTES, MAX_TOTAL_BYTES, Raw, RunRead, SessionCheck,
};
use garita_core::policy::PathAnswer;
use garita_core::query::{self, QueryKind};
use garita_core::report::{Finding, Report, RunContext, RunError, Severity};
use garita_core::verdict::Cause;
use sha2::Digest;

use super::finding::{finding, run_finding};
use super::policy::{
    self, Answered, FlagInputs, PolicyRequest, State, read_within, work_tree_once,
};

/// What `garita judge` was asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JudgeRequest {
    /// The top of the work tree that holds the paths; `None` for the one holding the current
    /// directory.
    pub work_tree: Option<PathBuf>,
    /// The fetched target ref, such as `origin/main`, or its commit.
    pub base: String,
    /// The target ref could not be fetched, so `base` is as last fetched.
    pub offline: bool,
    /// The forge login of the person attached to the session, echoed in the verdict.
    pub person: Option<String>,
    /// Each path and the full bytes the write would leave.
    pub paths: Vec<(String, Vec<u8>)>,
    /// The ceiling for the whole call.
    pub timeout: Duration,
}

/// One run of a session check on one path's proposed bytes, at the work tree's root.
#[derive(Debug, Clone)]
pub struct SessionJob {
    pub check: SessionCheck,
    pub path: String,
    pub content: Arc<[u8]>,
    pub work_tree: PathBuf,
    pub timeout: Duration,
    /// The full commit of the fetched target ref the policy was read at.
    pub base: String,
}

/// Runs a session check on proposed bytes: the adapter input of RFC-13 §2.
pub trait SessionRunner: Send + Sync + 'static {
    fn run(&self, job: &SessionJob) -> Raw;

    /// Runs one check once for every job it was given, when its tool judges them together
    /// (`urzua judge`); `None` runs each job alone.
    fn run_together(&self, jobs: &[SessionJob]) -> Option<Raw> {
        let _ = jobs;
        None
    }
}

/// How long past its own timeout garita waits for a runner that did not stop its tool.
const GRACE: Duration = Duration::from_millis(200);

/// Answers the judge query document read from `input` (agent-cli-kit RFC-7 §3).
pub(crate) fn from_document(
    input: impl io::Read + Send + 'static,
    flags: FlagInputs,
    timeout: Duration,
    runner: Arc<dyn SessionRunner>,
) -> Report {
    let started = Instant::now();
    let request = read_within(input, timeout, MAX_DOCUMENT_BYTES).and_then(|bytes| {
        request_from_document(bytes, flags, timeout.saturating_sub(started.elapsed()))
    });
    match request {
        Ok(request) => judge(&request, runner),
        Err(error) => Report::not_run(RunContext::default(), error),
    }
}

fn request_from_document(
    bytes: Vec<u8>,
    flags: FlagInputs,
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
    Ok(JudgeRequest {
        work_tree: work_tree_once(document.work_tree.map(PathBuf::from), flags.work_tree)?,
        base: document.base.as_str().to_string(),
        offline: flags.offline,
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
        Ok(report) | Err(report) => *report,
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
) -> Result<Box<Report>, Box<Report>> {
    if let Some(path) = twice(&request.paths) {
        return Err(policy::not_run(RunError::usage(format!(
            "`{path}` is asked twice"
        ))));
    }
    let policy_request = PolicyRequest {
        work_tree: request.work_tree.clone(),
        base: request.base.clone(),
        offline: request.offline,
        person: request.person.clone(),
        paths: request.paths.iter().map(|(p, _)| p.clone()).collect(),
        timeout: request.timeout,
    };
    let Answered {
        answer: policy,
        read,
        root,
    } = policy::answer(&policy_request, deadline)?;
    let tip = read.tip.clone();
    let mut causes = Vec::new();
    let mut findings = read.findings(request.offline);
    let mut entries = Vec::new();
    match bad_input(&request.paths) {
        Some(bad) => causes.push(bad),
        None => {
            let checks = checks_at(&read, &mut findings);
            let ran = run_checks(
                request,
                &root,
                &tip,
                &checks,
                &policy.paths,
                runner,
                deadline,
            )
            .map_err(policy::not_run)?;
            causes.extend(record_causes(&ran, &policy.paths));
            let asked: Vec<&str> = request.paths.iter().map(|(p, _)| p.as_str()).collect();
            for (check, given, reads, took) in ran {
                for (path, read) in &reads {
                    // A together-run's one read stands for each path, so its causes repeat.
                    for c in judge::causes_of(check, path, read, &asked) {
                        if !causes.contains(&c) {
                            causes.push(c);
                        }
                    }
                    let failed = match read {
                        Ok(read) => {
                            for f in &read.findings {
                                if !findings.contains(f) {
                                    findings.push(f.clone());
                                }
                            }
                            read.warning.as_ref()
                        }
                        Err(failed) => Some(failed),
                    };
                    if let Some(failed) = failed {
                        let mut f = finding(
                            &check.name,
                            failed.severity,
                            failed.failure.rule(),
                            failed.message.clone(),
                        );
                        f.file = Some(path.clone());
                        if !findings.contains(&f) {
                            findings.push(f);
                        }
                    }
                }
                if given.is_empty() {
                    let message = format!("{} owns none of the paths asked", check.name);
                    findings.push(finding(&check.name, Severity::Info, "no-input", message));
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
        paths,
    };
    Ok(Box::new(judge::into_report(
        verdict, detail, entries, findings,
    )))
}

/// The session checks the policy at the target ref marks; none, with a warning, when that
/// policy could not be read.
fn checks_at(read: &policy::Read, findings: &mut Vec<Finding>) -> Vec<SessionCheck> {
    match (&read.state, &read.config) {
        (State::Read, Some(config)) => judge::session_checks(config),
        (State::NotRead(why), _) => {
            let message = format!(
                "no session check runs, since the policy at {} could not be read: {why}",
                read.tip.as_str()
            );
            findings.push(run_finding(Severity::Warning, "checks-not-read", message));
            Vec::new()
        }
        _ => Vec::new(),
    }
}

/// `garita/record-in-session` for each path an urzua check owns, unless that urzua reports the
/// decider group a change needs and its run on the path read whole.
fn record_causes(ran: &[Ran<'_>], paths: &[PathAnswer]) -> Vec<Cause> {
    let mut causes = Vec::new();
    for (check, _, reads, _) in ran.iter().filter(|r| r.0.is_urzua()) {
        for p in paths.iter().filter(|p| check.owns(&p.path)) {
            let judged = reads.iter().any(|(path, read)| {
                *path == p.path
                    && read
                        .as_ref()
                        .is_ok_and(|r| r.judges_records && r.warning.is_none())
            });
            if !judged {
                causes.push(judge::record_cause(check, &p.path));
            }
        }
    }
    causes
}

type Ran<'a> = (
    &'a SessionCheck,
    Vec<String>,
    Vec<(String, RunRead)>,
    Duration,
);

/// Runs every check on every path it is given, all at once; each run stops at its own timeout
/// and the whole at `deadline`. A check whose tool judges its paths together runs once, and
/// that one answer is read for each of its paths.
#[allow(clippy::too_many_arguments)]
fn run_checks<'a>(
    request: &JudgeRequest,
    root: &std::path::Path,
    base: &ObjectId,
    checks: &'a [SessionCheck],
    paths: &[PathAnswer],
    runner: Arc<dyn SessionRunner>,
    deadline: Instant,
) -> Result<Vec<Ran<'a>>, RunError> {
    let routes = judge::route(checks, paths);
    let started = Instant::now();
    let (sender, receiver) = mpsc::channel();
    let mut units: Vec<(usize, String)> = Vec::new();
    for (i, (check, given)) in checks.iter().zip(&routes).enumerate() {
        let mut jobs = Vec::new();
        for path in given {
            let content: Arc<[u8]> = request
                .paths
                .iter()
                .find(|(p, _)| p == path)
                .map(|(_, c)| Arc::from(c.as_slice()))
                .unwrap_or_else(|| Arc::from(&[][..]));
            jobs.push((
                units.len(),
                SessionJob {
                    check: check.clone(),
                    path: path.clone(),
                    content,
                    work_tree: root.to_path_buf(),
                    timeout: check.timeout,
                    base: base.as_str().to_string(),
                },
            ));
            units.push((i, path.clone()));
        }
        if !jobs.is_empty() {
            spawn(jobs, Arc::clone(&runner), sender.clone(), started);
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
        let raw = raw.unwrap_or(Raw::TimedOut);
        let together = matches!(raw, Raw::Judged { .. });
        let given = if together { routes[i].len() as u64 } else { 1 };
        let mut read = judge::read_run(&checks[i], given, raw);
        if let (true, false, Ok(r)) = (together, reads[i].is_empty(), read.as_mut()) {
            // One run read for each path: its suppressed findings count once.
            r.suppressed.clear();
        }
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

type Answer = (usize, Raw, Duration);

/// Runs one check's jobs: once for all of them when the runner judges them together, else one
/// run per job, each answered under its unit. A runner that overstays is left behind; its
/// answer is dropped.
fn spawn(
    jobs: Vec<(usize, SessionJob)>,
    runner: Arc<dyn SessionRunner>,
    sender: mpsc::Sender<Answer>,
    started: Instant,
) {
    std::thread::spawn(move || {
        let together: Vec<SessionJob> = jobs.iter().map(|(_, j)| j.clone()).collect();
        if let Some(raw) = runner.run_together(&together) {
            for (unit, _) in &jobs {
                let _ = sender.send((*unit, raw.clone(), started.elapsed()));
            }
            return;
        }
        for (unit, job) in jobs {
            let sender = sender.clone();
            let runner = Arc::clone(&runner);
            std::thread::spawn(move || {
                let raw = runner.run(&job);
                let _ = sender.send((unit, raw, started.elapsed()));
            });
        }
    });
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
