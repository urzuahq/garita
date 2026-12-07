//! `garita judge`'s answer for a proposed edit (RFC-13 Phase 1), in agent-cli-kit RFC-7's shapes:
//! which checks run in session, what a check's run says, and the one verdict for the call.

use std::collections::BTreeMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::adapter::fingerprint;
use crate::config::{Check, CheckForm, Config, URZUA};
#[cfg(test)]
use crate::mutation::Mutation;
use crate::policy::{PathAnswer, Reason};
use crate::report::{
    CheckEntry, CheckKind, CheckStatus, Finding, NextAction, Report, RunContext, RunStatus,
    Severity,
};
use crate::verdict::{Bound, Cause, Kind, Needs, SCHEMA, Verdict};
use crate::{ObjectId, glob};

/// The most bytes one path's proposed content may hold.
pub const MAX_PATH_BYTES: u64 = 1024 * 1024;
/// The most bytes the proposed content of every path may hold together.
pub const MAX_TOTAL_BYTES: u64 = 10 * 1024 * 1024;
/// The largest judge document garita reads: the base64 of `MAX_TOTAL_BYTES`, with room for keys.
pub const MAX_DOCUMENT_BYTES: u64 = 16 * 1024 * 1024;
/// How long a judge call may take before it answers `not-run` (RFC-13 §3).
pub const CALL_TIMEOUT: Duration = Duration::from_secs(10);
/// The source garita's own causes name.
pub const SOURCE: &str = "garita";
/// urzua's rule for a change a decider group must make (RFC-13 §4).
pub const DECIDER_RULE: &str = "diff.decider-required";

/// Which commit's definition a session check runs with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Side {
    Both,
    MergeBase,
    Tip,
}

/// A check that runs in session, its definitions at the merge base and the tip combined as
/// RFC-13 §2 says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionCheck {
    pub name: String,
    /// The name in the report: the check's, with the side when each side runs its own definition.
    pub label: String,
    pub side: Side,
    pub form: CheckForm,
    pub kind: CheckKind,
    /// `None` when a definition names no globs, so every path is the check's.
    pub globs: Option<Vec<String>>,
    /// Each definition's `exclude`; a path is excluded only when every list matches it.
    pub excludes: Vec<Vec<String>>,
    pub min_severity: Severity,
    pub timeout: Duration,
}

impl SessionCheck {
    pub fn owns(&self, path: &str) -> bool {
        let included = self
            .globs
            .as_ref()
            .is_none_or(|globs| globs.iter().any(|g| matches_folded(g, path)));
        let excluded = self
            .excludes
            .iter()
            .all(|list| list.iter().any(|g| glob::matches(g, path)));
        included && !excluded
    }

    /// The source a cause from the check's tool names: the native tool, else the check.
    pub fn source(&self) -> &str {
        match &self.form {
            CheckForm::Native { tool } => tool,
            _ => &self.name,
        }
    }

    pub fn is_urzua(&self) -> bool {
        matches!(&self.form, CheckForm::Native { tool } if tool == URZUA)
    }
}

/// An exact match, or one with pattern and path both folded, so a path a case-insensitive file
/// system treats as the same is still matched. Only ever used to widen a match, never an exclude.
/// The ASCII fold keeps the length a `?` or class needs where the Unicode fold changes it.
pub fn matches_folded(pattern: &str, path: &str) -> bool {
    glob::matches(pattern, path)
        || glob::matches(&pattern.to_ascii_lowercase(), &path.to_ascii_lowercase())
        || glob::matches(&fold(pattern), &fold(path))
}

/// Simple case folding (upper then lower, so `ſ` is `s` and the Kelvin sign `k`), with the code
/// points HFS+ ignores dropped.
fn fold(text: &str) -> String {
    text.chars()
        .filter(|c| !crate::policy::hfs_ignored(*c))
        .flat_map(char::to_uppercase)
        .flat_map(char::to_lowercase)
        .collect()
}

/// The units a session check's `examined` counts paths in, in the order garita reads them.
const PATH_UNITS: [&str; 3] = ["paths", "files", "records"];

fn kind_of(check: &Check) -> CheckKind {
    check.kind.unwrap_or(match &check.form {
        CheckForm::Native { tool } if tool == URZUA => CheckKind::Records,
        _ => CheckKind::Other,
    })
}

