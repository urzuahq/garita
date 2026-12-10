use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::Path;
use std::time::Duration;

use garita_core::adapter::{Adapter, Parser, complete_turbo_argv};
use garita_core::argv::{Command, Placeholder};
use garita_core::config::{Check, CheckForm, Config};
use garita_core::glob;
use garita_core::report::{Finding, RunError, Severity, Trigger};

use super::finding::{finding, plural};
use super::scope::Resolved;
use crate::git;

/// One invocation of the tool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unit {
    pub argv: Vec<String>,
    /// Repository-relative, empty for the root.
    pub cwd: String,
    pub files: u64,
    /// The argv carries the run's `--actors` file.
    pub actors: bool,
}

#[derive(Debug, Clone)]
pub struct Plan<'a> {
    pub check: &'a Check,
    /// The config whose top-level keys the check inherits.
    pub config: &'a Config,
    pub parser: Parser,
    pub units: Vec<Unit>,
    /// The check's input, repository-relative.
    pub files: Vec<String>,
    /// How many files the tool was given; `None` when the command has no `{files}`.
    pub given: Option<u64>,
    pub findings: Vec<Finding>,
    pub timeout: Duration,
    pub trigger: Trigger,
    /// The class requires and enforces the check, so a crash or timeout fails it whatever `on_crash` says, and a no-op of the whole check is an error.
    pub required: bool,
    pub turbo: bool,
    pub env: Vec<(OsString, OsString)>,
    /// The repository root as the tool sees it, with symlinks resolved; empty for a native check.
    pub root: String,
}

#[derive(Debug, Clone)]
pub enum Planned<'a> {
    Run(Plan<'a>),
    Skip {
        check: &'a Check,
        files: Vec<String>,
        findings: Vec<Finding>,
    },
    NotRun {
        check: &'a Check,
        reason: RunError,
    },
}

pub fn plan<'a>(
    root: &Path,
    config: &'a Config,
    trigger: Trigger,
    check: &'a Check,
    scope: &Resolved,
    required: bool,
) -> Planned<'a> {
    match try_plan(root, config, trigger, check, scope, required) {
        Ok(planned) => planned,
        Err(reason) => Planned::NotRun {
            check,
            reason: reason.with_message(format!("checks.{}: {}", check.name, reason.message)),
        },
    }
}

fn try_plan<'a>(
    root: &Path,
    config: &'a Config,
    trigger: Trigger,
    check: &'a Check,
    scope: &Resolved,
    required: bool,
) -> Result<Planned<'a>, RunError> {
    let CheckForm::Run {
        command, parser, ..
    } = &check.form
    else {
        return Err(RunError::internal("only a `run` check can be planned"));
    };
    let adapter = Adapter::from_parser_name(parser).map_err(|e| RunError::config(e.to_string()))?;
    let turbo = check.via.is_some();
    let files = inputs(check, &scope.files);
    let wants_files = command.placeholders().contains(&Placeholder::Files);
    let (groups, dropped) = groups(root, check, &files, wants_files)?;
    let mut findings = Vec::new();
    if wants_files && dropped > 0 {
        let (verb, pronoun) = if dropped == 1 {
            ("lies", "it")
        } else {
            ("lie", "them")
        };
        let message = format!(
            "{} in scope {verb} outside every directory this check runs in, so it does not see {pronoun}",
            plural(dropped, "file")
        );
        findings.push(finding(
            &check.name,
            Severity::Info,
            "outside-root",
            message,
        ));
    }
    let given: usize = groups.values().map(Vec::len).sum();
    let unselected = !wants_files
        && !check.globs.is_empty()
        && files.is_empty()
        && inputs(check, &scope.removed).is_empty();
    if (wants_files && given == 0) || unselected {
        let message = if files.is_empty() {
            "no file in scope matches this check, so it did not run"
        } else {
            "no file in scope lies where this check runs, so it did not run"
        };
        return Ok(no_input(check, files, findings, message));
    }
    let affected = if scope.affected() {
        vec!["--affected".to_string()]
    } else {
        Vec::new()
    };
    let mut units = Vec::new();
    let fixed = command
        .expand(&[], &affected)
        .iter()
        .map(|a| a.len() + 1)
        .sum::<usize>();
    for (cwd, rel) in groups {
        let batches = if wants_files {
            batches(&rel, fixed, ARG_LIMIT)
        } else {
            vec![rel]
        };
        for batch in batches {
            units.push(
                unit(command, adapter, turbo, cwd.clone(), &batch, &affected)
                    .map_err(RunError::config)?,
            );
        }
    }
    if units.is_empty() {
        let message =
            "no tracked directory matches this check's partition roots, so it did not run";
        return Ok(no_input(check, files, findings, message));
    }
    let env = match (&scope.base, turbo && scope.affected()) {
        (Some(base), true) => vec![(OsString::from("TURBO_SCM_BASE"), OsString::from(base))],
        _ => Vec::new(),
    };
    Ok(Planned::Run(Plan {
        check,
        config,
        parser: Parser::Adapter(adapter),
        units,
        files,
        given: wants_files.then(|| u64::try_from(given).unwrap_or(u64::MAX)),
        findings,
        timeout: config.timeout(check, trigger),
        trigger,
        required,
        turbo,
        env,
        root: tool_root(root),
    }))
}

