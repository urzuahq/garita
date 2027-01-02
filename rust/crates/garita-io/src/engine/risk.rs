//! The change's risk class, judged by the policies at the merge base and the target branch's tip
//! (RFC-3 §3).

use std::path::Path;
use std::time::{Duration, Instant};

use garita_core::ObjectId;
use garita_core::config::Config;
use garita_core::report::{
    Finding, Report, RequiredCheck, Risk, RunContext, RunError, Severity, Trigger,
};
use garita_core::risk::{RiskPolicy, Touched};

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
    let mut judged = judge(&root, base, false, scope::Fallback::Any);
    let requires_none = judged.requires_none(&loaded.config);
    let mut findings = std::mem::take(&mut judged.findings);
    if let Some(base) = &judged.base {
        let (head, tip) = (&loaded.config, judged.tip.as_ref());
        findings.extend(checks::from_base(head, base, tip, Trigger::Ci, |_| true));
        if let Some(tip) = tip {
            findings.extend(checks::from_tip(head, tip, Trigger::Ci, |_| true));
        }
    }
    let required = if requires_none {
        Vec::new()
    } else {
        required_at_ci(&loaded.config, &judged)
    };
    let mut report = Report::from_run(context, Vec::new(), findings, None);
    report.risk = Some(judged.risk.map(|risk| risk.with_required(required)));
    report
}

