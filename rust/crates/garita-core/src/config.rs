//! The model of `.garita/config.yaml` (RFC-1 §3, RFC-2 §2).

mod duration;
mod parse;
mod version;

use std::collections::BTreeMap;
use std::fmt;
use std::time::Duration;

use thiserror::Error;

use crate::argv::Command;
use crate::report::{CheckKind, ScopeKind, Severity, Trigger};
use crate::risk::RiskPolicy;

pub use duration::{DurationError, parse_duration};
pub const VIA_TURBO: &str = parse::VIA_TURBO;
pub const URZUA: &str = parse::URZUA;
/// A session check's timeout when `session` gives none (RFC-13 §3).
pub const SESSION_TIMEOUT: Duration = parse::SESSION_TIMEOUT;
/// urzua's, until its corpus cache ships.
pub const URZUA_SESSION_TIMEOUT: Duration = parse::URZUA_SESSION_TIMEOUT;
pub use version::{Op, Version, VersionError, VersionReq, satisfies};

pub const CONFIG_SCHEMA_VERSION: u64 = 1;
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(600);
pub const DEFAULT_TIMEOUT_FACTOR: f64 = 10.0;
pub const DEFAULT_RECEIPTS_KEEP: u64 = 200;
pub const DEFAULT_PARSER: &str = "exit-code";

/// One problem in a config, located by its key path such as `checks.lint.on`.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ConfigError {
    #[error("the config is not valid YAML: {message}")]
    Syntax { message: String },
    #[error("{path}: unknown key; the keys allowed here are {allowed}")]
    UnknownKey { path: String, allowed: String },
    #[error("{path}: expected {expected}")]
    Type { path: String, expected: String },
    #[error("{path}: missing; {hint}")]
    Missing { path: String, hint: String },
    #[error("{path}: {message}")]
    Invalid { path: String, message: String },
}

impl ConfigError {
    pub fn path(&self) -> &str {
        match self {
            ConfigError::Syntax { .. } => "",
            ConfigError::UnknownKey { path, .. }
            | ConfigError::Type { path, .. }
            | ConfigError::Missing { path, .. }
            | ConfigError::Invalid { path, .. } => path,
        }
    }
}

/// Every problem found in a config, in document order.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub struct ConfigErrors(pub Vec<ConfigError>);

impl fmt::Display for ConfigErrors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let lines: Vec<String> = self.0.iter().map(ToString::to_string).collect();
        f.write_str(&lines.join("; "))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnExceed {
    Warn,
    Fail,
    Demote,
}

