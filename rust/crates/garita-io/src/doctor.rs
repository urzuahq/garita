//! `garita doctor`: whether the gate will actually run here. It reads and never writes.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use garita_core::adapter::Adapter;
use garita_core::argv::Arg;
use garita_core::config::{Check, CheckForm, Config};
use garita_core::forge::{self, Target};
use garita_core::glob;
use garita_core::report::{Examined, Finding, NextAction, RunError, ScopeKind, Severity};

use crate::config_file;
use crate::engine::native;
use crate::engine::scope::{base_unresolved, first_candidate};
use crate::engine::session::requires_error;
use crate::forge::{Gh, github_remote};
use crate::git;
use crate::hooks::{self, HOOK_FORMAT, HOOKS, Kind};
use crate::receipts;
use crate::shown::shown;
use crate::verdict::{self, Next, Verdict, finding};

const INSTALL: &str = "garita hooks install";
const RECEIPTS_LINE: &str = ".garita/receipts/";
const DESCRIBE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// What `garita doctor` looks at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// Where it starts; the repository root is found from here.
    pub dir: PathBuf,
    /// The running garita's version, checked against the config's `requires`.
    pub version: String,
    /// The `PATH` that tools are looked up in, as the hooks would see it.
    pub path: Option<OsString>,
    /// The target branch's ref; else the base RFC-1 §2 picks.
    pub base: Option<String>,
}

pub fn doctor(request: &Request) -> Verdict {
    let root = match git::root(&request.dir) {
        Ok(root) => root,
        Err(e) => return not_run(RunError::environment(e.to_string())),
    };
    let loaded = match config_file::load(&root) {
        Ok(loaded) => loaded,
        Err(e) => return not_run(RunError::config(e.to_string())),
    };
    let config = &loaded.config;
    if let Some(error) = requires_error(config, &request.version) {
        return not_run(RunError::config(error));
    }
    let path = request.path.as_deref();
    let mut findings = match hook_findings(&root) {
        Ok(findings) => findings,
        Err(e) => return not_run(RunError::environment(e)),
    };
    if find_program("garita", &root, path).is_none() {
        let message = "garita is not on PATH, and every hook calls it by name, so each would fail"
            .to_string();
        findings.push(finding(
            Severity::Error,
            "doctor/garita-not-on-path",
            message,
        ));
    }
    let describes = native::Describes::default();
    for check in &config.checks {
        findings.extend(check_findings(&root, check, path, &describes));
    }
    match repository_findings(&root, config) {
        Ok(more) => findings.extend(more),
        Err(e) => return not_run(RunError::environment(e)),
    }
    findings.extend(forge_findings(&root, request));
    let examined = Examined::from([
        (
            "checks".to_string(),
            u64::try_from(config.checks.len()).unwrap_or(u64::MAX),
        ),
        (
            "hooks".to_string(),
            u64::try_from(HOOKS.len()).unwrap_or(u64::MAX),
        ),
    ]);
    let next = next_action(&findings);
    verdict::verdict(findings, examined, next)
}

/// A doctor that cannot look has nothing to suggest but the error itself.
fn not_run(error: RunError) -> Verdict {
    let mut v = verdict::not_run(error);
    v.report.set_next(NextAction::NONE);
    v
}

