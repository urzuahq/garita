use std::fs;

use garita_core::report::{CheckStatus, RunStatus, Severity, Trigger};
use serde_json::{Value, json};

use crate::support::{Repo, check, finding, rules, run_rules};

/// `stages: [static, test]` with the given checks; `{fail}`, `{ok}`, `{rec}` and `{slow}` in
/// `checks` are replaced by tools that fail, pass, record their call, and pass after sleeping
/// past the 2s trigger budget the budget tests set, which every other stub stays far below.
fn staged(repo: &Repo, top: &str, checks: &str) {
    staged_sleeping(repo, top, checks, "2.5");
}

fn staged_sleeping(repo: &Repo, top: &str, checks: &str, slow_seconds: &str) {
    let fail = repo.tool("fail", "echo broken; exit 1");
    let ok = repo.tool("ok", "exit 0");
    let rec = repo.recorder("rec");
    let slow = repo.tool("slow", &format!("sleep {slow_seconds}"));
    let checks = checks
        .replace("{fail}", &fail)
        .replace("{ok}", &ok)
        .replace("{rec}", &rec)
        .replace("{slow}", &slow);
    repo.config(&format!(
        "schema_version: 1\nstages: [static, test]\n{top}checks:\n{checks}"
    ));
}

fn report_json(out: &garita_io::engine::Outcome) -> Value {
    serde_json::to_value(&out.report).unwrap()
}

fn stage(value: &Value, name: &str) -> Value {
    value["stages"]
        .as_array()
        .unwrap_or_else(|| panic!("no stages in {value:#}"))
        .iter()
        .find(|s| s["name"] == name)
        .unwrap_or_else(|| panic!("no stage {name} in {value:#}"))
        .clone()
}

const FAST_AND_SLOW: &str = "  lint:
    run: \"{fail}\"
    stage: static
  format:
    run: \"{ok}\"
    stage: static
  test:
    run: \"{rec}\"
    stage: test
";

