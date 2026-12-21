use std::collections::BTreeMap;
use std::time::Duration;

use yaml_serde::{Mapping, Value};

use super::{
    Budget, Budgets, Builtin, CONFIG_SCHEMA_VERSION, Check, CheckForm, Config, ConfigError,
    ConfigErrors, DEFAULT_PARSER, DEFAULT_RECEIPTS_KEEP, DEFAULT_TIMEOUT_FACTOR, DoctorConfig,
    DurationError, EvidenceAccept, MergeConfig, MergeMode, OnCrash, OnExceed, Partition,
    Regression, StageBudget, TriggerConfig, VersionReq, Worktree, parse_duration,
};
use crate::argv::{Arg, Command, Placeholder};
use crate::forge;
use crate::regenerate::{self, Spec};
use crate::report::{CheckKind, ScopeKind, Severity, Trigger};
use crate::risk::{Escalation, MatchRule, Person, RELEASABLE, RiskClass, RiskPolicy, Session};
use crate::system1;
use crate::weakening::{self, Pattern, Rule, Settings};

const TOP_KEYS: &[&str] = &[
    "schema_version",
    "requires",
    "triggers",
    "budgets",
    "on_crash",
    "timeout",
    "receipts",
    "merge",
    "evidence",
    "risk",
    "doctor",
    "stages",
    "checks",
];
const RISK_KEYS: &[&str] = &[
    "classes",
    "default",
    "protected",
    "release_builtin",
    "enforce",
    "match",
    "escalate",
    "people",
];
const DOCTOR_KEYS: &[&str] = &["levels", "needs_person_app"];
const PERSON_KEYS: &[&str] = &["actor_type", "actor_id"];
const WEAKENING_KEYS: &[&str] = &["tests", "expected", "skip_markers", "assertions"];
const ESCALATE_KEYS: &[&str] = &[
    "rule",
    "class",
    "tests",
    "expected",
    "skip_markers",
    "assertions",
    "timeout",
];
const ESCALATE_TIMEOUT: Duration = Duration::from_secs(30);
const CLASS_KEYS: &[&str] = &[
    "name",
    "requires",
    "approvals",
    "author_counts",
    "evidence",
    "session",
];
const HIGHEST_SYSTEM: u64 = 2;
const CHECK_KEYS: &[&str] = &[
    "run",
    "parser",
    "native",
    "builtin",
    "globs",
    "exclude",
    "partition",
    "via",
    "cwd",
    "kind",
    "budget",
    "on_exceed",
    "stage",
    "on",
    "advisory",
    "min_severity",
    "tests",
    "expected",
    "skip_markers",
    "assertions",
    "generate",
    "paths",
    "env",
    "session",
    "system",
    "threshold",
    "observe",
];
const REGENERATED_KEYS: &[&str] = &["generate", "paths", "env"];
const NOT_REGENERATED: &str = "only a `regenerated` check runs a generator";
const BUILTIN_FORBIDS: &[&str] = &["parser", "globs", "partition", "via", "exclude", "cwd"];
const NOT_WEAKENING: &str = "only a `test-weakening` check reads test files";
pub(super) const VIA_TURBO: &str = "turbo";
pub(super) const URZUA: &str = "urzua";
pub(super) const SESSION_TIMEOUT: Duration = Duration::from_millis(1500);
pub(super) const URZUA_SESSION_TIMEOUT: Duration = Duration::from_secs(3);
const MIN_SEVERITY: &[(&str, Severity)] = &[
    ("error", Severity::Error),
    ("warning", Severity::Warning),
    ("info", Severity::Info),
];
const ON_EXCEED: &[(&str, OnExceed)] = &[
    ("warn", OnExceed::Warn),
    ("fail", OnExceed::Fail),
    ("demote", OnExceed::Demote),
];

pub(super) fn parse(yaml: &str) -> Result<Config, ConfigErrors> {
    let root: Value = yaml_serde::from_str(yaml).map_err(|e| {
        ConfigErrors(vec![ConfigError::Syntax {
            message: e.to_string(),
        }])
    })?;
    let mut w = Walker::default();
    w.reject_tags(&root, "");
    let config = w.config(&root);
    match config {
        Some(config) if w.errors.is_empty() => Ok(config),
        _ => Err(ConfigErrors(w.errors)),
    }
}

pub(super) fn may_declare_risk(yaml: &str) -> bool {
    match yaml_serde::from_str::<Value>(yaml) {
        Ok(Value::Mapping(map)) => map.contains_key("risk"),
        _ => true,
    }
}

fn join(path: &str, key: &str) -> String {
    if path.is_empty() {
        key.to_string()
    } else {
        format!("{path}.{key}")
    }
}

type Fields<'a> = BTreeMap<&'a str, &'a Value>;

#[derive(Default)]
struct Walker {
    errors: Vec<ConfigError>,
}

impl Walker {
    fn invalid(&mut self, path: &str, message: impl Into<String>) {
        self.errors.push(ConfigError::Invalid {
            path: path.to_string(),
            message: message.into(),
        });
    }

    fn wrong_type(&mut self, path: &str, expected: &str) {
        self.errors.push(ConfigError::Type {
            path: path.to_string(),
            expected: expected.to_string(),
        });
    }

    fn missing(&mut self, path: &str, hint: &str) {
        self.errors.push(ConfigError::Missing {
            path: path.to_string(),
            hint: hint.to_string(),
        });
    }

