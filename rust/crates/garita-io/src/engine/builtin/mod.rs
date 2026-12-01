//! The builtins garita runs inside itself as checks (RFC-7 §7), and the check entry every
//! builtin's result becomes.

mod clean_tree;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use garita_core::ObjectId;
use garita_core::config::{Builtin, Check, CheckForm, Config, OnCrash};
use garita_core::report::{
    CheckEntry, CheckStatus, Examined, Finding, RunError, Severity, Trigger, rerun_command,
};

use super::exec::read_tail;
use super::finding::{finding, millis, seconds};
use super::judge::{self, CheckResult, Record};
use super::weakening;
use crate::receipts;

/// One `clean-tree` or `test-weakening` check to run.
pub struct Job<'a> {
    pub root: &'a Path,
    pub run_id: &'a str,
    pub config: &'a Config,
    pub check: &'a Check,
    /// The tree being judged: the index's at `commit`, else HEAD's.
    pub tree: &'a ObjectId,
    pub trigger: Trigger,
    /// The class requires and enforces the check.
    pub required: bool,
    /// The base ref the run was given, from which the merge base is found.
    pub base: Option<&'a str>,
}

impl Job<'_> {
    pub fn context(&self) -> Context<'_> {
        Context {
            config: self.config,
            check: self.check,
            trigger: self.trigger,
            required: self.required,
        }
    }

    fn builtin(&self) -> Option<Builtin> {
        match &self.check.form {
            CheckForm::Builtin { builtin, .. } => Some(*builtin),
            _ => None,
        }
    }

    /// Whether the check must run after every other check of its stage.
    pub fn runs_last(&self) -> bool {
        self.builtin() == Some(Builtin::CleanTree)
    }
}

/// What a builtin's verdict is read against.
#[derive(Clone, Copy)]
pub struct Context<'a> {
    pub config: &'a Config,
    pub check: &'a Check,
    pub trigger: Trigger,
    pub required: bool,
}

/// What a builtin found before its findings are filtered.
#[derive(Default)]
pub struct Found {
    pub findings: Vec<Finding>,
    pub examined: Option<u64>,
    pub exit_code: Option<i32>,
    /// Why the check examined nothing, when it did not.
    pub no_op: Option<String>,
}

/// Why a builtin stopped before it reached a verdict.
pub enum Stop {
    NotRun(RunError),
    /// Its timeout passed.
    TimedOut,
}

impl Stop {
    pub fn environment(message: impl Into<String>) -> Self {
        Stop::NotRun(RunError::environment(message))
    }

    pub fn git(e: crate::git::GitError, what: &str) -> Self {
        match e {
            crate::git::GitError::TimedOut(_) => Stop::TimedOut,
            e => Stop::environment(format!("could not {what}: {e}")),
        }
    }
}

impl From<RunError> for Stop {
    fn from(e: RunError) -> Self {
        Stop::NotRun(e)
    }
}

pub fn run(job: &Job<'_>) -> CheckResult {
    let started = SystemTime::now();
    let clock = Instant::now();
    let cx = job.context();
    let deadline = deadline(clock, cx.config.timeout(cx.check, cx.trigger));
    let done = match (job.builtin(), &job.check.form) {
        (Some(Builtin::CleanTree), _) => clean_tree::run(job, deadline),
        (
            Some(Builtin::TestWeakening),
            CheckForm::Builtin {
                settings: Some(settings),
                ..
            },
        ) => weakening::check(job, settings, deadline),
        _ => Err(Stop::NotRun(RunError::internal(
            "this builtin has no settings to run with",
        ))),
    };
    let (found, not_run) = match done {
        Ok(found) => (found, None),
        Err(Stop::NotRun(e)) => (Found::default(), Some(e)),
        Err(Stop::TimedOut) => {
            let findings = vec![crash(&cx, &timed_out(&cx))];
            let found = Found {
                findings,
                ..Found::default()
            };
            (found, None)
        }
    };
    let output = receipts::output_path(job.root, job.run_id, &job.check.name).ok();
    let output = output.filter(|path| fs::write(path, summary(&found, not_run.as_ref())).is_ok());
    let tail = output.as_deref().map(read_tail).unwrap_or_default();
    let timing = Timing {
        started,
        duration: clock.elapsed(),
        output,
        tail,
    };
    result(&cx, found, not_run, timing)
}

