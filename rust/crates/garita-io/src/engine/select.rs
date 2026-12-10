use std::time::Duration;

use garita_core::config::{Check, Config, OnExceed};
use garita_core::report::{CheckStatus, Finding, Severity, Trigger};

use super::checks::{Checks, Owned};
use super::finding::{finding, run_file_finding, seconds};
use crate::receipts::{Listing, Stored};

/// Why a receipt cannot be trusted to demote a check, if it cannot.
pub type Vouch<'v> = dyn FnMut(&Stored) -> Result<(), String> + 'v;

/// What the run does with one check.
#[derive(Debug)]
pub enum Pick<'a> {
    Run(Owned<'a>),
    /// Skipped before it ran, with the finding that says why.
    Skip(&'a Check, Box<Finding>),
    /// A name on the command line that is not a check; it gets no entry in the report.
    Unknown(String),
}

/// The checks named on the command line, else those whose `on` has the trigger, less the demoted,
/// and a finding for each receipt that would have demoted a check but was not vouched for.
pub fn select<'a>(
    checks: &Checks<'a>,
    trigger: Trigger,
    named: &[String],
    history: &Listing,
    vouch: &mut Vouch<'_>,
) -> (Vec<Pick<'a>>, Vec<Finding>) {
    let mut ignored = Vec::new();
    if !named.is_empty() {
        let mut seen: Vec<&str> = Vec::new();
        let picks = named
            .iter()
            .filter(|n| {
                let first = !seen.contains(&n.as_str());
                seen.push(n.as_str());
                first
            })
            .map(|name| match checks.find(name) {
                Some(owned) => Pick::Run(owned),
                None => Pick::Unknown(name.clone()),
            })
            .collect();
        return (picks, ignored);
    }
    let picks = checks
        .iter()
        .filter(|o| o.check.on.contains(&trigger))
        .map(
            |o| match demoted(o.config, o.check, trigger, history, vouch, &mut ignored) {
                Some(finding) => Pick::Skip(o.check, Box::new(finding)),
                None => Pick::Run(o),
            },
        )
        .collect();
    (picks, ignored)
}

/// The `demoted` finding when the last run of `check` at `trigger` went over its budget, exited
/// on its own and passed or warned; a check that failed, was killed or could not run keeps
/// gating here, so a tool that hangs is never skipped for hanging. A receipt that is not vouched
/// for demotes nothing, and `ignored` gets a finding naming it.
fn demoted(
    config: &Config,
    check: &Check,
    trigger: Trigger,
    history: &Listing,
    vouch: &mut Vouch<'_>,
    ignored: &mut Vec<Finding>,
) -> Option<Finding> {
    if config.on_exceed(check) != OnExceed::Demote {
        return None;
    }
    let later = check.next_trigger(trigger)?;
    let budget = check.budget?.duration;
    let last = history.last_run_of(&check.name, trigger)?;
    let entry = last.receipt.checks.iter().find(|c| c.name == check.name)?;
    let took = Duration::from_millis(entry.duration_ms);
    let gated =
        matches!(entry.status, CheckStatus::Pass | CheckStatus::Warn) && entry.exit_code.is_some();
    if !gated || took <= budget {
        return None;
    }
    if let Err(why) = vouch(last) {
        let file = last.relative();
        let message = format!(
            "{file} is not used to demote `{}`, so it runs here: {why}",
            check.name
        );
        ignored.push(run_file_finding(
            Severity::Info,
            "receipt-ignored",
            Some(file),
            message,
        ));
        return None;
    }
    let message = format!(
        "demoted to {}: its last run at {} took {}, over its budget of {}; \
         `garita run {} --trigger {}` runs it here again",
        later.as_str(),
        trigger.as_str(),
        seconds(took),
        seconds(budget),
        check.name,
        trigger.as_str(),
    );
    Some(finding(&check.name, Severity::Info, "demoted", message))
}
