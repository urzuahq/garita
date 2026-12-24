//! `garita policy`: the in-session query (RFC-12 §1, §4), read from the fetched target ref.

use std::fs;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use garita_core::ObjectId;
use garita_core::config::Config;
use garita_core::policy::{
    self, Facts, Judged, PathSource, PolicyAnswer, PolicyMatch, lexically_canonical, names_git_dir,
};
use garita_core::query::{self, MAX_BYTES, QueryKind};
use garita_core::report::{
    Finding, NextAction, NextActionInput, Report, RiskSource, RunContext, RunError, Severity,
};
use garita_core::risk::Touched;

use super::finding::run_finding;
use crate::config_file;
use crate::git::{self, GitError, Objects};

/// How long a query may take before it answers `not-run`.
pub const POLICY_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyRequest {
    /// The top of the work tree that holds the paths; `None` for the one holding the current
    /// directory.
    pub work_tree: Option<PathBuf>,
    /// The fetched target ref, such as `origin/main`, or its commit.
    pub base: String,
    /// The target ref could not be fetched, so `base` is as last fetched.
    pub offline: bool,
    /// The forge login of the person attached to the session, echoed in the answer.
    pub person: Option<String>,
    pub paths: Vec<String>,
    pub timeout: Duration,
}

/// The inputs given as flags beside a query document on stdin.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FlagInputs {
    pub work_tree: Option<PathBuf>,
    pub offline: bool,
}

/// Answers the query document read from `input` (agent-cli-kit RFC-7 §3).
pub(crate) fn from_document(
    input: impl io::Read + Send + 'static,
    flags: FlagInputs,
    timeout: Duration,
) -> Report {
    let started = Instant::now();
    let request = read_within(input, timeout, MAX_BYTES).and_then(|bytes| {
        request_from_document(bytes, flags, timeout.saturating_sub(started.elapsed()))
    });
    match request {
        Ok(request) => query(&request),
        Err(error) => Report::not_run(RunContext::default(), error),
    }
}

/// Reads at most one byte past `limit`, giving up when `timeout` passes first.
pub(super) fn read_within(
    input: impl io::Read + Send + 'static,
    timeout: Duration,
    limit: u64,
) -> Result<Vec<u8>, RunError> {
    let (sender, receiver) = mpsc::channel();
    // The reader is left blocked on a stdin that never closes; the process exits around it.
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let read = input.take(limit + 1).read_to_end(&mut bytes).map(|_| bytes);
        let _ = sender.send(read);
    });
    match receiver.recv_timeout(timeout) {
        Ok(Ok(bytes)) => Ok(bytes),
        Ok(Err(e)) => Err(RunError::environment(format!(
            "the input could not be read: {e}"
        ))),
        Err(_) => Err(RunError::environment(format!(
            "the input did not close within {} ms",
            timeout.as_millis()
        ))),
    }
}

fn request_from_document(
    bytes: Vec<u8>,
    flags: FlagInputs,
    timeout: Duration,
) -> Result<PolicyRequest, RunError> {
    if bytes.len() as u64 > MAX_BYTES {
        return Err(RunError::usage(format!(
            "the query document is over {MAX_BYTES} bytes"
        )));
    }
    let text = String::from_utf8(bytes)
        .map_err(|_| RunError::usage("stdin is not a query document: it is not UTF-8"))?;
    let document = query::parse(&text)?;
    if document.query != QueryKind::Policy {
        return Err(RunError::usage(format!(
            "`garita policy` answers the policy query, not the {} query",
            document.query.as_str()
        )));
    }
    if let Some(p) = document.paths.iter().find(|p| p.content.is_some()) {
        return Err(RunError::usage(format!(
            "a policy query carries no content, and `{}` does",
            p.path
        )));
    }
    Ok(PolicyRequest {
        work_tree: work_tree_once(document.work_tree.map(PathBuf::from), flags.work_tree)?,
        base: document.base.as_str().to_string(),
        offline: flags.offline,
        person: document.person,
        paths: document.paths.into_iter().map(|p| p.path).collect(),
        timeout,
    })
}

/// The work tree, given at most once, in the document or as `--work-tree`.
pub(super) fn work_tree_once(
    document: Option<PathBuf>,
    flag: Option<PathBuf>,
) -> Result<Option<PathBuf>, RunError> {
    match (document, flag) {
        (Some(_), Some(_)) => Err(RunError::usage(
            "work_tree is given both in the document and as --work-tree",
        )),
        (one, other) => Ok(one.or(other)),
    }
}

