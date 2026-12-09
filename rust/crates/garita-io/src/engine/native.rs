//! Native checks (RFC-2 §6): the tool's `describe`, read once per run and version-checked, and
//! its gate command planned with the scope passed as agent-cli-kit RFC-3 §6 says.

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use garita_core::adapter::{Outcome as Parsed, ParseContext, Parser, ToolOutput};
use garita_core::config::{Check, Config};
use garita_core::judge::Failure;
use garita_core::native::{self, Description, Input, Reader, SCOPE_BASE_REF, SCOPE_PATHS};
use garita_core::report::{RunError, ScopeKind, Severity, Trigger};

use super::exec::NULL_DEVICE;
use super::finding::{finding, plural};
use super::plan::{self, ARG_LIMIT, Plan, Planned, Unit};
use super::scope::Resolved;
use crate::process::{self, Invocation, Outcome};

/// Why a native tool cannot be run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub error: RunError,
    /// How the tool failed, as RFC-13 §5 names it.
    pub failure: Failure,
}

impl Refusal {
    fn environment(failure: Failure, message: String) -> Self {
        Self {
            error: RunError::environment(message),
            failure,
        }
    }

    /// The tool speaks a different major of the contract; `error` names both versions.
    pub fn incompatible(&self) -> bool {
        self.failure == Failure::Unknown
    }
}

/// The program a `native:` value names: a name is looked up on `PATH`, a path is taken from
/// the check's working directory.
pub fn program(tool: &str, cwd: &Path) -> String {
    if tool.contains('/') && !Path::new(tool).is_absolute() {
        cwd.join(tool).to_string_lossy().into_owned()
    } else {
        tool.to_string()
    }
}

/// Runs `<program> describe` in `root` and reads it: a tool that cannot start, is killed,
/// could not run, prints something that is not a describe, speaks another major of the
/// contract or has no gate command is refused.
pub fn describe(program: &str, root: &Path, timeout: Duration) -> Result<Description, Refusal> {
    let argv = vec![program.to_string(), "describe".to_string()];
    let mut invocation = Invocation::new(argv, root, timeout, Path::new(NULL_DEVICE));
    invocation.root = Some(root.to_path_buf());
    let finished = match process::run(&invocation) {
        Err(e) => return Err(Refusal::environment(Failure::Missing, e.to_string())),
        Ok(Outcome::CouldNotStart { reason }) => {
            return Err(Refusal::environment(Failure::Missing, reason));
        }
        Ok(Outcome::Ran(finished)) => finished,
    };
    let shown = format!("`{program} describe`");
    let exit = match (finished.exit_code, finished.timed_out) {
        (_, true) => {
            return Err(Refusal::environment(
                Failure::Timeout,
                format!(
                    "{shown} did not finish within {}s and was killed",
                    timeout.as_secs_f64()
                ),
            ));
        }
        (None, false) => {
            return Err(Refusal::environment(
                Failure::Crashed,
                format!("{shown} was killed before it finished"),
            ));
        }
        (Some(code), false) => code,
    };
    if exit == 2 {
        let output = ToolOutput {
            stdout: &finished.stdout,
            stderr: &finished.stderr,
            exit_code: Some(2),
        };
        let reader = Reader {
            tool: program.to_string(),
            kind: None,
        };
        if let Parsed::NotRun { reason } = reader.parse(&output, &ParseContext::default()).outcome {
            return Err(Refusal {
                error: reason,
                failure: Failure::NotRun,
            });
        }
    }
    let unreadable = |why: String| {
        Refusal::environment(
            Failure::Unreadable,
            format!(
                "{shown} gave no describe garita can read (agent-cli-kit RFC-1 §3), as a tool \
             older than the agent CLI contract would not: {why}"
            ),
        )
    };
    if exit != 0 {
        return Err(unreadable(format!("it exited with code {exit}")));
    }
    let description = native::read_describe(&finished.stdout).map_err(unreadable)?;
    description.compatible().map_err(|message| Refusal {
        error: RunError::environment(message),
        failure: Failure::Unknown,
    })?;
    description
        .gate()
        .map_err(|e| Refusal::environment(Failure::NotRun, e))?;
    Ok(description)
}

/// Each program's `describe`, read at most once per run.
#[derive(Debug, Default)]
pub struct Describes(Mutex<BTreeMap<String, Result<Description, Refusal>>>);

impl Describes {
    pub fn get(
        &self,
        program: &str,
        root: &Path,
        timeout: Duration,
    ) -> Result<Description, Refusal> {
        let mut seen = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        seen.entry(program.to_string())
            .or_insert_with(|| describe(program, root, timeout))
            .clone()
    }
}