fn hook_findings(root: &Path) -> Result<Vec<Finding>, String> {
    let dir = git::hooks_dir(root).map_err(|e| e.to_string())?;
    let mut findings = Vec::new();
    for (name, trigger) in HOOKS {
        let path = dir.join(name);
        let shown = shown(root, &path);
        let file = hooks::examine(&path, name, trigger)
            .map_err(|e| format!("could not read {shown}: {e}"))?;
        let (wants_exec, found) = match file.kind {
            Kind::Missing => (
                false,
                Some((
                    Severity::Warning,
                    "doctor/hook-missing",
                    format!("{shown} does not exist; run `{INSTALL}`"),
                )),
            ),
            Kind::Garita(format) if format < HOOK_FORMAT => (
                true,
                Some((
                    Severity::Warning,
                    "doctor/hook-outdated",
                    format!(
                        "{shown} is hook format {format}, older than {HOOK_FORMAT}; run `{INSTALL}`"
                    ),
                )),
            ),
            Kind::Garita(_) => (true, None),
            Kind::Modified { calls_garita } => (
                calls_garita,
                Some((
                    Severity::Warning,
                    "doctor/hook-modified",
                    format!(
                        "{shown} was written by garita and has been edited; `{INSTALL} --replace` restores it"
                    ),
                )),
            ),
            Kind::Foreign { calls_garita: true } => (
                true,
                Some((
                    Severity::Info,
                    "doctor/hook-calls-garita",
                    format!(
                        "{shown} is not garita's hook, but it runs `garita run --trigger {}`",
                        trigger.as_str()
                    ),
                )),
            ),
            Kind::Foreign {
                calls_garita: false,
            } => (
                false,
                Some((
                    Severity::Warning,
                    "doctor/hook-foreign",
                    format!(
                        "{shown} is not garita's hook and does not run `garita run`, so the gate does not run there"
                    ),
                )),
            ),
        };
        findings.extend(found.map(|(s, rule, m)| finding(s, rule, m)));
        if wants_exec && !file.executable {
            let message = format!("{shown} is not executable, so git skips it; run `{INSTALL}`");
            findings.push(finding(
                Severity::Error,
                "doctor/hook-not-executable",
                message,
            ));
        }
    }
    Ok(findings)
}

/// A check that cannot run blocks the hooks' triggers; one that runs only in CI may have its
/// tools only there.
fn blocking_severity(check: &Check) -> Severity {
    let at_hooks = HOOKS.iter().any(|(_, t)| check.on.contains(t));
    if at_hooks {
        Severity::Error
    } else {
        Severity::Warning
    }
}

fn check_findings(
    root: &Path,
    check: &Check,
    path: Option<&OsStr>,
    describes: &native::Describes,
) -> Vec<Finding> {
    let name = &check.name;
    let severity = blocking_severity(check);
    let mut findings = Vec::new();
    let mut push = |rule: &str, message: String| {
        findings.push(finding(severity, rule, format!("checks.{name}: {message}")));
    };
    let mut base = root.to_path_buf();
    if let Some(cwd) = &check.cwd {
        base = root.join(cwd);
        if !base.is_dir() {
            push(
                "doctor/cwd-missing",
                format!("the directory `{cwd}` given as `cwd` does not exist"),
            );
        }
    }
    for pattern in check.partition.iter().flat_map(|p| &p.roots) {
        if !partition_root_exists(root, pattern) {
            push(
                "doctor/partition-root-missing",
                format!("no directory matches the partition root `{pattern}`"),
            );
        }
    }
    match &check.form {
        CheckForm::Run {
            command, parser, ..
        } => {
            if let Err(e) = Adapter::from_parser_name(parser) {
                push("doctor/unknown-parser", e.to_string());
            }
            if let (Some(Arg::Literal(program)), true) = (command.args().first(), base.is_dir()) {
                match lookup(program, &base, path) {
                    Lookup::Found(_) => {}
                    Lookup::NotExecutable(at) => push(
                        "doctor/tool-not-executable",
                        format!(
                            "the program `{program}` at {} is not executable",
                            shown(root, &at)
                        ),
                    ),
                    Lookup::Missing => push(
                        "doctor/tool-missing",
                        format!("the program `{program}` cannot be found"),
                    ),
                }
            }
        }
        CheckForm::Builtin { .. } => {}
        CheckForm::Native { tool } => {
            if let Some((rule, message)) = native_finding(root, tool, &base, path, describes) {
                push(rule, message);
            }
        }
    }
    findings
}