pub(crate) fn query(request: &PolicyRequest) -> Report {
    let deadline = Instant::now() + request.timeout;
    match answer(request, deadline) {
        Ok(Answered { answer, read, .. }) => answer.into_report(read.findings(request.offline)),
        Err(report) => *report,
    }
}

pub(super) fn timed_out() -> RunError {
    RunError::environment(format!(
        "the query ran past its {}s limit",
        POLICY_TIMEOUT.as_secs()
    ))
}

fn in_time(deadline: Instant) -> Result<(), RunError> {
    if Instant::now() >= deadline {
        Err(timed_out())
    } else {
        Ok(())
    }
}

pub(super) fn not_run(error: RunError) -> Box<Report> {
    Box::new(Report::not_run(RunContext::default(), error))
}

/// `dir` is in no work tree: `not-run`, `environment`, with a next action that finds one.
fn outside_a_work_tree(dir: &Path) -> Box<Report> {
    let mut report = Report::not_run(
        RunContext::default(),
        RunError::environment(format!("{} is not inside a git repository", dir.display())),
    );
    let placeholder = "<dir>".to_string();
    report.set_next(NextAction::run(
        vec![
            "git".into(),
            "-C".into(),
            placeholder.clone(),
            "rev-parse".into(),
            "--show-toplevel".into(),
        ],
        "garita answers only inside a git repository; ask again with --work-tree set to the top of the work tree that holds the paths, which this prints".into(),
    ));
    report.next_action_inputs = vec![NextActionInput {
        placeholder,
        flag: "-C".into(),
        means: "a directory inside the repository that holds the paths".into(),
    }];
    Box::new(report)
}

/// The top of the work tree the request names, or the one holding the current directory.
fn work_tree(request: &PolicyRequest, deadline: Instant) -> Result<PathBuf, Box<Report>> {
    let dir = match &request.work_tree {
        Some(dir) if !fs::metadata(dir).is_ok_and(|m| m.is_dir()) => {
            return Err(not_run(RunError::usage(format!(
                "--work-tree is the top of a work tree, and {} is no directory",
                dir.display()
            ))));
        }
        Some(dir) => dir.clone(),
        None => std::env::current_dir()
            .map_err(|e| not_run(RunError::environment(format!("no current directory: {e}"))))?,
    };
    let top = match git::top_level(&dir, deadline) {
        Ok(Some(top)) => top,
        Ok(None) => return Err(outside_a_work_tree(&dir)),
        Err(GitError::TimedOut(_)) => return Err(not_run(timed_out())),
        Err(e) => return Err(not_run(RunError::environment(e.to_string()))),
    };
    if request.work_tree.is_some() {
        let same = matches!(
            (fs::canonicalize(&dir), fs::canonicalize(&top)),
            (Ok(a), Ok(b)) if a == b
        );
        if !same {
            return Err(not_run(RunError::usage(format!(
                "--work-tree is the top of a work tree, and {} is inside {}",
                dir.display(),
                top.display()
            ))));
        }
    }
    Ok(top)
}

/// The answer, with what was read to give it.
pub(super) struct Answered {
    pub(super) answer: PolicyAnswer,
    pub(super) read: Read,
    pub(super) root: PathBuf,
}

pub(super) fn answer(request: &PolicyRequest, deadline: Instant) -> Result<Answered, Box<Report>> {
    in_time(deadline).map_err(not_run)?;
    if request.base.is_empty() {
        return Err(not_run(RunError::usage(
            "--base is the fetched target ref or its commit, and it is empty",
        )));
    }
    let root = work_tree(request, deadline)?;
    let read = read_policy(&root, &request.base, deadline)?;
    let mut paths = Vec::with_capacity(request.paths.len());
    for path in &request.paths {
        in_time(deadline).map_err(not_run)?;
        let facts = inspect(&root, path, &read, deadline).map_err(not_run)?;
        paths.push(policy::answer(path, facts, read.judge(path)));
    }
    let answer = PolicyAnswer::new(read.tip.as_str().to_string(), request.person.clone(), paths);
    Ok(Answered { answer, read, root })
}

/// How the policy at the target ref was read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum State {
    Read,
    /// It is broken: RFC-12 row 3 refuses every path.
    Broken(String),
    /// It could not be read: rows 1, 2 and 4 apply and the rest is allowed.
    NotRead(String),
}

/// The config at the target ref, and the reader it came from.
pub(super) struct Read {
    pub(super) tip: ObjectId,
    pub(super) state: State,
    /// The config there, when it parses.
    pub(super) config: Option<Config>,
    pub(super) objects: Objects,
}