    /// A mapping's entries keyed by name, reporting keys outside `allowed` (all keys when empty).
    fn fields<'a>(&mut self, value: &'a Value, path: &str, allowed: &[&str]) -> Fields<'a> {
        let mut out = Fields::new();
        let Some(map) = self.mapping(value, path) else {
            return out;
        };
        for (key, v) in map {
            let Some(name) = key.as_str() else {
                self.wrong_type(path, "keys that are strings");
                continue;
            };
            if allowed.is_empty() || allowed.contains(&name) {
                out.insert(name, v);
            } else {
                self.errors.push(ConfigError::UnknownKey {
                    path: join(path, name),
                    allowed: allowed.join(", "),
                });
            }
        }
        out
    }

    /// Accessors read through a tag, so a tag anywhere would otherwise be silently dropped.
    fn reject_tags(&mut self, value: &Value, path: &str) {
        match value {
            Value::Tagged(tagged) => {
                let at = if path.is_empty() {
                    "(the document)"
                } else {
                    path
                };
                self.invalid(
                    at,
                    format!(
                        "YAML tags such as `{}` are not allowed; remove it",
                        tagged.tag
                    ),
                );
            }
            Value::Sequence(items) => {
                for (i, item) in items.iter().enumerate() {
                    self.reject_tags(item, &format!("{path}[{i}]"));
                }
            }
            Value::Mapping(map) => {
                for (key, v) in map {
                    let name = key.as_str().map_or_else(|| "?".to_string(), str::to_string);
                    self.reject_tags(key, &join(path, &name));
                    self.reject_tags(v, &join(path, &name));
                }
            }
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
        }
    }

    fn mapping<'a>(&mut self, value: &'a Value, path: &str) -> Option<&'a Mapping> {
        let map = value.as_mapping();
        if map.is_none() {
            self.wrong_type(path, "a mapping");
        }
        map
    }

    fn string(&mut self, value: &Value, path: &str) -> Option<String> {
        match value.as_str() {
            Some(s) if !s.is_empty() => Some(s.to_string()),
            _ => {
                self.wrong_type(path, "a non-empty string");
                None
            }
        }
    }

    fn strings(&mut self, value: &Value, path: &str) -> Option<Vec<String>> {
        let Some(items) = value.as_sequence() else {
            self.wrong_type(path, "a list of strings");
            return None;
        };
        let mut out = Vec::new();
        for (i, item) in items.iter().enumerate() {
            out.extend(self.string(item, &format!("{path}[{i}]")));
        }
        (out.len() == items.len()).then_some(out)
    }

    /// A list of path globs, each within the size `glob` matches in bounded time.
    fn globs(&mut self, value: &Value, path: &str) -> Option<Vec<String>> {
        let globs = self.strings(value, path)?;
        let mut fits = true;
        for (i, glob) in globs.iter().enumerate() {
            if crate::glob::too_large(glob) {
                self.invalid(
                    &format!("{path}[{i}]"),
                    "keep the glob under 4096 bytes and its brace alternatives few",
                );
                fits = false;
            }
        }
        fits.then_some(globs)
    }

    fn positive_int(&mut self, value: &Value, path: &str) -> Option<u64> {
        match value.as_u64() {
            Some(n) if n > 0 => Some(n),
            _ => {
                self.wrong_type(path, "a whole number greater than zero");
                None
            }
        }
    }

    fn boolean(&mut self, value: &Value, path: &str) -> Option<bool> {
        let b = value.as_bool();
        if b.is_none() {
            self.wrong_type(path, "true or false");
        }
        b
    }

    fn choice<T: Copy>(&mut self, value: &Value, path: &str, options: &[(&str, T)]) -> Option<T> {
        let found = value
            .as_str()
            .and_then(|s| options.iter().find(|(name, _)| *name == s))
            .map(|(_, t)| *t);
        if found.is_none() {
            let names: Vec<&str> = options.iter().map(|(n, _)| *n).collect();
            self.wrong_type(path, &format!("one of {}", names.join(", ")));
        }
        found
    }

    fn duration(&mut self, value: &Value, path: &str) -> Option<Duration> {
        match value.as_str().map(parse_duration) {
            Some(Ok(d)) => Some(d),
            Some(Err(DurationError::Zero)) => {
                self.invalid(path, DurationError::Zero.to_string());
                None
            }
            Some(Err(DurationError::Format)) | None => {
                self.wrong_type(path, "a duration such as 500ms, 3s, 10m or 1h");
                None
            }
        }
    }

    fn budget(&mut self, value: &Value, path: &str) -> Option<Budget> {
        let f = self.fields(value, path, &["duration"]);
        let Some(d) = f.get("duration") else {
            if value.is_mapping() {
                self.missing(
                    &join(path, "duration"),
                    "a budget needs a duration such as 3s",
                );
            }
            return None;
        };
        self.duration(d, &join(path, "duration"))
            .map(|duration| Budget { duration })
    }

    fn trigger_name(&mut self, value: &Value, path: &str) -> Option<Trigger> {
        let options: Vec<(&str, Trigger)> = Trigger::ALL.iter().map(|t| (t.as_str(), *t)).collect();
        self.choice(value, path, &options)
    }

    fn config(&mut self, root: &Value) -> Option<Config> {
        let f = self.fields(root, "", TOP_KEYS);
        if !root.is_mapping() {
            return None;
        }
        self.schema_version(f.get("schema_version").copied());
        let mut config = Config {
            requires: None,
            triggers: Trigger::ALL
                .iter()
                .map(|t| (*t, TriggerConfig::default_for(*t)))
                .collect(),
            budgets: Budgets {
                on_exceed: OnExceed::Warn,
                regression: None,
                stages: StageBudget::Run,
            },
            on_crash: OnCrash::Warn,
            timeout_factor: DEFAULT_TIMEOUT_FACTOR,
            receipts_keep: DEFAULT_RECEIPTS_KEEP,
            merge: MergeConfig {
                mode: MergeMode::Status,
                method: None,
            },
            evidence_accept: EvidenceAccept::Ci,
            risk: None,
            doctor: DoctorConfig::default(),
            stages: Vec::new(),
            checks: Vec::new(),
        };
        self.settings(&f, &mut config);
        if let Some(v) = f.get("risk") {
            config.risk = self.risk(v);
        }
        if let Some(v) = f.get("doctor") {
            config.doctor = self.doctor(v);
        }
        let stages = f.get("stages").map(|v| self.stages(v));
        if let Some(v) = f.get("checks") {
            config.checks = self.checks(v);
        }
        self.staged(&f, stages.as_ref(), &config.checks);
        if let Some(risk) = &config.risk {
            self.requirable(risk, &config.checks);
        }
        config.stages = stages.flatten().unwrap_or_default();
        Some(config)
    }

    /// The stage names, or `None` when any is missing, blank or repeated, or the list is empty.
    fn stages(&mut self, value: &Value) -> Option<Vec<String>> {
        let Some(items) = value.as_sequence() else {
            self.wrong_type("stages", "a list of stage names, in the order they run");
            return None;
        };
        if items.is_empty() {
            self.invalid("stages", "list at least one stage, or remove `stages`");
            return None;
        }
        let mut names: Vec<String> = Vec::new();
        let mut ok = true;
        for (i, item) in items.iter().enumerate() {
            let path = format!("stages[{i}]");
            match self.string(item, &path) {
                Some(n) if n.trim().is_empty() => {
                    self.invalid(&path, "a stage name is not blank");
                    ok = false;
                }
                Some(n) => match names.iter().position(|e| *e == n) {
                    Some(j) => {
                        self.invalid(&path, format!("`{n}` is already the name of stages[{j}]"));
                        ok = false;
                    }
                    None => names.push(n),
                },
                None => ok = false,
            }
        }
        ok.then_some(names)
    }

    /// Each check's `stage` names a declared stage, and `budgets.stages` needs `stages`.
    fn staged(&mut self, f: &Fields<'_>, stages: Option<&Option<Vec<String>>>, checks: &[Check]) {
        if stages.is_none() {
            let set = f
                .get("budgets")
                .and_then(|b| b.as_mapping())
                .is_some_and(|b| b.contains_key("stages"));
            if set {
                self.invalid(
                    "budgets.stages",
                    "only a config that declares `stages` sets it",
                );
            }
        }
        let Some(stages) = stages else {
            for check in checks.iter().filter(|c| c.stage.is_some()) {
                let path = join(&join("checks", &check.name), "stage");
                self.invalid(&path, "no `stages` is declared; list them at the top level");
            }
            return;
        };
        let Some(names) = stages else { return };
        let known: Vec<String> = names.iter().map(|n| format!("`{n}`")).collect();
        for check in checks {
            let Some(stage) = check
                .stage
                .as_deref()
                .filter(|s| !names.iter().any(|n| n == s))
            else {
                continue;
            };
            let message = format!(
                "`{stage}` is not a stage in stages; the stages are {}",
                known.join(", ")
            );
            self.invalid(&join(&join("checks", &check.name), "stage"), message);
        }
    }

    fn schema_version(&mut self, value: Option<&Value>) {
        match value {
            None => self.missing("schema_version", "add `schema_version: 1`"),
            Some(v) if v.as_u64() == Some(CONFIG_SCHEMA_VERSION) => {}
            Some(v) => self.invalid(
                "schema_version",
                format!(
                    "this garita reads schema_version {CONFIG_SCHEMA_VERSION}, not {}",
                    yaml_serde::to_string(v).unwrap_or_default().trim()
                ),
            ),
        }
    }

    fn settings(&mut self, f: &Fields<'_>, config: &mut Config) {
        if let Some(v) = f.get("requires") {
            config.requires = self.requires(v);
        }
        if let Some(v) = f.get("triggers") {
            self.triggers(v, &mut config.triggers);
        }
        if let Some(v) = f.get("budgets") {
            self.budgets(v, &mut config.budgets);
        }
        if let Some(v) = f.get("on_crash") {
            let options = [("warn", OnCrash::Warn), ("fail", OnCrash::Fail)];
            config.on_crash = self
                .choice(v, "on_crash", &options)
                .unwrap_or(config.on_crash);
        }
        if let Some(v) = f.get("timeout") {
            self.timeout(v, &mut config.timeout_factor);
        }
        if let Some(v) = f.get("receipts") {
            let r = self.fields(v, "receipts", &["keep"]);
            if let Some(keep) = r.get("keep") {
                config.receipts_keep = self
                    .positive_int(keep, "receipts.keep")
                    .unwrap_or(config.receipts_keep);
            }
        }
        if let Some(v) = f.get("merge") {
            self.merge(v, &mut config.merge);
        }
        if let Some(v) = f.get("evidence") {
            self.evidence(v, "evidence", &mut config.evidence_accept);
        }
    }

    fn doctor(&mut self, value: &Value) -> DoctorConfig {
        let f = self.fields(value, "doctor", DOCTOR_KEYS);
        let mut doctor = DoctorConfig::default();
        if let Some(v) = f.get("levels") {
            self.levels(v, &mut doctor);
        }
        if let Some(v) = f.get("needs_person_app") {
            doctor.needs_person_app = self.positive_int(v, "doctor.needs_person_app");
        }
        doctor
    }

    fn levels(&mut self, value: &Value, doctor: &mut DoctorConfig) {
        let path = "doctor.levels";
        let f = self.fields(value, path, &[]);
        let settable: Vec<&str> = forge::SETTABLE
            .iter()
            .filter_map(|r| r.strip_prefix("doctor/"))
            .collect();
        for (id, v) in f {
            let key = join(path, id);
            let rule = format!("doctor/{id}");
            if forge::SETTABLE.contains(&rule.as_str()) {
                if let Some(level) = self.choice(v, &key, MIN_SEVERITY) {
                    doctor.levels.insert(rule, level);
                }
            } else if forge::RULES.contains(&rule.as_str())
                || forge::NOT_YET_RAISED.contains(&rule.as_str())
            {
                let message = format!(
                    "RFC-11 §3 fixes this finding's level, so a config cannot set it; the levels a config may set are {}",
                    settable.join(", ")
                );
                self.invalid(&key, message);
            } else {
                let message = format!(
                    "unknown finding id; the levels a config may set are {}",
                    settable.join(", ")
                );
                self.invalid(&key, message);
            }
        }
    }

    fn risk(&mut self, value: &Value) -> Option<RiskPolicy> {
        let path = "risk";
        let f = self.fields(value, path, RISK_KEYS);
        if !value.is_mapping() {
            return None;
        }
        let classes = match f.get("classes") {
            Some(v) => self.classes(v, &join(path, "classes")),
            None => {
                let hint = "list the classes, lowest first, such as [{ name: routine }]";
                self.missing(&join(path, "classes"), hint);
                Vec::new()
            }
        };
        let names: Vec<Option<&str>> = classes
            .iter()
            .map(|c| c.as_ref().map(|c| c.name.as_str()))
            .collect();
        let default = f
            .get("default")
            .and_then(|v| self.class_ref(v, &join(path, "default"), &names));
        let protected = f
            .get("protected")
            .and_then(|v| self.globs(v, &join(path, "protected")))
            .unwrap_or_default();
        let release_builtin = f
            .get("release_builtin")
            .and_then(|v| self.release_builtin(v, &join(path, "release_builtin")))
            .unwrap_or_default();
        let enforce = f
            .get("enforce")
            .and_then(|v| self.boolean(v, &join(path, "enforce")))
            .unwrap_or(true);
        let rules = f
            .get("match")
            .map(|v| self.match_rules(v, &join(path, "match"), &names))
            .unwrap_or_default();
        let escalate = f
            .get("escalate")
            .map(|v| self.escalations(v, &join(path, "escalate"), &names))
            .unwrap_or_default();
        let people = f
            .get("people")
            .map(|v| self.people(v, &join(path, "people")))
            .unwrap_or_default();
        let classes: Option<Vec<RiskClass>> = classes.into_iter().collect();
        Some(RiskPolicy {
            classes: classes.filter(|c| !c.is_empty())?,
            default,
            protected,
            release_builtin,
            enforce,
            rules: rules.into_iter().collect::<Option<_>>()?,
            escalate: escalate.into_iter().collect::<Option<_>>()?,
            people: people.into_iter().collect::<Option<_>>()?,
        })
    }

    /// `risk.release_builtin`: only [`RELEASABLE`] may be named (RFC-9 §2a); `.garita/**` is the
    /// gate's own policy and the spec patterns guard the specs, so naming any other string is an
    /// error, as an unknown key is.
    fn release_builtin(&mut self, value: &Value, path: &str) -> Option<Vec<String>> {
        let patterns = self.strings(value, path)?;
        let mut ok = true;
        for (i, p) in patterns.iter().enumerate() {
            if p != RELEASABLE {
                let message = format!(
                    "only `{RELEASABLE}` can be released from the built-in protected set (RFC-9 §2a)"
                );
                self.invalid(&format!("{path}[{i}]"), message);
                ok = false;
            }
        }
        ok.then(|| {
            let mut out: Vec<String> = Vec::new();
            for p in patterns {
                if !out.contains(&p) {
                    out.push(p);
                }
            }
            out
        })
    }

    fn people(&mut self, value: &Value, path: &str) -> Vec<Option<Person>> {
        let Some(items) = value.as_sequence() else {
            self.wrong_type(
                path,
                "a list of bypass actors, each { actor_type, actor_id }",
            );
            return vec![None];
        };
        items
            .iter()
            .enumerate()
            .map(|(i, item)| self.person(item, &format!("{path}[{i}]")))
            .collect()
    }

    fn person(&mut self, value: &Value, path: &str) -> Option<Person> {
        let f = self.fields(value, path, PERSON_KEYS);
        if !value.is_mapping() {
            return None;
        }
        let kind_path = join(path, "actor_type");
        let id_path = join(path, "actor_id");
        let Some(kind) = f.get("actor_type") else {
            self.missing(&kind_path, "Team or OrganizationAdmin");
            return None;
        };
        let options = [("Team", true), ("OrganizationAdmin", false)];
        let team = self.choice(kind, &kind_path, &options)?;
        let id = f.get("actor_id");
        if team {
            return match id {
                Some(v) => self.positive_int(v, &id_path).map(Person::Team),
                None => {
                    self.missing(&id_path, "a Team is named by its numeric id");
                    None
                }
            };
        }
        if id.is_some_and(|v| !v.is_null() && v.as_u64().is_none()) {
            self.wrong_type(
                &id_path,
                "a whole number or null; it is ignored for OrganizationAdmin",
            );
            return None;
        }
        Some(Person::OrganizationAdmin)
    }

    fn classes(&mut self, value: &Value, path: &str) -> Vec<Option<RiskClass>> {
        let Some(items) = value.as_sequence() else {
            self.wrong_type(path, "a list of classes, lowest first");
            return Vec::new();
        };
        if items.is_empty() {
            self.invalid(path, "list at least one class");
        }
        let mut classes: Vec<Option<RiskClass>> = Vec::new();
        for (i, item) in items.iter().enumerate() {
            let class = self.class(item, &format!("{path}[{i}]"));
            let earlier = class.as_ref().and_then(|c| {
                classes
                    .iter()
                    .position(|e| e.as_ref().is_some_and(|e| e.name == c.name))
            });
            if let (Some(c), Some(j)) = (&class, earlier) {
                let message = format!("`{}` is already the name of {path}[{j}]", c.name);
                self.invalid(&format!("{path}[{i}].name"), message);
            }
            classes.push(class);
        }
        classes
    }

    fn class(&mut self, value: &Value, path: &str) -> Option<RiskClass> {
        let f = self.fields(value, path, CLASS_KEYS);
        if !value.is_mapping() {
            return None;
        }
        let name_path = join(path, "name");
        let name = match f.get("name") {
            Some(v) => self.string(v, &name_path),
            None => {
                self.missing(&name_path, "a class needs a name, such as `routine`");
                None
            }
        };
        let name = name.filter(|n| {
            let blank = n.trim().is_empty();
            if blank {
                self.invalid(&name_path, "a class name is not blank");
            }
            !blank
        });
        let requires = match f.get("requires") {
            Some(v) => self.system(v, &join(path, "requires")),
            None => Some(0),
        };
        let approvals = match f.get("approvals") {
            Some(v) => {
                let n = v.as_u64();
                if n.is_none() {
                    self.wrong_type(&join(path, "approvals"), "a whole number, 0 or more");
                }
                n
            }
            None => Some(1),
        };
        let author_counts = match f.get("author_counts") {
            Some(v) => self.boolean(v, &join(path, "author_counts")),
            None => Some(false),
        };
        let session = match f.get("session") {
            Some(v) => {
                let options = [("refuse", Session::Refuse), ("ask", Session::Ask)];
                self.choice(v, &join(path, "session"), &options)
            }
            None => Some(Session::Refuse),
        };
        let mut evidence = None;
        if let Some(v) = f.get("evidence") {
            let mut accept = EvidenceAccept::Ci;
            let before = self.errors.len();
            self.evidence(v, &join(path, "evidence"), &mut accept);
            if self.errors.len() == before && v.as_mapping().is_some_and(|m| !m.is_empty()) {
                evidence = Some(accept);
            }
        }
        Some(RiskClass {
            name: name?,
            requires: requires?,
            approvals: approvals?,
            author_counts: author_counts?,
            evidence,
            session: session?,
        })
    }

    fn system(&mut self, value: &Value, path: &str) -> Option<u8> {
        match value.as_u64() {
            Some(n @ (0 | 1)) => u8::try_from(n).ok(),
            Some(n) if n <= HIGHEST_SYSTEM => {
                let message = format!(
                    "a class may require system {n} only once a check of that system can be declared, and none can yet; remove `requires` or set it to 0 or 1"
                );
                self.invalid(path, message);
                None
            }
            _ => {
                self.wrong_type(path, "a system: 0, 1 or 2");
                None
            }
        }
    }

    /// RFC-3 §5: a class that requires System 1 needs an enforced System 1 check at `ci` or
    /// `merge`, since a local hook can be skipped.
    fn requirable(&mut self, risk: &RiskPolicy, checks: &[Check]) {
        let enforced = checks.iter().any(|c| {
            c.system() == 1
                && c.enforces()
                && !c.advisory
                && c.on
                    .iter()
                    .any(|t| matches!(t, Trigger::Ci | Trigger::Merge))
        });
        if enforced {
            return;
        }
        for (i, class) in risk.classes.iter().enumerate() {
            if class.requires >= 1 {
                let message = "a class may require system 1 only when a System 1 check with `observe: false`, not advisory, runs at `ci` or `merge`";
                self.invalid(&format!("risk.classes[{i}].requires"), message);
            }
        }
    }

    /// The index of the class `value` names among `names`.
    fn class_ref(&mut self, value: &Value, path: &str, names: &[Option<&str>]) -> Option<usize> {
        let name = self.string(value, path)?;
        let found = names.iter().position(|n| *n == Some(name.as_str()));
        if found.is_none() {
            let known: Vec<String> = names.iter().flatten().map(|n| format!("`{n}`")).collect();
            let list = if known.is_empty() {
                "none is declared".to_string()
            } else {
                format!("the classes are {}", known.join(", "))
            };
            let message = format!("`{name}` is not a class in risk.classes; {list}");
            self.invalid(path, message);
        }
        found
    }

    fn match_rules(
        &mut self,
        value: &Value,
        path: &str,
        names: &[Option<&str>],
    ) -> Vec<Option<MatchRule>> {
        let Some(items) = value.as_sequence() else {
            self.wrong_type(
                path,
                "a list of rules such as { paths: [\"docs/**\"], class: routine }",
            );
            return vec![None];
        };
        let mut rules = Vec::new();
        for (i, item) in items.iter().enumerate() {
            let at = format!("{path}[{i}]");
            let f = self.fields(item, &at, &["paths", "class"]);
            if !item.is_mapping() {
                rules.push(None);
                continue;
            }
            let paths = match f.get("paths") {
                Some(v) => self.globs(v, &join(&at, "paths")).filter(|p| {
                    if p.is_empty() {
                        self.invalid(&join(&at, "paths"), "list at least one path glob");
                    }
                    !p.is_empty()
                }),
                None => {
                    self.missing(&join(&at, "paths"), "list the path globs the rule matches");
                    None
                }
            };
            let class = match f.get("class") {
                Some(v) => self.class_ref(v, &join(&at, "class"), names),
                None => {
                    self.missing(&join(&at, "class"), "name the class the paths match");
                    None
                }
            };
            rules.push(
                paths
                    .zip(class)
                    .map(|(paths, class)| MatchRule { paths, class }),
            );
        }
        rules
    }

    fn escalations(
        &mut self,
        value: &Value,
        path: &str,
        names: &[Option<&str>],
    ) -> Vec<Option<Escalation>> {
        let Some(items) = value.as_sequence() else {
            self.wrong_type(
                path,
                "a list of escalations such as { rule: test-weakening, class: guarded, tests: [\"tests/**\"] }",
            );
            return vec![None];
        };
        items
            .iter()
            .enumerate()
            .map(|(i, item)| self.escalation(item, &format!("{path}[{i}]"), names))
            .collect()
    }

    fn escalation(
        &mut self,
        value: &Value,
        path: &str,
        names: &[Option<&str>],
    ) -> Option<Escalation> {
        let f = self.fields(value, path, ESCALATE_KEYS);
        if !value.is_mapping() {
            return None;
        }
        let rule = match f.get("rule") {
            Some(v) => self.escalation_rule(v, &join(path, "rule")),
            None => {
                self.missing(
                    &join(path, "rule"),
                    "name the builtin, such as test-weakening",
                );
                None
            }
        };
        let class = match f.get("class") {
            Some(v) => self.class_ref(v, &join(path, "class"), names),
            None => {
                self.missing(
                    &join(path, "class"),
                    "name the class a finding escalates to",
                );
                None
            }
        };
        let settings = self.weakening(&f, path);
        let timeout = match f.get("timeout") {
            Some(v) => self.duration(v, &join(path, "timeout")),
            None => Some(ESCALATE_TIMEOUT),
        };
        let (rule, only) = rule?;
        Some(Escalation {
            rule,
            only,
            class: class?,
            settings: settings?,
            timeout: timeout?,
        })
    }

    /// A pure builtin's name, optionally with one of its rule ids after a `/`.
    fn escalation_rule(&mut self, value: &Value, path: &str) -> Option<(String, Option<Rule>)> {
        let text = self.string(value, path)?;
        let (name, id) = match text.split_once('/') {
            Some((name, id)) => (name, Some(id)),
            None => (text.as_str(), None),
        };
        let pure: Vec<&str> = Builtin::ALL
            .iter()
            .filter(|b| b.is_pure())
            .map(|b| b.as_str())
            .collect();
        let message = match Builtin::ALL.into_iter().find(|b| b.as_str() == name) {
            None => format!(
                "`{name}` is not a builtin; the builtins that may escalate are {}",
                pure.join(", ")
            ),
            Some(b) if !b.is_pure() => format!(
                "only a pure builtin may escalate, and `{name}` {}; the builtins that may are {}",
                if b == Builtin::Regenerated {
                    "runs a program"
                } else {
                    "reads the working tree"
                },
                pure.join(", ")
            ),
            Some(_) => match id {
                None => return Some((text, None)),
                Some(id) => match Rule::ALL.into_iter().find(|r| r.id() == id) {
                    Some(rule) => return Some((text, Some(rule))),
                    None => {
                        let ids: Vec<&str> = Rule::ALL.iter().map(|r| r.id()).collect();
                        format!(
                            "`{id}` is not a rule of {}; its rules are {}",
                            weakening::BUILTIN,
                            ids.join(", ")
                        )
                    }
                },
            },
        };
        self.invalid(path, message);
        None
    }

    /// The `test-weakening` keys of an escalation or a check at `path`.
    fn weakening(&mut self, f: &Fields<'_>, path: &str) -> Option<Settings> {
        let tests_path = join(path, "tests");
        let tests = match f.get("tests") {
            Some(v) => self.globs(v, &tests_path).filter(|t| {
                if t.is_empty() {
                    self.invalid(&tests_path, "list at least one glob naming the test files");
                }
                !t.is_empty()
            }),
            None => {
                self.missing(&tests_path, "list the globs naming the test files it reads");
                None
            }
        };
        let expected = match f.get("expected") {
            Some(v) => self.globs(v, &join(path, "expected")),
            None => Some(Vec::new()),
        };
        let skip_markers =
            self.patterns(f.get("skip_markers").copied(), &join(path, "skip_markers"));
        let assertions = self.patterns(f.get("assertions").copied(), &join(path, "assertions"));
        Some(Settings {
            tests: tests?,
            expected: expected?,
            skip_markers: skip_markers?,
            assertions: assertions?,
        })
    }

    fn patterns(&mut self, value: Option<&Value>, path: &str) -> Option<Vec<Pattern>> {
        let Some(value) = value else {
            return Some(Vec::new());
        };
        let sources = self.strings(value, path)?;
        let mut out = Vec::new();
        for (i, source) in sources.iter().enumerate() {
            match Pattern::new(source) {
                Ok(p) => out.push(p),
                Err(e) => self.invalid(&format!("{path}[{i}]"), e),
            }
        }
        (out.len() == sources.len()).then_some(out)
    }

    fn requires(&mut self, value: &Value) -> Option<VersionReq> {
        let text = self.string(value, "requires")?;
        match VersionReq::parse(&text) {
            Ok(req) => Some(req),
            Err(e) => {
                self.invalid("requires", e.to_string());
                None
            }
        }
    }

    fn triggers(&mut self, value: &Value, triggers: &mut BTreeMap<Trigger, TriggerConfig>) {
        let names: Vec<&str> = Trigger::ALL.iter().map(|t| t.as_str()).collect();
        let f = self.fields(value, "triggers", &names);
        for trigger in Trigger::ALL {
            let Some(v) = f.get(trigger.as_str()) else {
                continue;
            };
            let path = join("triggers", trigger.as_str());
            let t = self.fields(v, &path, &["scope", "budget", "worktree"]);
            let entry = triggers
                .entry(trigger)
                .or_insert_with(|| TriggerConfig::default_for(trigger));
            if let Some(s) = t.get("scope") {
                let options: Vec<(&str, ScopeKind)> =
                    ScopeKind::ALL.iter().map(|k| (k.as_str(), *k)).collect();
                entry.scope = self
                    .choice(s, &join(&path, "scope"), &options)
                    .unwrap_or(entry.scope);
            }
            if let Some(b) = t.get("budget") {
                entry.budget = self.budget(b, &join(&path, "budget"));
            }
            if let Some(w) = t.get("worktree") {
                let options = [("current", Worktree::Current), ("merged", Worktree::Merged)];
                entry.worktree = self
                    .choice(w, &join(&path, "worktree"), &options)
                    .unwrap_or(entry.worktree);
            }
        }
    }

    fn budgets(&mut self, value: &Value, budgets: &mut Budgets) {
        let f = self.fields(value, "budgets", &["on_exceed", "regression", "stages"]);
        if let Some(v) = f.get("on_exceed") {
            budgets.on_exceed = self
                .choice(v, "budgets.on_exceed", ON_EXCEED)
                .unwrap_or(budgets.on_exceed);
        }
        if let Some(v) = f.get("regression") {
            budgets.regression = Some(self.regression(v));
        }
        if let Some(v) = f.get("stages") {
            let options = [("run", StageBudget::Run), ("skip", StageBudget::Skip)];
            budgets.stages = self
                .choice(v, "budgets.stages", &options)
                .unwrap_or(budgets.stages);
        }
    }

    fn regression(&mut self, value: &Value) -> Regression {
        let path = "budgets.regression";
        let f = self.fields(value, path, &["window", "threshold"]);
        let window = f
            .get("window")
            .and_then(|v| self.positive_int(v, &join(path, "window")));
        let threshold_percent = f.get("threshold").and_then(|v| {
            let parsed = v
                .as_str()
                .and_then(|s| s.strip_suffix('%'))
                .and_then(|n| n.parse::<f64>().ok())
                .filter(|n| n.is_finite() && *n >= 0.0);
            if parsed.is_none() {
                self.wrong_type(&join(path, "threshold"), "a percentage such as 25%");
            }
            parsed
        });
        Regression {
            window,
            threshold_percent,
        }
    }

    fn timeout(&mut self, value: &Value, factor: &mut f64) {
        let f = self.fields(value, "timeout", &["factor"]);
        if let Some(v) = f.get("factor") {
            match v.as_f64().filter(|n| n.is_finite() && *n > 0.0) {
                Some(n) => *factor = n,
                None => self.wrong_type("timeout.factor", "a number greater than zero"),
            }
        }
    }

    fn merge(&mut self, value: &Value, merge: &mut MergeConfig) {
        let f = self.fields(value, "merge", &["mode", "method"]);
        if let Some(v) = f.get("mode") {
            let options = [
                ("admin", MergeMode::Admin),
                ("status", MergeMode::Status),
                ("auto", MergeMode::Auto),
            ];
            merge.mode = self.choice(v, "merge.mode", &options).unwrap_or(merge.mode);
        }
        if let Some(v) = f.get("method") {
            merge.method = self.string(v, "merge.method");
        }
    }

    fn evidence(&mut self, value: &Value, path: &str, accept: &mut EvidenceAccept) {
        let f = self.fields(value, path, &["accept"]);
        if let Some(v) = f.get("accept") {
            let options = [
                ("ci", EvidenceAccept::Ci),
                ("local", EvidenceAccept::Local),
                ("any", EvidenceAccept::Any),
            ];
            *accept = self
                .choice(v, &join(path, "accept"), &options)
                .unwrap_or(*accept);
        }
    }

    fn checks(&mut self, value: &Value) -> Vec<Check> {
        let Some(map) = self.mapping(value, "checks") else {
            return Vec::new();
        };
        let mut checks = Vec::new();
        for (key, v) in map {
            match key.as_str() {
                Some(name) if is_check_name(name) => checks.extend(self.check(name, v)),
                Some(name) => self.invalid(
                    &join("checks", name),
                    "a check name starts with a letter or digit and holds only letters, digits, `-`, `_` and `.`",
                ),
                None => self.wrong_type("checks", "check names that are strings"),
            }
        }
        checks
    }

    fn check(&mut self, name: &str, value: &Value) -> Option<Check> {
        let path = join("checks", name);
        let f = self.fields(value, &path, CHECK_KEYS);
        if !value.is_mapping() {
            return None;
        }
        let form = self.form(&f, &path);
        let list = |w: &mut Self, key: &str| {
            f.get(key)
                .and_then(|v| w.globs(v, &join(&path, key)))
                .unwrap_or_default()
        };
        let globs = list(self, "globs");
        let exclude = list(self, "exclude");
        let partition = f
            .get("partition")
            .and_then(|v| self.partition(v, &join(&path, "partition")));
        let via = f
            .get("via")
            .and_then(|v| self.string(v, &join(&path, "via")));
        let cwd = f.get("cwd").and_then(|v| self.cwd(v, &join(&path, "cwd")));
        let kind = f.get("kind").and_then(|v| {
            let options: Vec<(&str, CheckKind)> =
                CheckKind::ALL.iter().map(|k| (k.as_str(), *k)).collect();
            self.choice(v, &join(&path, "kind"), &options)
        });
        let budget = f
            .get("budget")
            .and_then(|v| self.budget(v, &join(&path, "budget")));
        let on_exceed = f
            .get("on_exceed")
            .and_then(|v| self.choice(v, &join(&path, "on_exceed"), ON_EXCEED));
        let stage = f
            .get("stage")
            .and_then(|v| self.string(v, &join(&path, "stage")));
        let on = self.on(f.get("on").copied(), &join(&path, "on"));
        let advisory = f
            .get("advisory")
            .and_then(|v| self.boolean(v, &join(&path, "advisory")))
            .unwrap_or(false);
        let min_severity = f
            .get("min_severity")
            .and_then(|v| self.choice(v, &join(&path, "min_severity"), MIN_SEVERITY))
            .unwrap_or(Severity::Info);
        let system1 = self.system1(&f, &path, form.as_ref());
        let session = self.session(
            f.get("session").copied(),
            &join(&path, "session"),
            form.as_ref(),
            kind,
            // Only a `run` check may have `via`; on any other form that key is already the error.
            f.contains_key("via") && matches!(form, Some(CheckForm::Run { .. })),
        );
        Some(Check {
            name: name.to_string(),
            form: form?,
            globs,
            exclude,
            partition,
            via,
            cwd,
            kind,
            budget,
            on_exceed,
            stage,
            on: on?,
            advisory,
            min_severity,
            session,
            system1: system1?,
        })
        .inspect(|check| self.check_invocation(check, &path))
    }

    /// `system`, `threshold` and `observe`: `Some(None)` for a System 0 check, `None` when they
    /// are invalid.
    fn system1(
        &mut self,
        f: &Fields<'_>,
        path: &str,
        form: Option<&CheckForm>,
    ) -> Option<Option<system1::Settings>> {
        let system = match f.get("system") {
            None => 0,
            Some(v) => match v.as_u64() {
                Some(n @ (0 | 1)) => n,
                Some(2) => {
                    let message = "no System 2 check can be declared yet; use 0 or 1";
                    self.invalid(&join(path, "system"), message);
                    return None;
                }
                _ => {
                    self.wrong_type(&join(path, "system"), "a system: 0 or 1");
                    return None;
                }
            },
        };
        if system == 0 {
            let note = "only a System 1 check has a threshold and an observe mode";
            self.forbid(f, path, &["threshold", "observe"], note);
            return Some(None);
        }
        if form.is_some_and(|form| !matches!(form, CheckForm::Run { .. })) {
            let message = "a System 1 check runs a command with `run`";
            self.invalid(&join(path, "system"), message);
        }
        let note = "garita reads a System 1 check's score itself, from one run of its command";
        self.forbid(
            f,
            path,
            &["parser", "via", "partition", "min_severity"],
            note,
        );
        let threshold_path = join(path, "threshold");
        let threshold = match f.get("threshold") {
            Some(v) => {
                let t = v.as_f64().filter(|t| (0.0..=1.0).contains(t));
                if t.is_none() {
                    self.wrong_type(&threshold_path, "a number from 0 to 1");
                }
                t
            }
            None => {
                let hint = "a System 1 check declares the score that holds a change, such as 0.8";
                self.missing(&threshold_path, hint);
                None
            }
        };
        let observe = match f.get("observe") {
            Some(v) => self.boolean(v, &join(path, "observe")),
            None => Some(true),
        };
        Some(Some(system1::Settings {
            threshold: threshold?,
            observe: observe?,
        }))
    }

    /// RFC-13 §2: `true`, `false` or `{ timeout }`; omitted, only urzua runs in session.
    fn session(
        &mut self,
        value: Option<&Value>,
        path: &str,
        form: Option<&CheckForm>,
        kind: Option<CheckKind>,
        via: bool,
    ) -> Option<Duration> {
        let urzua = matches!(form, Some(CheckForm::Native { tool }) if tool == URZUA);
        let default = if urzua {
            URZUA_SESSION_TIMEOUT
        } else {
            SESSION_TIMEOUT
        };
        let Some(value) = value else {
            return (urzua && !via).then_some(default);
        };
        let timeout = match value {
            Value::Bool(false) => return None,
            Value::Bool(true) => Some(default),
            Value::Mapping(_) => {
                let f = self.fields(value, path, &["timeout"]);
                match f.get("timeout") {
                    Some(t) => self.duration(t, &join(path, "timeout")),
                    None => Some(default),
                }
            }
            _ => {
                self.wrong_type(path, "true, false or a mapping with `timeout`");
                None
            }
        }?;
        let refused = if via {
            Some("a check run through a task runner never runs in session")
        } else if !urzua {
            Some(
                "only a check whose tool takes proposed content as input runs in session, and \
                 in this version that is `native: urzua` alone",
            )
        } else if kind
            .is_some_and(|k| !matches!(k, CheckKind::Lint | CheckKind::Format | CheckKind::Records))
        {
            Some("only a check of kind lint, format or records runs in session")
        } else {
            None
        };
        match refused {
            Some(message) => {
                self.invalid(path, message);
                None
            }
            None => Some(timeout),
        }
    }

    fn cwd(&mut self, value: &Value, path: &str) -> Option<String> {
        let dir = self.string(value, path)?;
        let segments: Vec<&str> = dir
            .split('/')
            .filter(|s| !s.is_empty() && *s != ".")
            .collect();
        if dir.starts_with('/') || dir.contains('\\') || segments.contains(&"..") {
            self.invalid(
                path,
                "a repository-relative directory with `/` separators and no `..`",
            );
            return None;
        }
        (!segments.is_empty()).then(|| segments.join("/"))
    }

    fn check_invocation(&mut self, check: &Check, path: &str) {
        let CheckForm::Run { command, .. } = &check.form else {
            return;
        };
        if let Some(via) = check.via.as_deref().filter(|v| *v != VIA_TURBO) {
            let message =
                format!("`{via}` is not a task runner garita knows; the only one is `turbo`");
            self.invalid(&join(path, "via"), message);
        }
        if check.cwd.is_some() && check.partition.is_some() {
            let message = "a check runs in one `cwd` or once per `partition` root, not both";
            self.invalid(&join(path, "cwd"), message);
        }
        if check.system1.is_some() && command.has_placeholder() {
            let message = "a System 1 check is one run of its scorer and gives one score; remove `{files}` and `{affected}` from `run`";
            self.invalid(&join(path, "run"), message);
            return;
        }
        if command.placeholders().contains(&Placeholder::Affected) && check.via.is_none() {
            let message = "`{affected}` is filled by a task runner; add `via: turbo`";
            self.invalid(&join(path, "run"), message);
        }
    }

    fn form(&mut self, f: &Fields<'_>, path: &str) -> Option<CheckForm> {
        let present: Vec<&str> = ["run", "native", "builtin"]
            .into_iter()
            .filter(|k| f.contains_key(k))
            .collect();
        match (
            present.as_slice(),
            f.get(present.first().copied().unwrap_or("run")),
        ) {
            (["run"], Some(run)) => {
                self.forbid(f, path, WEAKENING_KEYS, NOT_WEAKENING);
                self.forbid(f, path, REGENERATED_KEYS, NOT_REGENERATED);
                self.run_form(run, f.get("parser").copied(), path)
            }
            (["native"], Some(native)) => {
                let note = "a native check reads the tool's report itself";
                self.forbid(f, path, &["parser"], note);
                let note = "a native check is one run of the tool's gate command";
                self.forbid(f, path, &["via", "partition"], note);
                self.forbid(f, path, WEAKENING_KEYS, NOT_WEAKENING);
                self.forbid(f, path, REGENERATED_KEYS, NOT_REGENERATED);
                let tool = self.string(native, &join(path, "native"))?;
                Some(CheckForm::Native { tool })
            }
            (["builtin"], Some(builtin)) => {
                let note = "a builtin check takes no parser and no input";
                self.forbid(f, path, BUILTIN_FORBIDS, note);
                self.builtin(builtin, f, path)
            }
            ([], _) => {
                let hint = "a check needs `run` (with an optional `parser`), `native` or `builtin`";
                self.missing(&join(path, "run"), hint);
                None
            }
            (many, _) => {
                let names: Vec<String> = many.iter().map(|k| format!("`{k}`")).collect();
                let message = format!(
                    "declare only one of `run`, `native` or `builtin`, not {}",
                    names.join(" and ")
                );
                self.invalid(path, message);
                None
            }
        }
    }

    fn forbid(&mut self, f: &Fields<'_>, path: &str, keys: &[&str], note: &str) {
        for key in keys.iter().filter(|k| f.contains_key(*k)) {
            self.invalid(&join(path, key), format!("{note}; remove `{key}`"));
        }
    }

    fn builtin(&mut self, value: &Value, f: &Fields<'_>, check: &str) -> Option<CheckForm> {
        let path = &join(check, "builtin");
        let name = self.string(value, path)?;
        match Builtin::ALL.into_iter().find(|b| b.as_str() == name) {
            Some(Builtin::TestWeakening) => {
                self.forbid(f, check, REGENERATED_KEYS, NOT_REGENERATED);
                Some(CheckForm::Builtin {
                    builtin: Builtin::TestWeakening,
                    settings: Some(self.weakening(f, check)?),
                    regenerate: None,
                })
            }
            Some(Builtin::Regenerated) => {
                self.forbid(f, check, WEAKENING_KEYS, NOT_WEAKENING);
                Some(CheckForm::Builtin {
                    builtin: Builtin::Regenerated,
                    settings: None,
                    regenerate: Some(self.regenerated(f, check)?),
                })
            }
            Some(builtin) => {
                self.forbid(f, check, WEAKENING_KEYS, NOT_WEAKENING);
                self.forbid(f, check, REGENERATED_KEYS, NOT_REGENERATED);
                Some(CheckForm::Builtin {
                    builtin,
                    settings: None,
                    regenerate: None,
                })
            }
            None => {
                let known: Vec<&str> = Builtin::ALL.iter().map(|b| b.as_str()).collect();
                let message = format!(
                    "`{name}` is not a builtin check; the known builtins are {}",
                    known.join(", ")
                );
                self.invalid(path, message);
                None
            }
        }
    }

    fn regenerated(&mut self, f: &Fields<'_>, check: &str) -> Option<Spec> {
        let generate_path = join(check, "generate");
        let generate = match f.get("generate") {
            Some(v) => self.generator(v, &generate_path),
            None => {
                self.missing(
                    &generate_path,
                    "give the generator's argv, such as [sh, -c, \"...\"]",
                );
                None
            }
        };
        let paths_path = join(check, "paths");
        let paths = match f.get("paths") {
            Some(v) => self.globs(v, &paths_path).filter(|p| {
                let empty = p.is_empty();
                if empty {
                    self.invalid(
                        &paths_path,
                        "list at least one glob naming a generated file",
                    );
                }
                !empty
            }),
            None => {
                self.missing(&paths_path, "list the globs naming the generated files");
                None
            }
        };
        let env_path = join(check, "env");
        let env = match f.get("env") {
            Some(v) => self.strings(v, &env_path).filter(|names| {
                let bad = names.iter().find_map(|n| regenerate::bad_env_name(n));
                if let Some(why) = bad {
                    self.invalid(&env_path, why);
                }
                bad.is_none()
            }),
            None => Some(Vec::new()),
        };
        Some(Spec {
            generate: generate?,
            paths: paths?,
            env: env?,
        })
    }

    /// A generator's argv: a list, or a string split as a `run` string is, with no placeholder.
    fn generator(&mut self, value: &Value, path: &str) -> Option<Vec<String>> {
        let words = match value.as_str() {
            Some(text) => match crate::argv::split(text) {
                Ok(words) => words,
                Err(e) => {
                    self.invalid(path, e.to_string());
                    return None;
                }
            },
            None => self.strings(value, path)?,
        };
        let message = if words.first().is_none_or(String::is_empty) {
            "give the generator's argv, starting with a program"
        } else if words
            .iter()
            .any(|w| Placeholder::ALL.iter().any(|p| w.contains(p.as_str())))
        {
            "a generator takes no placeholder; it reads the whole tree"
        } else {
            return Some(words);
        };
        self.invalid(path, message);
        None
    }

    fn run_form(&mut self, run: &Value, parser: Option<&Value>, path: &str) -> Option<CheckForm> {
        let parser = match parser {
            Some(p) => self.string(p, &join(path, "parser")),
            None => Some(DEFAULT_PARSER.to_string()),
        };
        let run_path = join(path, "run");
        let run = self.string(run, &run_path)?;
        let command = match Command::parse(&run) {
            Ok(command) => command,
            Err(e) => {
                self.invalid(&run_path, e.to_string());
                return None;
            }
        };
        if matches!(command.args().first(), Some(Arg::Placeholder(_))) {
            self.invalid(
                &run_path,
                "the command must start with a program, not a placeholder",
            );
            return None;
        }
        Some(CheckForm::Run {
            run,
            command,
            parser: parser?,
        })
    }

    fn partition(&mut self, value: &Value, path: &str) -> Option<Partition> {
        let f = self.fields(value, path, &["by", "roots"]);
        if !value.is_mapping() {
            return None;
        }
        let by_ok = match f.get("by") {
            Some(by) => self.choice(by, &join(path, "by"), &[("dir", ())]).is_some(),
            None => {
                self.missing(&join(path, "by"), "set `by: dir`");
                false
            }
        };
        let roots = match f.get("roots") {
            Some(r) => self.globs(r, &join(path, "roots")),
            None => {
                self.missing(
                    &join(path, "roots"),
                    "list the root globs, such as [\"packages/*\"]",
                );
                None
            }
        };
        match roots {
            Some(roots) if roots.is_empty() => {
                self.invalid(&join(path, "roots"), "list at least one root");
                None
            }
            Some(roots) if by_ok => Some(Partition { roots }),
            _ => None,
        }
    }

    fn on(&mut self, value: Option<&Value>, path: &str) -> Option<Vec<Trigger>> {
        let Some(value) = value else {
            return Some(Trigger::ALL.to_vec());
        };
        let Some(items) = value.as_sequence() else {
            self.wrong_type(path, "a list of triggers: commit, push, ci, merge");
            return None;
        };
        if items.is_empty() {
            self.invalid(path, "list at least one trigger, or remove the check");
            return None;
        }
        let mut on = Vec::new();
        let mut ok = true;
        for (i, item) in items.iter().enumerate() {
            let item_path = format!("{path}[{i}]");
            match self.trigger_name(item, &item_path) {
                Some(t) if on.contains(&t) => {
                    self.invalid(&item_path, format!("`{}` is listed twice", t.as_str()));
                    ok = false;
                }
                Some(t) => on.push(t),
                None => ok = false,
            }
        }
        on.sort();
        ok.then_some(on)
    }
}

fn is_check_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphanumeric())
        && chars.all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
}