/// The `--actors` file as the absolute path native checks are given: it must be a regular file
/// that neither lies in the work tree nor is reached through a symlink there, since a change
/// under review could have committed either. Its content is the tool's to read (RFC-11: garita
/// reads no approvals file).
pub fn actors_file(dir: &Path, root: &Path, given: &Path) -> Result<String, RunError> {
    let shown = given.display();
    let unreadable = |e: std::io::Error| {
        RunError::usage(format!("the --actors file `{shown}` cannot be read: {e}"))
    };
    let start = if given.is_relative() {
        std::fs::canonicalize(dir)
            .map_err(|e| RunError::usage(format!("the working directory cannot be read: {e}")))?
            .join(given)
    } else {
        given.to_path_buf()
    };
    let (resolved, links) = resolve(&start).map_err(unreadable)?;
    let root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    // On macOS canonicalize returns the volume's stored spelling, so another case or
    // normalization of the root compares equal; `directory_id` covers every other alias on unix.
    let on_disk = |p: &PathBuf| match (p.parent().map(std::fs::canonicalize), p.file_name()) {
        (Some(Ok(parent)), Some(name)) => parent.join(name),
        _ => p.clone(),
    };
    let spellings: Vec<PathBuf> = links
        .iter()
        .chain(std::iter::once(&resolved))
        .flat_map(|p| [p.clone(), on_disk(p)])
        .chain(std::fs::canonicalize(&resolved).ok())
        .collect();
    let inside = spellings.iter().find_map(|p| p.strip_prefix(&root).ok());
    let inside = inside.map(Path::to_path_buf).or_else(|| {
        let root = directory_id(&root)?;
        links
            .iter()
            .filter_map(|l| l.parent().map(|d| (d, l.as_path())))
            .chain(std::iter::once((resolved.as_path(), resolved.as_path())))
            .find_map(|(dir, p)| {
                dir.ancestors()
                    .find(|a| directory_id(a) == Some(root))
                    .and_then(|a| p.strip_prefix(a).ok().map(Path::to_path_buf))
            })
    });
    let inside = inside.map(|p| p.display().to_string());
    if let Some(inside) = inside {
        return Err(RunError::usage(format!(
            "the --actors file `{inside}` lies inside the work tree, where a change under review \
             could have committed it; write it outside the repository"
        )));
    }
    let metadata = std::fs::metadata(&resolved).map_err(unreadable)?;
    if !metadata.is_file() {
        return Err(RunError::usage(format!(
            "the --actors file `{shown}` is not a regular file"
        )));
    }
    if hard_linked(&metadata) {
        return Err(RunError::usage(format!(
            "the --actors file `{shown}` has other hard links, which could reach a file in the \
             work tree; write a fresh file"
        )));
    }
    Ok(resolved.to_string_lossy().into_owned())
}

/// A directory's identity, the same whatever spelling, case or mount reached it.
#[cfg(unix)]
fn directory_id(path: &Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let m = std::fs::metadata(path).ok()?;
    m.is_dir().then(|| (m.dev(), m.ino()))
}

#[cfg(not(unix))]
fn directory_id(_: &Path) -> Option<(u64, u64)> {
    None
}

#[cfg(unix)]
fn hard_linked(metadata: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    metadata.nlink() > 1
}

#[cfg(not(unix))]
fn hard_linked(_: &std::fs::Metadata) -> bool {
    false
}

/// The most symlinks [`resolve`] follows, as Linux's `MAXSYMLINKS`.
const SYMLINK_HOPS: usize = 40;

/// `path` with every symlink followed, component by component, and where each symlink followed
/// lies, its own parent already resolved.
fn resolve(path: &Path) -> std::io::Result<(PathBuf, Vec<PathBuf>)> {
    use std::path::Component;
    let parts = |p: &Path| -> VecDeque<PathBuf> {
        p.components()
            .map(|c| PathBuf::from(c.as_os_str()))
            .collect()
    };
    let mut pending = parts(path);
    let mut current = PathBuf::new();
    let mut links = Vec::new();
    while let Some(part) = pending.pop_front() {
        match part.components().next() {
            Some(Component::Prefix(_) | Component::RootDir) => current.push(&part),
            Some(Component::CurDir) | None => {}
            Some(Component::ParentDir) => {
                current.pop();
            }
            Some(Component::Normal(_)) => {
                let next = current.join(&part);
                if !std::fs::symlink_metadata(&next)?.file_type().is_symlink() {
                    current = next;
                    continue;
                }
                if links.len() == SYMLINK_HOPS {
                    return Err(std::io::Error::other(format!(
                        "more than {SYMLINK_HOPS} symlinks to follow"
                    )));
                }
                let mut target = parts(&std::fs::read_link(&next)?);
                links.push(next);
                target.append(&mut pending);
                pending = target;
            }
        }
    }
    Ok((current, links))
}

