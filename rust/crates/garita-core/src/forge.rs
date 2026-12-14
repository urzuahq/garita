//! RFC-11 §3: whether the forge enforces the reviews the policy's classes ask for. It reads
//! through [`Forge`], so a recording stands in for the network in tests.

pub mod codeowners;
pub mod github;
pub mod needs_person;
#[cfg(test)]
mod tests;

use crate::adapter::ToolFinding;
use crate::config::DoctorConfig;
use crate::report::{Finding, Severity};
use crate::risk::{BUILTIN_PROTECTED, Person, RiskPolicy};

use github::{Actor, Classic, Read, Reader, Ruleset, Unreadable};

/// The status RFC-11 §6 has garita post for needs with no static path.
pub const NEEDS_PERSON: &str = "garita/needs-person";

/// The environment that holds the key of the App posting `garita/needs-person` (RFC-11 §6).
pub const NEEDS_PERSON_ENVIRONMENT: &str = "garita-needs-person";

/// GitHub Actions' integration id, which any workflow's token posts statuses as.
const ACTIONS_APP: u64 = 15368;

/// Every finding id this module raises: garita's extended contract (RFC-1 §5).
pub const RULES: [&str; 19] = [
    "doctor/base-not-default",
    "doctor/rulesets-unreadable",
    "doctor/ruleset-not-active",
    "doctor/review-pr-not-required",
    "doctor/review-codeowners-not-required",
    "doctor/review-stale-kept",
    "doctor/review-last-push-not-required",
    "doctor/review-count-low",
    "doctor/review-bypassable",
    "doctor/branch-rewritable",
    "doctor/needs-person-not-required",
    "doctor/needs-person-stale",
    "doctor/codeowners-gap",
    "doctor/codeowners-ignored",
    "doctor/codeowners-unprotected",
    "doctor/codeowners-drift",
    "doctor/status-unpinned",
    "doctor/actions-can-approve",
    "doctor/rules-editable-by-app",
];

/// The findings whose level a config may set: those RFC-11 §3 leaves open.
pub const SETTABLE: [&str; 1] = ["doctor/codeowners-drift"];

/// Findings RFC-11 §3 names that no check raises yet; their levels are fixed too.
pub const NOT_YET_RAISED: [&str; 1] = ["doctor/merged-with-bypass"];

const REVIEW_RULES: [&str; 3] = ["pull_request", "deletion", "non_fast_forward"];
const APP_WRITE: [&str; 3] = ["administration", "organization_administration", "members"];
const PROPERTY_WRITE: [&str; 2] = [
    "repository_custom_properties",
    "organization_custom_properties",
];

/// One GET's answer, or why there is none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    Answered { status: u16, body: String },
    Failed(String),
}

/// Reads the GitHub REST API; `path` starts with `/` and carries its query.
pub trait Forge {
    fn get(&self, path: &str) -> Reply;
    /// The same, asking for a file's raw bytes.
    fn get_raw(&self, path: &str) -> Reply;
    /// POSTs `fields` as one JSON object of strings.
    fn post(&self, path: &str, fields: &[(&str, &str)]) -> Reply {
        let _ = (path, fields);
        Reply::Failed("this forge reads and cannot post".to_string())
    }
}

/// The repository and the branch a pull request targets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub owner: String,
    pub repo: String,
    /// `None` for the forge's default branch.
    pub branch: Option<String>,
}

fn finding(severity: Severity, rule: &str, message: String) -> Finding {
    ToolFinding {
        severity,
        rule: rule.to_string(),
        file: None,
        line: None,
        column: None,
        message,
        fix: None,
    }
    .into_run_finding()
}

/// The finding that `what` could not be read; it is never a pass.
pub fn unreadable(what: &str) -> Finding {
    finding(
        Severity::Error,
        "doctor/rulesets-unreadable",
        format!("{what}; the checks that need it are not reported as passing"),
    )
}