fn globs_of(check: &Check) -> Option<Vec<String>> {
    (!check.globs.is_empty()).then(|| check.globs.clone())
}

fn one_side(check: &Check, side: Side, label: String, timeout: Duration) -> SessionCheck {
    SessionCheck {
        name: check.name.clone(),
        label,
        side,
        form: check.form.clone(),
        kind: kind_of(check),
        globs: globs_of(check),
        excludes: vec![check.exclude.clone()],
        min_severity: check.min_severity,
        timeout,
    }
}

fn join_globs(
    mut base: Vec<String>,
    tip: Vec<String>,
    #[cfg(test)] mutation: Mutation,
) -> Vec<String> {
    #[cfg(test)]
    if mutation == Mutation::IntersectGlobs {
        base.retain(|g| tip.contains(g));
        return base;
    }
    for g in tip {
        if !base.contains(&g) {
            base.push(g);
        }
    }
    base
}

/// The checks that run in session, from the config at the merge base and at the tip; `tip` is
/// `None` when the two are one commit.
pub fn combine(base: Option<&Config>, tip: Option<&Config>) -> Vec<SessionCheck> {
    combine_in(
        base,
        tip,
        #[cfg(test)]
        Mutation::None,
    )
}

fn combine_in(
    base: Option<&Config>,
    tip: Option<&Config>,
    #[cfg(test)] mutation: Mutation,
) -> Vec<SessionCheck> {
    let mut names: Vec<&str> = Vec::new();
    for config in [base, tip].into_iter().flatten() {
        for check in &config.checks {
            if !names.contains(&check.name.as_str()) {
                names.push(&check.name);
            }
        }
    }
    let mut out = Vec::new();
    for name in names {
        let at_base = base.and_then(|c| c.check(name));
        let at_tip = tip.and_then(|c| c.check(name));
        match (at_base, at_tip) {
            (Some(b), Some(t)) if b.form == t.form => {
                let Some(timeout) = [b.session, t.session].into_iter().flatten().min() else {
                    continue;
                };
                let globs = match (globs_of(b), globs_of(t)) {
                    (Some(gb), Some(gt)) => Some(join_globs(
                        gb,
                        gt,
                        #[cfg(test)]
                        mutation,
                    )),
                    _ => None,
                };
                out.push(SessionCheck {
                    name: name.to_string(),
                    label: name.to_string(),
                    side: Side::Both,
                    form: b.form.clone(),
                    kind: kind_of(b),
                    globs,
                    excludes: vec![b.exclude.clone(), t.exclude.clone()],
                    min_severity: b.min_severity.max(t.min_severity),
                    timeout,
                });
            }
            (Some(b), Some(t)) => {
                if let Some(timeout) = b.session {
                    out.push(one_side(
                        b,
                        Side::MergeBase,
                        format!("{name}@merge-base"),
                        timeout,
                    ));
                }
                if let Some(timeout) = t.session {
                    out.push(one_side(t, Side::Tip, format!("{name}@tip"), timeout));
                }
            }
            (Some(one), None) | (None, Some(one)) => {
                let side = if at_base.is_some() {
                    Side::MergeBase
                } else {
                    Side::Tip
                };
                if let Some(timeout) = one.session {
                    out.push(one_side(one, side, name.to_string(), timeout));
                }
            }
            (None, None) => {}
        }
    }
    out
}

/// Whether RFC-12 rows 1 to 3 refused the path, so no check is given it.
pub fn refused_before_checks(reason: Reason) -> bool {
    matches!(
        reason,
        Reason::NotCanonical | Reason::GitDir | Reason::Unreadable
    )
}

/// The paths each check is given: those it owns that rows 1 to 3 did not refuse.
pub fn route(checks: &[SessionCheck], paths: &[PathAnswer]) -> Vec<Vec<String>> {
    route_in(
        checks,
        paths,
        #[cfg(test)]
        Mutation::None,
    )
}