/// Whether a stage that would start after the trigger's budget is spent starts (RFC-6 §2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StageBudget {
    Run,
    Skip,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnCrash {
    Warn,
    Fail,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MergeMode {
    Admin,
    Status,
    Auto,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvidenceAccept {
    Ci,
    Local,
    Any,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budget {
    pub duration: Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TriggerConfig {
    pub scope: ScopeKind,
    pub budget: Option<Budget>,
    pub worktree: Worktree,
}

/// Where a trigger's checks run: the working tree, or a throwaway merge of the PR (RFC-1 §7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Worktree {
    Current,
    Merged,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Builtin {
    CleanTree,
    TestWeakening,
    Regenerated,
}

impl Builtin {
    pub const ALL: [Builtin; 3] = [
        Builtin::CleanTree,
        Builtin::TestWeakening,
        Builtin::Regenerated,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Builtin::CleanTree => crate::clean_tree::BUILTIN,
            Builtin::TestWeakening => crate::weakening::BUILTIN,
            Builtin::Regenerated => crate::regenerate::BUILTIN,
        }
    }

    /// Whether it reads only git objects and the config, runs nothing but git and writes
    /// nothing, so it may escalate a class (RFC-7 §1).
    pub fn is_pure(self) -> bool {
        match self {
            Builtin::CleanTree | Builtin::Regenerated => false,
            Builtin::TestWeakening => true,
        }
    }
}

impl TriggerConfig {
    pub fn default_for(trigger: Trigger) -> Self {
        let scope = match trigger {
            Trigger::Commit => ScopeKind::Staged,
            Trigger::Push => ScopeKind::Changed,
            Trigger::Ci | Trigger::Merge => ScopeKind::All,
        };
        Self {
            scope,
            budget: None,
            worktree: Worktree::Current,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Regression {
    pub window: Option<u64>,
    pub threshold_percent: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Budgets {
    pub on_exceed: OnExceed,
    pub regression: Option<Regression>,
    pub stages: StageBudget,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeConfig {
    pub mode: MergeMode,
    pub method: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Partition {
    pub roots: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckForm {
    Run {
        run: String,
        command: Command,
        parser: String,
    },
    Native {
        tool: String,
    },
    Builtin {
        builtin: Builtin,
        /// A `test-weakening` check's settings; `None` for every other builtin.
        settings: Option<crate::weakening::Settings>,
        /// A `regenerated` check's generator and paths; `None` for every other builtin.
        regenerate: Option<crate::regenerate::Spec>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    pub name: String,
    pub form: CheckForm,
    pub globs: Vec<String>,
    pub exclude: Vec<String>,
    pub partition: Option<Partition>,
    pub via: Option<String>,
    /// Repository-relative, normalised, never empty or `.` (that is `None`).
    pub cwd: Option<String>,
    pub kind: Option<CheckKind>,
    pub budget: Option<Budget>,
    pub on_exceed: Option<OnExceed>,
    /// A name in the config's `stages`; `None` runs the check in the last stage.
    pub stage: Option<String>,
    /// Sorted in trigger order (commit, push, ci, merge), whatever order the config lists.
    pub on: Vec<Trigger>,
    pub advisory: bool,
    /// Tool findings below this severity are dropped and counted, not reported.
    pub min_severity: Severity,
    /// The check's timeout when it runs in session (RFC-13 §2); `None` when it is not marked.
    pub session: Option<Duration>,
    /// A System 1 check's threshold and mode; `None` for a System 0 check.
    pub system1: Option<crate::system1::Settings>,
}

impl Check {
    /// The system the check belongs to (RFC-3 §2).
    pub fn system(&self) -> u8 {
        u8::from(self.system1.is_some())
    }

    /// Whether the check can block for its system: a System 1 check in observe mode never does.
    pub fn enforces(&self) -> bool {
        self.system1.is_none_or(|s| !s.observe)
    }

    /// The trigger a check demotes to from `from`: the next later one in its own `on` list.
    pub fn next_trigger(&self, from: Trigger) -> Option<Trigger> {
        self.on.iter().copied().find(|t| *t > from)
    }
}

/// The `doctor` section (RFC-11 §3): the level of each finding whose level the RFC leaves open.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DoctorConfig {
    /// Keyed by the full finding id, such as `doctor/codeowners-drift`.
    pub levels: BTreeMap<String, Severity>,
    /// The id of the GitHub App that posts `garita/needs-person`, once the repository names it.
    pub needs_person_app: Option<u64>,
}

impl DoctorConfig {
    pub fn level(&self, rule: &str) -> Option<Severity> {
        self.levels.get(rule).copied()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub requires: Option<VersionReq>,
    pub triggers: BTreeMap<Trigger, TriggerConfig>,
    pub budgets: Budgets,
    pub on_crash: OnCrash,
    pub timeout_factor: f64,
    pub receipts_keep: u64,
    pub merge: MergeConfig,
    pub evidence_accept: EvidenceAccept,
    pub risk: Option<RiskPolicy>,
    pub doctor: DoctorConfig,
    /// The stages in the order they run; empty when the config declares none.
    pub stages: Vec<String>,
    pub checks: Vec<Check>,
}

impl Config {
    pub fn parse(yaml: &str) -> Result<Self, ConfigErrors> {
        parse::parse(yaml)
    }

    /// Whether a config's text may hold a `risk` section: false only for a YAML mapping
    /// without the key, so a document that cannot be read never counts as declaring none.
    pub fn may_declare_risk(yaml: &str) -> bool {
        parse::may_declare_risk(yaml)
    }

    pub fn trigger(&self, trigger: Trigger) -> TriggerConfig {
        self.triggers
            .get(&trigger)
            .copied()
            .unwrap_or_else(|| TriggerConfig::default_for(trigger))
    }

    pub fn check(&self, name: &str) -> Option<&Check> {
        self.checks.iter().find(|c| c.name == name)
    }

    /// The index in `stages` of the stage `check` runs in: the one it names, else the last;
    /// `None` when the config declares no stages.
    pub fn stage_of(&self, check: &Check) -> Option<usize> {
        let last = self.stages.len().checked_sub(1)?;
        let named = check
            .stage
            .as_deref()
            .and_then(|name| self.stages.iter().position(|s| s == name));
        Some(named.unwrap_or(last))
    }

    pub fn on_exceed(&self, check: &Check) -> OnExceed {
        check.on_exceed.unwrap_or(self.budgets.on_exceed)
    }

    /// `timeout.factor` times the check's budget, else its trigger's, else ten minutes (RFC-1 §4).
    pub fn timeout(&self, check: &Check, trigger: Trigger) -> Duration {
        let budget = check.budget.or(self.trigger(trigger).budget);
        match budget {
            Some(b) => Duration::try_from_secs_f64(b.duration.as_secs_f64() * self.timeout_factor)
                .unwrap_or(Duration::MAX),
            None => DEFAULT_TIMEOUT,
        }
    }
}

#[cfg(test)]
mod tests;