/// Every finding for `target` under `policy`, read from the target tip. The forge's default
/// branch is judged too when the target is another branch.
pub fn judge(
    forge: &dyn Forge,
    target: &Target,
    policy: &RiskPolicy,
    doctor: &DoctorConfig,
) -> Vec<Finding> {
    if !policy.classes.iter().any(|c| c.approvals >= 1) {
        return Vec::new();
    }
    let reader = Reader {
        forge,
        owner: &target.owner,
        repo: &target.repo,
    };
    let mut judge = Judge {
        policy,
        doctor,
        level: if policy.enforce {
            Severity::Error
        } else {
            Severity::Warning
        },
        out: Vec::new(),
        prefix: String::new(),
        pinned: Vec::new(),
        statuses: Vec::new(),
        by_property: false,
    };
    let repository = match reader.repository() {
        Ok(r) => r,
        Err(Unreadable(why)) => {
            judge.review_count();
            let mut out = vec![unreadable(&why)];
            out.append(&mut judge.out);
            return out;
        }
    };
    let mut out = Vec::new();
    let default_branch = repository.default_branch.as_str();
    let target_branch = target.branch.as_deref().unwrap_or(default_branch);
    let mut branches = vec![target_branch];
    if target_branch != default_branch {
        out.push(finding(
            Severity::Warning,
            "doctor/base-not-default",
            format!(
                "the base names `{target_branch}`, not the default branch `{default_branch}`; pull requests into other branches are not judged, and `{default_branch}` is checked as well"
            ),
        ));
        branches.push(default_branch);
    }
    for (i, branch) in branches.iter().enumerate() {
        judge.prefix = if i == 0 && branches.len() == 1 {
            String::new()
        } else {
            format!("on `{branch}`: ")
        };
        judge.branch(&reader, branch, default_branch);
    }
    judge.review_count();
    judge.status_unpinned(&reader, target_branch);
    judge.repository(&reader, repository.organization);
    out.append(&mut judge.out);
    out
}

/// Whether a requirement holds: met by a source, missing from every readable one, or unknown
/// because a source that might meet it could not be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Held {
    Met,
    Missing,
    Unknown,
}

fn held(rulesets: Option<bool>, classic: Option<bool>) -> Held {
    match (rulesets, classic) {
        (Some(true), _) | (_, Some(true)) => Held::Met,
        (Some(false), Some(false)) => Held::Missing,
        _ => Held::Unknown,
    }
}

struct Judge<'a> {
    policy: &'a RiskPolicy,
    doctor: &'a DoctorConfig,
    level: Severity,
    out: Vec<Finding>,
    prefix: String,
    /// The Apps a required garita status is pinned to.
    pinned: Vec<u64>,
    /// Each required garita status, its App, and what requires it.
    statuses: Vec<(String, Option<u64>, String)>,
    /// Whether an applicable ruleset targets repositories by a custom property.
    by_property: bool,
}

struct Seen {
    active: Option<Vec<(String, Ruleset)>>,
    classic: Option<Option<Classic>>,
}

impl Seen {
    fn rulesets(&self) -> Vec<&Ruleset> {
        let mut out: Vec<&Ruleset> = Vec::new();
        for (_, r) in self.active.iter().flatten() {
            if r.active() && !out.iter().any(|o| o.id == r.id) {
                out.push(r);
            }
        }
        out
    }

    fn by_rulesets(&self, test: impl Fn(&Ruleset) -> bool) -> Option<bool> {
        self.active.as_ref()?;
        Some(self.rulesets().into_iter().any(test))
    }

    fn by_classic(&self, test: impl Fn(&Classic) -> bool) -> Option<bool> {
        Some(self.classic.as_ref()?.as_ref().is_some_and(test))
    }

    fn pr_param(&self, key: &str) -> Option<bool> {
        self.by_rulesets(|r| {
            r.rule("pull_request")
                .is_some_and(|p| p[key].as_bool() == Some(true))
        })
    }
}