/// `root` with symlinks resolved, and without the `\\?\` prefix Windows adds to a canonical path.
fn tool_root(root: &Path) -> String {
    let path = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let path = path.to_string_lossy();
    path.strip_prefix(r"\\?\").unwrap_or(&path).to_string()
}

/// The files in `scope` that `check`'s globs select and its excludes leave.
pub(super) fn inputs(check: &Check, scope: &[String]) -> Vec<String> {
    scope
        .iter()
        .filter(|f| check.globs.is_empty() || glob::any_matches(&check.globs, f))
        .filter(|f| !glob::any_matches(&check.exclude, f))
        .cloned()
        .collect()
}

/// Whether `check` would be given any of `files`: one it selects that lies where it runs.
pub fn selects(check: &Check, files: &[String]) -> bool {
    let files = inputs(check, files);
    match (&check.partition, check.cwd.as_deref().unwrap_or_default()) {
        (Some(partition), _) => !by_root(&files, &partition.roots).0.is_empty(),
        (None, "") => !files.is_empty(),
        (None, cwd) => files.iter().any(|f| f.starts_with(&format!("{cwd}/"))),
    }
}

pub(super) fn no_input<'a>(
    check: &'a Check,
    files: Vec<String>,
    mut findings: Vec<Finding>,
    message: &str,
) -> Planned<'a> {
    let rule = finding(&check.name, Severity::Info, "no-input", message.to_string());
    findings.push(rule);
    Planned::Skip {
        check,
        files,
        findings,
    }
}

fn unit(
    command: &Command,
    adapter: Adapter,
    turbo: bool,
    cwd: String,
    files: &[String],
    affected: &[String],
) -> Result<Unit, String> {
    let args: Vec<String> = files
        .iter()
        .map(|f| {
            if f.starts_with('-') {
                format!("./{f}")
            } else {
                f.clone()
            }
        })
        .collect();
    let mut argv = command.expand(&args, affected);
    adapter.complete_argv(&mut argv, turbo)?;
    if turbo {
        complete_turbo_argv(&mut argv);
    }
    Ok(Unit {
        argv,
        cwd,
        files: u64::try_from(files.len()).unwrap_or(u64::MAX),
        actors: false,
    })
}

type Groups = BTreeMap<String, Vec<String>>;

/// The most argument bytes one invocation carries, well under common OS limits.
pub(super) const ARG_LIMIT: usize = 128 * 1024;
/// Room for the flags an adapter appends and the `./` a dash-led path gets.
const RESERVE: usize = 256;

/// Splits `files` into runs of at most `limit` bytes of arguments, counting each argument's
/// bytes plus its terminator and `fixed` for the rest of the command; order is kept and every
/// batch holds at least one file.
pub fn batches(files: &[String], fixed: usize, limit: usize) -> Vec<Vec<String>> {
    let room = limit.saturating_sub(fixed + RESERVE);
    let mut out: Vec<Vec<String>> = Vec::new();
    let mut size = 0;
    for file in files {
        let cost = file.len() + 3;
        match out.last_mut() {
            Some(batch) if size + cost <= room => batch.push(file.clone()),
            _ => {
                out.push(vec![file.clone()]);
                size = 0;
            }
        }
        size += cost;
    }
    out
}

/// The directories the tool runs in, each with its files relative to it, and how many files
/// fell outside all of them.
fn groups(
    root: &Path,
    check: &Check,
    files: &[String],
    wants_files: bool,
) -> Result<(Groups, usize), RunError> {
    if let Some(partition) = &check.partition {
        let (mut groups, dropped) = by_root(files, &partition.roots);
        if !wants_files {
            let tracked = git::all_files(root).map_err(|e| RunError::environment(e.to_string()))?;
            let tracked: Vec<String> = tracked
                .iter()
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .collect();
            for dir in by_root(&tracked, &partition.roots).0.into_keys() {
                groups.entry(dir).or_default();
            }
        }
        return Ok((groups, dropped));
    }
    let cwd = check.cwd.clone().unwrap_or_default();
    if !root.join(&cwd).is_dir() {
        return Err(RunError::config(format!(
            "the directory `{cwd}` given as `cwd` does not exist"
        )));
    }
    if cwd.is_empty() {
        return Ok((BTreeMap::from([(cwd, files.to_vec())]), 0));
    }
    let prefix = format!("{cwd}/");
    let inside: Vec<String> = files
        .iter()
        .filter_map(|f| f.strip_prefix(&prefix).map(str::to_string))
        .collect();
    let dropped = files.len() - inside.len();
    Ok((BTreeMap::from([(cwd, inside)]), dropped))
}