/// The instant `timeout` after `from`, or as far off as it can be.
pub fn deadline(from: Instant, timeout: Duration) -> Instant {
    from.checked_add(timeout)
        .unwrap_or_else(|| from + Duration::from_secs(u64::from(u32::MAX)))
}

fn summary(found: &Found, not_run: Option<&RunError>) -> String {
    let lines: Vec<String> = not_run
        .map(|e| e.message.clone())
        .into_iter()
        .chain(found.findings.iter().map(|f| match &f.file {
            Some(file) => format!("{}: {file}: {}", f.rule, f.message),
            None => format!("{}: {}", f.rule, f.message),
        }))
        .collect();
    match lines.as_slice() {
        [] => "garita: nothing to report\n".to_string(),
        lines => format!("garita: {}\n", lines.join("\ngarita: ")),
    }
}

pub fn timed_out(cx: &Context<'_>) -> String {
    format!(
        "timed out after {} and was killed",
        seconds(cx.config.timeout(cx.check, cx.trigger))
    )
}

pub fn crash(cx: &Context<'_>, why: &str) -> Finding {
    let severity = if cx.required || cx.config.on_crash == OnCrash::Fail {
        Severity::Error
    } else {
        Severity::Warning
    };
    let name = &cx.check.name;
    let message = format!("{name} {why}; it gave no verdict of its own");
    finding(name, severity, "crash", message)
}

/// When the check ran and where its output is.
pub struct Timing {
    pub started: SystemTime,
    pub duration: Duration,
    pub output: Option<PathBuf>,
    pub tail: String,
}

/// The check's result: its own findings above `min_severity`, `no-op` when it examined nothing,
/// its budget, and errors capped at `warning` when it is advisory.
pub fn result(
    cx: &Context<'_>,
    found: Found,
    not_run: Option<RunError>,
    timing: Timing,
) -> CheckResult {
    let check = cx.check;
    let own = match &check.form {
        CheckForm::Builtin { builtin, .. } => builtin.as_str(),
        _ => "",
    };
    let mut findings = Vec::new();
    let mut suppressed = BTreeMap::new();
    for f in found.findings {
        let is_own = f.rule.starts_with(&format!("{own}/"));
        if is_own && f.severity > check.min_severity {
            *suppressed.entry(f.severity).or_insert(0) += 1;
        } else {
            findings.push(f);
        }
    }
    if let Some(why) = found.no_op.filter(|_| not_run.is_none()) {
        let severity = if cx.required {
            Severity::Error
        } else {
            Severity::Warning
        };
        findings.push(finding(&check.name, severity, "no-op", why));
    }
    findings.extend(judge::budget_finding(cx.config, check, timing.duration));
    if check.advisory {
        for f in &mut findings {
            if f.severity == Severity::Error {
                f.severity = Severity::Warning;
            }
        }
    }
    let not_run = not_run.map(|e| e.with_message(format!("checks.{}: {}", check.name, e.message)));
    let status = match &not_run {
        Some(_) => CheckStatus::NotRun,
        None => judge::status_of(&findings),
    };
    let examined: Examined = found
        .examined
        .map(|n| ("files".to_string(), n))
        .into_iter()
        .collect();
    let entry = CheckEntry {
        duration_ms: millis(timing.duration),
        examined,
        rerun: Some(rerun_command(Some(cx.trigger), &check.name, &[])),
        suppressed,
        ..CheckEntry::new(&check.name, judge::kind_of(check, None), status)
    };
    let record = Record {
        command: format!("builtin: {own}"),
        files: Vec::new(),
        started: timing.started,
        finished: SystemTime::now(),
        exit_code: found.exit_code,
        output: timing.output,
        tail: timing.tail,
    };
    CheckResult {
        entry,
        findings,
        not_run,
        record,
    }
}