impl Judge<'_> {
    fn push(&mut self, severity: Severity, rule: &str, message: String) {
        self.out
            .push(finding(severity, rule, format!("{}{message}", self.prefix)));
    }

    fn require(&mut self, held: Held, rule: &str, message: &str) {
        if held == Held::Missing {
            self.push(self.level, rule, message.to_string());
        }
    }

    fn branch(&mut self, reader: &Reader<'_>, branch: &str, default_branch: &str) {
        let active = self.read(reader.applied(branch));
        let has_rules = active.as_ref().is_none_or(|a| !a.is_empty());
        let classic = self.read(reader.classic(branch, has_rules));
        let seen = Seen { active, classic };
        for set in seen.rulesets() {
            self.by_property |= set.by_property;
            for (context, app) in set.checks() {
                if !context.starts_with("garita/") {
                    continue;
                }
                self.pinned.extend(app);
                let by = format!("{}{}", self.prefix, set.shown());
                self.statuses.push((context, app, by));
            }
        }
        if let Some(Some(classic)) = &seen.classic {
            for (context, app) in &classic.checks {
                if context.starts_with("garita/") {
                    let by = format!("{}branch protection", self.prefix);
                    self.statuses.push((context.clone(), *app, by));
                }
            }
        }
        if let Some(inactive) = self.read(reader.inactive(branch, default_branch)) {
            self.not_active(&seen, &inactive);
        }
        self.reviews(&seen);
        self.bypass(&seen);
        self.rewritable(&seen);
        self.needs_person(&seen);
        if let Some(file) = self.read(reader.codeowners(branch)) {
            self.codeowners(file.as_ref());
            if let Some(active) = file.filter(|a| a.bytes <= codeowners::MAX_BYTES) {
                self.drift(reader, branch, &active);
            }
        }
    }

    fn read<T>(&mut self, read: Read<T>) -> Option<T> {
        match read {
            Ok(t) => Some(t),
            Err(Unreadable(why)) => {
                let message = format!("{}{why}", self.prefix);
                self.out.push(unreadable(&message));
                None
            }
        }
    }

    fn not_active(&mut self, seen: &Seen, inactive: &[Ruleset]) {
        let Some(active) = &seen.active else {
            return;
        };
        for set in inactive {
            for (kind, _) in &set.rules {
                if !active.iter().any(|(k, r)| k == kind && r.active()) {
                    let message = format!(
                        "the `{kind}` rule is only in {}, whose enforcement is `{}`, so the forge does not enforce it",
                        set.shown(),
                        set.enforcement
                    );
                    self.push(self.level, "doctor/ruleset-not-active", message);
                }
            }
        }
    }

    fn reviews(&mut self, seen: &Seen) {
        let pr = held(
            seen.by_rulesets(|r| r.rule("pull_request").is_some()),
            seen.by_classic(Classic::requires_pr),
        );
        self.require(
            pr,
            "doctor/review-pr-not-required",
            "no active ruleset or branch protection requires a pull request before merging",
        );
        let owners = held(
            seen.pr_param("require_code_owner_review"),
            seen.by_classic(|c| c.code_owners() && c.review_count() > 0),
        );
        self.require(
            owners,
            "doctor/review-codeowners-not-required",
            "no active ruleset requires review from code owners; branch protection with a review count of 0 is not accepted",
        );
        let stale = held(
            seen.pr_param("dismiss_stale_reviews_on_push"),
            seen.by_classic(Classic::dismisses_stale),
        );
        self.require(
            stale,
            "doctor/review-stale-kept",
            "no active rule dismisses stale reviews on push",
        );
        let last = held(
            seen.pr_param("require_last_push_approval"),
            seen.by_classic(Classic::last_push),
        );
        self.require(
            last,
            "doctor/review-last-push-not-required",
            "no active rule requires approval of the most recent push",
        );
    }

    fn review_count(&mut self) {
        self.prefix.clear();
        let short: Vec<String> = self
            .policy
            .classes
            .iter()
            .filter(|c| c.approvals >= 2)
            .map(|c| format!("`{}` ({})", c.name, c.approvals))
            .collect();
        if !short.is_empty() {
            let message = format!(
                "{} ask for 2 or more approvals, which only per-path required reviewers can enforce, and whether they can is RFC-11 open question 2",
                short.join(", ")
            );
            self.push(Severity::Warning, "doctor/review-count-low", message);
        }
    }

    fn people(&self, actor: &Actor) -> bool {
        self.policy.people.iter().any(|p| match p {
            Person::OrganizationAdmin => actor.kind == "OrganizationAdmin",
            Person::Team(id) => actor.kind == "Team" && actor.id == Some(*id),
        })
    }

    fn bypass(&mut self, seen: &Seen) {
        for set in seen.rulesets() {
            let reviews = REVIEW_RULES.iter().any(|k| set.rule(k).is_some());
            let checks = set.checks();
            let garita = checks.iter().any(|(c, _)| c.starts_with("garita/"));
            if !reviews && !garita {
                continue;
            }
            let needs_person_only = !reviews && only_needs_person(set);
            for actor in &set.bypass {
                if needs_person_only && self.people(actor) {
                    continue;
                }
                let (severity, why) = if actor.admin() {
                    (Severity::Info, "an admin's bypass, an accepted risk")
                } else {
                    (Severity::Warning, "a bypass nobody has accepted")
                };
                let message = format!("{} lets {} bypass it: {why}", set.shown(), actor.shown());
                self.push(severity, "doctor/review-bypassable", message);
            }
        }
        let Some(Some(classic)) = &seen.classic else {
            return;
        };
        let allowances = classic.allowances();
        if !allowances.is_empty() {
            let message = format!(
                "branch protection's bypass_pull_request_allowances name {}: a bypass nobody has accepted",
                allowances.join(", ")
            );
            self.push(Severity::Warning, "doctor/review-bypassable", message);
        }
        if !classic.enforce_admins {
            let message = "branch protection does not enforce its rules for admins: an admin's bypass, an accepted risk".to_string();
            self.push(Severity::Info, "doctor/review-bypassable", message);
        }
    }

    fn rewritable(&mut self, seen: &Seen) {
        let deletion = held(
            seen.by_rulesets(|r| r.rule("deletion").is_some()),
            seen.by_classic(|c| !c.allow_deletions),
        );
        let force = held(
            seen.by_rulesets(|r| r.rule("non_fast_forward").is_some()),
            seen.by_classic(|c| !c.allow_force_pushes),
        );
        let open: Vec<&str> = [(deletion, "deletion"), (force, "force pushes")]
            .into_iter()
            .filter(|(h, _)| *h == Held::Missing)
            .map(|(_, what)| what)
            .collect();
        if !open.is_empty() {
            let message = format!(
                "no active rule blocks {} on the branch, and a revert cannot restore what they remove",
                open.join(" or ")
            );
            self.push(self.level, "doctor/branch-rewritable", message);
        }
    }

    fn needs_person(&mut self, seen: &Seen) {
        let requiring: Vec<&Ruleset> = seen
            .rulesets()
            .into_iter()
            .filter(|r| r.checks().iter().any(|(c, _)| c == NEEDS_PERSON))
            .collect();
        let classic = seen.by_classic(|c| c.checks.iter().any(|(ctx, _)| ctx == NEEDS_PERSON));
        let rulesets = seen.active.as_ref().map(|_| !requiring.is_empty());
        match held(rulesets, classic) {
            Held::Missing => {
                let message =
                    format!("no active ruleset or branch protection requires `{NEEDS_PERSON}`");
                self.push(self.level, "doctor/needs-person-not-required", message);
                return;
            }
            Held::Unknown => return,
            Held::Met => {}
        }
        for set in &requiring {
            if !only_needs_person(set) {
                let message = format!(
                    "{} requires `{NEEDS_PERSON}` and holds other rules or checks, which a bypass that clears the status would bypass too",
                    set.shown()
                );
                self.push(self.level, "doctor/needs-person-not-required", message);
            }
            let outside: Vec<String> = set
                .bypass
                .iter()
                .filter(|a| !self.people(a))
                .map(Actor::shown)
                .collect();
            if !outside.is_empty() {
                let message = format!(
                    "{} requires `{NEEDS_PERSON}` and lets {} bypass it, which `risk.people` does not list",
                    set.shown(),
                    outside.join(", ")
                );
                self.push(self.level, "doctor/needs-person-not-required", message);
            }
        }
        let strict = seen.by_rulesets(|r| {
            let up_to_date = requiring.iter().any(|q| q.id == r.id)
                && r.rule("required_status_checks").is_some_and(|p| {
                    p["strict_required_status_checks_policy"].as_bool() == Some(true)
                });
            up_to_date || r.rule("merge_queue").is_some()
        });
        let classic_strict =
            seen.by_classic(|c| c.strict && c.checks.iter().any(|(x, _)| x == NEEDS_PERSON));
        self.require(
            held(strict, classic_strict),
            "doctor/needs-person-stale",
            "`garita/needs-person` may be judged against an old target tip: require branches to be up to date on its ruleset, or use a merge queue",
        );
    }

    /// The patterns of each class that needs a person (RFC-11 §3, Coverage).
    fn class_patterns(&self) -> Vec<(String, String)> {
        let policy = self.policy;
        let highest = policy.classes.len().saturating_sub(1);
        let mut out = Vec::new();
        for (i, class) in policy.classes.iter().enumerate() {
            if class.approvals == 0 {
                continue;
            }
            let mut patterns: Vec<String> = policy
                .rules
                .iter()
                .filter(|r| r.class == i)
                .flat_map(|r| r.paths.iter().cloned())
                .collect();
            if i == highest {
                patterns.extend(BUILTIN_PROTECTED.iter().map(|p| (*p).to_string()));
                patterns.extend(policy.protected.iter().cloned());
            }
            for e in policy.escalate.iter().filter(|e| e.class == i) {
                patterns.extend(e.settings.tests.iter().cloned());
                patterns.extend(e.settings.expected.iter().cloned());
            }
            for p in patterns {
                if !out.iter().any(|(_, q)| *q == p) {
                    out.push((class.name.clone(), p));
                }
            }
        }
        out
    }

    fn named(&self) -> Vec<String> {
        let policy = self.policy;
        let mut out: Vec<String> = policy
            .rules
            .iter()
            .flat_map(|r| r.paths.iter().cloned())
            .collect();
        out.extend(BUILTIN_PROTECTED.iter().map(|p| (*p).to_string()));
        out.extend(policy.protected.iter().cloned());
        out
    }

    fn codeowners(&mut self, active: Option<&github::ActiveFile>) {
        let empty = codeowners::Codeowners::default();
        let (file, location) = match active {
            Some(a) if a.bytes > codeowners::MAX_BYTES => {
                let message = format!(
                    "{} is {} bytes, over the 3 MB above which the forge ignores it, so it counts as absent",
                    a.location, a.bytes
                );
                self.push(self.level, "doctor/codeowners-ignored", message);
                (&empty, a.location)
            }
            Some(a) => (&a.file, a.location),
            None => (&empty, "CODEOWNERS"),
        };
        for line in file.lines.iter().filter(|l| l.ignored.is_some()) {
            let why = line.ignored.as_deref().unwrap_or_default();
            let message = format!(
                "{location} line {} (`{}`) is ignored by the forge, so it covers nothing: {why}",
                line.number, line.pattern
            );
            self.push(self.level, "doctor/codeowners-ignored", message);
        }
        self.coverage(file, location);
        self.unprotected(file, location);
    }

    fn drift(&mut self, reader: &Reader<'_>, branch: &str, active: &github::ActiveFile) {
        let Some(paths) = self.read(reader.tree(branch)) else {
            return;
        };
        let policy = self.policy;
        let needs = |path: &str| {
            let m = policy.match_change(&[crate::risk::Touched::path(path)]);
            policy.classes[m.class].approvals > 0
        };
        for (line, count, first) in active.file.drifting(&paths, needs) {
            let message = format!(
                "{} line {} (`{}`) owns {count} path(s), such as `{first}`, that no class needing a person matches",
                active.location, line.number, line.pattern
            );
            let level = self.doctor.level("doctor/codeowners-drift");
            self.push(
                level.unwrap_or(self.level),
                "doctor/codeowners-drift",
                message,
            );
        }
    }

    fn coverage(&mut self, file: &codeowners::Codeowners, location: &str) {
        for (class, pattern) in self.class_patterns() {
            if let Some(why) = file.gap(&pattern) {
                let message = format!(
                    "class `{class}` needs a person for `{pattern}`, and {location} does not give it owners: {why}"
                );
                self.push(self.level, "doctor/codeowners-gap", message);
            }
        }
        let default = self.policy.default_class();
        if self.policy.classes[default].approvals == 0 {
            return;
        }
        if let Some(why) = file.default_gap(&self.named()) {
            let message = format!(
                "class `{}` needs a person for paths no match rule names, and {location} does not give them owners: {why}",
                self.policy.classes[default].name
            );
            self.push(self.level, "doctor/codeowners-gap", message);
        }
    }

    fn unprotected(&mut self, file: &codeowners::Codeowners, location: &str) {
        for path in codeowners::LOCATIONS {
            let matched = self
                .policy
                .match_change(&[crate::risk::Touched::path(path)]);
            let needs = self.policy.classes[matched.class].approvals > 0;
            let owned = file.owns(path);
            if needs && owned {
                continue;
            }
            let why = match (owned, needs) {
                (false, false) => {
                    format!("{location} gives it no owners, and its class needs no person")
                }
                (false, true) => format!("{location} gives it no owners"),
                _ => "its class needs no person".to_string(),
            };
            let message = format!(
                "`{path}` can change who reviews, so it must be owned and need a person, whether or not it exists: {why}"
            );
            self.push(self.level, "doctor/codeowners-unprotected", message);
        }
    }

    /// RFC-11 §6, "Who can post it": what `doctor` can verify of who posts a required garita
    /// status, and a warning for the rest. A required `garita/needs-person` must be pinned to the
    /// App `doctor.needs_person_app` names; with the key unset, any App but GitHub Actions passes.
    fn status_unpinned(&mut self, reader: &Reader<'_>, target: &str) {
        self.prefix.clear();
        let rule = "doctor/status-unpinned";
        let configured = self.doctor.needs_person_app;
        for (context, app, by) in std::mem::take(&mut self.statuses) {
            let expected = configured.filter(|_| context == NEEDS_PERSON);
            let why = match (app, expected) {
                (Some(found), Some(want)) if found == want => continue,
                (found, Some(want)) => {
                    let found = found.map_or("no App".to_string(), |id| format!("App {id}"));
                    format!(
                        "is pinned to {found}, not the App {want} that `doctor.needs_person_app` names, so another App's token can post it"
                    )
                }
                (None, None) => {
                    "is pinned to no App, so any token that may write statuses can post it".into()
                }
                (Some(ACTIONS_APP), None) => {
                    "is pinned to GitHub Actions, so any branch's workflow with statuses: write can post it to another pull request's head".into()
                }
                (Some(_), None) => continue,
            };
            self.push(
                Severity::Warning,
                rule,
                format!("`{context}`, required by {by}, {why}"),
            );
        }
        let env = NEEDS_PERSON_ENVIRONMENT;
        match reader.environment(env) {
            Err(Unreadable(why)) => self.push(
                Severity::Warning,
                rule,
                format!("the environment `{env}` that holds the posting App's key cannot be read: {why}"),
            ),
            Ok(None) => self.push(
                Severity::Warning,
                rule,
                format!("there is no environment `{env}` to hold the posting App's key, so where the key lives cannot be verified"),
            ),
            Ok(Some((policy, branches))) => {
                if let Some(why) = environment_gap(&policy, &branches, target) {
                    self.push(
                        Severity::Warning,
                        rule,
                        format!("the environment `{env}` that holds the posting App's key {why}"),
                    );
                }
            }
        }
        let unverified = if configured.is_some() {
            "who posts `garita/needs-person` is not fully verified: doctor cannot see a key kept outside Actions, or that the posting job runs no code from the head and takes nothing from the triggering payload"
        } else {
            "who posts `garita/needs-person` is not fully verified: doctor cannot tell which App should post it, because `doctor.needs_person_app` is not set, nor see a key kept outside Actions, or that the posting job runs no code from the head and takes nothing from the triggering payload"
        };
        self.push(Severity::Warning, rule, unverified.to_string());
    }

    fn repository(&mut self, reader: &Reader<'_>, organization: bool) {
        self.prefix.clear();
        if let Some(true) = self.read(reader.actions_can_approve()) {
            self.push(
                self.level,
                "doctor/actions-can-approve",
                "GitHub Actions may approve pull requests (can_approve_pull_request_reviews), so a workflow can fill a review".to_string(),
            );
        }
        if !organization {
            return;
        }
        let Some(installations) = self.read(reader.installations()) else {
            return;
        };
        for (installation, writes) in editors(&installations, &self.pinned, self.by_property) {
            let message = format!(
                "the App `{}` ({}) is installed with write on {}, so it can change the rules it is judged by",
                installation.slug,
                installation.app_id,
                writes.join(", ")
            );
            self.push(Severity::Warning, "doctor/rules-editable-by-app", message);
        }
    }
}

