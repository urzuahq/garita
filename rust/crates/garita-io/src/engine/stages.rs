//! Stages: the order in which a trigger's checks run, and why a stage did not start (RFC-6).

use std::time::Duration;

use garita_core::report::{
    CheckStatus, Finding, RunStatus, Severity, StageEntry, StageStatus, Trigger, run_status,
};

use super::finding::{finding, millis, plural, run_finding, seconds};
use super::judge::CheckResult;

pub const BLOCKED: &str = "stage-blocked";
pub const BUDGET: &str = "stage-budget";
pub const BUDGET_SKIPPED: &str = "stage-budget-skipped";

/// Why a stage, and every stage after it, did not start.
#[derive(Debug, Clone)]
pub enum Stop {
    Blocked {
        stage: String,
        failed: Vec<String>,
    },
    Budget {
        stage: String,
        at: Duration,
        budget: Duration,
        trigger: Trigger,
    },
}

impl Stop {
    pub fn rule(&self) -> &'static str {
        match self {
            Stop::Blocked { .. } => BLOCKED,
            Stop::Budget { .. } => BUDGET,
        }
    }

    /// The finding on a check this stop skipped.
    pub fn finding(&self, check: &str) -> Finding {
        match self {
            Stop::Blocked { stage, failed } => {
                let message = format!("not run: stage {stage} failed ({})", failed.join(", "));
                finding(check, Severity::Info, BLOCKED, message)
            }
            Stop::Budget { .. } => finding(check, Severity::Info, BUDGET_SKIPPED, self.past()),
        }
    }

    fn past(&self) -> String {
        match self {
            Stop::Blocked { .. } => String::new(),
            Stop::Budget {
                stage,
                at,
                budget,
                trigger,
            } => format!(
                "not run: stage {stage} would start at {}, past the {} trigger's budget of {}",
                seconds(*at),
                trigger.as_str(),
                seconds(*budget)
            ),
        }
    }
}

/// The run's `stage-budget` finding for the checks a budget stop skipped: an error, or a
/// warning when every one of them is advisory.
pub fn budget_finding(stop: &Stop, skipped: &[(String, bool)]) -> Finding {
    let advisory = skipped.iter().all(|(_, advisory)| *advisory);
    let severity = if advisory {
        Severity::Warning
    } else {
        Severity::Error
    };
    let names: Vec<&str> = skipped.iter().map(|(n, _)| n.as_str()).collect();
    let message = format!(
        "{}: {}; run them by name, or raise the trigger's budget",
        stop.past(),
        names.join(", ")
    );
    run_finding(severity, BUDGET, message)
}

pub fn budget_reason(skipped: usize) -> String {
    format!(
        "{} skipped past the trigger's budget",
        plural(skipped, "check")
    )
}

/// The checks of a finished stage that fail it: those that failed or could not start.
pub fn failed(results: &[&CheckResult]) -> Vec<String> {
    results
        .iter()
        .filter(|r| matches!(r.entry.status, CheckStatus::Fail | CheckStatus::NotRun))
        .map(|r| r.entry.name.clone())
        .collect()
}

/// A stage's report entry from its checks' results, and the stop that skipped it, if any.
pub fn entry(name: &str, results: &[&CheckResult], skipped_by: Option<&Stop>) -> StageEntry {
    let checks: Vec<String> = results.iter().map(|r| r.entry.name.clone()).collect();
    let (status, skipped_by, duration_ms) = match skipped_by {
        _ if checks.is_empty() => (StageStatus::Empty, None, None),
        Some(stop) => (StageStatus::Skipped, Some(stop.rule().to_string()), None),
        None => (status_of(results), None, Some(duration_of(results))),
    };
    StageEntry {
        name: name.to_string(),
        status,
        skipped_by,
        duration_ms,
        checks,
    }
}

fn status_of(results: &[&CheckResult]) -> StageStatus {
    let entries: Vec<_> = results.iter().map(|r| r.entry.clone()).collect();
    let findings: Vec<Finding> = results
        .iter()
        .flat_map(|r| r.findings.iter().cloned())
        .collect();
    match run_status(&entries, &findings, false) {
        RunStatus::Pass => StageStatus::Pass,
        RunStatus::Warn => StageStatus::Warn,
        RunStatus::Fail | RunStatus::NotRun => StageStatus::Fail,
    }
}

fn duration_of(results: &[&CheckResult]) -> u64 {
    let started = results.iter().map(|r| r.record.started).min();
    let finished = results.iter().map(|r| r.record.finished).max();
    match (started, finished) {
        (Some(started), Some(finished)) => finished
            .duration_since(started)
            .map(millis)
            .unwrap_or_default(),
        _ => 0,
    }
}

/// When `budget` is already spent at `elapsed`, the stop that skips `stage` and those after it.
pub fn past_budget(
    stage: &str,
    elapsed: Duration,
    budget: Option<Duration>,
    trigger: Trigger,
) -> Option<Stop> {
    let budget = budget?;
    (elapsed > budget).then(|| Stop::Budget {
        stage: stage.to_string(),
        at: elapsed,
        budget,
        trigger,
    })
}
