use garita_core::report::{CheckStatus, Report, RunStatus, Severity, Trigger};

use crate::support::{Repo, assert_contract, check, finding, recording, replay_body, run_rules};

const ENFORCED: &str = "risk:\n  classes:\n    - { name: core }\n";
const OBSERVED: &str = "risk:\n  enforce: false\n  classes:\n    - { name: core }\n";
const NO_FILES: &str = "oxlint@1.94.0/no-files-matched-allowed-json";

fn oxlint(repo: &Repo) -> String {
    repo.tool("oxlint", &replay_body(NO_FILES))
}

/// A branch whose `ci` run has an oxlint `gate` that exits 0 having examined no file, beside
/// the checks in `rest`, under `policy`.
fn no_op_gate(policy: &str, rest: &str) -> Repo {
    gate_running(policy, "oxlint", "src", &replay_body(NO_FILES), rest)
}

/// The same branch, with `gate` running `parser`'s tool as the shell `body`, given `args`.
fn gate_running(policy: &str, parser: &str, args: &str, body: &str, rest: &str) -> Repo {
    let repo = Repo::new();
    let tool = repo.tool(parser, body);
    repo.config(&format!(
        "schema_version: 1\n{policy}checks:\n  gate:\n    run: {tool} {args}\n    parser: {parser}\n    on: [ci]\n{rest}"
    ));
    repo.write("README.md", "r\n");
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.write("README.md", "s\n");
    repo.commit_all("head");
    repo
}

fn met(report: &Report) -> Option<bool> {
    report.risk.clone().unwrap().unwrap().met
}

fn reached(report: &Report) -> Option<u8> {
    report.risk.clone().unwrap().unwrap().reached
}

fn rules<'a>(report: &'a Report, rule: &str) -> Vec<&'a garita_core::report::Finding> {
    report.findings.iter().filter(|f| f.rule == rule).collect()
}

fn status_of(report: &Report, name: &str) -> Option<CheckStatus> {
    let risk = report.risk.clone().unwrap().unwrap();
    risk.required.iter().find(|r| r.check == name)?.status
}

fn assert_receipt_agrees(repo: &Repo, report: &Report) {
    assert_contract(report);
    assert_eq!(repo.receipt_of(report).report, *report);
}

#[test]
fn an_enforced_required_check_that_examined_nothing_fails_its_class() {
    let repo = no_op_gate(ENFORCED, "");
    let out = repo.run_at(Trigger::Ci);
    let r = &out.report;
    assert_eq!(check(r, "gate").status, CheckStatus::Fail, "{r:#?}");
    assert_eq!(finding(r, "no-op").severity, Severity::Error);
    assert_eq!(status_of(r, "gate"), Some(CheckStatus::Fail));
    assert_eq!(met(r), Some(false));
    assert_eq!(r.status, RunStatus::Fail);
    assert_eq!(out.exit_code(), 1);
    assert_receipt_agrees(&repo, r);
}

#[test]
fn an_observed_required_check_that_examined_nothing_leaves_the_class_unmet_without_failing_the_run()
{
    let repo = no_op_gate(OBSERVED, "");
    let out = repo.run_at(Trigger::Ci);
    let r = &out.report;
    assert_eq!(check(r, "gate").status, CheckStatus::Warn, "{r:#?}");
    assert_eq!(finding(r, "no-op").severity, Severity::Warning);
    assert_eq!(status_of(r, "gate"), Some(CheckStatus::Fail));
    assert_eq!(met(r), Some(false));
    let risk: Vec<_> = r.findings.iter().filter(|f| f.rule == "risk").collect();
    assert_eq!(risk.len(), 1, "{:#?}", r.findings);
    assert_eq!(risk[0].severity, Severity::Info);
    assert!(
        risk[0].message.contains("`gate` (fail)"),
        "{}",
        risk[0].message
    );
    assert_eq!(r.status, RunStatus::Warn);
    assert_eq!(out.exit_code(), 0);
    assert_receipt_agrees(&repo, r);
}

