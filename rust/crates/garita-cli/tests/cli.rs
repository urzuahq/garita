use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

use garita_core::argv::split;
use garita_core::report::{ErrorKind, Report, RequiredCheck, RiskSource, RunStatus};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

struct Temp(PathBuf);

impl Temp {
    fn new() -> Self {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("garita-cli-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("repo")).unwrap();
        Self(fs::canonicalize(dir).unwrap())
    }

    fn repo(&self) -> PathBuf {
        self.0.join("repo")
    }

    fn write(&self, rel: &str, text: &str) {
        let path = self.repo().join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn tool(&self, name: &str, body: &str) -> String {
        let path = self.0.join(name);
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path.to_string_lossy().into_owned()
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap()
        .status
        .success();
    assert!(ok, "git {args:?}");
}

fn garita(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_garita"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

/// Whether garita wrote a finding's message itself, rather than passing on a tool's diagnostic.
fn garitas_own(rule: &str) -> bool {
    !rule.contains('/')
        || rule.starts_with("doctor/")
        || ["/unrecognized-output", "/failed", "/task-failed"]
            .iter()
            .any(|s| rule.ends_with(s))
}

/// Whether `text` names a path inside a test sandbox's `repo` directory.
fn names_sandbox_repo(text: &str) -> bool {
    text.match_indices("garita-cli-").any(|(at, _)| {
        let rest = text.get(at..).unwrap_or_default();
        rest.split('/')
            .nth(1)
            .and_then(|segment| segment.strip_prefix("repo"))
            .is_some_and(|after| !after.starts_with(|c: char| c.is_alphanumeric() || c == '-'))
    })
}

fn assert_no_sandbox_path(report: &Report) {
    let error = report.error.as_deref().unwrap_or_default();
    assert!(!names_sandbox_repo(error), "{error}");
    for f in report.findings.iter().filter(|f| garitas_own(&f.rule)) {
        assert!(!names_sandbox_repo(&f.message), "{}", f.message);
    }
}

/// stdout is exactly one JSON object and a newline; it is a report that keeps the contract.
fn report_of(out: &Output) -> Report {
    let stdout = String::from_utf8(out.stdout.clone()).unwrap();
    assert!(stdout.ends_with('\n'), "{stdout:?}");
    assert_eq!(stdout.matches('\n').count(), 1, "{stdout:?}");
    let value: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert!(value.is_object());
    let report: Report = serde_json::from_value(value).unwrap();
    assert_eq!(i32::from(report.exit_code()), out.status.code().unwrap());
    assert_eq!(report.blocking, report.exit_code() == 1);
    assert_eq!(
        report.next_action.is_none(),
        report.next_action_reason.is_none()
    );
    if report.status == RunStatus::NotRun {
        assert!(report.error.is_some());
        assert!(report.error_kinds.is_some());
    }
    match (&report.next_action, &report.next_action_argv) {
        (None, None) => {}
        (Some(action), Some(argv)) => assert_eq!(&split(action).unwrap(), argv),
        other => panic!("next_action and next_action_argv disagree: {other:?}"),
    }
    assert!(
        !report.error.as_deref().unwrap_or_default().contains('\n'),
        "{:?}",
        report.error
    );
    for f in &report.findings {
        assert!(
            !garitas_own(&f.rule) || !f.message.contains('\n'),
            "{}",
            f.message
        );
    }
    assert_no_sandbox_path(&report);
    assert_eq!(stderr(out), "", "stderr carries nothing but a diagnostic");
    for f in &report.findings {
        if let Some(check) = &f.check {
            assert!(report.checks.iter().any(|c| &c.name == check), "{check}");
        }
    }
    report
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

/// A repository with a lint check whose fake tool reports an error in every file it is given.
fn lint_repo(t: &Temp) {
    git(&t.repo(), &["init", "-q", "-b", "main"]);
    let tool = t.tool(
        "lint",
        r#"for f in "$@"; do case "$f" in -*) ;; *) printf '%s:1:1 bad\n' "$f";; esac; done; exit 1"#,
    );
    t.write(".gitignore", ".garita/receipts/\n");
    t.write(
        ".garita/config.yaml",
        &format!("schema_version: 1\nchecks:\n  lint:\n    run: {tool} {{files}}\n"),
    );
}

#[test]
fn a_failing_run_prints_one_json_report_and_exits_1() {
    let t = Temp::new();
    lint_repo(&t);
    t.write("a.ts", "x\n");
    git(&t.repo(), &["add", "a.ts"]);
    let out = garita(&t.repo(), &["run"]);
    let report = report_of(&out);
    assert_eq!(report.status, RunStatus::Fail);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(report.next_action.as_deref(), Some("garita run lint"));
    assert!(report.receipt.is_some());
}

#[test]
fn outside_a_repository_is_not_run_and_exits_2() {
    let t = Temp::new();
    let out = garita(&t.repo(), &["run", "--trigger", "push"]);
    let report = report_of(&out);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(
        report.error.as_deref(),
        Some("the current directory is not inside a git repository")
    );
}

#[test]
fn a_bad_config_is_named_relative_to_the_repository() {
    let t = Temp::new();
    git(&t.repo(), &["init", "-q", "-b", "main"]);
    t.write(".garita/config.yaml", "schema_version: 1\nchecks: 3\n");
    let out = garita(&t.repo(), &["run"]);
    let report = report_of(&out);
    assert_eq!(report.error_kinds, Some(vec![ErrorKind::Config]));
    let error = report.error.unwrap();
    assert!(
        error.starts_with(".garita/config.yaml is not a valid config: "),
        "{error}"
    );
}

#[test]
fn a_missing_config_is_named_relative_to_the_repository() {
    let t = Temp::new();
    git(&t.repo(), &["init", "-q", "-b", "main"]);
    let out = garita(&t.repo(), &["run"]);
    assert_eq!(
        report_of(&out).error.as_deref(),
        Some(".garita/config.yaml does not exist")
    );
}

#[test]
fn a_name_that_is_not_a_check_has_no_entry_and_no_output_file() {
    let t = Temp::new();
    lint_repo(&t);
    t.write("a.ts", "x\n");
    git(&t.repo(), &["add", "a.ts"]);
    let out = garita(&t.repo(), &["run", "nosuch", "alsonot"]);
    let report = report_of(&out);
    assert_eq!(report.status, RunStatus::NotRun);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(report.error_kinds, Some(vec![ErrorKind::Usage]));
    assert_eq!(
        report.error.as_deref(),
        Some("`nosuch`, `alsonot` are not checks in the config")
    );
    assert_eq!(report.next_action.as_deref(), Some("garita describe"));
    assert!(report.checks.is_empty(), "{:?}", report.checks);
    let runs: Vec<_> = fs::read_dir(t.repo().join(".garita/receipts"))
        .unwrap()
        .flatten()
        .filter(|e| e.path().is_dir())
        .collect();
    for run in runs {
        assert_eq!(fs::read_dir(run.path()).unwrap().count(), 0);
    }
}

#[test]
fn files_after_a_double_dash_may_begin_with_a_dash() {
    let t = Temp::new();
    lint_repo(&t);
    t.write("-a.ts", "x\n");
    t.write("b.ts", "x\n");
    let out = garita(
        &t.repo(),
        &["run", "lint", "--files", "b.ts", "--", "-a.ts"],
    );
    let report = report_of(&out);
    let scope = report.scope.unwrap().files.unwrap();
    assert_eq!(scope, ["b.ts", "-a.ts"]);
    assert_eq!(report.status, RunStatus::Fail);
    let out = garita(&t.repo(), &["run", "lint", "--files", "--", "-a.ts"]);
    let report = report_of(&out);
    assert!(report.scope.is_some(), "{report:?}");
    assert_eq!(report.scope.unwrap().files.unwrap(), ["-a.ts"]);
}

#[test]
fn next_action_puts_a_dash_file_after_a_double_dash() {
    let t = Temp::new();
    git(&t.repo(), &["init", "-q", "-b", "main"]);
    let tool = t.tool(
        "oxlint",
        r#"printf '{"diagnostics":[{"message":"m","code":"eslint(x)","severity":"error","filename":"-a.ts","labels":[{"span":{"offset":0,"length":1,"line":1,"column":1}}]}],"number_of_files":1,"number_of_rules":1}\n'; exit 1"#,
    );
    t.write(".gitignore", ".garita/receipts/\n");
    t.write(
        ".garita/config.yaml",
        &format!(
            "schema_version: 1\nchecks:\n  lint:\n    run: {tool} {{files}}\n    parser: oxlint\n"
        ),
    );
    t.write("-a.ts", "x\n");
    let out = garita(&t.repo(), &["run", "--files", "--", "-a.ts"]);
    let report = report_of(&out);
    assert_eq!(
        report.next_action.as_deref(),
        Some("garita run lint --files -- -a.ts")
    );
    let again = garita(&t.repo(), &["run", "lint", "--files", "--", "-a.ts"]);
    assert_eq!(report_of(&again).findings, report.findings);
}

#[test]
fn a_usage_error_under_run_is_still_one_not_run_report() {
    let t = Temp::new();
    let out = garita(&t.repo(), &["run", "--trigger", "lunch"]);
    let report = report_of(&out);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(report.error_kinds, Some(vec![ErrorKind::Usage]));
    let error = report.error.unwrap();
    assert!(error.contains("lunch"), "{error}");
    assert!(!error.starts_with("error:"), "{error}");
    assert!(!error.contains("Usage") && !error.contains('\n'), "{error}");
}

#[test]
fn a_top_level_usage_error_is_one_not_run_report_naming_the_argument() {
    let t = Temp::new();
    for (args, named) in [
        (&[][..], "no command was given"),
        (&["lunch"], "lunch"),
        (&["--bogus"], "--bogus"),
        (&["hooks"], "no command was given"),
    ] {
        let out = garita(&t.repo(), args);
        let report = report_of(&out);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert_eq!(report.error_kinds, Some(vec![ErrorKind::Usage]), "{args:?}");
        let error = report.error.unwrap();
        assert!(error.contains(named), "{args:?}: {error}");
        assert!(!error.contains("Usage") && !error.contains('\n'), "{error}");
    }
}

#[test]
fn a_usage_error_report_matches_its_golden() {
    let t = Temp::new();
    let out = garita(&t.repo(), &["--bogus"]);
    report_of(&out);
    let value: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let text = format!("{}\n", serde_json::to_string_pretty(&value).unwrap());
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../garita-core/tests/contract/examples/run-report.usage-error.json");
    if std::env::var("GARITA_UPDATE_GOLDEN").is_ok_and(|v| v == "1") {
        fs::write(&path, &text).unwrap();
    } else {
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
    }
}

#[test]
fn a_failing_check_carries_its_output_on_the_check_and_one_sentence_in_the_finding() {
    let t = Temp::new();
    git(&t.repo(), &["init", "-q", "-b", "main"]);
    let tool = t.tool(
        "records",
        "echo 'checked 3 records'; echo 'error: 0004-x.md has no status' >&2; exit 1",
    );
    t.write(".gitignore", ".garita/receipts/\n");
    t.write(
        ".garita/config.yaml",
        &format!(
            "schema_version: 1\nchecks:\n  records:\n    run: {tool}\n    parser: exit-code\n"
        ),
    );
    let out = garita(&t.repo(), &["run"]);
    let report = report_of(&out);
    assert_eq!(report.status, RunStatus::Fail);
    let check = &report.checks[0];
    let tail = check.output_tail.as_deref().unwrap();
    assert!(
        tail.contains("checked 3 records") && tail.contains("0004-x.md"),
        "{tail}"
    );
    assert_eq!(check.output_notable, ["error: 0004-x.md has no status"]);
    let output = check.output.as_deref().unwrap();
    assert!(t.repo().join(output).is_file(), "{output}");
    assert_eq!(report.findings[0].message, "exited with code 1");
}

#[test]
fn version_exits_zero() {
    let t = Temp::new();
    assert_eq!(garita(&t.repo(), &["--version"]).status.code(), Some(0));
}

#[test]
fn a_usage_error_under_any_subcommand_is_one_report_with_the_error_said_once() {
    let t = Temp::new();
    for args in [&["doctor", "--bogus"][..], &["hooks", "install", "--bogus"]] {
        let out = garita(&t.repo(), args);
        let report = report_of(&out);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(report.error.unwrap().contains("--bogus"), "{args:?}");
    }
}

#[test]
fn a_passing_run_prints_one_json_report_and_nothing_else() {
    let t = Temp::new();
    git(&t.repo(), &["init", "-q", "-b", "main"]);
    let tool = t.tool("lint", "exit 0");
    t.write(".gitignore", ".garita/receipts/\n");
    t.write(
        ".garita/config.yaml",
        &format!("schema_version: 1\nchecks:\n  lint:\n    run: {tool} {{files}}\n"),
    );
    t.write("a.ts", "x\n");
    git(&t.repo(), &["add", "a.ts"]);
    let out = garita(&t.repo(), &["run"]);
    let report = report_of(&out);
    assert_eq!(report.status, RunStatus::Pass);
    assert_eq!(out.status.code(), Some(0));
}

#[test]
fn an_actors_file_in_the_work_tree_is_refused_as_usage_and_exits_2() {
    let t = Temp::new();
    lint_repo(&t);
    t.write("actors.json", "{}");
    let out = garita(
        &t.repo(),
        &["run", "--base", "main", "--actors", "actors.json"],
    );
    let report = report_of(&out);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(report.error_kinds, Some(vec![ErrorKind::Usage]));
    let error = report.error.unwrap();
    assert!(
        error.contains("`actors.json` lies inside the work tree"),
        "{error}"
    );
}

/// The version is the crate's, which a release changes; the golden holds a fixed one.
fn without_version(mut value: serde_json::Value) -> serde_json::Value {
    value["version"] = "0.0.0".into();
    value
}

#[test]
fn describe_prints_the_golden_and_nothing_else() {
    let t = Temp::new();
    let out = garita(&t.repo(), &["describe"]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(stderr(&out), "");
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert_eq!(stdout.matches('\n').count(), 1, "{stdout:?}");
    let printed: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(printed["version"], env!("CARGO_PKG_VERSION"));
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../garita-core/tests/contract/examples/describe.garita.json");
    let golden: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
    assert_eq!(without_version(printed), golden);
}

fn risk_repo(t: &Temp, policy: &str) {
    let repo = t.repo();
    git(&repo, &["init", "-q", "-b", "main"]);
    let tool = t.tool("lint", "exit 1");
    t.write(
        ".garita/config.yaml",
        &format!(
            "schema_version: 1\n{policy}checks:\n  lint:\n    run: {tool}\n    on: [push, ci]\n  local:\n    run: {tool}\n    on: [commit]\n"
        ),
    );
    t.write("a.txt", "a\n");
    git(&repo, &["add", "-A"]);
    git(
        &repo,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.com",
            "commit",
            "-q",
            "-m",
            "base",
        ],
    );
    git(&repo, &["switch", "-q", "-c", "feature"]);
    t.write("crates/core/a.rs", "x\n");
    git(&repo, &["add", "-A"]);
    git(
        &repo,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.com",
            "commit",
            "-q",
            "-m",
            "change",
        ],
    );
}

const RISK_POLICY: &str = "risk:\n  classes: [{ name: routine, approvals: 0 }, { name: core }]\n  default: routine\n  match: [{ paths: [\"crates/core/**\"], class: core }]\n";

#[test]
fn risk_prints_the_class_and_runs_no_check() {
    let t = Temp::new();
    risk_repo(&t, RISK_POLICY);
    let out = garita(&t.repo(), &["risk"]);
    let report = report_of(&out);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(report.status, RunStatus::Pass);
    assert!(report.checks.is_empty());
    assert_eq!((report.trigger, report.receipt.as_deref()), (None, None));
    assert!(report.commit.is_some());
    let risk = report.risk.unwrap().unwrap();
    assert_eq!(risk.class.as_deref(), Some("core"));
    assert_eq!(risk.source, RiskSource::Matched);
    assert!(risk.needs_person);
    assert_eq!((risk.reached, risk.met), (None, None));
    assert_eq!(
        risk.required,
        [RequiredCheck {
            check: "lint".into(),
            system: 0,
            status: None,
            met_by: None,
        }]
    );
    assert!(!t.repo().join(".garita/receipts").exists());
}

#[test]
fn risk_takes_a_base() {
    let t = Temp::new();
    risk_repo(&t, RISK_POLICY);
    let out = garita(&t.repo(), &["risk", "--base", "feature"]);
    let risk = report_of(&out).risk.unwrap().unwrap();
    assert_eq!(risk.class.as_deref(), Some("routine"));
    assert_eq!(risk.source, RiskSource::Default);
    let out = garita(&t.repo(), &["risk", "--base", "nope"]);
    let report = report_of(&out);
    assert_eq!(report.status, RunStatus::Pass);
    let risk = report.risk.unwrap().unwrap();
    assert_eq!(risk.source, RiskSource::BaseUnreadable);
    assert!(
        report.findings[0].message.contains("`nope`"),
        "{:?}",
        report.findings
    );
}

fn policy_args(t: &Temp, paths: &[&str]) -> Vec<String> {
    let repo = t.repo();
    let out = Command::new("git")
        .arg("-C")
        .arg(&repo)
        .args(["rev-parse", "main"])
        .output()
        .unwrap();
    let base = String::from_utf8(out.stdout).unwrap().trim().to_string();
    let mut args = vec![
        "policy".to_string(),
        "--work-tree".into(),
        repo.to_string_lossy().into_owned(),
        "--base".into(),
        base,
    ];
    for path in paths {
        args.extend(["--path".to_string(), (*path).to_string()]);
    }
    args
}

#[test]
fn policy_prints_one_answer_per_path_and_nothing_on_stderr() {
    use garita_core::verdict::Kind;
    let t = Temp::new();
    risk_repo(&t, RISK_POLICY);
    let args = policy_args(&t, &["crates/core/a.rs", "a.txt", ".git/config"]);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let out = garita(&t.0, &args);
    assert!(out.stderr.is_empty());
    let report = report_of(&out);
    assert_eq!(
        (report.status, out.status.code()),
        (RunStatus::Fail, Some(1))
    );
    let kinds: Vec<Kind> = report
        .policy
        .unwrap()
        .paths
        .iter()
        .map(|p| p.kind)
        .collect();
    assert_eq!(kinds, [Kind::Refuse, Kind::Allow, Kind::Refuse]);
    let args = policy_args(&t, &["a.txt"]);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let out = garita(&t.0, &args);
    assert_eq!(
        (report_of(&out).blocking, out.status.code()),
        (false, Some(0))
    );
}

fn garita_with_stdin(dir: &Path, args: &[&str], stdin: &str) -> Output {
    use std::io::Write as _;
    use std::process::Stdio;
    let mut child = Command::new(env!("CARGO_BIN_EXE_garita"))
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

/// The query document for `paths`, with the work tree from `policy_args`.
fn policy_document(t: &Temp, query: &str, paths: &str) -> String {
    let args = policy_args(t, &[]);
    let flag = |name: &str| {
        let at = args.iter().position(|a| a == name).unwrap();
        args[at + 1].clone()
    };
    format!(
        r#"{{"schema":1,"query":"{query}","base":"{}","person":"alice","paths":{paths},"work_tree":"{}"}}"#,
        flag("--base"),
        flag("--work-tree"),
    )
}

#[test]
fn a_query_document_with_only_base_and_paths_runs_in_the_work_tree_it_is_asked_from() {
    let t = Temp::new();
    risk_repo(&t, RISK_POLICY);
    let args = policy_args(&t, &[]);
    let base = &args[args.iter().position(|a| a == "--base").unwrap() + 1];
    for (command, entry) in [
        ("policy", r#"{"path":"a.txt"}"#),
        ("judge", r#"{"path":"a.txt","content":"bmV3Cg=="}"#),
    ] {
        let doc = format!(
            r#"{{"schema":1,"query":"{command}","base":"{base}","person":null,"paths":[{entry}]}}"#
        );
        let out = garita_with_stdin(&t.repo(), &[command], &doc);
        let report = report_of(&out);
        assert_eq!(
            (report.status, out.status.code()),
            (RunStatus::Pass, Some(0)),
            "{command}: {report:?}"
        );
    }
}

#[test]
fn policy_reads_a_fetched_ref_name_and_offline_says_the_policy_is_stale() {
    let t = Temp::new();
    risk_repo(&t, RISK_POLICY);
    git(
        &t.repo(),
        &["update-ref", "refs/remotes/origin/main", "main"],
    );
    let local = ["policy", "--base", "main", "--path", "a.txt"];
    let report = report_of(&garita(&t.repo(), &local));
    assert_eq!(report.error_kinds, Some(vec![ErrorKind::Usage]));
    let args = [
        "policy",
        "--base",
        "origin/main",
        "--offline",
        "--path",
        "a.txt",
    ];
    let out = garita(&t.repo(), &args);
    let report = report_of(&out);
    assert_eq!(out.status.code(), Some(0), "{report:?}");
    let stale = report.findings.iter().find(|f| f.rule == "policy-stale");
    assert_eq!(
        stale.map(|f| f.severity),
        Some(garita_core::report::Severity::Info)
    );
    let outside = t.0.join("outside");
    fs::create_dir_all(&outside).unwrap();
    let out = garita(&outside, &args);
    let report = report_of(&out);
    assert_eq!(
        (report.status, out.status.code()),
        (RunStatus::NotRun, Some(2))
    );
    assert_eq!(report.error_kinds, Some(vec![ErrorKind::Environment]));
    assert!(report.next_action.is_some());
}

#[test]
fn policy_reads_the_rfc_7_query_document_on_stdin() {
    let t = Temp::new();
    risk_repo(&t, RISK_POLICY);
    let doc = policy_document(
        &t,
        "policy",
        r#"[{"path":"crates/core/a.rs"},{"path":"a.txt"}]"#,
    );
    let out = garita_with_stdin(&t.0, &["policy"], &doc);
    assert!(out.stderr.is_empty());
    let report = report_of(&out);
    assert_eq!(out.status.code(), Some(1));
    let policy = report.policy.unwrap();
    assert_eq!(policy.person.as_deref(), Some("alice"));
    assert_eq!(policy.paths.len(), 2);
    let value: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let entry = &value["policy"]["paths"][0];
    assert_eq!(entry["kind"], "refuse");
    assert!(entry.get("mode").is_none());
    for key in ["class", "source", "matched_by"] {
        assert!(entry.get(key).is_some(), "{key}");
    }
}

#[test]
fn policy_answers_a_judge_query_not_run_with_usage() {
    let t = Temp::new();
    risk_repo(&t, RISK_POLICY);
    let doc = policy_document(&t, "judge", r#"[{"path":"a.txt","content":"YQ=="}]"#);
    let out = garita_with_stdin(&t.0, &["policy"], &doc);
    let report = report_of(&out);
    assert_eq!(
        (report.status, out.status.code()),
        (RunStatus::NotRun, Some(2))
    );
    assert_eq!(report.error_kinds, Some(vec![ErrorKind::Usage]));
    assert!(report.policy.is_none());
}

#[test]
fn policy_without_a_base_or_a_path_or_with_a_path_twice_is_not_run() {
    let t = Temp::new();
    risk_repo(&t, RISK_POLICY);
    let no_path = policy_args(&t, &[]);
    let no_path: Vec<&str> = no_path.iter().map(String::as_str).collect();
    let twice = policy_args(&t, &["a.txt", "a.txt"]);
    let twice: Vec<&str> = twice.iter().map(String::as_str).collect();
    let dropped = [
        "policy",
        "--root-id",
        "1:2",
        "--base",
        "main",
        "--path",
        "a.txt",
    ];
    for args in [
        &["policy", "--path", "a.txt"][..],
        &no_path,
        &twice,
        &dropped,
    ] {
        let out = garita(&t.repo(), args);
        let report = report_of(&out);
        assert_eq!(report.status, RunStatus::NotRun, "{args:?}");
        assert_eq!(report.error_kinds, Some(vec![ErrorKind::Usage]));
        assert!(report.policy.is_none());
    }
}

#[test]
fn describe_declares_policy_safe_its_stdin_document_and_the_queries_it_answers() {
    let described = garita_core::describe::describe("0.0.0");
    let policy = described.command("policy").unwrap();
    assert!(policy.safe);
    assert_eq!(policy.stdin.as_ref().map(|s| s.format), Some("json"));
    assert_eq!(policy.queries, ["policy"]);
    let judge = described.command("judge").unwrap();
    assert!(judge.safe);
    assert_eq!(judge.stdin.as_ref().map(|s| s.format), Some("json"));
    assert_eq!(judge.queries, ["judge"]);
    for other in described
        .commands
        .iter()
        .filter(|c| c.name != "policy" && c.name != "judge")
    {
        assert!(
            other.stdin.is_none() && other.queries.is_empty(),
            "{}",
            other.name
        );
    }
}

#[test]
fn risk_is_null_and_passes_without_a_policy() {
    let t = Temp::new();
    risk_repo(&t, "");
    let out = garita(&t.repo(), &["risk"]);
    let stdout = String::from_utf8(out.stdout.clone()).unwrap();
    assert!(stdout.contains("\"risk\":null"), "{stdout}");
    assert_eq!(report_of(&out).status, RunStatus::Pass);
}

#[test]
fn risk_is_not_run_outside_a_repository_or_without_a_config() {
    let t = Temp::new();
    let report = report_of(&garita(&t.repo(), &["risk"]));
    assert_eq!(report.error_kinds, Some(vec![ErrorKind::Environment]));
    assert_eq!(report.risk, None);
    git(&t.repo(), &["init", "-q", "-b", "main"]);
    let report = report_of(&garita(&t.repo(), &["risk"]));
    assert_eq!(report.error_kinds, Some(vec![ErrorKind::Config]));
    assert_eq!(
        report.error.as_deref(),
        Some(".garita/config.yaml does not exist")
    );
    let report = report_of(&garita(&t.repo(), &["risk", "--bogus"]));
    assert_eq!(report.error_kinds, Some(vec![ErrorKind::Usage]));
}

#[test]
fn a_git_failure_does_not_name_the_repository_path() {
    let t = Temp::new();
    lint_repo(&t);
    fs::write(t.repo().join(".git/index"), "junk\n").unwrap();
    let out = garita(&t.repo(), &["run"]);
    let report = report_of(&out);
    assert_eq!(report.status, RunStatus::NotRun);
    assert!(report.error.unwrap().contains(" .git/garita-index-"));
}

#[test]
fn a_failing_fast_stage_skips_the_slow_stage() {
    let t = Temp::new();
    git(&t.repo(), &["init", "-q", "-b", "main"]);
    let marker = t.0.join("slow-ran");
    let lint = t.tool("lint", "echo 'a.ts:1:1 bad'; exit 1");
    let slow = t.tool("slow", &format!("touch '{}'; sleep 1", marker.display()));
    t.write(".gitignore", ".garita/receipts/\n");
    t.write(
        ".garita/config.yaml",
        &format!(
            "schema_version: 1\nstages: [fast, slow]\nchecks:\n  lint:\n    run: {lint}\n    \
             stage: fast\n  test:\n    run: {slow}\n    stage: slow\n"
        ),
    );
    t.write("a.ts", "x\n");
    git(&t.repo(), &["add", "a.ts"]);
    let out = garita(&t.repo(), &["run"]);
    let report = report_of(&out);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(report.status, RunStatus::Fail);
    assert!(!marker.exists(), "the slow stage did not start");
    assert_eq!(report.next_action.as_deref(), Some("garita run lint"));
    let value: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        value["stages"],
        serde_json::json!([
            { "name": "fast", "status": "fail", "duration_ms": value["stages"][0]["duration_ms"],
              "checks": ["lint"] },
            { "name": "slow", "status": "skipped", "skipped_by": "stage-blocked",
              "checks": ["test"] }
        ])
    );
    assert!(value["stages"][0]["duration_ms"].is_u64());
    let test = value["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "test")
        .unwrap();
    assert_eq!(
        (&test["stage"], &test["status"]),
        (&serde_json::json!("slow"), &serde_json::json!("skipped"))
    );
    let blocked: Vec<&serde_json::Value> = value["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["rule"] == "stage-blocked")
        .collect();
    assert_eq!(blocked.len(), 1);
    assert_eq!(blocked[0]["check"], "test");
    assert_eq!(blocked[0]["message"], "not run: stage fast failed (lint)");
}

#[test]
fn risk_runs_the_escalation_pass_and_still_answers_pass() {
    let t = Temp::new();
    let policy = format!(
        "{RISK_POLICY}  escalate:\n    - {{ rule: test-weakening, class: core, tests: [\"a.txt\"] }}\n"
    );
    risk_repo(&t, &policy.replace("crates/core/**", "nothing/**"));
    let repo = t.repo();
    git(&repo, &["rm", "-q", "a.txt"]);
    git(
        &repo,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.com",
            "commit",
            "-q",
            "-m",
            "drop",
        ],
    );
    let out = garita(&repo, &["risk"]);
    assert_eq!(out.status.code(), Some(0));
    let printed: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(printed["status"], "pass");
    assert_eq!(printed["risk"]["class"], "core");
    assert_eq!(printed["risk"]["source"], "escalated");
    assert_eq!(
        printed["risk"]["matched_by"],
        serde_json::json!([{
            "rule": "test-weakening/deleted-file",
            "path": "a.txt",
            "pattern": "test-weakening",
            "class": "core",
        }])
    );
    assert_eq!(
        printed["findings"][0]["rule"],
        "test-weakening/deleted-file"
    );
    assert_eq!(printed["findings"][0]["severity"], "info");
}

#[test]
fn a_regenerated_generator_sees_no_git_variable_and_no_unlisted_token() {
    let t = Temp::new();
    let log = t.0.join("env");
    let repo = t.repo();
    git(&repo, &["init", "-q", "-b", "main"]);
    t.write(".gitignore", ".garita/receipts/\n");
    t.write(
        ".garita/config.yaml",
        &format!(
            "schema_version: 1\nchecks:\n  gen:\n    builtin: regenerated\n    generate: [sh, -c, \"env > '{}'; cp in.txt out.txt\"]\n    paths: [out.txt]\n    env: [GIT_LISTED, LISTED_TOKEN]\n    on: [commit]\n",
            log.display()
        ),
    );
    t.write("in.txt", "a\n");
    t.write("out.txt", "a\n");
    git(&repo, &["add", "-A"]);
    let index = repo.join(".git/index");
    let out = Command::new(env!("CARGO_BIN_EXE_garita"))
        .args(["run", "gen"])
        .current_dir(&repo)
        .env("GIT_INDEX_FILE", &index)
        .env("GIT_LISTED", "1")
        .env("LISTED_TOKEN", "listed")
        .env("UNLISTED_TOKEN", "secret")
        .output()
        .unwrap();
    let report = report_of(&out);
    assert_eq!(report.status, RunStatus::Pass, "{}", stderr(&out));
    let env = fs::read_to_string(&log).unwrap();
    let names: Vec<&str> = env.lines().filter_map(|l| l.split('=').next()).collect();
    assert!(
        names
            .iter()
            .all(|n| !n.starts_with("GIT_") || *n == "GIT_CEILING_DIRECTORIES"),
        "{env}"
    );
    assert!(names.contains(&"LISTED_TOKEN"), "{env}");
    assert!(!names.contains(&"UNLISTED_TOKEN"), "{env}");
}

#[test]
fn garita_run_passes_clean_tree_on_a_clean_tree_and_fails_it_on_a_dirty_one() {
    let t = Temp::new();
    let repo = t.repo();
    git(&repo, &["init", "-q", "-b", "main"]);
    t.write(".gitignore", ".garita/receipts/\n");
    t.write(
        ".garita/config.yaml",
        "schema_version: 1\nchecks:\n  clean:\n    builtin: clean-tree\n    on: [ci]\n",
    );
    t.write("a.txt", "a\n");
    git(&repo, &["add", "-A"]);
    git(
        &repo,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.com",
            "commit",
            "-q",
            "-m",
            "base",
        ],
    );
    git(&repo, &["update-ref", "refs/remotes/origin/main", "main"]);
    let clean = garita(&repo, &["run", "--trigger", "ci"]);
    assert_eq!(clean.status.code(), Some(0), "{}", stderr(&clean));
    assert_eq!(report_of(&clean).status, RunStatus::Pass);
    t.write("a.txt", "edited\n");
    let dirty = garita(&repo, &["run", "--trigger", "ci"]);
    assert_eq!(dirty.status.code(), Some(1), "{}", stderr(&dirty));
    let report = report_of(&dirty);
    assert_eq!(report.status, RunStatus::Fail);
    let dirty = report
        .findings
        .iter()
        .find(|f| f.rule == "clean-tree/dirty")
        .expect("a clean-tree/dirty finding");
    assert_eq!(dirty.file.as_deref(), Some("a.txt"));
}

/// `garita judge` with the inputs `policy_args` gives, and `pairs` of `--path` and `--content`.
fn judge_args(t: &Temp, pairs: &[(&str, &str)]) -> Vec<String> {
    let mut args = policy_args(t, &[]);
    args[0] = "judge".into();
    for (path, content) in pairs {
        args.extend([
            "--path".to_string(),
            (*path).to_string(),
            "--content".into(),
            (*content).to_string(),
        ]);
    }
    args
}

fn sha256_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let digest = <sha2::Sha256 as sha2::Digest>::digest(bytes);
    digest.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

#[test]
fn judge_pairs_each_path_with_its_content_from_a_file_or_stdin() {
    use garita_core::verdict::Kind;
    let t = Temp::new();
    risk_repo(&t, RISK_POLICY);
    let proposed = t.0.join("proposed.txt");
    fs::write(&proposed, "new\n").unwrap();
    let args = judge_args(&t, &[("a.txt", proposed.to_str().unwrap()), ("b.txt", "-")]);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let out = garita_with_stdin(&t.0, &args, "from stdin\n");
    assert!(out.stderr.is_empty(), "{}", stderr(&out));
    let report = report_of(&out);
    assert_eq!(out.status.code(), Some(0));
    let verdict = report.verdict.unwrap();
    assert_eq!(verdict.kind, Kind::Allow);
    assert_eq!(
        verdict
            .bound
            .iter()
            .map(|b| (b.path.as_str(), b.sha256.clone()))
            .collect::<Vec<_>>(),
        [
            ("a.txt", sha256_hex(b"new\n")),
            ("b.txt", sha256_hex(b"from stdin\n"))
        ]
    );
    let value: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(value["judge"]["paths"][0]["kind"], "allow");
    assert!(value["judge"]["paths"][0].get("mode").is_none());

    let args = judge_args(&t, &[("crates/core/a.rs", proposed.to_str().unwrap())]);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let out = garita(&t.0, &args);
    let report = report_of(&out);
    assert_eq!(
        (report.status, out.status.code(), report.blocking),
        (RunStatus::Fail, Some(1), true)
    );
    assert_eq!(report.verdict.unwrap().kind, Kind::Refuse);
}

#[test]
fn judge_reads_the_rfc_7_judge_query_on_stdin() {
    let t = Temp::new();
    risk_repo(&t, RISK_POLICY);
    let doc = policy_document(&t, "judge", r#"[{"path":"a.txt","content":"bmV3Cg=="}]"#);
    let out = garita_with_stdin(&t.0, &["judge"], &doc);
    let report = report_of(&out);
    assert_eq!(out.status.code(), Some(0), "{report:?}");
    let verdict = report.verdict.unwrap();
    assert_eq!(verdict.person.as_deref(), Some("alice"));
    assert_eq!(verdict.bound[0].sha256, sha256_hex(b"new\n"));
}

#[test]
fn judge_with_a_path_twice_a_path_without_content_or_a_person_is_not_run() {
    let t = Temp::new();
    risk_repo(&t, RISK_POLICY);
    let proposed = t.0.join("proposed.txt");
    fs::write(&proposed, "x").unwrap();
    let file = proposed.to_str().unwrap();
    let twice = judge_args(&t, &[("a.txt", file), ("a.txt", file)]);
    let mut unpaired = judge_args(&t, &[("a.txt", file)]);
    unpaired.extend(["--path".into(), "b.txt".into()]);
    let mut reordered = judge_args(&t, &[]);
    reordered.extend([
        "--path".into(),
        "a.txt".into(),
        "--path".into(),
        "b.txt".into(),
        "--content".into(),
        file.into(),
        "--content".into(),
        file.into(),
    ]);
    let two_stdin = judge_args(&t, &[("a.txt", "-"), ("b.txt", "-")]);
    let mut person = judge_args(&t, &[("a.txt", file)]);
    person.extend(["--person".into(), "alice".into()]);
    for args in [twice, unpaired, reordered, two_stdin, person] {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let out = garita(&t.repo(), &args);
        let report = report_of(&out);
        assert_eq!(report.status, RunStatus::NotRun, "{args:?}");
        assert_eq!(report.error_kinds, Some(vec![ErrorKind::Usage]), "{args:?}");
        assert!(report.verdict.is_none());
    }
}

#[test]
fn judge_refuses_every_path_when_a_content_file_is_over_1_mib() {
    let t = Temp::new();
    risk_repo(&t, RISK_POLICY);
    let big = t.0.join("big.txt");
    fs::write(&big, vec![b'a'; 1024 * 1024 + 1]).unwrap();
    let small = t.0.join("small.txt");
    fs::write(&small, "x").unwrap();
    let args = judge_args(
        &t,
        &[
            ("a.txt", big.to_str().unwrap()),
            ("b.txt", small.to_str().unwrap()),
        ],
    );
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let out = garita(&t.0, &args);
    let verdict = report_of(&out).verdict.unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(verdict.reasons.len(), 1);
    assert_eq!(verdict.reasons[0].rule, "garita/bad-input");
    assert_eq!(verdict.reasons[0].path, None);
}

#[test]
fn judge_gives_urzua_garitas_environment_without_git_or_urzua_variables() {
    let t = Temp::new();
    let repo = t.repo();
    git(&repo, &["init", "-q", "-b", "main"]);
    t.write(
        ".garita/config.yaml",
        "schema_version: 1\nrisk:\n  classes: [{ name: routine, approvals: 0 }]\n  default: routine\n  protected: [\".urzua/**\"]\nchecks:\n  records:\n    native: urzua\n    globs: [\"docs/**\"]\n",
    );
    t.write(".urzua/config.yaml", "schema_version: 2\n");
    git(&repo, &["add", "-A"]);
    git(
        &repo,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.com",
            "commit",
            "-q",
            "-m",
            "base",
        ],
    );
    let bin = t.0.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let seen = t.0.join("env");
    fs::write(
        bin.join("urzua"),
        format!(
            "#!/bin/sh\n\
             if [ \"$1\" = describe ]; then echo '{{\"name\":\"urzua\",\"version\":\"0.4.17\",\"contract_version\":\"1.0\",\"config\":[{{\"path\":\".urzua/config.yaml\"}}],\"commands\":[{{\"name\":\"check\",\"profile\":\"gate\",\"scopes\":[\"paths\"],\"args\":[{{\"name\":\"--config\",\"kind\":\"option\"}},{{\"name\":\"--stdin-path\",\"kind\":\"option\"}}]}}]}}'; exit 0; fi\n\
             env > '{}'\n\
             cat > /dev/null\n\
             echo '{{\"status\":\"ok\",\"blocking\":false,\"findings\":[],\"examined\":{{\"files\":1}}}}'\n",
            seen.display()
        ),
    )
    .unwrap();
    fs::set_permissions(bin.join("urzua"), fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let proposed = t.0.join("proposed.md");
    fs::write(&proposed, "x\n").unwrap();
    let args = judge_args(&t, &[("docs/a.md", proposed.to_str().unwrap())]);
    let out = Command::new(env!("CARGO_BIN_EXE_garita"))
        .args(&args)
        .current_dir(&t.0)
        .env("PATH", &path)
        .env("HOME", &t.0)
        .env("GIT_GARITA_PROBE", "1")
        .env("URZUA_HOOK_OVERRIDE", "someone")
        .env("GARITA_KEPT", "1")
        .output()
        .unwrap();
    let env = fs::read_to_string(&seen).unwrap_or_else(|_| panic!("{}", stderr(&out)));
    let names: Vec<&str> = env.lines().filter_map(|l| l.split('=').next()).collect();
    assert!(names.contains(&"GARITA_KEPT"), "{env}");
    assert!(env.contains(&format!("PATH={path}")), "{env}");
    assert!(names.contains(&"HOME"), "{env}");
    assert!(
        !names
            .iter()
            .any(|n| n.starts_with("GIT_") || n.starts_with("URZUA_")),
        "{env}"
    );
}