/// Why an environment's deployment-branch policy admits more than `target` (RFC-11 §6).
fn environment_gap(
    policy: &serde_json::Value,
    branches: &[serde_json::Value],
    target: &str,
) -> Option<String> {
    if policy.is_null() {
        return Some("has no deployment-branch policy, so any branch's workflow can use it".into());
    }
    if policy["protected_branches"].as_bool() != Some(false)
        || policy["custom_branch_policies"].as_bool() != Some(true)
    {
        return Some(
            "does not limit its deployments to named branches (protected_branches false, custom_branch_policies true)"
                .into(),
        );
    }
    let [only] = branches else {
        return Some(format!(
            "has {} branch policies, not exactly one naming `{target}`",
            branches.len()
        ));
    };
    let name = only["name"].as_str().unwrap_or_default();
    let Some(kind) = only["type"].as_str() else {
        return Some(format!(
            "admits `{name}` with no type, so whether it names a branch or a tag cannot be read"
        ));
    };
    let glob = name.contains(['*', '?', '[', ']']);
    if kind != "branch" || name != target || glob {
        return Some(format!(
            "admits the {kind} pattern `{name}`, not the target branch `{target}` alone"
        ));
    }
    None
}

fn only_needs_person(set: &Ruleset) -> bool {
    set.rules.len() == 1
        && set.checks().len() == 1
        && set.checks().first().is_some_and(|(c, _)| c == NEEDS_PERSON)
}

/// The installations, other than the Apps `pinned` names, that can edit the rules (RFC-11 §3).
pub fn editors<'a>(
    installations: &'a [github::Installation],
    pinned: &[u64],
    by_property: bool,
) -> Vec<(&'a github::Installation, Vec<&'a str>)> {
    installations
        .iter()
        .filter(|i| !pinned.contains(&i.app_id))
        .filter_map(|i| {
            let writes: Vec<&str> = i
                .permissions
                .iter()
                .filter(|(k, v)| {
                    v == "write"
                        && (APP_WRITE.contains(&k.as_str())
                            || (by_property && PROPERTY_WRITE.contains(&k.as_str())))
                })
                .map(|(k, _)| k.as_str())
                .collect();
            (!writes.is_empty()).then_some((i, writes))
        })
        .collect()
}
