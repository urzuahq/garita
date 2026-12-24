use std::fs;
use std::process::Command;

use garita_core::report::{CheckKind, CheckStatus, RunStatus, Severity, Trigger};

use crate::support::{Repo, check, finding, rules};

/// Narrows the fake tool's gate command to taking paths, not `--base`.
pub(crate) fn paths_only(repo: &Repo, name: &str) {
    let path = repo.base().join(format!("{name}.describe"));
    let text = fs::read_to_string(&path).unwrap();
    fs::write(
        &path,
        text.replace(r#"["paths","base-ref"]"#, r#"["paths"]"#),
    )
    .unwrap();
}

pub(crate) fn describe(name: &str, contract: &str) -> String {
    format!(
        r#"{{"name":"{name}","version":"9.9.9","contract_version":"{contract}","system":0,"commands":[
        {{"name":"new","profile":"base","safe":false,"scopes":[],"metrics":[]}},
        {{"name":"check","profile":"gate","kind":"records","safe":true,"scopes":["paths","base-ref"],"metrics":["files"]}}]}}"#
    )
}

pub(crate) fn report(blocking: bool, findings: &str, files: u64) -> String {
    format!(
        r#"{{"status":"{}","blocking":{blocking},"findings":[{findings}],"examined":{{"files":{files}}},
        "next_action":null,"next_action_reason":null,"next_action_inputs":[]}}"#,
        if blocking { "findings-present" } else { "ok" }
    )
}

/// A contract tool named `name` whose `describe` declares `contract` and whose gate command
/// prints `out` and exits `exit`; every call is logged as `<cwd>|<args>`.
pub(crate) fn fake(repo: &Repo, name: &str, contract: &str, exit: i32, out: &str) -> String {
    let base = repo.base();
    let described = base.join(format!("{name}.describe"));
    let printed = base.join(format!("{name}.out"));
    fs::write(&described, describe(name, contract)).unwrap();
    fs::write(&printed, out).unwrap();
    let log = repo.log_path(name);
    repo.tool(
        name,
        &format!(
            "printf '%s|%s\\n' \"$PWD\" \"$*\" >> '{log}'\n\
             if [ \"$1\" = describe ]; then cat '{d}'; exit 0; fi\n\
             cat '{p}'\nexit {exit}",
            log = log.display(),
            d = described.display(),
            p = printed.display(),
        ),
    )
}

pub(crate) fn native_config(tool: &str, extra: &str) -> String {
    format!("schema_version: 1\nchecks:\n  records:\n    native: {tool}\n{extra}")
}

pub(crate) fn calls(repo: &Repo, name: &str) -> Vec<String> {
    repo.log(name)
        .into_iter()
        .map(|l| l.split_once('|').unwrap().1.to_string())
        .collect()
}

#[test]
fn a_clean_native_check_passes_with_its_kind_and_examined_count() {
    let repo = Repo::new();
    let tool = fake(&repo, "urzua", "1.0", 0, &report(false, "", 3));
    repo.config(&native_config(&tool, ""));
    repo.commit_all("base");
    let out = repo.run_at(Trigger::Ci);
    assert_eq!(out.exit_code(), 0, "{:#?}", out.report);
    let entry = check(&out.report, "records");
    assert_eq!(entry.status, CheckStatus::Pass);
    assert_eq!(entry.kind, CheckKind::Records);
    assert_eq!(entry.examined.get("files"), Some(&3));
    assert_eq!(calls(&repo, "urzua"), ["describe", "check"]);
    let receipt = repo.receipt_of(&out.report);
    let command = &receipt.checks[0].command;
    assert!(command.ends_with("urzua check"), "{command}");
}

#[test]
fn a_blocking_report_fails_the_check_with_the_tools_findings() {
    let repo = Repo::new();
    let finding_json = r#"{"rule":"header.required","severity":"error","file":"docs/a.md","line":2,"message":"no Status"}"#;
    let tool = fake(&repo, "urzua", "1.1", 1, &report(true, finding_json, 1));
    repo.config(&native_config(&tool, ""));
    repo.commit_all("base");
    let out = repo.run_at(Trigger::Ci);
    assert_eq!(out.exit_code(), 1);
    assert_eq!(check(&out.report, "records").status, CheckStatus::Fail);
    let f = finding(&out.report, "urzua/header.required");
    assert_eq!(f.severity, Severity::Error);
    assert_eq!(f.file.as_deref(), Some("docs/a.md"));
    assert_eq!(f.line.map(|n| n.get()), Some(2));
    assert_eq!(f.check.as_deref(), Some("records"));
}

