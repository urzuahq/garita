//! `garita judge`'s answer for a proposed edit (RFC-13 Phase 1), in agent-cli-kit RFC-7's shapes:
//! which checks run in session, what a check's run says, and the one verdict for the call. The
//! verdict steers the session; the forge's required review is the boundary.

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
/// urzua's finding for a gated status move, naming its decider group in `detail` (urzua MILE-391).
pub const DECIDER_GROUP_RULE: &str = "status.decider-group-needed";
// urzua 0.4.28 is the first release that ships MILE-391's finding.
pub const URZUA_DECIDER_FINDING_SINCE: (u64, u64, u64) = (0, 4, 28);

/// A plain `major.minor.patch`; anything else, a pre-release included, is unreadable.
pub fn semver(version: &str) -> Option<(u64, u64, u64)> {
    let mut parts = version.split('.').map(|p| {
        (!p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
            .then(|| p.parse().ok())
            .flatten()
    });
    let triple = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some(triple)
}

/// Whether an urzua at `version` reports the decider group a change needs, so its report, not
/// `garita/record-in-session`, judges a record in session.
pub fn reports_decider_group(version: Option<&str>) -> bool {
    version
        .and_then(semver)
        .is_some_and(|v| v >= URZUA_DECIDER_FINDING_SINCE)
}

// urzua 0.4.28 is the first release that ships `urzua judge` (urzua MILE-431).
pub const URZUA_JUDGE_SINCE: (u64, u64, u64) = (0, 4, 28);

/// Whether a native urzua check runs `urzua judge` once for all its paths (RFC-13 §2): from
/// 0.4.28, when `describe` lists `judge`. Otherwise it runs `check --stdin-path` per path.
pub fn runs_urzua_judge(description: &crate::native::Description) -> bool {
    semver(&description.version).is_some_and(|v| v >= URZUA_JUDGE_SINCE)
        && description.judge().is_some()
}

/// The agent-cli-kit RFC-7 judge query garita sends `urzua judge`: `base` is the full commit
/// the policy was read at (decision 3958), and Phase 1 names no person.
pub fn judge_query(base: &str, paths: &[(&str, &[u8])]) -> String {
    let paths: Vec<Value> = paths
        .iter()
        .map(|(path, content)| {
            serde_json::json!({"path": path, "content": crate::query::encode_base64(content)})
        })
        .collect();
    serde_json::json!({
        "schema": 1,
        "query": "judge",
        "base": base,
        "person": null,
        "paths": paths,
    })
    .to_string()
}

/// A check that runs in session, as the policy at the target ref defines it (RFC-13 §2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionCheck {
    pub name: String,
    pub form: CheckForm,
    pub kind: CheckKind,
    /// `None` when the check names no globs, so every path is the check's.
    pub globs: Option<Vec<String>>,
    pub exclude: Vec<String>,
    pub min_severity: Severity,
    pub timeout: Duration,
}

impl SessionCheck {
    pub fn owns(&self, path: &str) -> bool {
        let included = self
            .globs
            .as_ref()
            .is_none_or(|globs| globs.iter().any(|g| matches_folded(g, path)));
        let excluded = self.exclude.iter().any(|g| glob::matches(g, path));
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

/// The checks that run in session, from the config at the target ref.
pub fn session_checks(config: &Config) -> Vec<SessionCheck> {
    config
        .checks
        .iter()
        .filter_map(|check| {
            Some(SessionCheck {
                name: check.name.clone(),
                form: check.form.clone(),
                kind: kind_of(check),
                globs: globs_of(check),
                exclude: check.exclude.clone(),
                min_severity: check.min_severity,
                timeout: check.session?,
            })
        })
        .collect()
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
        /// The tool's version, as its `describe` gave it.
        version: Option<String>,
    },
    /// `urzua judge` answered for every path the check was given, with its RFC-7 judge report.
    Judged {
        code: i32,
        stdout: String,
        version: Option<String>,
    },
}

/// Why a check's run gave no verdict garita can use (RFC-13 §2, §5).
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
    /// Why the findings read are not the whole answer, though the run did not refuse: a finding
    /// garita does not know, or paths left unexamined, at exit 0.
    pub warning: Option<Failed>,
    /// The run is urzua's, at a version that reports the decider group a change needs.
    pub judges_records: bool,
    /// The causes of an `urzua judge` verdict that is not `allow`, each under `urzua/<rule>`.
    pub reasons: Vec<Cause>,
}

