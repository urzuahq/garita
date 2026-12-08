//! The session runner (RFC-13 §2): a native tool's gate command on one path's proposed bytes,
//! given on stdin with `--stdin-path`, at the work tree's root and only while the tool's
//! configuration there is what the job's commit holds.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use garita_core::config::CheckForm;
use garita_core::judge::{Failure, Raw};
use garita_core::native::{self, CONFIG_OPTION, Description, STDIN_PATH};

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
}

impl SessionRunner for NativeRunner {
    fn run(&self, job: &SessionJob) -> Raw {
        let deadline = Instant::now() + job.timeout;
        let CheckForm::Native { tool } = &job.check.form else {
            return Raw::Unavailable("only a native tool runs in session".to_string());
        };
        let program = self
            .programs
            .get(tool)
            .cloned()
            .unwrap_or_else(|| tool.clone());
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
        if let Err(why) = pinned(job, &description, deadline) {
            return Raw::Failed(Failure::NotRun, why);
        }
        let config = match description.config.as_slice() {
            [] => None,
            [one] if gate.takes(CONFIG_OPTION) => {
                Some(job.work_tree.join(one).to_string_lossy().into_owned())
            }
            _ => {
                return Raw::Failed(
                    Failure::NotRun,
                    format!(
                        "{}'s configuration cannot be pinned as one {CONFIG_OPTION}, and it is not left to discover it",
                        description.name
                    ),
                );
            }
        };
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Raw::TimedOut;
        }
        let argv = native::stdin_argv(&program, gate, config.as_deref(), &job.path);
        let mut invocation = Invocation::new(argv, &job.work_tree, left, Path::new(NULL_DEVICE));
        invocation.root = Some(job.work_tree.clone());
        invocation.stdin = Some(Arc::clone(&job.content));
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
                (Some(code), _) => Raw::Exited {
                    code,
                    stdout: f.stdout,
                },
                (None, Some(signal)) => Raw::Killed(format!("was killed by signal {signal}")),
                (None, None) => Raw::Killed("was killed before it finished".to_string()),
            },
        }
    }
}

fn refused(refusal: Refusal) -> Raw {
    match refusal.failure {
        Failure::Timeout => Raw::TimedOut,
        failure => Raw::Failed(failure, refusal.error.message),
    }
}

/// Errs unless every configuration file the tool declares is, in the work tree, byte for byte
/// what the job's commit holds: the tool reads it from the work tree (RFC-13 open question a).
fn pinned(job: &SessionJob, description: &Description, deadline: Instant) -> Result<(), String> {
    let commit = job.commit.as_str();
    for path in &description.config {
        let at = job
            .files
            .bytes(&job.commit, path, deadline)
            .map_err(|e| format!("{path} cannot be read at {commit}: {e}"))?;
        let same = same_on_disk(&job.work_tree.join(path), at.as_deref())
            .map_err(|e| format!("{path} cannot be read in the work tree: {e}"))?;
        if !same {
            return Err(format!(
                "{} reads {path} from the work tree, where it is not what {commit} holds",
                description.name
            ));
        }
    }
    Ok(())
}

/// Whether `path` is a regular file holding exactly `expected`, or is absent as `expected` is.
fn same_on_disk(path: &Path, expected: Option<&[u8]>) -> io::Result<bool> {
    let meta = match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(expected.is_none()),
        other => other?,
    };
    if !meta.file_type().is_file() {
        return Err(io::Error::other("it is not a regular file"));
    }
    let Some(expected) = expected else {
        return Ok(false);
    };
    Ok(meta.len() == expected.len() as u64 && fs::read(path)? == expected)
}
