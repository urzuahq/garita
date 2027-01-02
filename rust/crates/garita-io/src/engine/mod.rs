//! `garita run` end to end: config, scope, checks, verdict and receipt (RFC-1 §2–§5, §8).

mod builtin;
mod checks;
mod exec;
pub(crate) mod finding;
mod judge;
mod judge_query;
mod links;
pub(crate) mod native;
mod plan;
mod policy;
mod record;
mod regenerate;
pub(crate) mod risk;
pub(crate) mod scope;
mod select;
pub(crate) mod session;
mod session_runner;
mod stages;
mod turbo;
mod weakening;

use std::path::PathBuf;
use std::time::SystemTime;

use garita_core::report::{Report, RunContext, RunError, Trigger};

/// The time source for a run's start and finish.
pub trait Clock: Send + Sync {
    fn now(&self) -> SystemTime;
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> SystemTime {
        SystemTime::now()
    }
}

/// What `garita run` was asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// Where the run starts; the repository root is found from here.
    pub dir: PathBuf,
    /// The running garita's version, checked against the config's `requires`.
    pub version: String,
    pub trigger: Trigger,
    pub base: Option<String>,
    /// Repository-relative files that replace the trigger's scope.
    pub files: Option<Vec<String>>,
    /// Checks named on the command line: run exactly these.
    pub checks: Vec<String>,
    /// The actors file forwarded to native checks that take `--actors` on a base-ref run.
    pub actors: Option<PathBuf>,
}

impl Request {
    pub fn new(dir: PathBuf, version: &str, trigger: Trigger) -> Self {
        Self {
            dir,
            version: version.to_string(),
            trigger,
            base: None,
            files: None,
            checks: Vec::new(),
            actors: None,
        }
    }
}

/// The report to print.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub report: Report,
}

impl Outcome {
    fn not_run(trigger: Trigger, tree: Option<String>, error: RunError) -> Self {
        let context = RunContext {
            trigger: Some(trigger),
            tree,
            ..RunContext::default()
        };
        Self {
            report: Report::not_run(context, error),
        }
    }

    pub fn exit_code(&self) -> u8 {
        self.report.exit_code()
    }
}

/// Runs the gate. Every failure garita cannot attribute to a check is a `not-run` report.
pub fn run(request: &Request, clock: &dyn Clock) -> Outcome {
    session::run(request, clock)
}

/// `garita risk`: the change's risk class against `base`, with no check run and nothing written.
pub fn risk(dir: &std::path::Path, version: &str, base: Option<&str>) -> Report {
    risk::read(dir, version, base)
}

pub use policy::{FlagInputs, POLICY_TIMEOUT, PolicyRequest};

/// `garita policy`: per path, what a write needs before it lands (RFC-12 §1), read from the
/// policy at the fetched target ref; nothing in the work tree's config is read.
pub fn policy(request: &PolicyRequest) -> Report {
    policy::query(request)
}

/// `garita policy` asked by agent-cli-kit RFC-7 §3's query document on `input`, with the inputs
/// the document does not carry given as flags.
pub fn policy_document(input: impl std::io::Read + Send + 'static, flags: FlagInputs) -> Report {
    policy::from_document(input, flags, POLICY_TIMEOUT)
}

pub use judge_query::{JudgeRequest, SessionJob, SessionRunner};
pub use session_runner::NativeRunner;

/// `garita judge`: one verdict for proposed content (RFC-13 Phase 1), its session checks run by
/// their native tools found on `PATH`.
pub fn judge(request: &JudgeRequest) -> Report {
    judge_query::judge(request, std::sync::Arc::new(NativeRunner::new()))
}

/// `garita judge` with session checks run by `runner`.
pub fn judge_with(request: &JudgeRequest, runner: std::sync::Arc<dyn SessionRunner>) -> Report {
    judge_query::judge(request, runner)
}

/// Reads each `--content` given beside its `--path`, `-` from `stdin`.
pub fn read_contents(
    pairs: Vec<(String, String)>,
    stdin: impl std::io::Read + Send + 'static,
) -> Result<Vec<(String, Vec<u8>)>, RunError> {
    judge_query::read_contents(pairs, stdin, garita_core::judge::CALL_TIMEOUT)
}

/// [`read_contents`], giving up when `timeout` passes first.
pub fn read_contents_within(
    pairs: Vec<(String, String)>,
    stdin: impl std::io::Read + Send + 'static,
    timeout: std::time::Duration,
) -> Result<Vec<(String, Vec<u8>)>, RunError> {
    judge_query::read_contents(pairs, stdin, timeout)
}

/// `garita judge` asked by agent-cli-kit RFC-7 §3's query document on `input`.
pub fn judge_document(input: impl std::io::Read + Send + 'static, flags: FlagInputs) -> Report {
    judge_document_with(input, flags, std::sync::Arc::new(NativeRunner::new()))
}

pub fn judge_document_with(
    input: impl std::io::Read + Send + 'static,
    flags: FlagInputs,
    runner: std::sync::Arc<dyn SessionRunner>,
) -> Report {
    judge_query::from_document(input, flags, garita_core::judge::CALL_TIMEOUT, runner)
}

/// The report as one line of compact JSON.
pub fn to_json(report: &Report) -> String {
    serde_json::to_string(report).unwrap_or_else(|e| {
        let error = serde_json::Value::String(format!("could not serialize the report: {e}"));
        format!(
            "{{\"schema_version\":1,\"status\":\"not-run\",\"blocking\":false,\"trigger\":null,\
             \"commit\":null,\"tree\":null,\"scope\":null,\"checks\":[],\"findings\":[],\
             \"examined\":{{}},\"next_action\":\"garita doctor\",\
             \"next_action_reason\":\"the run could not start\",\
             \"next_action_argv\":[\"garita\",\"doctor\"],\"next_action_inputs\":[],\
             \"receipt\":null,\"error\":{error},\"error_kinds\":[\"internal\"]}}"
        )
    })
}