#[test]
fn an_error_the_tool_does_not_block_on_warns() {
    let repo = Repo::new();
    let waived = r#"{"rule":"r","severity":"error","file":"a.md","message":"m","waived":"w.md"}"#;
    let tool = fake(&repo, "urzua", "1.0", 0, &report(false, waived, 1));
    repo.config(&native_config(&tool, ""));
    repo.commit_all("base");
    let out = repo.run_at(Trigger::Ci);
    assert_eq!(out.exit_code(), 0);
    assert_eq!(check(&out.report, "records").status, CheckStatus::Warn);
    assert_eq!(finding(&out.report, "urzua/r").severity, Severity::Warning);
}

#[test]
fn exit_two_makes_the_check_and_the_run_not_run() {
    let repo = Repo::new();
    let not_run = r#"{"status":"not-run","error":"no .urzua/config.yaml","error_kinds":["config"],
        "next_action":null,"next_action_reason":null,"next_action_inputs":[]}"#;
    let tool = fake(&repo, "urzua", "1.0", 2, not_run);
    repo.config(&native_config(&tool, ""));
    repo.commit_all("base");
    let out = repo.run_at(Trigger::Ci);
    assert_eq!(out.exit_code(), 2);
    assert_eq!(out.report.status, RunStatus::NotRun);
    assert_eq!(check(&out.report, "records").status, CheckStatus::NotRun);
    let error = out.report.error.as_deref().unwrap();
    assert!(
        error.contains("checks.records") && error.contains("no .urzua/config.yaml"),
        "{error}"
    );
    let value = serde_json::to_value(&out.report).unwrap();
    assert_eq!(value["error_kinds"], serde_json::json!(["config"]));
    assert!(rules(&out.report, "records").iter().all(|r| *r != "crash"));
}

#[test]
fn a_different_contract_major_is_not_run_and_the_check_never_runs() {
    let repo = Repo::new();
    let tool = fake(&repo, "urzua", "2.0", 0, &report(false, "", 1));
    repo.config(&native_config(&tool, ""));
    repo.commit_all("base");
    let out = repo.run_at(Trigger::Ci);
    assert_eq!(out.exit_code(), 2);
    assert_eq!(check(&out.report, "records").status, CheckStatus::NotRun);
    let f = finding(&out.report, "contract-version");
    assert_eq!(f.check.as_deref(), Some("records"));
    assert!(
        f.message.contains("2.0") && f.message.contains(garita_core::describe::CONTRACT_VERSION),
        "{}",
        f.message
    );
    assert_eq!(calls(&repo, "urzua"), ["describe"]);
}

#[test]
fn a_missing_tool_or_an_unreadable_describe_is_not_run() {
    let repo = Repo::new();
    let missing = repo
        .base()
        .join("bin/nosuch")
        .to_string_lossy()
        .into_owned();
    let old = repo.tool("old", "echo 'usage: old <command>'; exit 1");
    repo.config(&format!(
        "schema_version: 1\nchecks:\n  a:\n    native: {missing}\n  b:\n    native: {old}\n"
    ));
    repo.commit_all("base");
    let out = repo.run_at(Trigger::Ci);
    assert_eq!(out.exit_code(), 2);
    assert_eq!(check(&out.report, "a").status, CheckStatus::NotRun);
    assert_eq!(check(&out.report, "b").status, CheckStatus::NotRun);
    let error = out.report.error.as_deref().unwrap();
    assert!(error.contains("checks.a: could not start"), "{error}");
    assert!(
        error.contains("checks.b: ") && error.contains("describe"),
        "{error}"
    );
    let value = serde_json::to_value(&out.report).unwrap();
    assert_eq!(value["error_kinds"], serde_json::json!(["environment"]));
}

#[test]
fn describe_runs_once_per_run_for_checks_sharing_a_tool() {
    let repo = Repo::new();
    let tool = fake(&repo, "urzua", "1.0", 0, &report(false, "", 1));
    repo.config(&format!(
        "schema_version: 1\nchecks:\n  a:\n    native: {tool}\n  b:\n    native: {tool}\n"
    ));
    repo.commit_all("base");
    let out = repo.run_at(Trigger::Ci);
    assert_eq!(out.exit_code(), 0, "{:#?}", out.report);
    let calls = calls(&repo, "urzua");
    assert_eq!(
        calls.iter().filter(|c| *c == "describe").count(),
        1,
        "{calls:?}"
    );
    assert_eq!(
        calls.iter().filter(|c| *c == "check").count(),
        2,
        "{calls:?}"
    );
}