#[test]
fn a_no_op_in_a_check_the_class_does_not_require_keeps_its_warning() {
    let repo = Repo::new();
    let tool = oxlint(&repo);
    let ok = repo.tool("ok", "exit 0");
    repo.config(&format!(
        "schema_version: 1\n{ENFORCED}checks:\n  ok:\n    run: {ok}\n    on: [ci]\n"
    ));
    repo.write("README.md", "r\n");
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.config(&format!(
        "schema_version: 1\n{ENFORCED}checks:\n  ok:\n    run: {ok}\n    on: [ci]\n  extra:\n    run: {tool} src\n    parser: oxlint\n    on: [ci]\n"
    ));
    repo.commit_all("head");
    let out = repo.run_at(Trigger::Ci);
    let r = &out.report;
    assert_eq!(check(r, "extra").status, CheckStatus::Warn, "{r:#?}");
    assert_eq!(finding(r, "no-op").severity, Severity::Warning);
    assert_eq!(status_of(r, "extra"), None);
    assert_eq!(met(r), Some(true));
    assert_eq!(r.status, RunStatus::Warn);
    assert_eq!(out.exit_code(), 0);
    assert_receipt_agrees(&repo, r);
}

#[test]
fn a_no_op_without_a_policy_keeps_its_warning() {
    let repo = no_op_gate("", "");
    let out = repo.run_at(Trigger::Ci);
    let r = &out.report;
    assert_eq!(r.risk, Some(None));
    assert_eq!(check(r, "gate").status, CheckStatus::Warn, "{r:#?}");
    assert_eq!(finding(r, "no-op").severity, Severity::Warning);
    assert!(!run_rules(r).contains(&"risk"));
    assert_eq!(r.status, RunStatus::Warn);
    assert_eq!(out.exit_code(), 0);
    assert_receipt_agrees(&repo, r);
}

#[test]
fn a_required_exit_code_check_that_reports_no_count_stays_met() {
    for policy in [ENFORCED, OBSERVED] {
        let repo = Repo::new();
        let gate = repo.tool("gate", "exit 0");
        repo.config(&format!(
            "schema_version: 1\n{policy}checks:\n  gate:\n    run: {gate}\n    on: [ci]\n"
        ));
        repo.write("README.md", "r\n");
        repo.commit_all("base");
        repo.git(&["switch", "-q", "-c", "feature"]);
        repo.write("README.md", "s\n");
        repo.commit_all("head");
        let out = repo.run_at(Trigger::Ci);
        let r = &out.report;
        assert!(check(r, "gate").examined.is_empty(), "{r:#?}");
        assert_eq!(check(r, "gate").status, CheckStatus::Pass);
        assert_eq!(status_of(r, "gate"), Some(CheckStatus::Pass));
        assert_eq!(met(r), Some(true));
        assert!(!run_rules(r).contains(&"no-op"));
        assert_eq!(r.status, RunStatus::Pass);
        assert_receipt_agrees(&repo, r);
    }
}

/// A required `lint` through turbo whose one task `b` ran and exited 0. With `log` its log is the
/// recorded no-files oxlint run; without, turbo wrote no execution record for it.
fn turbo_lint(policy: &str, log: bool, turbo_exit: i32) -> Repo {
    let repo = Repo::new();
    let (log_file, record, setup) = if log {
        (
            "\"packages/b/.turbo/lint.log\"",
            ",\"execution\":{\"exitCode\":0}",
            format!(
                "mkdir -p packages/b/.turbo\ncat '{}/stdout' > packages/b/.turbo/lint.log\n",
                recording(NO_FILES).display()
            ),
        )
    } else {
        ("null", "", String::new())
    };
    let task = format!(
        "{{\"taskId\":\"b#lint\",\"task\":\"lint\",\"package\":\"b\",\"directory\":\"packages/b\",\"logFile\":{log_file},\"cache\":{{\"status\":\"MISS\"}}{record}}}"
    );
    let body = format!(
        "mkdir -p .turbo/runs\n{setup}printf '%s' '{{\"tasks\":[{task}]}}' > .turbo/runs/L.json\nexit {turbo_exit}"
    );
    let tool = repo.tool("turbo", &body);
    repo.config(&format!(
        "schema_version: 1\n{policy}checks:\n  lint:\n    run: {tool} run lint\n    parser: oxlint\n    via: turbo\n    on: [ci]\n"
    ));
    repo.write("README.md", "r\n");
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.write("README.md", "s\n");
    repo.commit_all("head");
    repo
}