impl Read {
    /// Keeps the first warning `failed` gives, or answers it when it refuses.
    fn warn(&mut self, failed: Failed) -> Result<(), Failed> {
        if failed.refuses() {
            return Err(failed);
        }
        self.warning.get_or_insert(failed);
        Ok(())
    }
}

/// A run that gave no verdict garita can use, at the severity it is reported at: `warning` when
/// the check could not run, which decides nothing, and `error` when the tool exited non-zero or
/// said it blocks, which is a verdict garita cannot read and so refuses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failed {
    pub failure: Failure,
    pub message: String,
    pub severity: Severity,
}

impl Failed {
    /// Whether it refuses the path it was run on.
    pub fn refuses(&self) -> bool {
        self.severity == Severity::Error
    }
}

/// A run's outcome: what it reported, or why it gave no verdict garita can use.
pub type RunRead = Result<Read, Failed>;

/// Whether a finding names a group a person must come from: it carries `needs`, or it is urzua's
/// decider rules printed without one.
pub fn is_decider(finding: &Finding) -> bool {
    finding.needs.is_some()
        || finding
            .rule
            .rsplit_once('/')
            .is_some_and(|(_, rule)| rule == DECIDER_RULE || rule == DECIDER_GROUP_RULE)
}

/// Reads one run of `check` given `given` paths, as agent-cli-kit RFC-1's gate report from a
/// native tool (RFC-2 §6).
pub fn read_run(check: &SessionCheck, given: u64, raw: Raw) -> RunRead {
    let label = &check.name;
    let fail = |failure: Failure, message: String| {
        Err(Failed {
            failure,
            message,
            severity: Severity::Warning,
        })
    };
    let (code, stdout, version, judged) = match raw {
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
        Raw::Exited {
            code,
            stdout,
            version,
        } => (code, stdout, version, false),
        Raw::Judged {
            code,
            stdout,
            version,
        } => (code, stdout, version, true),
    };
    if code == 2 {
        return fail(
            Failure::NotRun,
            format!("{label} exited 2: it could not run"),
        );
    }
    if code != 0 && code != 1 {
        return Err(Failed {
            failure: Failure::Crashed,
            message: format!(
                "{label} exited with code {code}, which its contract does not have, and a non-zero exit is never a pass"
            ),
            severity: Severity::Error,
        });
    }
    let mut read = if judged {
        read_judged(check, given, code, &stdout)?
    } else {
        read_report(check, given, code, &stdout)?
    };
    read.judges_records = check.is_urzua() && reports_decider_group(version.as_deref());
    Ok(read)
}

/// Reads the gate report a native tool printed and exited `code` (0 or 1) with. A failure is at
/// `error` when the tool exited non-zero or the report says it blocks, and at `warning` otherwise.
fn read_report(check: &SessionCheck, given: u64, code: i32, stdout: &str) -> RunRead {
    let parsed = serde_json::from_str::<Value>(stdout.trim());
    let says_blocks =
        matches!(&parsed, Ok(Value::Object(r)) if r.get("blocking") == Some(&Value::Bool(true)));
    let severity = if code != 0 || says_blocks {
        Severity::Error
    } else {
        Severity::Warning
    };
    read_gate(check, given, Some(code), stdout, severity)
}