#[test]
fn unreadable_output_is_a_crash_at_exit_zero_and_an_error_otherwise() {
    let repo = Repo::new();
    let zero = fake(&repo, "zero", "1.0", 0, "garbage");
    let one = fake(&repo, "one", "1.0", 1, "garbage");
    repo.config(&format!(
        "schema_version: 1\nchecks:\n  zero:\n    native: {zero}\n  one:\n    native: {one}\n"
    ));
    repo.commit_all("base");
    let out = repo.run_at(Trigger::Ci);
    assert_eq!(rules(&out.report, "zero"), ["crash"]);
    assert_eq!(check(&out.report, "zero").status, CheckStatus::Warn);
    assert_eq!(rules(&out.report, "one"), ["one/unrecognized-output"]);
    assert_eq!(check(&out.report, "one").status, CheckStatus::Fail);
    assert_eq!(out.exit_code(), 1);
}

#[test]
fn a_crash_blocks_under_on_crash_fail() {
    let repo = Repo::new();
    let tool = fake(&repo, "urzua", "1.0", 0, "garbage");
    repo.config(&format!("{}on_crash: fail\n", native_config(&tool, "")));
    repo.commit_all("base");
    let out = repo.run_at(Trigger::Ci);
    assert_eq!(finding(&out.report, "crash").severity, Severity::Error);
    assert_eq!(out.exit_code(), 1);
}

#[test]
fn a_native_tool_past_its_timeout_is_killed_and_a_crash() {
    let repo = Repo::new();
    let out_file = repo.base().join("slow.out");
    fs::write(&out_file, report(false, "", 1)).unwrap();
    let tool = repo.tool(
        "slow",
        &format!(
            "if [ \"$1\" = describe ]; then printf '%s' '{}'; exit 0; fi\nsleep 5\ncat '{}'",
            describe("slow", "1.0"),
            out_file.display()
        ),
    );
    repo.config(&format!(
        "schema_version: 1\ntimeout: {{ factor: 1 }}\nchecks:\n  records:\n    native: {tool}\n    budget: {{ duration: 300ms }}\n"
    ));
    repo.commit_all("base");
    let out = repo.run_at(Trigger::Ci);
    let f = finding(&out.report, "crash");
    assert!(f.message.contains("timed out"), "{}", f.message);
}

#[test]
fn counts_of_zero_are_a_no_op() {
    let repo = Repo::new();
    let tool = fake(&repo, "urzua", "1.0", 0, &report(false, "", 0));
    repo.config(&native_config(&tool, ""));
    repo.commit_all("base");
    let out = repo.run_at(Trigger::Ci);
    assert_eq!(rules(&out.report, "records"), ["no-op"]);
    assert_eq!(check(&out.report, "records").status, CheckStatus::Warn);
}

#[test]
fn a_base_ref_is_passed_as_base_where_the_command_accepts_it() {
    let repo = Repo::new();
    let tool = fake(&repo, "urzua", "1.0", 0, &report(false, "", 1));
    repo.config(&native_config(&tool, ""));
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.write("docs/a.md", "a\n");
    repo.commit_all("change");
    let mut request = repo.request(Trigger::Push);
    request.base = Some("main".into());
    let out = repo.run_request(&request);
    assert_eq!(out.exit_code(), 0, "{:#?}", out.report);
    let calls = calls(&repo, "urzua");
    assert_eq!(calls.len(), 2, "{calls:?}");
    assert!(calls[1].starts_with("check --base "), "{calls:?}");
}

#[test]
fn without_a_base_the_files_its_globs_select_are_passed_as_paths() {
    let repo = Repo::new();
    let tool = fake(&repo, "urzua", "1.0", 0, &report(false, "", 1));
    repo.config(&native_config(&tool, "    globs: [\"docs/**\"]\n"));
    repo.commit_all("base");
    repo.write("docs/a.md", "a\n");
    repo.write("src/b.rs", "b\n");
    repo.stage(&["docs/a.md", "src/b.rs"]);
    let out = repo.run();
    assert_eq!(out.exit_code(), 0, "{:#?}", out.report);
    assert_eq!(calls(&repo, "urzua"), ["describe", "check docs/a.md"]);
}

#[test]
fn with_globs_and_no_matching_file_it_is_skipped_for_no_input() {
    let repo = Repo::new();
    let tool = fake(&repo, "urzua", "1.0", 0, &report(false, "", 1));
    repo.config(&native_config(&tool, "    globs: [\"docs/**\"]\n"));
    repo.commit_all("base");
    repo.write("src/b.rs", "b\n");
    repo.stage(&["src/b.rs"]);
    let out = repo.run();
    assert_eq!(check(&out.report, "records").status, CheckStatus::Skipped);
    assert_eq!(rules(&out.report, "records"), ["no-input"]);
    assert_eq!(calls(&repo, "urzua"), ["describe"]);
}