#[test]
fn an_enforced_turbo_task_with_no_execution_record_fails_the_check_and_the_run() {
    let repo = turbo_lint(ENFORCED, false, 0);
    let out = repo.run_at(Trigger::Ci);
    let r = &out.report;
    assert!(
        finding(r, "no-op")
            .message
            .contains("has no execution record"),
        "{r:#?}"
    );
    assert_eq!(finding(r, "no-op").severity, Severity::Error);
    assert_eq!(check(r, "lint").status, CheckStatus::Fail);
    assert_eq!(status_of(r, "lint"), Some(CheckStatus::Fail));
    assert_eq!(met(r), Some(false));
    assert_eq!(reached(r), None);
    assert_eq!(r.status, RunStatus::Fail);
    assert_eq!(out.exit_code(), 1);
    assert_receipt_agrees(&repo, r);
}

#[test]
fn an_observed_turbo_task_with_no_execution_record_keeps_its_warning() {
    let repo = turbo_lint(OBSERVED, false, 0);
    let out = repo.run_at(Trigger::Ci);
    let r = &out.report;
    assert_eq!(finding(r, "no-op").severity, Severity::Warning);
    assert_eq!(check(r, "lint").status, CheckStatus::Warn);
    assert_eq!(status_of(r, "lint"), Some(CheckStatus::Fail));
    assert_eq!(met(r), Some(false));
    assert_eq!(r.status, RunStatus::Warn);
    assert_eq!(out.exit_code(), 0);
    assert_receipt_agrees(&repo, r);
}

#[test]
fn a_turbo_task_with_no_execution_record_without_a_policy_keeps_its_warning() {
    let repo = turbo_lint("", false, 0);
    let out = repo.run_at(Trigger::Ci);
    let r = &out.report;
    assert_eq!(r.risk, Some(None));
    assert_eq!(finding(r, "no-op").severity, Severity::Warning);
    assert_eq!(r.status, RunStatus::Warn);
    assert_eq!(out.exit_code(), 0);
}

#[test]
fn an_enforced_turbo_no_op_does_not_hide_turbos_own_failure() {
    let repo = turbo_lint(ENFORCED, true, 1);
    let out = repo.run_at(Trigger::Ci);
    let r = &out.report;
    assert_eq!(finding(r, "no-op").severity, Severity::Error);
    let unrecognized = finding(r, "turbo/unrecognized-output");
    assert!(
        unrecognized.message.contains("exited with code 1"),
        "{}",
        unrecognized.message
    );
    assert_eq!(out.exit_code(), 1);
}

const CLEAN: &str = "oxlint@1.94.0/clean-json";

/// A branch whose `ci` run has an oxlint `gate` partitioned over `packages/a` and `packages/b`,
/// running the shell `a` in the first and `b` in the second, under `policy`.
fn partitioned_gate(policy: &str, a: &str, b: &str) -> Repo {
    let repo = Repo::new();
    let tool = repo.tool(
        "oxlint",
        &format!("case \"$PWD\" in\n*/packages/a) {a};;\n*) {b};;\nesac"),
    );
    repo.config(&format!(
        "schema_version: 1\n{policy}checks:\n  gate:\n    run: {tool} {{files}}\n    parser: oxlint\n    \
         partition: {{ by: dir, roots: ['packages/*'] }}\n    on: [ci]\n"
    ));
    repo.write("packages/a/x.ts", "x\n");
    repo.write("packages/b/y.ts", "y\n");
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.write("packages/a/x.ts", "z\n");
    repo.commit_all("head");
    repo
}

fn examined_sum(report: &Report, name: &str) -> u64 {
    check(report, name).examined.values().sum()
}

#[test]
fn one_empty_partition_does_not_fail_a_required_check_that_examined_something() {
    for policy in [ENFORCED, OBSERVED] {
        let repo = partitioned_gate(policy, &replay_body(CLEAN), &replay_body(NO_FILES));
        let out = repo.run_at(Trigger::Ci);
        let r = &out.report;
        assert!(examined_sum(r, "gate") > 0, "{r:#?}");
        assert!(rules(r, "no-op").is_empty(), "{r:#?}");
        let f = finding(r, "empty-unit");
        assert_eq!(f.severity, Severity::Warning);
        assert!(f.message.contains("in packages/b"), "{}", f.message);
        assert_eq!(check(r, "gate").status, CheckStatus::Warn);
        assert_eq!(status_of(r, "gate"), Some(CheckStatus::Warn));
        assert_eq!(met(r), Some(true));
        assert_eq!(reached(r), Some(0));
        assert!(!run_rules(r).contains(&"risk"), "{:#?}", r.findings);
        assert_eq!(r.status, RunStatus::Warn);
        assert_eq!(out.exit_code(), 0);
        assert_receipt_agrees(&repo, r);
    }
}