/// The checks the `ci` trigger runs that the class requires, with no status since none ran: the
/// policies' required checks when they are readable, otherwise the head's own blocking checks.
fn required_at_ci(head: &Config, judged: &Judged) -> Vec<RequiredCheck> {
    let checks = checks::Checks::new(head, judged.base.as_ref(), judged.tip.as_ref(), Trigger::Ci);
    let names: Vec<&str> = match checks.required_names() {
        Some(names) => names.to_vec(),
        None => checks::required_by(head, Trigger::Ci)
            .map(|c| c.name.as_str())
            .collect(),
    };
    let requires = judged.risk.as_ref().and_then(|r| r.requires);
    let found = |name: &str| checks.find(name).map(|o| o.check);
    names
        .into_iter()
        .filter(|name| found(name).is_none_or(|c| checks::counts(c, requires)))
        .map(|name| RequiredCheck {
            check: name.to_string(),
            system: found(name).map_or(0, garita_core::config::Check::system),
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
    /// The base ref's tip's config, when it declares a policy and differs from the merge base's;
    /// its required checks and trigger settings are used.
    pub tip: Option<Config>,
    /// Every path the class was matched on, both sides of a rename and deleted paths among them.
    pub touched: Vec<String>,
    /// Whether the class is unreadable for want of a merge base, rather than an unreadable policy.
    pub no_merge_base: bool,
    /// The base ref the class was judged against, so the run's scope is measured from it too.
    pub measured: Option<scope::BaseRef>,
}

impl Judged {
    fn unreadable(why: &str) -> Self {
        let message = format!("the change has no risk class, so a person must approve it: {why}");
        Self {
            risk: Some(Risk::base_unreadable()),
            findings: vec![run_finding(Severity::Info, "risk-unreadable", message)],
            base: None,
            tip: None,
            touched: Vec::new(),
            no_merge_base: false,
            measured: None,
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
        tip: None,
        touched: Vec::new(),
        no_merge_base: false,
        measured: None,
    };
}

/// Matches the change against the policy at its merge base with `base` (chosen as the `changed`
/// scope chooses it) and the policy at that base ref's tip, then raises each class by its own
/// policy's `escalate` entries, so nothing in the head's config reaches either; the stricter of
/// the two judges the change, so a change cannot pick a weaker policy by where it branched from.
/// When the tip declares a policy and the merge base does not, or either cannot be read, the
/// class is unreadable. `staged` judges the index rather than HEAD, against the merge base, or
/// against HEAD alone when no merge base is found and no `base` was given, since a staged change
/// cannot alter HEAD's policy; `push` and `ci` judge the commits again. Otherwise, without a merge
/// base the class is unreadable whatever the head declares, since the head is the change being
/// judged; only a repository with no commit on any ref has no policy, as none was ever committed.
/// A git error is unreadable too. A local branch fallen back on as the base adds a finding naming
/// it.
pub(crate) fn judge(
    root: &Path,
    base: Option<&str>,
    staged: bool,
    fallback: scope::Fallback,
) -> Judged {
    let at = match change_base(root, base, staged, fallback) {
        Ok(at) => at,
        Err(NoBase::Failed(why)) => return Judged::unreadable(&why),
        Err(NoBase::Missing(why)) => {
            return match git::has_commits(root) {
                Ok(false) => Judged::NO_POLICY,
                Ok(true) => Judged::without_merge_base(&why),
                Err(e) => Judged::unreadable(&format!(
                    "could not tell whether the repository has a commit: {e}"
                )),
            };
        }
    };
    let read = |commit: &ObjectId| {
        git::show_file(root, commit.as_str(), config_file::PATH).map_err(|e| e.to_string())
    };
    let judged = policies(&read, &at).and_then(|found| {
        found
            .map(|(base, tip)| judged_by(root, &at, staged, base, tip))
            .transpose()
    });
    let mut judged = match judged {
        Ok(Some(judged)) => judged,
        Ok(None) => Judged::NO_POLICY,
        Err(why) => Judged::unreadable(&why),
    };
    if let Some(name) = &at.local {
        judged.findings.push(scope::local_base(name));
    }
    judged.measured = at.found;
    judged
}

/// The commits a change is judged against: its merge base, and the tip of the base ref it was
/// found with; no tip when a staged change is judged against HEAD alone.
pub(crate) struct ChangeBase {
    pub merge_base: ObjectId,
    pub tip: Option<ObjectId>,
    /// The local branch fallen back on as the base, when one was.
    pub local: Option<String>,
    /// The base ref as found; none when judged against HEAD alone.
    pub found: Option<scope::BaseRef>,
}

/// Why there is no [`ChangeBase`]: none was found, or git failed looking for one.
pub(crate) enum NoBase {
    Missing(String),
    Failed(String),
}

impl NoBase {
    pub fn why(self) -> String {
        match self {
            NoBase::Missing(why) | NoBase::Failed(why) => why,
        }
    }
}

/// The commits a change is judged against: the merge base with `base` (chosen as the `changed`
/// scope chooses it) and that ref's tip, or HEAD alone when `staged`, no `base` was given and no
/// merge base is found, since a staged change cannot alter HEAD.
pub(crate) fn change_base(
    root: &Path,
    base: Option<&str>,
    staged: bool,
    fallback: scope::Fallback,
) -> Result<ChangeBase, NoBase> {
    let failed = |e: git::GitError| NoBase::Failed(e.to_string());
    match scope::merge_base(root, base, fallback).map_err(failed)? {
        Ok(found) => Ok(ChangeBase {
            local: found.local.then(|| found.name.clone()),
            merge_base: found.merge_base.clone(),
            tip: Some(found.tip.clone()),
            found: Some(found),
        }),
        Err(_) if staged && base.is_none() => match git::head_commit(root).map_err(failed)? {
            Some(head) => Ok(ChangeBase {
                merge_base: head,
                tip: None,
                local: None,
                found: None,
            }),
            None => Err(NoBase::Missing("there is no commit yet".to_string())),
        },
        Err(why) => Err(NoBase::Missing(why)),
    }
}

/// Reads the config's text at a commit; `None` when the commit has no config.
pub(crate) type ReadConfig<'a> = dyn Fn(&ObjectId) -> Result<Option<String>, String> + 'a;

/// The merge base's config and the tip's, each only when it declares a policy, the tip's only
/// when it differs from the merge base's; `None` when neither declares one.
pub(crate) fn policies(
    read: &ReadConfig,
    at: &ChangeBase,
) -> Result<Option<(Config, Option<Config>)>, String> {
    let base = policy_at(read, &at.merge_base, "the merge base")?;
    let tip = match &at.tip {
        Some(tip) if *tip != at.merge_base => policy_at(read, tip, "the target branch's tip")?,
        _ => None,
    };
    match (base, tip) {
        (None, None) => Ok(None),
        (None, Some(_)) => Err(
            "the target branch declares `risk` and the merge base does not, so the change was cut \
             from before its policy"
                .to_string(),
        ),
        (Some(base), tip) => {
            let tip = tip.filter(|tip| *tip != base);
            Ok(Some((base, tip)))
        }
    }
}

/// The config at `commit` when it declares a policy.
fn policy_at(read: &ReadConfig, commit: &ObjectId, label: &str) -> Result<Option<Config>, String> {
    let at = format!("{} at {label} {}", config_file::PATH, short(commit));
    let text = match read(commit) {
        Ok(Some(text)) => text,
        Ok(None) => return Ok(None),
        Err(e) => return Err(format!("could not read {at}: {e}")),
    };
    if !Config::may_declare_risk(&text) {
        return Ok(None);
    }
    let config = Config::parse(&text).map_err(|e| format!("{at} is not a valid config: {e}"))?;
    Ok(config.risk.is_some().then_some(config))
}

/// The change judged by the merge base's policy, and by the tip's when it differs.
fn judged_by(
    root: &Path,
    at: &ChangeBase,
    staged: bool,
    base: Config,
    tip: Option<Config>,
) -> Result<Judged, String> {
    let touched = git::touched_since(root, &at.merge_base, staged)
        .map_err(|e| format!("could not list the paths the change touches: {e}"))?;
    // A newly added symlink to a directory opens every file under it up at the link's own path, so
    // the policy judges the link by the patterns those exposed paths match, not only by the link
    // entry itself.
    let for_match: Vec<Touched> = touched
        .iter()
        .cloned()
        .chain(exposed_by_symlinks(root, staged, &touched))
        .collect();
    let mut findings = Vec::new();
    let mut judge_by = |config: &Config| {
        let policy = config
            .risk
            .as_ref()
            .expect("policy_at keeps only a declared policy");
        let found = weakening::escalations(root, &at.merge_base, staged, &touched, policy);
        for finding in found.iter().map(|f| f.weakening.finding()) {
            if !findings.contains(&finding) {
                findings.push(finding);
            }
        }
        policy.report(policy.escalate(policy.match_change(&for_match), &found))
    };
    let mut risk = judge_by(&base);
    if let Some(tip) = &tip {
        let at_tip = judge_by(tip);
        risk = stricter(tip.risk.as_ref().expect("a declared policy"), at_tip, risk)?;
    }
    let touched = touched
        .into_iter()
        .flat_map(|t| [Some(t.path), t.from])
        .flatten()
        .collect();
    Ok(Judged {
        risk: Some(risk),
        findings,
        base: Some(base),
        tip,
        touched,
        no_merge_base: false,
        measured: None,
    })
}

/// The stricter of the class at the tip and at the merge base: the class `order` ranks higher,
/// the merge base's on a tie, with each property at its stricter value.
pub(crate) fn stricter(order: &RiskPolicy, tip: Risk, base: Risk) -> Result<Risk, String> {
    let rank = |risk: &Risk| {
        let name = risk.class.as_deref()?;
        order.classes.iter().position(|c| c.name == name)
    };
    let (Some(at_tip), Some(at_base)) = (rank(&tip), rank(&base)) else {
        return Err(format!(
            "the merge base's class `{}` is not a class at the target branch's tip, so the two \
             policies cannot be compared",
            base.class.unwrap_or_default()
        ));
    };
    let (mut out, other) = if at_tip > at_base {
        (tip, base)
    } else {
        (base, tip)
    };
    out.tighten(&other);
    Ok(out)
}

fn short(id: &ObjectId) -> &str {
    id.as_str().get(..12).unwrap_or(id.as_str())
}

const SYMLINK_DEADLINE: Duration = Duration::from_secs(60);

/// The paths an added or changed symlink among `touched` exposes: when a link points at a directory
/// inside the repository, every file under that directory is reachable through the link's own path,
/// so each such file, re-rooted at the link, is returned for the policy to match as well as the link
/// itself. Best effort: a read that fails exposes nothing, since the link entry is still judged.
fn exposed_by_symlinks(root: &Path, staged: bool, touched: &[Touched]) -> Vec<Touched> {
    use std::collections::HashSet;
    let changed: HashSet<&str> = touched.iter().map(|t| t.path.as_str()).collect();
    let tree = if staged {
        git::tree_of_index(root)
    } else {
        match git::resolve_commit(root, "HEAD") {
            Ok(Some(head)) => git::tree_of_commit(root, head.as_str()),
            _ => return Vec::new(),
        }
    };
    let Ok(tree) = tree else {
        return Vec::new();
    };
    let Ok(entries) = git::ls_tree(root, &tree, Instant::now() + SYMLINK_DEADLINE) else {
        return Vec::new();
    };
    let files: Vec<String> = entries
        .iter()
        .map(|e| String::from_utf8_lossy(&e.path).replace('\\', "/"))
        .collect();
    let mut out = Vec::new();
    for entry in &entries {
        if entry.kind != git::EntryKind::Symlink {
            continue;
        }
        let link = String::from_utf8_lossy(&entry.path).replace('\\', "/");
        if !changed.contains(link.as_str()) {
            continue;
        }
        let Ok(Some(target)) = git::show_file(root, tree.as_str(), &link) else {
            continue;
        };
        let Some(dir) = resolve_symlink_dir(&link, target.trim()) else {
            continue;
        };
        let prefix = if dir.is_empty() {
            String::new()
        } else {
            format!("{dir}/")
        };
        for file in &files {
            if let Some(rel) = file.strip_prefix(&prefix) {
                if !rel.is_empty() && rel != link {
                    out.push(Touched::path(&format!("{link}/{rel}")));
                }
            }
        }
    }
    out
}

/// The repository-relative directory a symlink at `link` resolving to `target` points to, kept
/// inside the repository; `None` for an absolute target or one that climbs above the root.
fn resolve_symlink_dir(link: &str, target: &str) -> Option<String> {
    if target.is_empty() || target.starts_with('/') {
        return None;
    }
    let mut parts: Vec<&str> = link.split('/').collect();
    parts.pop();
    for part in target.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            other => parts.push(other),
        }
    }
    Some(parts.join("/"))
}