#[test]
fn without_a_base_or_globs_the_tool_runs_on_its_own_default() {
    let repo = Repo::new();
    let tool = fake(&repo, "urzua", "1.0", 0, &report(false, "", 1));
    repo.config(&native_config(&tool, ""));
    repo.commit_all("base");
    repo.write("src/b.rs", "b\n");
    repo.stage(&["src/b.rs"]);
    let out = repo.run();
    assert_eq!(out.exit_code(), 0, "{:#?}", out.report);
    assert_eq!(calls(&repo, "urzua"), ["describe", "check"]);
}

#[test]
fn a_native_check_runs_in_its_cwd() {
    let repo = Repo::new();
    let tool = fake(&repo, "urzua", "1.0", 0, &report(false, "", 1));
    repo.config(&native_config(&tool, "    cwd: docs\n"));
    repo.write("docs/a.md", "a\n");
    repo.commit_all("base");
    let out = repo.run_at(Trigger::Ci);
    assert_eq!(out.exit_code(), 0, "{:#?}", out.report);
    let log = repo.log("urzua");
    assert!(
        log[1].starts_with(&format!("{}|", repo.root().join("docs").display())),
        "{log:?}"
    );
}

/// The urzua on `PATH` as a tool of `repo`, when it speaks contract 1. It is a copy, so
/// reinstalling urzua during the test changes nothing, and it reads no git config of the host's.
fn installed_urzua(repo: &Repo) -> Option<String> {
    let found = std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|dir| dir.join("urzua"))
        .find(|path| path.is_file())?;
    let copy = repo.base().join("bin/urzua-copy");
    fs::copy(found, &copy).unwrap();
    let tool = repo.tool(
        "urzua",
        &format!(
            "export GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null\nexec '{}' \"$@\"",
            copy.display()
        ),
    );
    let out = Command::new(&tool).arg("describe").output().ok()?;
    garita_core::native::read_describe(&String::from_utf8_lossy(&out.stdout))
        .is_ok_and(|d| d.contract_version.starts_with("1."))
        .then_some(tool)
}

#[test]
fn a_real_urzua_runs_as_a_native_check() {
    let repo = Repo::new();
    let Some(tool) = installed_urzua(&repo) else {
        eprintln!("skipped: no urzua speaking contract 1 on PATH");
        return;
    };
    repo.git(&["config", "user.name", "t"]);
    repo.git(&["config", "user.email", "t@example.com"]);
    let urzua = |args: &[&str]| {
        let out = Command::new(&tool)
            .args(args)
            .current_dir(repo.root())
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "urzua {args:?}: {}",
            String::from_utf8_lossy(&out.stdout)
        );
    };
    urzua(&["init", "--types", "adr"]);
    repo.git(&["add", "-A"]);
    urzua(&["new", "adr", "Use a gate"]);
    repo.config(&native_config(&tool, ""));
    repo.commit_all("base");
    let out = repo.run_at(Trigger::Ci);
    let entry = check(&out.report, "records");
    assert_ne!(entry.status, CheckStatus::NotRun, "{:#?}", out.report);
    assert_eq!(entry.kind, CheckKind::Records);
    assert_eq!(entry.examined.get("files"), Some(&1), "{:#?}", out.report);
    assert!(
        rules(&out.report, "records")
            .iter()
            .all(|r| r.starts_with("urzua/")),
        "{:#?}",
        out.report
    );
    assert!(out.report.error.is_none(), "{:#?}", out.report);
}

#[test]
fn a_report_that_blocks_at_exit_zero_fails_the_check() {
    let repo = Repo::new();
    let tool = fake(&repo, "urzua", "1.0", 0, &report(true, "", 1));
    repo.config(&native_config(&tool, ""));
    repo.commit_all("base");
    let out = repo.run_at(Trigger::Ci);
    assert_eq!(out.exit_code(), 1, "{:#?}", out.report);
    assert_eq!(check(&out.report, "records").status, CheckStatus::Fail);
    assert_eq!(rules(&out.report, "records"), ["urzua/exit-mismatch"]);
}

#[test]
fn a_not_run_report_at_exit_zero_is_not_run() {
    let repo = Repo::new();
    let not_run = r#"{"status":"not-run","error":"no config","error_kinds":["config"],
        "next_action":null,"next_action_reason":null,"next_action_inputs":[]}"#;
    let tool = fake(&repo, "urzua", "1.0", 0, not_run);
    repo.config(&native_config(&tool, ""));
    repo.commit_all("base");
    let out = repo.run_at(Trigger::Ci);
    assert_eq!(out.exit_code(), 2);
    assert_eq!(check(&out.report, "records").status, CheckStatus::NotRun);
}