impl Read {
    pub(super) fn findings(&self, offline: bool) -> Vec<Finding> {
        let mut findings = Vec::new();
        match &self.state {
            State::Read => {}
            State::Broken(why) => findings.push(run_finding(
                Severity::Info,
                "policy-unreadable",
                format!("every path needs a person, since {why}"),
            )),
            State::NotRead(why) => findings.push(run_finding(
                Severity::Warning,
                "policy-not-read",
                format!(
                    "the policy at {} could not be read, so only the path's spelling and garita's built-in protected paths decide: {why}",
                    self.tip.as_str()
                ),
            )),
        }
        if offline {
            let message = match self.state {
                State::NotRead(_) => format!(
                    "the target ref could not be fetched, and its commit as last fetched, {}, could not be read either",
                    self.tip.as_str()
                ),
                _ => format!(
                    "the target ref could not be fetched, so the policy is read at {}, as last fetched",
                    self.tip.as_str()
                ),
            };
            findings.push(run_finding(Severity::Info, "policy-stale", message));
        }
        findings
    }

    pub(super) fn judge(&self, path: &str) -> Judged {
        match self.state {
            State::Broken(_) => return Judged::Unreadable,
            State::NotRead(_) => return Judged::NotRead,
            State::Read => {}
        }
        let Some(policy) = self.config.as_ref().and_then(|c| c.risk.as_ref()) else {
            return Judged::NoPolicy;
        };
        let matched = policy.match_change(&[Touched::path(path)]);
        let exact = matched.matched_by.clone();
        let risk = policy.report(matched);
        let Some(class) = risk.class else {
            return Judged::Unreadable;
        };
        Judged::Class {
            class,
            source: match risk.source {
                RiskSource::Matched | RiskSource::Escalated => PathSource::Matched,
                RiskSource::Default => PathSource::Default,
                RiskSource::BaseUnreadable => PathSource::BaseUnreadable,
            },
            needs_person: risk.needs_person,
            matched_by: risk
                .matched_by
                .into_iter()
                .map(|m| PolicyMatch {
                    folded: !exact.contains(&m),
                    pattern: m.pattern,
                    class: m.class,
                })
                .collect(),
        }
    }
}

/// What `--base` names: a full commit id, or a ref under `refs/remotes/`.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Base {
    Commit(ObjectId),
    Fetched(String),
}

/// `--base` as RFC-12 §1 takes it, or a usage error. A name passes only in the shape of a
/// remote-tracking ref, so no revision syntax reaches git and none starts with `-`.
fn parse_base(base: &str) -> Result<Base, Box<Report>> {
    if let Ok(id) = base.parse::<ObjectId>() {
        return Ok(Base::Commit(id));
    }
    let segments: Vec<&str> = base.split('/').collect();
    let named = segments.len() >= 2
        && segments.iter().all(|s| {
            !s.is_empty() && !s.starts_with(['.', '-']) && !s.ends_with(".lock") && *s != "@"
        })
        && !base.ends_with('.')
        && !base.contains("..")
        && !base.contains("@{")
        && !base
            .chars()
            .any(|c| c.is_ascii_control() || " ~^:?*[\\".contains(c));
    if named {
        return Ok(Base::Fetched(base.to_string()));
    }
    Err(not_run(RunError::usage(format!(
        "--base is a full commit id or a fetched remote-tracking branch without the refs/remotes/ prefix, such as origin/main, and {base} is neither"
    ))))
}

/// The not-run answer for a fetched ref that names no commit, with the fetch that brings it.
fn not_fetched(name: &str) -> Box<Report> {
    let mut report = Report::not_run(
        RunContext::default(),
        RunError::environment(format!(
            "--base {name} names no commit in this repository, so the policy cannot be read and no path is answered; fetch the target branch and ask again"
        )),
    );
    if let Some((remote, branch)) = name.split_once('/') {
        report.set_next(NextAction::run(
            vec!["git".into(), "fetch".into(), remote.into(), branch.into()],
            format!("this fetches {name}; ask again once it names a commit"),
        ));
    }
    Box::new(report)
}