#[test]
fn a_failed_stage_skips_the_stages_after_it() {
    let repo = Repo::new();
    staged(&repo, "", FAST_AND_SLOW);
    let out = repo.run();
    assert_eq!(out.report.status, RunStatus::Fail);
    assert_eq!(out.exit_code(), 1);
    assert!(repo.log("rec").is_empty(), "the test stage did not start");
    assert_eq!(check(&out.report, "test").status, CheckStatus::Skipped);
    assert_eq!(rules(&out.report, "test"), ["stage-blocked"]);
    let f = finding(&out.report, "stage-blocked");
    assert_eq!(f.severity, Severity::Info);
    assert_eq!(f.message, "not run: stage static failed (lint)");
    assert_eq!(out.report.next_action.as_deref(), Some("garita run lint"));

    let value = report_json(&out);
    let first = stage(&value, "static");
    assert_eq!(first["status"], "fail");
    assert_eq!(first["checks"], json!(["lint", "format"]));
    assert!(first["duration_ms"].is_u64(), "{first:#}");
    assert!(first.get("skipped_by").is_none(), "{first:#}");
    let second = stage(&value, "test");
    assert_eq!(second["status"], "skipped");
    assert_eq!(second["skipped_by"], "stage-blocked");
    assert_eq!(second["checks"], json!(["test"]));
    assert!(second.get("duration_ms").is_none(), "{second:#}");
    let names: Vec<&str> = value["stages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["static", "test"]);
    for (name, stage) in [("lint", "static"), ("format", "static"), ("test", "test")] {
        let entry = value["checks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == name)
            .unwrap();
        assert_eq!(entry["stage"], stage, "{entry:#}");
    }

    let receipt = repo.receipt_of(&out.report);
    assert_eq!(receipt.report, out.report, "the receipt holds both keys");
}

#[test]
fn a_passing_stage_starts_the_next() {
    let repo = Repo::new();
    staged(
        &repo,
        "",
        "  format:\n    run: \"{ok}\"\n    stage: static\n  test:\n    run: \"{rec}\"\n    stage: test\n",
    );
    let out = repo.run();
    assert_eq!(out.report.status, RunStatus::Pass);
    assert_eq!(repo.log("rec").len(), 1);
    let value = report_json(&out);
    assert_eq!(stage(&value, "static")["status"], "pass");
    assert_eq!(stage(&value, "test")["status"], "pass");
}

#[test]
fn a_check_without_a_stage_runs_in_the_last_stage() {
    let repo = Repo::new();
    staged(
        &repo,
        "",
        "  unplaced:\n    run: \"{rec}\"\n  lint:\n    run: \"{fail}\"\n    stage: static\n",
    );
    let out = repo.run();
    assert!(repo.log("rec").is_empty());
    assert_eq!(check(&out.report, "unplaced").status, CheckStatus::Skipped);
    let value = report_json(&out);
    assert_eq!(stage(&value, "test")["checks"], json!(["unplaced"]));
    assert_eq!(stage(&value, "static")["checks"], json!(["lint"]));
}

#[test]
fn a_warning_does_not_fail_a_stage() {
    let repo = Repo::new();
    staged(
        &repo,
        "",
        "  lint:\n    run: \"{fail}\"\n    stage: static\n    advisory: true\n  test:\n    run: \"{rec}\"\n    stage: test\n",
    );
    let out = repo.run();
    assert_eq!(out.report.status, RunStatus::Warn);
    assert_eq!(repo.log("rec").len(), 1);
    assert_eq!(stage(&report_json(&out), "static")["status"], "warn");
}

#[test]
fn a_check_skipped_for_no_input_does_not_fail_a_stage() {
    let repo = Repo::new();
    staged(
        &repo,
        "",
        "  lint:\n    run: {fail} {files}\n    globs: ['**/*.ts']\n    stage: static\n  test:\n    run: \"{rec}\"\n    stage: test\n",
    );
    repo.write("a.md", "x\n");
    repo.stage(&["a.md"]);
    let out = repo.run();
    assert_eq!(rules(&out.report, "lint"), ["no-input"]);
    assert_eq!(repo.log("rec").len(), 1);
    assert_eq!(out.report.status, RunStatus::Pass);
}

#[test]
fn a_check_that_could_not_start_fails_its_stage() {
    let repo = Repo::new();
    staged(
        &repo,
        "",
        "  lint:\n    run: /nonexistent/tool\n    stage: static\n  test:\n    run: \"{rec}\"\n    stage: test\n",
    );
    let out = repo.run();
    assert_eq!(out.report.status, RunStatus::NotRun);
    assert!(repo.log("rec").is_empty());
    assert_eq!(check(&out.report, "test").status, CheckStatus::Skipped);
    assert_eq!(
        finding(&out.report, "stage-blocked").message,
        "not run: stage static failed (lint)"
    );
}

#[test]
fn a_stage_with_no_check_at_the_trigger_is_empty() {
    let repo = Repo::new();
    staged(
        &repo,
        "",
        "  lint:\n    run: \"{ok}\"\n    stage: static\n    on: [ci]\n  test:\n    run: \"{rec}\"\n    stage: test\n",
    );
    let out = repo.run();
    assert_eq!(out.report.status, RunStatus::Pass);
    assert_eq!(repo.log("rec").len(), 1);
    let empty = stage(&report_json(&out), "static");
    assert_eq!(empty["status"], "empty");
    assert_eq!(empty["checks"], json!([]));
    assert!(empty.get("duration_ms").is_none(), "{empty:#}");
    assert!(out.report.findings.is_empty(), "{:#?}", out.report.findings);
}

#[test]
fn named_checks_keep_their_stage_order() {
    let repo = Repo::new();
    staged(&repo, "", FAST_AND_SLOW);
    let out = repo.run_named(Trigger::Commit, &["test", "lint"]);
    assert!(repo.log("rec").is_empty());
    assert_eq!(check(&out.report, "test").status, CheckStatus::Skipped);
    assert_eq!(rules(&out.report, "test"), ["stage-blocked"]);
    let value = report_json(&out);
    assert_eq!(stage(&value, "static")["checks"], json!(["lint"]));
}

const SLOW_THEN_RECORD: &str = "  slow:
    run: \"{slow}\"
    stage: static
  test:
    run: \"{rec}\"
    stage: test
";

#[test]
fn by_default_every_stage_starts_past_the_budget() {
    let repo = Repo::new();
    staged(
        &repo,
        "triggers:\n  commit: { budget: { duration: 2s } }\n",
        SLOW_THEN_RECORD,
    );
    let out = repo.run();
    assert_eq!(repo.log("rec").len(), 1);
    assert_eq!(run_rules(&out.report), ["budget"]);
    assert_eq!(out.exit_code(), 0);
}

#[test]
fn budgets_stages_skip_skips_a_stage_that_would_start_past_the_budget() {
    let repo = Repo::new();
    staged(
        &repo,
        "triggers:\n  commit: { budget: { duration: 2s } }\nbudgets: { stages: skip }\n",
        SLOW_THEN_RECORD,
    );
    let out = repo.run();
    assert!(repo.log("rec").is_empty());
    assert_eq!(out.report.status, RunStatus::Fail);
    assert_eq!(out.exit_code(), 1);
    assert_eq!(check(&out.report, "test").status, CheckStatus::Skipped);
    assert_eq!(rules(&out.report, "test"), ["stage-budget-skipped"]);
    assert_eq!(
        finding(&out.report, "stage-budget-skipped").severity,
        Severity::Info
    );
    let f = finding(&out.report, "stage-budget");
    assert_eq!((f.check.as_deref(), f.severity), (None, Severity::Error));
    assert!(
        f.message.starts_with("not run: stage test would start at "),
        "{}",
        f.message
    );
    assert!(
        f.message
            .contains("past the commit trigger's budget of 2.000s: test"),
        "{}",
        f.message
    );
    assert!(f.message.contains("raise"), "{}", f.message);
    assert!(run_rules(&out.report).contains(&"budget"));
    assert_eq!(out.report.next_action.as_deref(), Some("garita run test"));
    assert_eq!(
        out.report.next_action_reason.as_deref(),
        Some("1 check skipped past the trigger's budget")
    );
    let value = report_json(&out);
    assert_eq!(stage(&value, "static")["status"], "pass");
    let skipped = stage(&value, "test");
    assert_eq!(skipped["status"], "skipped");
    assert_eq!(skipped["skipped_by"], "stage-budget");
}

#[test]
fn a_budget_skip_of_advisory_checks_only_warns() {
    let repo = Repo::new();
    staged(
        &repo,
        "triggers:\n  commit: { budget: { duration: 2s } }\nbudgets: { stages: skip }\n",
        "  slow:\n    run: \"{slow}\"\n    stage: static\n  test:\n    run: \"{rec}\"\n    stage: test\n    advisory: true\n",
    );
    let out = repo.run();
    assert!(repo.log("rec").is_empty());
    assert_eq!(
        finding(&out.report, "stage-budget").severity,
        Severity::Warning
    );
    assert_eq!(out.report.status, RunStatus::Warn);
}

#[test]
fn a_named_rerun_starts_its_stages_afresh() {
    let repo = Repo::new();
    staged_sleeping(
        &repo,
        "triggers:\n  commit: { budget: { duration: 5s } }\nbudgets: { stages: skip }\n",
        SLOW_THEN_RECORD,
        "6",
    );
    repo.run();
    let out = repo.run_named(Trigger::Commit, &["test"]);
    assert_eq!(repo.log("rec").len(), 1);
    assert_eq!(out.report.status, RunStatus::Pass);
}

#[test]
fn without_stages_nothing_in_the_report_changes() {
    let repo = Repo::new();
    let ok = repo.tool("ok", "exit 0");
    repo.config(&format!(
        "schema_version: 1\nchecks:\n  a:\n    run: {ok}\n"
    ));
    let value = report_json(&repo.run());
    assert!(value.get("stages").is_none(), "{value:#}");
    assert!(value["checks"][0].get("stage").is_none(), "{value:#}");
}

#[test]
fn a_skipped_check_is_not_its_last_run_for_demotion() {
    let repo = Repo::new();
    let delay = repo.base().join("delay");
    fs::write(&delay, "0.4").unwrap();
    let sleepy = repo.tool("sleepy", &format!("sleep \"$(cat '{}')\"", delay.display()));
    let flag = repo.base().join("flag");
    let gate = repo.tool(
        "gate",
        &format!("test -f '{}' && exit 1; exit 0", flag.display()),
    );
    repo.config(&format!(
        "schema_version: 1\nstages: [static, test]\nbudgets: {{ on_exceed: demote }}\nchecks:\n  \
         gate:\n    run: {gate}\n    stage: static\n  sleepy:\n    run: {sleepy}\n    \
         stage: test\n    budget: {{ duration: 150ms }}\n    on: [commit, ci]\n"
    ));
    repo.commit_all("base");
    let slow = repo.run();
    assert_eq!(check(&slow.report, "sleepy").status, CheckStatus::Warn);
    fs::write(&delay, "0").unwrap();
    fs::write(&flag, "").unwrap();
    let blocked = repo.run_named(Trigger::Commit, &["gate", "sleepy"]);
    assert_eq!(rules(&blocked.report, "sleepy"), ["stage-blocked"]);
    fs::remove_file(&flag).unwrap();
    let after = repo.run();
    assert_eq!(rules(&after.report, "sleepy"), ["demoted"]);
}

#[test]
fn a_required_check_skipped_by_a_stage_has_not_passed() {
    let repo = Repo::new();
    staged(
        &repo,
        "risk:\n  classes: [{ name: core, approvals: 0 }]\n",
        FAST_AND_SLOW,
    );
    repo.write("a.txt", "a\n");
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.write("b.txt", "b\n");
    repo.commit_all("change");
    let out = repo.run_at(Trigger::Push);
    let risk = out.report.risk.clone().flatten().expect("a class");
    assert_eq!(risk.met, Some(false));
    assert_eq!(risk.reached, None);
    let test = risk.required.iter().find(|r| r.check == "test").unwrap();
    assert_eq!(test.status, Some(CheckStatus::Skipped));
}

#[test]
fn a_native_check_in_a_blocked_stage_is_skipped_without_running_its_tool() {
    let repo = Repo::new();
    staged(
        &repo,
        "",
        "  lint:\n    run: \"{fail}\"\n    stage: static\n  records:\n    native: some-tool\n    stage: test\n",
    );
    let out = repo.run();
    assert_eq!(check(&out.report, "records").status, CheckStatus::Skipped);
    assert_eq!(rules(&out.report, "records"), ["stage-blocked"]);
    assert_eq!(out.report.status, RunStatus::Fail);
    assert_eq!(out.report.next_action.as_deref(), Some("garita run lint"));
}

/// `main` declares `base_top` above the staged checks and the class; `feature` swaps in
/// `head_top` and touches a file.
fn branched_staged(base_top: &str, head_top: &str, checks: &str) -> Repo {
    let repo = Repo::new();
    let policy = "risk:\n  classes: [{ name: core, approvals: 0 }]\n";
    staged(&repo, &format!("{policy}{base_top}"), checks);
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    staged(&repo, &format!("{policy}{head_top}"), checks);
    repo.write("b.txt", "b\n");
    repo.commit_all("change");
    repo
}

#[test]
fn a_head_cannot_turn_off_the_merge_base_budget_skip() {
    let budget = "triggers:\n  push: { budget: { duration: 2s } }\n";
    let repo = branched_staged(
        &format!("{budget}budgets: {{ stages: skip }}\n"),
        &format!("{budget}budgets: {{ stages: run }}\n"),
        SLOW_THEN_RECORD,
    );
    let out = repo.run_at(Trigger::Push);
    assert!(repo.log("rec").is_empty(), "the test stage did not start");
    assert_eq!(rules(&out.report, "test"), ["stage-budget-skipped"]);
    assert_eq!(out.report.status, RunStatus::Fail);
}

#[test]
fn a_head_cannot_turn_on_a_budget_skip_the_merge_base_lacks() {
    let budget = "triggers:\n  push: { budget: { duration: 2s } }\n";
    let repo = branched_staged(
        budget,
        &format!("{budget}budgets: {{ stages: skip }}\n"),
        SLOW_THEN_RECORD,
    );
    let out = repo.run_at(Trigger::Push);
    assert_eq!(repo.log("rec").len(), 1, "the test stage ran");
    assert_eq!(check(&out.report, "test").status, CheckStatus::Pass);
}

#[test]
fn a_required_check_that_examined_nothing_blocks_the_stages_after_it() {
    let repo = Repo::new();
    let oxlint = repo.tool(
        "oxlint",
        &crate::support::replay_body("oxlint@1.94.0/no-files-matched-allowed-json"),
    );
    let rec = repo.recorder("rec");
    repo.config(&format!(
        "schema_version: 1\nrisk:\n  classes: [{{ name: core, approvals: 0 }}]\n\
         stages: [static, test]\nchecks:\n  gate:\n    run: {oxlint} src\n    parser: oxlint\n    \
         stage: static\n  test:\n    run: {rec}\n    stage: test\n"
    ));
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.write("b.txt", "b\n");
    repo.commit_all("change");
    let out = repo.run_at(Trigger::Push);
    assert_eq!(check(&out.report, "gate").status, CheckStatus::Fail);
    assert_eq!(finding(&out.report, "no-op").severity, Severity::Error);
    assert!(repo.log("rec").is_empty());
    assert_eq!(rules(&out.report, "test"), ["stage-blocked"]);
    assert_eq!(
        finding(&out.report, "stage-blocked").message,
        "not run: stage static failed (gate)"
    );
}