fn route_in(
    checks: &[SessionCheck],
    paths: &[PathAnswer],
    #[cfg(test)] mutation: Mutation,
) -> Vec<Vec<String>> {
    checks
        .iter()
        .map(|check| {
            paths
                .iter()
                .filter(|p| {
                    #[cfg(test)]
                    if mutation == Mutation::RouteRefusedPaths {
                        return check.owns(&p.path);
                    }
                    !refused_before_checks(p.reason) && check.owns(&p.path)
                })
                .map(|p| p.path.clone())
                .collect()
        })
        .collect()
}

/// What a runner gives back for one run of a session check on one path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Raw {
    /// The tool's binary is missing or could not start.
    Missing(String),
    /// It was killed by a signal, or garita lost it.
    Killed(String),
    /// It ran past its own timeout and was killed.
    TimedOut,
    /// garita has no way to run the tool in session.
    Unavailable(String),
    /// The runner refused the tool before its gate command answered, for this reason.
    Failed(Failure, String),
    Exited {
        code: i32,
        stdout: String,
    },
}

/// Why a check's run decides `refuse` whatever it printed (RFC-13 §2, §5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    Missing,
    Crashed,
    Timeout,
    Unreadable,
    NotRun,
    Unknown,
    /// It examined nothing, or fewer paths than it was given.
    Quiet,
}

impl Failure {
    pub fn rule(self) -> &'static str {
        match self {
            Failure::Missing => "check-missing",
            Failure::Crashed => "check-crashed",
            Failure::Timeout => "check-timeout",
            Failure::Unreadable => "check-unreadable",
            Failure::NotRun => "check-not-run",
            Failure::Unknown => "check-unknown",
            Failure::Quiet => "check-quiet",
        }
    }
}

/// What a run that answered reported.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Read {
    pub findings: Vec<Finding>,
    pub suppressed: BTreeMap<Severity, u64>,
    pub examined: u64,
}

/// A run's outcome: what it reported, or why it decides `refuse` whatever it printed.
pub type RunRead = Result<Read, (Failure, String)>;

/// Whether a finding names a group a person must come from: it carries `needs`, or it is urzua's
/// decider rule printed without one.
pub fn is_decider(finding: &Finding) -> bool {
    finding.needs.is_some()
        || finding
            .rule
            .rsplit_once('/')
            .is_some_and(|(_, rule)| rule == DECIDER_RULE)
}

/// Reads one run of `check` given `given` paths, as agent-cli-kit RFC-1's gate report from a
/// native tool (RFC-2 §6).
pub fn read_run(check: &SessionCheck, given: u64, raw: Raw) -> RunRead {
    let label = &check.label;
    let fail = |failure: Failure, message: String| Err((failure, message));
    let (code, stdout) = match raw {
        Raw::Missing(why) => {
            return fail(Failure::Missing, format!("{label} could not start: {why}"));
        }
        Raw::Killed(why) => return fail(Failure::Crashed, format!("{label} {why}")),
        Raw::TimedOut => {
            let limit = seconds(check.timeout);
            return fail(
                Failure::Timeout,
                format!("{label} did not answer within {limit} and was killed"),
            );
        }
        Raw::Unavailable(why) => return fail(Failure::NotRun, format!("{label}: {why}")),
        Raw::Failed(failure, why) => return fail(failure, format!("{label}: {why}")),
        Raw::Exited { code, stdout } => (code, stdout),
    };
    if code == 2 {
        return fail(
            Failure::NotRun,
            format!("{label} exited 2: it could not run"),
        );
    }
    if code != 0 && code != 1 {
        return fail(
            Failure::Crashed,
            format!("{label} exited with code {code}, which its contract does not have"),
        );
    }
    read_report(check, given, code, &stdout)
}