/// Reads `.garita/config.yaml` at `base` alone. Running out of time, a `--base` of the wrong
/// shape and a fetched ref that names no commit end the query; an entry of another kind than a
/// file there, or an object over its size limit on the way, is a broken policy; a commit garita cannot read leaves the policy not read.
fn read_policy(root: &Path, base: &str, deadline: Instant) -> Result<Read, Box<Report>> {
    let base = parse_base(base)?;
    let objects = Objects::new(root);
    let tip = match base {
        Base::Commit(id) => match objects.commit(id.as_str(), deadline) {
            Ok(Some(commit)) => commit,
            Err(GitError::TimedOut(_)) => return Err(not_run(timed_out())),
            Ok(None) => {
                let why = format!("{} is no commit in this repository", id.as_str());
                return Ok(not_read(id, why, objects));
            }
            Err(e) => return Ok(not_read(id, e.to_string(), objects)),
        },
        Base::Fetched(name) => {
            let found = |rev: &str| match objects.commit(rev, deadline) {
                Ok(found) => Ok(found),
                Err(GitError::TimedOut(_)) => Err(not_run(timed_out())),
                Err(e) => Err(not_run(RunError::environment(e.to_string()))),
            };
            match found(&format!("refs/remotes/{name}"))? {
                Some(commit) => commit,
                None if found(&name)?.is_some() => {
                    return Err(not_run(RunError::usage(format!(
                        "--base {name} is not a fetched ref under refs/remotes/; give the target branch as its remote-tracking ref, such as origin/main, or a full commit id"
                    ))));
                }
                None => return Err(not_fetched(&name)),
            }
        }
    };
    let at = &tip.as_str()[..12.min(tip.as_str().len())];
    let text = match objects.file(&tip, config_file::PATH, deadline) {
        Ok(text) => text,
        Err(GitError::TimedOut(_)) => return Err(not_run(timed_out())),
        Err(e @ (GitError::WrongKind(_) | GitError::ObjectTooLarge { .. })) => {
            let why = format!("{} at {at} is not a config: {e}", config_file::PATH);
            return Ok(Read {
                tip,
                state: State::Broken(why),
                config: None,
                objects,
            });
        }
        Err(e) => return Ok(not_read(tip, e.to_string(), objects)),
    };
    let (state, config) = match text.map(|t| Config::parse(&t)) {
        None => (State::Read, None),
        Some(Ok(config)) => (State::Read, Some(config)),
        Some(Err(e)) => {
            let why = format!("{} at {at} is not a valid config: {e}", config_file::PATH);
            (State::Broken(why), None)
        }
    };
    Ok(Read {
        tip,
        state,
        config,
        objects,
    })
}

fn not_read(tip: ObjectId, why: String, objects: Objects) -> Read {
    Read {
        tip,
        state: State::NotRead(why),
        config: None,
        objects,
    }
}

/// What a path's spelling and the disk say.
fn inspect(root: &Path, path: &str, read: &Read, deadline: Instant) -> Result<Facts, RunError> {
    let refused = |git_dir| Facts {
        canonical: false,
        git_dir,
    };
    let git_dir = path.split('/').any(names_git_dir);
    if !lexically_canonical(path) {
        return Ok(refused(git_dir));
    }
    let segments: Vec<&str> = path.split('/').collect();
    let mut at = root.to_path_buf();
    let mut nested_git = false;
    for (i, segment) in segments.iter().enumerate() {
        at.push(segment);
        let meta = match fs::symlink_metadata(&at) {
            Ok(meta) => meta,
            Err(e) if e.kind() == io::ErrorKind::NotFound => break,
            Err(_) => return Ok(refused(git_dir)),
        };
        if meta.file_type().is_symlink() {
            return Ok(refused(git_dir));
        }
        if i + 1 == segments.len() || !meta.is_dir() {
            break;
        }
        if !git_dir && fs::symlink_metadata(at.join(".git")).is_ok() {
            let dir = segments[..=i].join("/");
            nested_git |= !is_submodule(read, &dir, deadline)?;
        }
    }
    Ok(Facts {
        canonical: true,
        git_dir: git_dir || nested_git,
    })
}

fn is_submodule(read: &Read, dir: &str, deadline: Instant) -> Result<bool, RunError> {
    match read.objects.gitlink(&read.tip, dir, deadline) {
        Ok(found) => Ok(found),
        Err(GitError::TimedOut(_)) => Err(timed_out()),
        Err(_) => Ok(false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Open;

    impl io::Read for Open {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            std::thread::sleep(Duration::from_secs(60));
            Ok(0)
        }
    }

    #[test]
    fn a_stdin_left_open_answers_not_run_at_the_deadline() {
        let started = Instant::now();
        let error = read_within(Open, Duration::from_millis(50), MAX_BYTES).unwrap_err();
        assert!(started.elapsed() < Duration::from_secs(5));
        assert!(error.message.contains("did not close"), "{error:?}");
    }
}