#[test]
fn a_required_check_whose_every_partition_examined_nothing_fails_its_class() {
    let repo = partitioned_gate(ENFORCED, &replay_body(NO_FILES), &replay_body(NO_FILES));
    let out = repo.run_at(Trigger::Ci);
    let r = &out.report;
    assert_eq!(examined_sum(r, "gate"), 0, "{r:#?}");
    let no_ops = rules(r, "no-op");
    assert_eq!(no_ops.len(), 2, "{r:#?}");
    assert!(no_ops.iter().all(|f| f.severity == Severity::Error));
    assert!(rules(r, "empty-unit").is_empty());
    assert_eq!(check(r, "gate").status, CheckStatus::Fail);
    assert_eq!(status_of(r, "gate"), Some(CheckStatus::Fail));
    assert_eq!(met(r), Some(false));
    assert_eq!(reached(r), None);
    assert_eq!(r.status, RunStatus::Fail);
    assert_eq!(out.exit_code(), 1);
    assert_receipt_agrees(&repo, r);
}

/// A required `lint` through turbo with tasks that exit 0: `a#lint`, whose log replays the
/// recording `a` or is empty, and with `b`, `b#lint`, which has no execution record.
fn turbo_two_tasks(policy: &str, parser: &str, a: Option<&str>) -> Repo {
    turbo_tasks(policy, parser, a, true)
}

fn turbo_tasks(policy: &str, parser: &str, a: Option<&str>, b: bool) -> Repo {
    let repo = Repo::new();
    let log = a.map_or_else(
        || ": > packages/a/.turbo/lint.log".to_string(),
        |case| {
            format!(
                "cat '{}/stdout' > packages/a/.turbo/lint.log",
                recording(case).display()
            )
        },
    );
    let a_task = "{\"taskId\":\"a#lint\",\"task\":\"lint\",\"package\":\"a\",\"directory\":\"packages/a\",\"logFile\":\"packages/a/.turbo/lint.log\",\"cache\":{\"status\":\"MISS\"},\"execution\":{\"exitCode\":0}}";
    let b_task = "{\"taskId\":\"b#lint\",\"task\":\"lint\",\"package\":\"b\",\"directory\":\"packages/b\",\"logFile\":null,\"cache\":{\"status\":\"MISS\"}}";
    let tasks = if b {
        format!("{a_task},{b_task}")
    } else {
        a_task.to_string()
    };
    let body = format!(
        "mkdir -p .turbo/runs packages/a/.turbo\n{log}\nprintf '%s' '{{\"tasks\":[{tasks}]}}' > .turbo/runs/L.json\nexit 0"
    );
    let tool = repo.tool("turbo", &body);
    repo.config(&format!(
        "schema_version: 1\n{policy}checks:\n  lint:\n    run: {tool} run lint\n    parser: {parser}\n    via: turbo\n    on: [ci]\n"
    ));
    repo.write("README.md", "r\n");
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.write("README.md", "s\n");
    repo.commit_all("head");
    repo
}

#[test]
fn a_turbo_task_with_no_execution_record_does_not_fail_a_check_that_examined_something() {
    for policy in [ENFORCED, OBSERVED] {
        let repo = turbo_two_tasks(policy, "oxlint", Some(CLEAN));
        let out = repo.run_at(Trigger::Ci);
        let r = &out.report;
        assert!(examined_sum(r, "lint") > 0, "{r:#?}");
        assert_uncounted_turbo_meets(r);
        assert_eq!(out.exit_code(), 0);
        assert_receipt_agrees(&repo, r);
    }
}

/// A required `lint` through turbo whose tasks all exit 0 and name no log file, as for tasks
/// that are not cached: `a#lint` and `c#lint` ran, and with `b`, `b#lint` has no execution record.
fn turbo_unlogged(policy: &str, b: bool) -> Repo {
    let repo = Repo::new();
    let ran = |pkg: &str| {
        format!(
            "{{\"taskId\":\"{pkg}#lint\",\"task\":\"lint\",\"package\":\"{pkg}\",\"directory\":\"packages/{pkg}\",\"logFile\":null,\"cache\":{{\"status\":\"MISS\"}},\"execution\":{{\"exitCode\":0}}}}"
        )
    };
    let b_task = "{\"taskId\":\"b#lint\",\"task\":\"lint\",\"package\":\"b\",\"directory\":\"packages/b\",\"logFile\":null,\"cache\":{\"status\":\"MISS\"}}";
    let tasks = if b {
        format!("{},{b_task}", ran("a"))
    } else {
        format!("{},{}", ran("a"), ran("c"))
    };
    let body = format!(
        "mkdir -p .turbo/runs\nprintf '%s' '{{\"tasks\":[{tasks}]}}' > .turbo/runs/L.json\nexit 0"
    );
    let tool = repo.tool("turbo", &body);
    repo.config(&format!(
        "schema_version: 1\n{policy}checks:\n  lint:\n    run: {tool} run lint\n    parser: oxlint\n    via: turbo\n    on: [ci]\n"
    ));
    repo.write("README.md", "r\n");
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.write("README.md", "s\n");
    repo.commit_all("head");
    repo
}