/// Reads the gate report a native tool printed and exited `code` (0 or 1) with.
fn read_report(check: &SessionCheck, given: u64, code: i32, stdout: &str) -> RunRead {
    let label = &check.label;
    let fail = |failure: Failure, message: String| Err((failure, message));
    let unreadable = |why: &str| {
        Err((
            Failure::Unreadable,
            format!("{label} printed no report garita can read: {why}"),
        ))
    };
    let Ok(Value::Object(report)) = serde_json::from_str::<Value>(stdout.trim()) else {
        return unreadable("stdout is not one JSON object");
    };
    if let Some(version) = report.get("schema_version") {
        if version.as_u64() != Some(1) {
            return fail(
                Failure::Unknown,
                format!("{label} printed schema_version {version}; garita reads 1"),
            );
        }
    }
    if let Some(contract) = report.get("tool").and_then(|t| t.get("contract_version")) {
        let ours = crate::describe::CONTRACT_VERSION.split('.').next();
        let theirs = contract.as_str().and_then(|v| v.split('.').next());
        if theirs != ours {
            return fail(
                Failure::Unknown,
                format!("{label} speaks contract {contract}, whose major garita does not speak"),
            );
        }
    }
    let Some(status) = report
        .get("status")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    else {
        return unreadable("it has no status");
    };
    if status == "not-run" {
        return fail(
            Failure::NotRun,
            format!("{label} answered not-run: it could not run"),
        );
    }
    let Some(blocking) = report.get("blocking").and_then(Value::as_bool) else {
        return unreadable("it does not say whether it blocks");
    };
    let (Some(findings), Some(examined)) = (
        report.get("findings").and_then(Value::as_array),
        report.get("examined").and_then(Value::as_object),
    ) else {
        return unreadable("it has no findings or no examined counts");
    };
    if examined.values().any(|n| n.as_u64().is_none()) {
        return unreadable("an examined count is not a whole number");
    }
    let total = PATH_UNITS
        .iter()
        .find_map(|unit| examined.get(*unit))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let mut read = Read {
        examined: total,
        ..Read::default()
    };
    for value in findings {
        let finding = match tool_finding(check, value) {
            Ok(f) => f,
            Err(Failure::Unknown) => {
                return fail(
                    Failure::Unknown,
                    format!("{label} printed a finding garita does not know: {value}"),
                );
            }
            Err(_) => {
                return unreadable("a finding is not an object with rule, severity and message");
            }
        };
        if finding.severity > check.min_severity && !is_decider(&finding) {
            *read.suppressed.entry(finding.severity).or_insert(0) += 1;
        } else {
            read.findings.push(finding);
        }
    }
    let errors = read.findings.iter().any(|f| f.severity == Severity::Error);
    if code == 1 && !errors {
        return unreadable("it exited 1 and reported no error");
    }
    if blocking && !errors {
        return unreadable("it blocks and reported no error");
    }
    let silent_outside_records = check.is_urzua() && check.globs.is_none();
    if total < given && !(silent_outside_records && read.findings.is_empty()) {
        return fail(
            Failure::Quiet,
            format!(
                "{label} examined {total} of the {given} path(s) it was given, and nothing is quiet in session"
            ),
        );
    }
    Ok(read)
}

fn tool_finding(check: &SessionCheck, value: &Value) -> Result<Finding, Failure> {
    let object = value.as_object().ok_or(Failure::Unreadable)?;
    let text = |key: &str| object.get(key).and_then(Value::as_str);
    let rule = text("rule")
        .filter(|r| !r.is_empty())
        .ok_or(Failure::Unreadable)?;
    let message = text("message").ok_or(Failure::Unreadable)?;
    let severity = match object.get("severity").and_then(Value::as_str) {
        Some("error") => Severity::Error,
        Some("warning") => Severity::Warning,
        Some("info") => Severity::Info,
        Some(_) => return Err(Failure::Unknown),
        None => return Err(Failure::Unreadable),
    };
    let file = match object.get("file") {
        None | Some(Value::Null) => None,
        Some(Value::String(f)) => Some(f.clone()),
        Some(_) => return Err(Failure::Unreadable),
    };
    let needs = match object.get("needs") {
        None => None,
        Some(v) => Some(Box::new(needs(v).ok_or(Failure::Unknown)?)),
    };
    let rule = format!("{}/{rule}", check.source());
    Ok(Finding {
        check: Some(check.label.clone()),
        severity,
        fingerprint: Some(fingerprint(&rule, file.as_deref(), message)),
        rule,
        file,
        line: None,
        column: None,
        message: message.to_string(),
        fix: None,
        fix_argv: None,
        repro_argv: None,
        needs,
    })
}

fn needs(value: &Value) -> Option<Needs> {
    let group = value.get("group")?.as_str().filter(|g| !g.is_empty())?;
    let logins = value
        .get("logins")?
        .as_array()?
        .iter()
        .map(|l| l.as_str().filter(|l| !l.is_empty()).map(String::from))
        .collect::<Option<Vec<_>>>()?;
    let resolved_at: ObjectId = value.get("resolved_at")?.as_str()?.parse().ok()?;
    Some(Needs {
        group: group.to_string(),
        logins,
        resolved_at: resolved_at.as_str().to_string(),
    })
}

