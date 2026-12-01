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
use super::weakening;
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
    let judged = judge(&root, base, false);
    let requires_none = judged.requires_none(&loaded.config);
    let mut findings = judged.findings;
    if let Some(base) = &judged.base {
        findings.extend(checks::from_base(&loaded.config, base, Trigger::Ci, |_| {
            true
        }));
    }
    let required = if requires_none {
        Vec::new()
    } else {
        required_at_ci(judged.base.as_ref().unwrap_or(&loaded.config))
    };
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

/// The report's `risk`, and its findings: why the class could not be read, or what the
/// escalation pass found.
pub(crate) struct Judged {
    pub risk: Option<Risk>,
    pub findings: Vec<Finding>,
    /// The merge base's config, when it declares a readable policy; its required checks are used.
    pub base: Option<Config>,
    /// Every path the class was matched on, both sides of a rename and deleted paths among them.
    pub touched: Vec<String>,
    /// Whether the class is unreadable for want of a merge base, rather than an unreadable policy.
    pub no_merge_base: bool,
}

impl Judged {
    fn unreadable(why: &str) -> Self {
        let message = format!("the change has no risk class, so a person must approve it: {why}");
        Self {
            risk: Some(Risk::base_unreadable()),
            findings: vec![run_finding(Severity::Info, "risk-unreadable", message)],
            base: None,
            touched: Vec::new(),
            no_merge_base: false,
        }
    }

    fn without_merge_base(why: &str) -> Self {
        Self {
            no_merge_base: true,
            ..Self::unreadable(&format!("no merge base, so no policy to judge by: {why}"))
        }
    }

    /// Whether no check is required: with no merge base, only a head that declares `risk` makes its
    /// own blocking checks required.
    pub fn requires_none(&self, head: &Config) -> bool {
        self.no_merge_base && head.risk.is_none()
    }

    const NO_POLICY: Judged = Judged {
        risk: None,
        findings: Vec::new(),
        base: None,
        touched: Vec::new(),
        no_merge_base: false,
    };
}

/// Matches the change against the policy at its merge base with `base` (chosen as the `changed`
/// scope chooses it), then raises the class by that policy's `escalate` entries, so nothing in
/// the head's config reaches either. `staged` judges the index rather than HEAD, against the merge base, or
/// against HEAD when no merge base is found and no `base` was given, since a staged change cannot alter HEAD's
/// policy; `push` and `ci` judge the commits again. Otherwise, without a merge base the class is
/// unreadable whatever the head declares, since the head is the change being judged; only a
/// repository with no commit on any ref has no policy, as none was ever committed.
pub(crate) fn judge(root: &Path, base: Option<&str>, staged: bool) -> Judged {
    let merge_base = match change_base(root, base, staged) {
        Ok(merge_base) => merge_base,
        Err(_) if git::has_commits(root).is_ok_and(|any| !any) => return Judged::NO_POLICY,
        Err(why) => return Judged::without_merge_base(&why),
    };
    match at_merge_base(root, &merge_base, staged) {
        Ok(Some(AtBase {
            risk,
            base,
            findings,
            touched,
        })) => Judged {
            risk: Some(risk),
            findings,
            base: Some(base),
            touched,
            no_merge_base: false,
        },
        Ok(None) => Judged::NO_POLICY,
        Err(why) => Judged::unreadable(&why),
    }
}

/// The commit a change is judged against: the merge base with `base` (chosen as the `changed`
/// scope chooses it), or HEAD when `staged` and no base ref is found, since a staged change
/// cannot alter HEAD.
pub(crate) fn change_base(
    root: &Path,
    base: Option<&str>,
    staged: bool,
) -> Result<ObjectId, String> {
    match scope::merge_base(root, base) {
        Ok(Ok((_, merge_base))) => Ok(merge_base),
        Ok(Err(_)) if staged && base.is_none() => git::head_commit(root)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "there is no commit yet".to_string()),
        Ok(Err(why)) => Err(why),
        Err(e) => Err(e.to_string()),
    }
}

/// The class judged by the merge base's policy, the policy's config, the escalation pass's
/// findings, and every path the class was matched on.
struct AtBase {
    risk: Risk,
    base: Config,
    findings: Vec<Finding>,
    touched: Vec<String>,
}

fn at_merge_base(
    root: &Path,
    merge_base: &ObjectId,
    staged: bool,
) -> Result<Option<AtBase>, String> {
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
    let found = weakening::escalations(root, merge_base, staged, &touched, policy);
    let matched = policy.escalate(policy.match_change(&touched), &found);
    let mut findings: Vec<Finding> = Vec::new();
    for finding in found.iter().map(|f| f.weakening.finding()) {
        if !findings.contains(&finding) {
            findings.push(finding);
        }
    }
    let paths = touched
        .into_iter()
        .flat_map(|t| [Some(t.path), t.from])
        .flatten()
        .collect();
    Ok(Some(AtBase {
        risk: policy.report(matched),
        base: config,
        findings,
        touched: paths,
    }))
}

fn short(id: &ObjectId) -> &str {
    id.as_str().get(..12).unwrap_or(id.as_str())
}