/// Reads an `urzua judge` report (RFC-13 §2): its `verdict.kind` read with the exit code, the
/// stricter of the two deciding, and its findings read as any gate report's.
fn read_judged(check: &SessionCheck, given: u64, code: i32, stdout: &str) -> RunRead {
    let label = &check.name;
    let severity = if code == 0 {
        Severity::Warning
    } else {
        Severity::Error
    };
    let failed = |failure: Failure, message: String, severity: Severity| {
        Err(Failed {
            failure,
            message,
            severity,
        })
    };
    let unreadable = |why: &str, severity: Severity| {
        failed(
            Failure::Unreadable,
            format!("{label} printed no judge report garita can read: {why}"),
            severity,
        )
    };
    let Ok(Value::Object(report)) = serde_json::from_str::<Value>(stdout.trim()) else {
        return unreadable("stdout is not one JSON object", severity);
    };
    if let Some(why) = unspoken(label, &report) {
        return failed(Failure::Unknown, why, severity);
    }
    let Some(verdict) = report.get("verdict").and_then(Value::as_object) else {
        return unreadable("it has no verdict", severity);
    };
    let Some(kind) = verdict.get("kind").and_then(Value::as_str) else {
        return unreadable("its verdict has no kind", severity);
    };
    let entries = match kind {
        "allow" if code == 0 => return read_gate(check, given, None, stdout, Severity::Warning),
        "allow" => return unreadable("it allows and exited 1", Severity::Error),
        "refuse" => "reasons",
        // Phase 1 builds no `ask`, so urzua's refuses, naming what urzua would have asked.
        "ask" => "why",
        _ => {
            let why = format!("{label} answered `{kind}`, a verdict garita does not know");
            return failed(Failure::Unknown, why, severity);
        }
    };
    let reasons = verdict
        .get(entries)
        .and_then(Value::as_array)
        .and_then(|items| {
            items
                .iter()
                .map(|item| reason(check, kind, item))
                .collect::<Option<Vec<_>>>()
        })
        .filter(|reasons| !reasons.is_empty());
    let Some(reasons) = reasons else {
        let why = format!("it answered `{kind}` and gave no `{entries}` garita can read");
        return unreadable(&why, Severity::Error);
    };
    let mut read = read_gate(check, given, None, stdout, Severity::Error)?;
    read.reasons = reasons;
    Ok(read)
}

/// One entry of an `urzua judge` verdict's `reasons` or `why`, as a cause under `urzua/<rule>`.
fn reason(check: &SessionCheck, kind: &str, item: &Value) -> Option<Cause> {
    let rule = item.get("rule")?.as_str().filter(|r| !r.is_empty())?;
    let path = match item.get("path") {
        None | Some(Value::Null) => None,
        Some(p) => Some(p.as_str()?),
    };
    let message = match item.get("message").and_then(Value::as_str) {
        Some(m) => m.to_string(),
        None => format!(
            "{} answered `{kind}` ({rule}), and in this version that is refused",
            check.source()
        ),
    };
    Some(cause(&format!("{}/{rule}", check.source()), path, message))
}