fn seconds(d: Duration) -> String {
    let ms = d.as_millis();
    if ms % 1000 == 0 {
        format!("{} s", ms / 1000)
    } else {
        format!("{ms} ms")
    }
}

fn cause(rule: &str, path: Option<&str>, message: String) -> Cause {
    Cause {
        rule: rule.to_string(),
        path: path.map(String::from),
        message,
    }
}

fn garita(rule: &str) -> String {
    format!("{SOURCE}/{rule}")
}

/// The causes one run gives `path`: its failure, each decider finding and each finding at
/// `error`. A finding with no file, or a file outside `asked`, counts against every path.
pub fn causes_of(check: &SessionCheck, path: &str, read: &RunRead, asked: &[&str]) -> Vec<Cause> {
    match read {
        Err((failure, message)) => vec![cause(&garita(failure.rule()), Some(path), message.clone())],
        Ok(read) => read
            .findings
            .iter()
            .filter_map(|f| {
                let at = f.file.as_deref().filter(|file| asked.contains(file));
                if let Some(needs) = f.needs.as_ref().filter(|_| is_decider(f)) {
                    let message = format!(
                        "{}; it needs a person in {}'s group `{}`, and in this version that is refused",
                        f.message,
                        check.source(),
                        needs.group
                    );
                    return Some(cause(&f.rule, at, message));
                }
                if is_decider(f) {
                    let message = format!(
                        "{}; it needs a decider group, named from a configuration read from the work tree, so it is refused",
                        f.message
                    );
                    return Some(cause(&f.rule, at, message));
                }
                (f.severity == Severity::Error).then(|| cause(&f.rule, at, f.message.clone()))
            })
            .collect(),
    }
}

/// The cause RFC-12's mode gives a path it does not allow.
pub fn policy_cause(path: &PathAnswer) -> Option<Cause> {
    (path.kind != Kind::Allow).then(|| {
        let reason = serde_json::to_value(path.reason)
            .ok()
            .and_then(|v| v.as_str().map(String::from))
            .unwrap_or_default();
        cause(
            &garita(&reason),
            Some(&path.path),
            format!(
                "RFC-12's policy query does not allow a write to {} ({reason})",
                path.path
            ),
        )
    })
}

/// Phase 1: urzua cannot yet say which decider a change needs, so a path it owns is refused.
pub fn record_cause(check: &SessionCheck, path: &str) -> Cause {
    cause(
        &garita("record-in-session"),
        Some(path),
        format!(
            "{path} is a record {} judges, and until urzua reports the decider a change needs and reads its configuration at a commit, a record is not written in session",
            check.label
        ),
    )
}

/// urzua discovers its configuration from the work tree, so the session must not be able to write it.
pub fn urzua_config_cause() -> Cause {
    cause(
        &garita("urzua-config-writable"),
        None,
        "urzua runs in session and reads its configuration from the work tree, and RFC-12 does not refuse a write to .urzua/**".to_string(),
    )
}

/// A path that names urzua's configuration in another case, which RFC-12's exact match let through.
pub fn urzua_config_path_cause(path: &str) -> Cause {
    cause(
        &garita("urzua-config-writable"),
        Some(path),
        format!(
            "{path} names urzua's configuration on a case-insensitive file system, and urzua runs in session"
        ),
    )
}

/// One path asked, with the sha256 of its proposed bytes and RFC-12's answer for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    pub sha256: String,
    pub policy: PathAnswer,
}

/// garita's own detail of one path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JudgePath {
    pub path: String,
    pub sha256: String,
    /// RFC-12's mode for the path, under RFC-7's word.
    pub kind: Kind,
    pub reason: Reason,
    /// The strictest of `kind` and every cause against the path.
    pub verdict: Kind,
}

/// The report's `judge` key, garita's own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JudgeAnswer {
    pub tip: String,
    pub merge_base: Option<String>,
    pub paths: Vec<JudgePath>,
}

