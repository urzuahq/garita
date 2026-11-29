//! The change's risk class, judged by the merge base's policy (RFC-3 §3).

use std::path::Path;

use garita_core::ObjectId;
use garita_core::config::Config;
use garita_core::report::{
    Finding, Report, RequiredCheck, Risk, RunContext, RunError, Severity, Trigger,
};

use super::checks;
use super::finding::run_finding;
use super::scope;
use super::session::requires_error;
use crate::config_file;
use crate::git;

/// `garita risk`: the change's class read alone, with no check run and nothing written.
pub(crate) fn read(dir: &Path, version: &str, base: Option<&str>) -> Report {
    let root = match git::root(dir) {
        Ok(root) => root,
        Err(e) => {
            return Report::not_run(RunContext::default(), RunError::environment(e.to_string()));
        }
    };
    let commit = git::head_commit(&root).ok().flatten();
    let tree = commit
        .as_ref()
        .and_then(|c| git::tree_of_commit(&root, c.as_str()).ok());
    let context = RunContext {
        commit: commit.map(|c| c.as_str().to_string()),
        tree: tree.map(|t| t.as_str().to_string()),
        ..RunContext::default()
    };
    let loaded = match config_file::load(&root) {
        Ok(loaded) => loaded,
        Err(e) => return Report::not_run(context, RunError::config(e.to_string())),
    };
    if let Some(error) = requires_error(&loaded.config, version) {
        return Report::not_run(context, RunError::config(error));
    }
    let judged = judge(&root, base, false, loaded.config.risk.is_some());
    let mut findings: Vec<Finding> = judged.finding.into_iter().collect();
    if let Some(base) = &judged.base {
        findings.extend(checks::from_base(&loaded.config, base, Trigger::Ci, |_| {
            true
        }));
    }
    let required = required_at_ci(judged.base.as_ref().unwrap_or(&loaded.config));
    let mut report = Report::from_run(context, Vec::new(), findings, None);
    report.risk = Some(judged.risk.map(|risk| risk.with_required(required)));
    report
}

/// The checks the `ci` trigger runs that can block, with no status since none ran.
fn required_at_ci(config: &Config) -> Vec<RequiredCheck> {
    checks::required_by(config, Trigger::Ci)
        .map(|c| RequiredCheck {
            check: c.name.clone(),
            system: 0,
            status: None,
            met_by: None,
        })
        .collect()
}

/// The report's `risk`, and a finding saying why the class could not be read when it could not.
pub(crate) struct Judged {
    pub risk: Option<Risk>,
    pub finding: Option<Finding>,
    /// The merge base's config, when it declares a readable policy; its required checks are used.
    pub base: Option<Config>,
    /// Every path the class was matched on, both sides of a rename and deleted paths among them.
    pub touched: Vec<String>,
}

impl Judged {
    fn unreadable(why: &str) -> Self {
        let message = format!("the change has no risk class, so a person must approve it: {why}");
        Self {
            risk: Some(Risk::base_unreadable()),
            finding: Some(run_finding(Severity::Info, "risk-unreadable", message)),
            base: None,
            touched: Vec::new(),
        }
    }

    const NO_POLICY: Judged = Judged {
        risk: None,
        finding: None,
        base: None,
        touched: Vec::new(),
    };
}

/// Matches the change against the policy at its merge base with `base` (chosen as the `changed`
/// scope chooses it). `staged` judges the index rather than HEAD, against the merge base, or HEAD
/// when there is no base ref, since a staged change cannot alter HEAD's policy. Without a merge base the class is
/// unreadable when the head declares a policy, and there is no policy when it does not.
pub(crate) fn judge(root: &Path, base: Option<&str>, staged: bool, head_declares: bool) -> Judged {
    let found = scope::merge_base(root, base).and_then(|found| match found {
        Err(_) if staged && base.is_none() => {
            Ok(git::head_commit(root)?.ok_or_else(|| "there is no commit yet".to_string()))
        }
        found => Ok(found.map(|(_, merge_base)| merge_base)),
    });
    let merge_base = match found {
        Ok(Ok(merge_base)) => merge_base,
        Ok(Err(why)) if head_declares => {
            return Judged::unreadable(&format!("no merge base, so no policy to judge by: {why}"));
        }
        Err(e) if head_declares => {
            return Judged::unreadable(&format!("no merge base, so no policy to judge by: {e}"));
        }
        _ => return Judged::NO_POLICY,
    };
    match at_merge_base(root, &merge_base, staged) {
        Ok(Some((risk, base, touched))) => Judged {
            risk: Some(risk),
            finding: None,
            base: Some(base),
            touched,
        },
        Ok(None) => Judged::NO_POLICY,
        Err(why) => Judged::unreadable(&why),
    }
}

fn at_merge_base(
    root: &Path,
    merge_base: &ObjectId,
    staged: bool,
) -> Result<Option<(Risk, Config, Vec<String>)>, String> {
    let path = config_file::PATH;
    let at = format!("{path} at the merge base {}", short(merge_base));
    let text = match git::show_file(root, merge_base.as_str(), path) {
        Ok(Some(text)) => text,
        Ok(None) => return Ok(None),
        Err(e) => return Err(format!("could not read {at}: {e}")),
    };
    if !Config::may_declare_risk(&text) {
        return Ok(None);
    }
    let config = Config::parse(&text).map_err(|e| format!("{at} is not a valid config: {e}"))?;
    let Some(policy) = &config.risk else {
        return Ok(None);
    };
    let touched = git::touched_since(root, merge_base, staged)
        .map_err(|e| format!("could not list the paths the change touches: {e}"))?;
    let risk = policy.report(policy.match_change(&touched));
    let paths = touched
        .into_iter()
        .flat_map(|t| [Some(t.path), t.from])
        .flatten()
        .collect();
    Ok(Some((risk, config, paths)))
}

fn short(id: &ObjectId) -> &str {
    id.as_str().get(..12).unwrap_or(id.as_str())
}