#[test]
fn a_turbo_check_whose_every_task_exited_zero_with_no_log_passes() {
    for policy in [ENFORCED, OBSERVED] {
        let repo = turbo_unlogged(policy, false);
        let out = repo.run_at(Trigger::Ci);
        let r = &out.report;
        assert!(r.findings.is_empty(), "{r:#?}");
        assert_eq!(check(r, "lint").status, CheckStatus::Pass);
        assert_eq!(status_of(r, "lint"), Some(CheckStatus::Pass));
        assert_eq!(met(r), Some(true));
        assert_eq!(r.status, RunStatus::Pass);
        assert_eq!(out.exit_code(), 0);
        assert_receipt_agrees(&repo, r);
    }
}

#[test]
fn a_turbo_task_that_ran_with_no_log_counts_beside_one_with_no_execution_record() {
    for policy in [ENFORCED, OBSERVED] {
        let repo = turbo_unlogged(policy, true);
        let out = repo.run_at(Trigger::Ci);
        let r = &out.report;
        assert!(check(r, "lint").examined.is_empty(), "{r:#?}");
        assert_uncounted_turbo_meets(r);
        assert_eq!(out.exit_code(), 0);
        assert_receipt_agrees(&repo, r);
    }
}

fn assert_uncounted_turbo_meets(r: &Report) {
    assert!(rules(r, "no-op").is_empty(), "{r:#?}");
    let f = finding(r, "empty-unit");
    assert!(f.message.contains("has no execution record"), "{r:#?}");
    assert_eq!(f.severity, Severity::Warning);
    assert_eq!(check(r, "lint").status, CheckStatus::Warn);
    assert_eq!(status_of(r, "lint"), Some(CheckStatus::Warn));
    assert_eq!(met(r), Some(true));
    assert_eq!(reached(r), Some(0));
    assert_eq!(r.status, RunStatus::Warn);
}

#[test]
fn a_turbo_task_whose_adapter_reports_no_count_is_not_a_check_that_examined_nothing() {
    for policy in [ENFORCED, OBSERVED] {
        let repo = turbo_two_tasks(policy, "tsc", None);
        let out = repo.run_at(Trigger::Ci);
        let r = &out.report;
        assert!(check(r, "lint").examined.is_empty(), "{r:#?}");
        assert_uncounted_turbo_meets(r);
        assert_eq!(out.exit_code(), 0);
        assert_receipt_agrees(&repo, r);
    }
}

#[test]
fn a_crashed_partition_beside_an_empty_one_is_a_check_that_examined_nothing() {
    let repo = partitioned_gate(ENFORCED, "kill -9 $$", &replay_body(NO_FILES));
    let out = repo.run_at(Trigger::Ci);
    let r = &out.report;
    assert_eq!(finding(r, "crash").severity, Severity::Error, "{r:#?}");
    assert_eq!(finding(r, "no-op").severity, Severity::Error);
    assert!(rules(r, "empty-unit").is_empty());
    assert_eq!(check(r, "gate").status, CheckStatus::Fail);
    assert_eq!(status_of(r, "gate"), Some(CheckStatus::Fail));
    assert_eq!(met(r), Some(false));
    assert_eq!(reached(r), None);
    assert_eq!(out.exit_code(), 1);
    assert_receipt_agrees(&repo, r);
}

#[test]
fn a_turbo_check_whose_every_task_examined_nothing_fails_its_class() {
    let repo = turbo_two_tasks(ENFORCED, "oxlint", Some(NO_FILES));
    let out = repo.run_at(Trigger::Ci);
    let r = &out.report;
    assert_eq!(examined_sum(r, "lint"), 0, "{r:#?}");
    let no_ops = rules(r, "no-op");
    assert_eq!(no_ops.len(), 2, "{r:#?}");
    assert!(no_ops.iter().all(|f| f.severity == Severity::Error));
    assert_eq!(check(r, "lint").status, CheckStatus::Fail);
    assert_eq!(met(r), Some(false));
    assert_eq!(reached(r), None);
    assert_eq!(out.exit_code(), 1);
    assert_receipt_agrees(&repo, r);
}