#[test]
fn a_report_naming_another_tool_is_unrecognized_output() {
    let repo = Repo::new();
    let other = report(false, "", 1).replacen('{', r#"{"tool":{"name":"other","version":"1"},"#, 1);
    let tool = fake(&repo, "urzua", "1.0", 0, &other);
    repo.config(&native_config(&tool, ""));
    repo.commit_all("base");
    let out = repo.run_at(Trigger::Ci);
    assert_eq!(out.exit_code(), 1);
    assert_eq!(rules(&out.report, "records"), ["urzua/unrecognized-output"]);
}

#[test]
fn paths_are_passed_relative_to_the_checks_cwd() {
    let repo = Repo::new();
    let tool = fake(&repo, "urzua", "1.0", 0, &report(false, "", 1));
    repo.config(&native_config(
        &tool,
        "    cwd: docs\n    globs: [\"docs/**\", \"src/**\"]\n",
    ));
    repo.write("docs/keep", "k\n");
    repo.commit_all("base");
    repo.write("docs/adr/a.md", "a\n");
    repo.write("src/b.md", "b\n");
    repo.stage(&["docs/adr/a.md", "src/b.md"]);
    let out = repo.run();
    assert_eq!(out.exit_code(), 0, "{:#?}", out.report);
    assert_eq!(calls(&repo, "urzua"), ["describe", "check adr/a.md"]);
    assert_eq!(rules(&out.report, "records"), ["outside-root"]);
}

#[test]
fn a_dash_led_path_reaches_the_tool_as_a_path() {
    let repo = Repo::new();
    let tool = fake(&repo, "urzua", "1.0", 0, &report(false, "", 1));
    repo.config(&native_config(&tool, "    globs: [\"*.md\"]\n"));
    repo.commit_all("base");
    repo.write("-a.md", "a\n");
    repo.stage(&["-a.md"]);
    let out = repo.run();
    assert_eq!(out.exit_code(), 0, "{:#?}", out.report);
    assert_eq!(calls(&repo, "urzua"), ["describe", "check ./-a.md"]);
}

#[test]
fn a_staged_deletion_its_globs_select_runs_the_tool_on_its_default() {
    let repo = Repo::new();
    let tool = fake(&repo, "urzua", "1.0", 0, &report(false, "", 1));
    repo.config(&native_config(&tool, "    globs: [\"docs/**\"]\n"));
    repo.write("docs/a.md", "a\n");
    repo.commit_all("base");
    repo.git(&["rm", "-q", "docs/a.md"]);
    let out = repo.run();
    assert_eq!(out.exit_code(), 0, "{:#?}", out.report);
    assert_eq!(check(&out.report, "records").status, CheckStatus::Pass);
    assert_eq!(calls(&repo, "urzua"), ["describe", "check"]);
}

#[test]
fn a_deletion_since_the_base_runs_a_paths_only_tool_on_its_default() {
    let repo = Repo::new();
    let tool = fake(&repo, "urzua", "1.0", 0, &report(false, "", 1));
    paths_only(&repo, "urzua");
    repo.config(&native_config(&tool, "    globs: [\"docs/**\"]\n"));
    repo.write("docs/a.md", "a\n");
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.git(&["rm", "-q", "docs/a.md"]);
    repo.commit_all("delete");
    let mut request = repo.request(Trigger::Push);
    request.base = Some("main".into());
    let out = repo.run_request(&request);
    assert_eq!(
        check(&out.report, "records").status,
        CheckStatus::Pass,
        "{:#?}",
        out.report
    );
    assert_eq!(calls(&repo, "urzua"), ["describe", "check"]);
}

#[test]
fn files_only_outside_the_cwd_skip_as_lying_elsewhere() {
    let repo = Repo::new();
    let tool = fake(&repo, "urzua", "1.0", 0, &report(false, "", 1));
    repo.config(&native_config(
        &tool,
        "    cwd: docs\n    globs: [\"src/**\"]\n",
    ));
    repo.write("docs/keep", "k\n");
    repo.commit_all("base");
    repo.write("src/b.md", "b\n");
    repo.stage(&["src/b.md"]);
    let out = repo.run();
    assert_eq!(check(&out.report, "records").status, CheckStatus::Skipped);
    let f = finding(&out.report, "no-input");
    assert_eq!(
        f.message,
        "no file in scope lies where this check runs, so it did not run"
    );
}
