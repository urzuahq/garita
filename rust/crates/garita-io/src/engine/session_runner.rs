//! The session runner (RFC-13 §2): a native tool's gate command on one path's proposed bytes,
//! given on stdin with `--stdin-path`, at the work tree's root, where the tool finds its own
//! configuration; or, from urzua 0.4.28, `urzua judge` once on every path, given as an
//! agent-cli-kit RFC-7 judge query on stdin.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use garita_core::config::CheckForm;
use garita_core::judge::{self, Failure, Raw};
use garita_core::native::{self, Description, STDIN_PATH};

use super::exec::NULL_DEVICE;
use super::judge_query::{SessionJob, SessionRunner};
use super::native::{Describes, Refusal};
use crate::process::{self, Invocation, Outcome};

/// Runs each session check's native tool, reading each tool's `describe` once.
#[derive(Debug, Default)]
pub struct NativeRunner {
    describes: Describes,
    programs: BTreeMap<String, String>,
}

impl NativeRunner {
    /// A runner that finds each tool by its name on `PATH`.
    pub fn new() -> Self {
        Self::default()
    }

    /// Runs `tool` as `program` in place of the one `PATH` finds.
    #[must_use]
    pub fn with_program(mut self, tool: &str, program: impl Into<String>) -> Self {
        self.programs.insert(tool.to_string(), program.into());
        self
    }

    fn program(&self, tool: &str) -> String {
        self.programs
            .get(tool)
            .cloned()
            .unwrap_or_else(|| tool.to_string())
    }

    /// Runs `argv` at the work tree's root with `stdin`, until `deadline`.
    fn exec(
        &self,
        argv: Vec<String>,
        stdin: Arc<[u8]>,
        job: &SessionJob,
        deadline: Instant,
        description: &Description,
        judged: bool,
    ) -> Raw {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Raw::TimedOut;
        }
        let mut invocation = Invocation::new(argv, &job.work_tree, left, Path::new(NULL_DEVICE));
        invocation.root = Some(job.work_tree.clone());
        invocation.stdin = Some(stdin);
        invocation.clear_env = true;
        invocation.env = std::env::vars_os()
            .filter(|(name, _)| {
                let name = name.to_string_lossy();
                !name.starts_with("GIT_") && !name.starts_with("URZUA_")
            })
            .collect();
        match process::run(&invocation) {
            Err(e) => Raw::Failed(Failure::NotRun, e.to_string()),
            Ok(Outcome::CouldNotStart { reason }) => Raw::Failed(Failure::Missing, reason),
            Ok(Outcome::Ran(f)) if f.timed_out => Raw::TimedOut,
            Ok(Outcome::Ran(f)) => match (f.exit_code, f.signal) {
                (Some(code), _) => {
                    let version = Some(description.version.clone());
                    if judged {
                        Raw::Judged {
                            code,
                            stdout: f.stdout,
                            version,
                        }
                    } else {
                        Raw::Exited {
                            code,
                            stdout: f.stdout,
                            version,
                        }
                    }
                }
                (None, Some(signal)) => Raw::Killed(format!("was killed by signal {signal}")),
                (None, None) => Raw::Killed("was killed before it finished".to_string()),
            },
        }
    }
}

impl SessionRunner for NativeRunner {
    fn run(&self, job: &SessionJob) -> Raw {
        let deadline = Instant::now() + job.timeout;
        let CheckForm::Native { tool } = &job.check.form else {
            return Raw::Unavailable("only a native tool runs in session".to_string());
        };
        let program = self.program(tool);
        let description = match self.describes.get(&program, &job.work_tree, job.timeout) {
            Ok(description) => description,
            Err(refusal) => return refused(refusal),
        };
        let gate = match description.gate() {
            Ok(gate) => gate,
            Err(why) => return Raw::Failed(Failure::NotRun, why),
        };
        if !gate.takes(STDIN_PATH) {
            return Raw::Failed(
                Failure::NotRun,
                format!(
                    "{} {}'s `{}` declares no {STDIN_PATH}, so it cannot judge proposed content",
                    description.name, description.version, gate.name
                ),
            );
        }
        let argv = native::stdin_argv(&program, gate, &job.path);
        let stdin = Arc::clone(&job.content);
        self.exec(argv, stdin, job, deadline, &description, false)
    }

    fn run_together(&self, jobs: &[SessionJob]) -> Option<Raw> {
        let job = jobs.first()?;
        let deadline = Instant::now() + job.timeout;
        if !job.check.is_urzua() {
            return None;
        }
        let CheckForm::Native { tool } = &job.check.form else {
            return None;
        };
        let program = self.program(tool);
        // A describe that fails is answered by each path's own run, from the same cache.
        let description = self
            .describes
            .get(&program, &job.work_tree, job.timeout)
            .ok()?;
        let command = description
            .judge()
            .filter(|_| judge::runs_urzua_judge(&description))?;
        let paths: Vec<(&str, &[u8])> = jobs
            .iter()
            .map(|j| (j.path.as_str(), &j.content[..]))
            .collect();
        let query: Arc<[u8]> = Arc::from(judge::judge_query(&job.base, &paths).into_bytes());
        let argv = native::argv(&program, command, &native::Input::Default, None);
        Some(self.exec(argv, query, job, deadline, &description, true))
    }
}

fn refused(refusal: Refusal) -> Raw {
    match refusal.failure {
        Failure::Timeout => Raw::TimedOut,
        failure => Raw::Failed(failure, refusal.error.message),
    }
}