/// The one verdict for the call: the strictest of every path's mode and every cause.
pub fn decide(
    base: &ObjectId,
    person: Option<String>,
    asked: &[Asked],
    causes: Vec<Cause>,
) -> (Verdict, Vec<JudgePath>) {
    decide_in(
        base,
        person,
        asked,
        causes,
        #[cfg(test)]
        Mutation::None,
    )
}

fn decide_in(
    base: &ObjectId,
    person: Option<String>,
    asked: &[Asked],
    causes: Vec<Cause>,
    #[cfg(test)] mutation: Mutation,
) -> (Verdict, Vec<JudgePath>) {
    let mut reasons: Vec<Cause> = asked
        .iter()
        .filter_map(|a| policy_cause(&a.policy))
        .collect();
    for c in causes {
        if !reasons.contains(&c) {
            reasons.push(c);
        }
    }
    let paths: Vec<JudgePath> = asked
        .iter()
        .map(|a| {
            let against = reasons.iter().any(|c| {
                #[cfg(test)]
                if mutation == Mutation::SkipCallCauses && c.path.is_none() {
                    return false;
                }
                c.path.as_deref().is_none_or(|p| p == a.policy.path)
            });
            JudgePath {
                path: a.policy.path.clone(),
                sha256: a.sha256.clone(),
                kind: a.policy.kind,
                reason: a.policy.reason,
                verdict: if against || a.policy.kind != Kind::Allow {
                    Kind::Refuse
                } else {
                    Kind::Allow
                },
            }
        })
        .collect();
    let kind = if reasons.is_empty() && paths.iter().all(|p| p.verdict == Kind::Allow) {
        Kind::Allow
    } else {
        Kind::Refuse
    };
    let verdict = Verdict {
        schema: SCHEMA,
        kind,
        bound: asked
            .iter()
            .map(|a| Bound {
                path: a.policy.path.clone(),
                sha256: a.sha256.clone(),
            })
            .collect(),
        base: base.as_str().to_string(),
        person,
        whom: Vec::new(),
        why: Vec::new(),
        reasons,
    };
    (verdict, paths)
}

/// The report entry of a session check, in the run profile's shape.
pub fn entry(
    check: &SessionCheck,
    given: &[String],
    reads: &[RunRead],
    duration: Duration,
) -> CheckEntry {
    let mut entry = CheckEntry::new(&check.label, check.kind, CheckStatus::Skipped);
    entry.duration_ms = u64::try_from(duration.as_millis()).unwrap_or(u64::MAX);
    entry.examined = [("paths".to_string(), given.len() as u64)].into();
    if given.is_empty() {
        return entry;
    }
    for read in reads.iter().filter_map(|r| r.as_ref().ok()) {
        for (severity, n) in &read.suppressed {
            *entry.suppressed.entry(*severity).or_insert(0) += n;
        }
    }
    let findings: Vec<&Finding> = reads
        .iter()
        .filter_map(|r| r.as_ref().ok())
        .flat_map(|r| &r.findings)
        .collect();
    entry.status = if reads.iter().any(Result::is_err) {
        CheckStatus::NotRun
    } else if findings
        .iter()
        .any(|f| f.severity == Severity::Error || is_decider(f))
    {
        CheckStatus::Fail
    } else if findings.iter().any(|f| f.severity == Severity::Warning) {
        CheckStatus::Warn
    } else {
        CheckStatus::Pass
    };
    entry
}

/// The gate report that carries a verdict: `fail`, blocking and exit 1 exactly when it is not
/// `allow` (RFC-7 §5).
pub fn into_report(
    verdict: Verdict,
    judge: JudgeAnswer,
    checks: Vec<CheckEntry>,
    findings: Vec<Finding>,
) -> Report {
    let mut report = Report::from_run(RunContext::default(), Vec::new(), findings, None);
    report.status = if verdict.kind == Kind::Allow {
        RunStatus::Pass
    } else {
        RunStatus::Fail
    };
    report.blocking = report.status.blocking();
    report.examined = [("paths".to_string(), judge.paths.len() as u64)].into();
    report.checks = checks;
    report.set_next(NextAction::NONE);
    report.verdict = Some(verdict);
    report.judge = Some(judge);
    report
}

#[cfg(test)]
mod exhaustive;
#[cfg(test)]
mod tests;