/// Groups files under the shallowest directory that a root glob matches.
fn by_root(files: &[String], roots: &[String]) -> (Groups, usize) {
    let mut groups = Groups::new();
    let mut dropped = 0;
    for file in files {
        let found = file
            .match_indices('/')
            .map(|(at, _)| file.get(..at).unwrap_or_default())
            .find(|dir| glob::any_matches(roots, dir));
        match found {
            Some(dir) => {
                let rel = file.get(dir.len() + 1..).unwrap_or_default().to_string();
                groups.entry(dir.to_string()).or_default().push(rel);
            }
            None => dropped += 1,
        }
    }
    (groups, dropped)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| (*w).to_string()).collect()
    }

    #[test]
    fn batches_keep_order_respect_the_limit_and_drop_nothing() {
        let files: Vec<String> = (0..1000).map(|i| format!("dir/file-{i:04}.ts")).collect();
        let limit = 4096;
        let got = batches(&files, 100, limit);
        assert!(got.len() > 3);
        for batch in &got {
            assert!(!batch.is_empty());
            let bytes: usize = batch.iter().map(|f| f.len() + 1).sum();
            assert!(bytes + 100 <= limit, "{bytes}");
        }
        assert_eq!(got.concat(), files);
        assert_eq!(batches(&[], 0, limit), Vec::<Vec<String>>::new());
    }

    #[test]
    fn a_path_longer_than_the_limit_gets_its_own_batch() {
        let long = "x".repeat(10_000);
        let files = strings(&["a", &long, "b"]);
        let got = batches(&files, 0, 4096);
        assert_eq!(
            got,
            vec![strings(&["a"]), vec![long.clone()], strings(&["b"])]
        );
    }

    #[test]
    fn files_group_under_the_root_that_holds_them() {
        let files = strings(&[
            "packages/app/src/a.ts",
            "packages/lib/b.ts",
            "tools/c.ts",
            "packages/d.ts",
        ]);
        let (groups, dropped) = by_root(&files, &strings(&["packages/*"]));
        assert_eq!(dropped, 2);
        assert_eq!(groups.get("packages/app"), Some(&strings(&["src/a.ts"])));
        assert_eq!(groups.get("packages/lib"), Some(&strings(&["b.ts"])));
        assert_eq!(groups.len(), 2);
    }

    fn check_named(yaml: &str) -> (Config, Check) {
        let config = Config::parse(yaml).unwrap();
        let check = config.checks[0].clone();
        (config, check)
    }

    fn resolved() -> Resolved {
        Resolved {
            kind: garita_core::report::ScopeKind::All,
            files: Vec::new(),
            base: None,
            explicit: true,
            removed: Vec::new(),
            findings: Vec::new(),
        }
    }

    #[test]
    fn a_failed_git_command_is_an_environment_error_and_a_missing_cwd_a_config_one() {
        let dir = std::env::temp_dir().join(format!("garita-plan-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (config, partitioned) = check_named(
            "schema_version: 1\nchecks:\n  a:\n    run: x\n    partition: { by: dir, roots: ['p/*'] }\n",
        );
        let (_, missing) =
            check_named("schema_version: 1\nchecks:\n  a:\n    run: x\n    cwd: nope\n");
        let git = plan(
            &dir,
            &config,
            Trigger::Commit,
            &partitioned,
            &resolved(),
            false,
        );
        let cwd = plan(&dir, &config, Trigger::Commit, &missing, &resolved(), false);
        std::fs::remove_dir_all(&dir).unwrap();
        let (Planned::NotRun { reason: git, .. }, Planned::NotRun { reason: cwd, .. }) = (git, cwd)
        else {
            panic!("both checks should be not run");
        };
        assert_eq!(git.kinds, [garita_core::report::ErrorKind::Environment]);
        assert!(git.message.starts_with("checks.a: "), "{}", git.message);
        assert_eq!(cwd.kinds, [garita_core::report::ErrorKind::Config]);
    }
}