#[test]
fn a_silent_partition_beside_an_empty_one_is_a_check_that_examined_nothing() {
    for silent in ["exit 0", "echo hello"] {
        let repo = partitioned_gate(ENFORCED, silent, &replay_body(NO_FILES));
        let out = repo.run_at(Trigger::Ci);
        let r = &out.report;
        assert_eq!(examined_sum(r, "gate"), 0, "{r:#?}");
        assert_eq!(finding(r, "no-op").severity, Severity::Error, "{r:#?}");
        assert!(rules(r, "empty-unit").is_empty());
        assert_eq!(check(r, "gate").status, CheckStatus::Fail);
        assert_eq!(status_of(r, "gate"), Some(CheckStatus::Fail));
        assert_eq!(met(r), Some(false));
        assert_eq!(reached(r), None);
        assert_eq!(out.exit_code(), 1);
        assert_receipt_agrees(&repo, r);
    }
}

#[test]
fn an_empty_oxlint_log_beside_a_task_with_no_execution_record_meets_its_class() {
    for policy in [ENFORCED, OBSERVED] {
        let repo = turbo_two_tasks(policy, "oxlint", None);
        let out = repo.run_at(Trigger::Ci);
        let r = &out.report;
        assert!(check(r, "lint").examined.is_empty(), "{r:#?}");
        assert_eq!(rules(r, "empty-unit").len(), 1, "{r:#?}");
        assert_uncounted_turbo_meets(r);
        assert_eq!(out.exit_code(), 0);
        assert_receipt_agrees(&repo, r);
    }
}

/// A silent clean run reports no count, so it is neither a no-op nor an empty unit (RFC-1 §5).
fn assert_silent_passes(repo: &Repo, name: &str) {
    let out = repo.run_at(Trigger::Ci);
    let r = &out.report;
    assert!(check(r, name).examined.is_empty(), "{r:#?}");
    assert!(rules(r, "no-op").is_empty(), "{r:#?}");
    assert!(rules(r, "empty-unit").is_empty(), "{r:#?}");
    assert_eq!(check(r, name).status, CheckStatus::Pass);
    assert_eq!(status_of(r, name), Some(CheckStatus::Pass));
    assert_eq!(met(r), Some(true));
    assert_eq!(reached(r), Some(0));
    assert_eq!(r.status, RunStatus::Pass);
    assert_eq!(out.exit_code(), 0);
    assert_receipt_agrees(repo, r);
}

#[test]
fn a_required_oxlint_check_whose_every_partition_was_silent_meets_its_class() {
    assert_silent_passes(&partitioned_gate(ENFORCED, "exit 0", "echo hello"), "gate");
}

#[test]
fn a_required_oxlint_check_that_was_silent_meets_its_class() {
    assert_silent_passes(
        &gate_running(ENFORCED, "oxlint", "src", "exit 0", ""),
        "gate",
    );
}

#[test]
fn a_required_oxfmt_list_without_a_placeholder_that_was_silent_meets_its_class() {
    let repo = gate_running(ENFORCED, "oxfmt", "--list-different .", "exit 0", "");
    assert_silent_passes(&repo, "gate");
}

#[test]
fn a_required_turbo_check_whose_only_task_left_an_empty_oxlint_log_meets_its_class() {
    assert_silent_passes(&turbo_tasks(ENFORCED, "oxlint", None, false), "lint");
}

#[test]
fn a_silent_partition_beside_a_counted_one_passes_without_a_finding() {
    let repo = partitioned_gate(ENFORCED, "exit 0", &replay_body(CLEAN));
    let out = repo.run_at(Trigger::Ci);
    let r = &out.report;
    assert!(examined_sum(r, "gate") > 0, "{r:#?}");
    assert!(rules(r, "no-op").is_empty(), "{r:#?}");
    assert!(rules(r, "empty-unit").is_empty(), "{r:#?}");
    assert_eq!(check(r, "gate").status, CheckStatus::Pass);
    assert_eq!(met(r), Some(true));
    assert_eq!(out.exit_code(), 0);
    assert_receipt_agrees(&repo, r);
}