/// Whether a native check's tool resolves, describes itself, speaks garita's major of the
/// contract and has a gate command (RFC-2 §6); its `describe` writes nothing.
fn native_finding(
    root: &Path,
    tool: &str,
    base: &Path,
    path: Option<&OsStr>,
    describes: &native::Describes,
) -> Option<(&'static str, String)> {
    let program = match lookup(tool, base, path) {
        Lookup::Found(at) => at,
        Lookup::NotExecutable(at) => {
            let message = format!(
                "the native tool `{tool}` at {} is not executable",
                shown(root, &at)
            );
            return Some(("doctor/tool-not-executable", message));
        }
        Lookup::Missing => {
            let message = format!("the native tool `{tool}` cannot be found");
            return Some(("doctor/tool-missing", message));
        }
    };
    let refusal = describes
        .get(&program.to_string_lossy(), root, DESCRIBE_TIMEOUT)
        .err()?;
    let rule = if refusal.incompatible() {
        "doctor/contract-version"
    } else {
        "doctor/native-describe"
    };
    Some((rule, refusal.error.message))
}

fn partition_root_exists(root: &Path, pattern: &str) -> bool {
    if root.join(pattern).is_dir() {
        return true;
    }
    let Ok(files) = git::all_files(root) else {
        return false;
    };
    files.iter().any(|file| {
        let file = file.to_string_lossy().replace('\\', "/");
        file.match_indices('/')
            .filter_map(|(at, _)| file.get(..at))
            .any(|dir| glob::any_matches(&[pattern.to_string()], dir) && root.join(dir).is_dir())
    })
}

/// Where a program resolves, as `execvp` would look for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lookup {
    Found(PathBuf),
    /// A file of that name exists but cannot be executed.
    NotExecutable(PathBuf),
    Missing,
}

/// Resolves a name with a `/` against `base`, else along `PATH`.
pub fn lookup(program: &str, base: &Path, path: Option<&OsStr>) -> Lookup {
    let candidates: Vec<PathBuf> = if program.contains('/') {
        vec![base.join(program)]
    } else {
        path.map(|p| {
            std::env::split_paths(p)
                .map(|dir| base.join(dir).join(program))
                .collect()
        })
        .unwrap_or_default()
    };
    if let Some(found) = candidates.iter().find(|c| hooks::is_executable(c)) {
        return Lookup::Found(found.clone());
    }
    candidates
        .into_iter()
        .find(|c| c.is_file())
        .map_or(Lookup::Missing, Lookup::NotExecutable)
}

pub fn find_program(program: &str, base: &Path, path: Option<&OsStr>) -> Option<PathBuf> {
    match lookup(program, base, path) {
        Lookup::Found(p) => Some(p),
        _ => None,
    }
}

fn repository_findings(root: &Path, config: &Config) -> Result<Vec<Finding>, String> {
    let mut findings = Vec::new();
    if let Some(risk) = &config.risk {
        for pattern in &risk.release_builtin {
            let message = format!(
                "`risk.release_builtin` in {} releases `{pattern}` from the built-in protected set (RFC-9 §2a), so those paths take the class the policy gives them; name any that should stay protected in `risk.protected`",
                config_file::PATH
            );
            findings.push(finding(Severity::Info, "doctor/builtin-released", message));
        }
    }
    if !receipts::ignored_by_git(root).map_err(|e| e.to_string())? {
        let message = format!(
            "git does not ignore .garita/receipts/, so receipts would show up as changes; add the line `{RECEIPTS_LINE}` to .gitignore"
        );
        findings.push(finding(
            Severity::Warning,
            "doctor/receipts-not-ignored",
            message,
        ));
    }
    if git::is_shallow(root).map_err(|e| e.to_string())? {
        let message = "this is a shallow clone, so the `changed` scope widens to all tracked files when its merge base is missing".to_string();
        findings.push(finding(Severity::Info, "doctor/shallow", message));
    }
    let mut base: Option<Option<String>> = None;
    for (_, trigger) in HOOKS {
        let t = trigger.as_str();
        if !config.checks.iter().any(|c| c.on.contains(&trigger)) {
            let message = format!("no check runs at the `{t}` trigger");
            findings.push(finding(
                Severity::Info,
                "doctor/trigger-without-checks",
                message,
            ));
            continue;
        }
        if !matches!(
            config.trigger(trigger).scope,
            ScopeKind::Changed | ScopeKind::Affected
        ) {
            continue;
        }
        let why = match &base {
            Some(why) => why.clone(),
            None => {
                let why = base_unresolved(root).map_err(|e| e.to_string())?;
                base = Some(why.clone());
                why
            }
        };
        if let Some(why) = why {
            let message = format!("the `{t}` trigger's scope has no base: {why}");
            findings.push(finding(Severity::Info, "doctor/base-unresolved", message));
        }
    }
    Ok(findings)
}