/// One run of the tool's gate command: the run's base ref when the command takes one, else
/// the files the check's globs select when it takes paths, else the tool's own default.
#[allow(clippy::too_many_arguments)]
pub fn plan<'a>(
    root: &Path,
    config: &'a Config,
    trigger: Trigger,
    check: &'a Check,
    scope: &Resolved,
    required: bool,
    program: &str,
    description: &Description,
    actors: Option<&str>,
) -> Planned<'a> {
    let not_run = |reason: RunError| Planned::NotRun {
        check,
        reason: reason.with_message(format!("checks.{}: {}", check.name, reason.message)),
    };
    let cwd = check.cwd.clone().unwrap_or_default();
    if !root.join(&cwd).is_dir() {
        return not_run(RunError::config(format!(
            "the directory `{cwd}` given as `cwd` does not exist"
        )));
    }
    let command = match description.gate() {
        Ok(command) => command,
        Err(e) => return not_run(RunError::environment(e)),
    };
    let mut findings = Vec::new();
    let whole = scope.kind == ScopeKind::All && !scope.explicit;
    let files = plan::inputs(check, &scope.files);
    let input = match (&scope.base, scope.explicit) {
        _ if whole => Input::Default,
        (Some(base), false) if command.accepts(SCOPE_BASE_REF) => Input::Base(base.clone()),
        // A deleted record leaves no path to pass, and its referrers still need checking.
        _ if !plan::inputs(check, &scope.removed).is_empty() => Input::Default,
        _ if !check.globs.is_empty() && command.accepts(SCOPE_PATHS) => {
            let (inside, dropped) = within(&cwd, &files);
            if dropped > 0 {
                let message = format!(
                    "{} in scope {} outside `{cwd}`, where this check runs, so it does not see {}",
                    plural(dropped, "file"),
                    if dropped == 1 { "lies" } else { "lie" },
                    if dropped == 1 { "it" } else { "them" },
                );
                findings.push(finding(
                    &check.name,
                    Severity::Info,
                    "outside-root",
                    message,
                ));
            }
            if inside.is_empty() {
                let message = if files.is_empty() {
                    "no file in scope matches this check, so it did not run"
                } else {
                    "no file in scope lies where this check runs, so it did not run"
                };
                return plan::no_input(check, files, findings, message);
            }
            Input::Paths(inside)
        }
        _ => Input::Default,
    };
    let units: Vec<Unit> = match &input {
        Input::Paths(paths) => {
            let fixed = native::argv(program, command, &Input::Default, None)
                .iter()
                .map(|a| a.len() + 1)
                .sum();
            plan::batches(paths, fixed, ARG_LIMIT)
                .into_iter()
                .map(|batch| Unit {
                    files: u64::try_from(batch.len()).unwrap_or(u64::MAX),
                    argv: native::argv(program, command, &Input::Paths(batch), None),
                    cwd: cwd.clone(),
                    actors: false,
                })
                .collect()
        }
        other => vec![Unit {
            argv: native::argv(program, command, other, actors),
            cwd: cwd.clone(),
            files: 0,
            actors: actors.is_some() && native::forwards_actors(command, other),
        }],
    };
    let given = match &input {
        Input::Paths(paths) => Some(u64::try_from(paths.len()).unwrap_or(u64::MAX)),
        _ => None,
    };
    Planned::Run(Plan {
        check,
        config,
        parser: Parser::Native(Reader {
            tool: description.name.clone(),
            kind: command.kind,
        }),
        units,
        files,
        given,
        findings,
        timeout: config.timeout(check, trigger),
        trigger,
        required,
        turbo: false,
        env: Vec::new(),
        root: String::new(),
    })
}

/// The files under `cwd`, relative to it, since a tool resolves a path from where it runs;
/// and how many lie elsewhere.
fn within(cwd: &str, files: &[String]) -> (Vec<String>, usize) {
    if cwd.is_empty() {
        return (files.to_vec(), 0);
    }
    let prefix = format!("{cwd}/");
    let inside: Vec<String> = files
        .iter()
        .filter_map(|f| f.strip_prefix(&prefix).map(str::to_string))
        .collect();
    let dropped = files.len() - inside.len();
    (inside, dropped)
}

/// The directory a check runs in.
pub fn check_dir(root: &Path, check: &Check) -> PathBuf {
    root.join(check.cwd.as_deref().unwrap_or_default())
}

#[cfg(all(test, unix))]
mod identity_tests {
    use super::directory_id;
    use std::path::Path;

    #[test]
    fn a_directory_has_one_identity_whatever_spelling_reaches_it() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        assert!(directory_id(dir).is_some());
        assert_eq!(directory_id(dir), directory_id(&dir.join("src/..")));
        assert_ne!(directory_id(dir), directory_id(&dir.join("src")));
        assert_eq!(directory_id(&dir.join("Cargo.toml")), None);
    }
}