/// Reads a gate report's findings and examined counts. Given `code`, the exit code and
/// `blocking` must agree and a report that blocks must carry an error; for `urzua judge`, its
/// verdict read with the exit code takes their place.
fn read_gate(
    check: &SessionCheck,
    given: u64,
    code: Option<i32>,
    stdout: &str,
    severity: Severity,
) -> RunRead {
    let label = &check.name;
    let parsed = serde_json::from_str::<Value>(stdout.trim());
    let failed = |failure: Failure, message: String| Failed {
        failure,
        message,
        severity,
    };
    let fail = |failure: Failure, message: String| Err(failed(failure, message));
    let unreadable = |why: &str| {
        fail(
            Failure::Unreadable,
            format!("{label} printed no report garita can read: {why}"),
        )
    };
    let Ok(Value::Object(report)) = parsed else {
        return unreadable("stdout is not one JSON object");
    };
    if let Some(why) = unspoken(label, &report) {
        return fail(Failure::Unknown, why);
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
                let why = format!("{label} printed a finding garita does not know: {value}");
                read.warn(failed(Failure::Unknown, why))?;
                continue;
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
    if let Some(code) = code {
        if (code == 1) != blocking {
            return unreadable("its exit code and blocking disagree");
        }
        if blocking && !errors {
            return unreadable("it blocks and reported no error");
        }
    }
    if total < given {
        let why = format!(
            "{label} examined {total} of the {given} path(s) it was given, and nothing is quiet in session"
        );
        read.warn(failed(Failure::Quiet, why))?;
    }
    Ok(read)
}

/// Why garita cannot read a report of this schema or contract version, if it cannot.
fn unspoken(label: &str, report: &serde_json::Map<String, Value>) -> Option<String> {
    if let Some(version) = report.get("schema_version") {
        if version.as_u64() != Some(1) {
            return Some(format!(
                "{label} printed schema_version {version}; garita reads 1"
            ));
        }
    }
    if let Some(contract) = report.get("tool").and_then(|t| t.get("contract_version")) {
        let ours = crate::describe::CONTRACT_VERSION.split('.').next();
        let theirs = contract.as_str().and_then(|v| v.split('.').next());
        if theirs != ours {
            return Some(format!(
                "{label} speaks contract {contract}, whose major garita does not speak"
            ));
        }
    }
    None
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
        None if rule == DECIDER_GROUP_RULE => object.get("detail").and_then(detail).map(Box::new),
        None => None,
        Some(v) => Some(Box::new(needs(v).ok_or(Failure::Unknown)?)),
    };
    let rule = format!("{}/{rule}", check.source());
    Ok(Finding {
        check: Some(check.name.clone()),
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

/// The group urzua's decider-group finding names in `detail`; missing `logins` lists no one.
fn detail(value: &Value) -> Option<Needs> {
    let group = value.get("group")?.as_str().filter(|g| !g.is_empty())?;
    let logins = match value.get("logins") {
        None | Some(Value::Null) => Vec::new(),
        Some(v) => v
            .as_array()?
            .iter()
            .filter_map(|l| l.as_str().filter(|l| !l.is_empty()).map(String::from))
            .collect(),
    };
    let resolved_at: ObjectId = value.get("authority_rev")?.as_str()?.parse().ok()?;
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

/// The causes one run gives `path`: a failure that refuses, each decider finding and each finding
/// at `error`, whether or not the run also carries a warning. A finding with no file, or a file
/// outside `asked`, counts against every path. A check that could not run gives none (RFC-13 §5).
pub fn causes_of(check: &SessionCheck, path: &str, read: &RunRead, asked: &[&str]) -> Vec<Cause> {
    match read {
        Err(failed) if failed.refuses() => vec![cause(
            &garita(failed.failure.rule()),
            Some(path),
            failed.message.clone(),
        )],
        Err(_) => Vec::new(),
        Ok(read) => {
            let mut causes = finding_causes(check, read, asked);
            for reason in &read.reasons {
                let path = reason.path.as_deref().filter(|p| asked.contains(p));
                let same = |c: &Cause| c.rule == reason.rule && c.path.as_deref() == path;
                // A finding's cause already names the move; urzua's reason for it adds nothing.
                if !causes.iter().any(same) {
                    causes.push(cause(&reason.rule, path, reason.message.clone()));
                }
            }
            causes
        }
    }
}

fn finding_causes(check: &SessionCheck, read: &Read, asked: &[&str]) -> Vec<Cause> {
    read.findings
            .iter()
            .filter_map(|f| {
                let at = f.file.as_deref().filter(|file| asked.contains(file));
                if let Some(needs) = f.needs.as_ref().filter(|_| is_decider(f)) {
                    let message = if needs.logins.is_empty() {
                        format!(
                            "{}; it needs a person in {}'s group `{}`, which lists no one, so there is no one to ask and it is refused",
                            f.message,
                            check.source(),
                            needs.group
                        )
                    } else {
                        format!(
                            "{}; it needs a person in {}'s group `{}` ({}), and in this version that is refused",
                            f.message,
                            check.source(),
                            needs.group,
                            needs.logins.join(", ")
                        )
                    };
                    return Some(cause(&f.rule, at, message));
                }
                if is_decider(f) {
                    let message = format!(
                        "{}; it needs a decider group garita could not read, so there is no one to ask and it is refused",
                        f.message
                    );
                    return Some(cause(&f.rule, at, message));
                }
                (f.severity == Severity::Error).then(|| cause(&f.rule, at, f.message.clone()))
            })
            .collect()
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

/// Phase 1: a path an urzua check owns is refused while that urzua cannot report the decider a
/// change needs.
pub fn record_cause(check: &SessionCheck, path: &str) -> Cause {
    cause(
        &garita("record-in-session"),
        Some(path),
        format!(
            "{path} is a record {} judges, and until urzua reports the decider a change needs, a record is not written in session",
            check.name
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
    let mut entry = CheckEntry::new(&check.name, check.kind, CheckStatus::Skipped);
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
    let failed = || reads.iter().filter_map(|r| r.as_ref().err());
    let warned = || {
        reads
            .iter()
            .filter_map(|r| r.as_ref().ok())
            .any(|r| r.warning.is_some())
    };
    entry.status = if failed().any(Failed::refuses)
        || findings
            .iter()
            .any(|f| f.severity == Severity::Error || is_decider(f))
    {
        CheckStatus::Fail
    } else if failed().next().is_some() || warned() {
        CheckStatus::NotRun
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