/// RFC-11 §3: whether the forge enforces what the target tip's policy asks for. Each source
/// that cannot be read is a finding; the run goes on.
fn forge_findings(root: &Path, request: &Request) -> Vec<Finding> {
    let unreadable = |why: String| vec![forge::unreadable(&why)];
    let (name, tip) = match &request.base {
        Some(base) => match git::resolve_commit(root, base) {
            Ok(Some(tip)) => (base.clone(), tip),
            Ok(None) => {
                return unreadable(format!(
                    "the base `{base}` names no commit, so the policy at the target tip cannot be read"
                ));
            }
            Err(e) => return unreadable(e.to_string()),
        },
        None => match first_candidate(root) {
            Ok(Some(found)) => found,
            Ok(None) => return Vec::new(),
            Err(e) => return unreadable(e.to_string()),
        },
    };
    let text = match git::show_file(root, tip.as_str(), config_file::PATH) {
        Ok(Some(text)) if Config::may_declare_risk(&text) => text,
        Ok(_) => return Vec::new(),
        Err(e) => return unreadable(e.to_string()),
    };
    let (policy, levels) = match Config::parse(&text) {
        Ok(Config {
            risk: Some(risk),
            doctor,
            ..
        }) => (risk, doctor),
        Ok(_) => return Vec::new(),
        Err(e) => {
            return unreadable(format!(
                "{} at `{name}` is not a valid config: {e}",
                config_file::PATH
            ));
        }
    };
    if !policy.classes.iter().any(|c| c.approvals >= 1) {
        return Vec::new();
    }
    let (remote, branch) = match split_ref(root, &name) {
        Ok(split) => split,
        Err(e) => return unreadable(e.to_string()),
    };
    let remote_repo = match git::remote_url(root, &remote) {
        Ok(url) => url.as_deref().and_then(github_remote),
        Err(e) => return unreadable(e.to_string()),
    };
    let Some((owner, repo, hostname)) = remote_repo else {
        return unreadable(format!(
            "the remote `{remote}` does not name a GitHub repository, so the forge's rules for `{name}` cannot be read"
        ));
    };
    let Some(program) = find_program("gh", root, request.path.as_deref()) else {
        return unreadable(
            "`gh` is not on PATH, and garita reads the GitHub API through it".to_string(),
        );
    };
    let gh = Gh {
        program,
        cwd: root.to_path_buf(),
        hostname,
    };
    forge::judge(
        &gh,
        &Target {
            owner,
            repo,
            branch,
        },
        &policy,
        &levels,
    )
}

/// The remote a base ref comes from and the branch it names there; `None` for the remote's
/// `HEAD`, which is the default branch.
pub(crate) fn split_ref(
    root: &Path,
    name: &str,
) -> Result<(String, Option<String>), git::GitError> {
    let branch = |b: &str| (b != "HEAD").then(|| b.to_string());
    if let Some(local) = name.strip_prefix("refs/heads/") {
        return Ok(("origin".to_string(), branch(local)));
    }
    let short = name.strip_prefix("refs/remotes/").unwrap_or(name);
    for remote in git::remotes(root)? {
        if let Some(rest) = short.strip_prefix(&format!("{remote}/")) {
            return Ok((remote, branch(rest)));
        }
    }
    Ok(("origin".to_string(), branch(name)))
}

/// The command that fixes the first error, else the first warning, when one command does. A
/// missing `.gitignore` line has none: appending it takes a shell redirection, not one process.
fn next_action(findings: &[Finding]) -> Next {
    let first = findings
        .iter()
        .find(|f| f.severity == Severity::Error)
        .or_else(|| findings.iter().find(|f| f.severity == Severity::Warning))?;
    match first.rule.as_str() {
        "doctor/hook-missing" | "doctor/hook-outdated" | "doctor/hook-not-executable" => {
            let argv = INSTALL.split(' ').map(str::to_string).collect();
            Some((argv, first.message.clone()))
        }
        _ => None,
    }
}
