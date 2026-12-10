use std::fs;

use garita_core::report::{CheckStatus, Report, RunStatus, Severity, Trigger};

use crate::support::{Repo, assert_contract, check, finding, run_rules};

const OBSERVED: &str = "risk:\n  enforce: false\n  classes:\n    - { name: core }\n";
const ENFORCED: &str = "risk:\n  classes:\n    - { name: core }\n";

/// `main` declares `top` and a `gate` that runs `sh gate.sh` at `ci`; the `feature` branch makes
/// `gate.sh` run `script`.
fn gated(top: &str, script: &str) -> Repo {
    let repo = Repo::new();
    repo.config(&format!(
        "schema_version: 1\n{top}checks:\n  gate:\n    run: sh gate.sh\n    on: [ci]\n"
    ));
    repo.write("gate.sh", "exit 1\n");
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.write("gate.sh", script);
    repo.write("README.md", "head\n");
    repo.commit_all("head");
    repo
}

fn met(report: &Report) -> Option<bool> {
    report.risk.clone().unwrap().unwrap().met
}

fn risk_findings(report: &Report) -> Vec<&garita_core::report::Finding> {
    report
        .findings
        .iter()
        .filter(|f| f.rule == "risk")
        .collect()
}

fn assert_one_info_finding(repo: &Repo, report: &Report, listed: &str) {
    let found = risk_findings(report);
    assert_eq!(found.len(), 1, "{report:#?}");
    let f = finding(report, "risk");
    assert_eq!(f.severity, Severity::Info);
    assert_eq!(f.check, None);
    assert!(f.message.contains("`core`"), "{}", f.message);
    assert!(f.message.contains(listed), "{}", f.message);
    assert!(run_rules(report).contains(&"risk"));
    let receipt = repo.receipt_of(report);
    assert_eq!(receipt.report.findings, report.findings);
}

#[test]
fn an_observed_class_whose_required_check_fails_reports_a_risk_finding() {
    let repo = gated(OBSERVED, "exit 1\n");
    let out = repo.run_at(Trigger::Ci);
    assert_eq!(met(&out.report), Some(false));
    assert_one_info_finding(&repo, &out.report, "`gate` (fail)");
    assert_eq!(out.report.status, RunStatus::Fail);
    assert_eq!(out.report.exit_code(), 1);
}

#[test]
fn an_observed_class_whose_required_check_crashes_reports_a_risk_finding() {
    let repo = gated(&format!("{OBSERVED}on_crash: warn\n"), "kill -9 $$\n");
    let out = repo.run_at(Trigger::Ci);
    assert_eq!(finding(&out.report, "crash").severity, Severity::Warning);
    assert_eq!(met(&out.report), Some(false));
    assert_one_info_finding(&repo, &out.report, "`gate` (fail)");
    assert_eq!(out.report.status, RunStatus::Warn);
    assert_eq!(out.report.exit_code(), 0);
}

#[test]
fn an_observed_class_whose_required_check_is_not_run_reports_a_risk_finding() {
    let repo = Repo::new();
    repo.config(&format!(
        "schema_version: 1\n{OBSERVED}checks:\n  gate:\n    run: /nonexistent/garita-tool\n    on: [ci]\n"
    ));
    repo.write("README.md", "r\n");
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.write("README.md", "s\n");
    repo.commit_all("head");
    let out = repo.run_at(Trigger::Ci);
    assert_eq!(check(&out.report, "gate").status, CheckStatus::NotRun);
    assert_eq!(met(&out.report), Some(false));
    assert_one_info_finding(&repo, &out.report, "`gate` (not-run)");
    assert_eq!(out.report.status, RunStatus::NotRun);
    assert_eq!(out.report.exit_code(), 2);
}

#[test]
fn an_enforced_class_whose_required_check_fails_reports_a_risk_error_on_it() {
    let repo = gated(ENFORCED, "exit 1\n");
    let out = repo.run_at(Trigger::Ci);
    assert_eq!(met(&out.report), Some(false));
    let found = risk_findings(&out.report);
    assert_eq!(found.len(), 1, "{:#?}", out.report);
    assert_eq!(found[0].severity, Severity::Error);
    assert_eq!(found[0].check.as_deref(), Some("gate"));
    assert_eq!(out.report.exit_code(), 1);
    assert_eq!(
        out.report.next_action.as_deref(),
        Some("garita run --trigger ci gate")
    );
}

#[test]
fn an_enforced_class_whose_required_check_crashes_under_a_warning_fails_the_run() {
    let repo = gated(&format!("{ENFORCED}on_crash: warn\n"), "kill -9 $$\n");
    let out = repo.run_at(Trigger::Ci);
    assert_eq!(met(&out.report), Some(false));
    assert_eq!(finding(&out.report, "risk").severity, Severity::Error);
    assert_eq!(out.report.status, RunStatus::Fail, "{:#?}", out.report);
}

#[test]
fn an_observed_class_that_meets_its_requirements_reports_no_risk_finding() {
    let repo = gated(OBSERVED, "exit 0\n");
    let out = repo.run_at(Trigger::Ci);
    assert_eq!(met(&out.report), Some(true));
    assert!(risk_findings(&out.report).is_empty(), "{:#?}", out.report);
    assert_eq!(out.report.status, RunStatus::Pass);
    assert_eq!(out.report.exit_code(), 0);
}

#[test]
fn an_observed_class_with_no_required_check_at_the_trigger_reports_no_risk_finding() {
    let repo = Repo::new();
    repo.config(&format!(
        "schema_version: 1\n{OBSERVED}checks:\n  gate:\n    run: sh gate.sh\n    on: [merge]\n  ok:\n    run: sh gate.sh\n    on: [ci]\n    advisory: true\n"
    ));
    repo.write("gate.sh", "exit 1\n");
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.write("gate.sh", "exit 1\n# edited\n");
    repo.commit_all("head");
    let out = repo.run_at(Trigger::Ci);
    assert_eq!(met(&out.report), None);
    assert!(risk_findings(&out.report).is_empty(), "{:#?}", out.report);
}

#[test]
fn an_observed_class_with_a_required_check_left_unrun_reports_no_risk_finding() {
    let repo = Repo::new();
    repo.config(&format!(
        "schema_version: 1\n{OBSERVED}checks:\n  gate:\n    run: sh gate.sh\n    on: [ci]\n  ok:\n    run: sh ok.sh\n    on: [ci]\n"
    ));
    repo.write("gate.sh", "exit 1\n");
    repo.write("ok.sh", "exit 0\n");
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.write("ok.sh", "exit 0\n# head\n");
    repo.commit_all("head");
    let out = repo.run_named(Trigger::Ci, &["ok"]);
    assert_eq!(met(&out.report), None, "{:#?}", out.report);
    assert!(risk_findings(&out.report).is_empty(), "{:#?}", out.report);
}

#[test]
fn a_run_without_a_policy_reports_no_risk_finding() {
    let repo = gated("", "exit 1\n");
    let out = repo.run_at(Trigger::Ci);
    assert_eq!(out.report.risk, Some(None));
    assert!(risk_findings(&out.report).is_empty(), "{:#?}", out.report);
    assert_eq!(out.report.exit_code(), 1);
}

const GATE_SH: &str = "  gate:\n    run: sh gate.sh\n    on: [ci]\n";

fn cfg(policy: &str, top: &str, checks: &str) -> String {
    format!("schema_version: 1\n{policy}{top}checks:\n{checks}")
}

fn branched(
    base_cfg: &str,
    base_files: &[(&str, &str)],
    head_cfg: Option<&str>,
    head_files: &[(&str, &str)],
) -> Repo {
    let repo = Repo::new();
    repo.config(base_cfg);
    for (path, content) in base_files {
        repo.write(path, content);
    }
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    if let Some(config) = head_cfg {
        repo.config(config);
    }
    for (path, content) in head_files {
        repo.write(path, content);
    }
    repo.commit_all("head");
    repo
}

/// The same run with and without the policy: the `risk` finding is the only difference, in the
/// report and in the receipt.
fn assert_inert(repo: &Repo, observed: &Report, plain: &Report) {
    assert_eq!(observed.status, plain.status);
    assert_eq!(observed.blocking, plain.blocking);
    assert_eq!(observed.exit_code(), plain.exit_code());
    assert_eq!(observed.next_action, plain.next_action);
    assert_eq!(observed.next_action_argv, plain.next_action_argv);
    assert_eq!(observed.next_action_reason, plain.next_action_reason);
    assert_eq!(observed.error, plain.error);
    let rest: Vec<&str> = observed
        .findings
        .iter()
        .filter(|f| f.rule != "risk")
        .map(|f| f.rule.as_str())
        .collect();
    let plain_rules: Vec<&str> = plain.findings.iter().map(|f| f.rule.as_str()).collect();
    assert_eq!(rest, plain_rules);
    assert_contract(observed);
    assert_eq!(repo.receipt_of(observed).report, *observed);
}

fn pair(
    top: &str,
    checks: &str,
    base: &[(&str, &str)],
    head: &[(&str, &str)],
) -> (Repo, Report, Report) {
    let observed = branched(&cfg(OBSERVED, top, checks), base, None, head);
    let report = observed.run_at(Trigger::Ci).report;
    let plain = branched(&cfg("", top, checks), base, None, head);
    let plain_report = plain.run_at(Trigger::Ci).report;
    (observed, report, plain_report)
}

#[test]
fn a_required_check_killed_at_its_timeout_reports_a_risk_finding() {
    let top = "on_crash: warn\ntimeout: { factor: 1 }\ntriggers:\n  ci: { budget: { duration: 300ms } }\nbudgets: { on_exceed: warn }\n";
    let (repo, observed, plain) = pair(
        top,
        GATE_SH,
        &[("gate.sh", "exit 1\n")],
        &[("gate.sh", "exec sleep 5\n")],
    );
    let found = risk_findings(&observed);
    assert_eq!(found.len(), 1, "{:#?}", observed.findings);
    assert!(
        found[0].message.contains("`gate` (fail)"),
        "{}",
        found[0].message
    );
    assert_eq!(observed.exit_code(), 0);
    assert_inert(&repo, &observed, &plain);
}

#[test]
fn a_partitioned_required_check_with_one_crashed_unit_reports_a_risk_finding() {
    let gate = "  gate:\n    run: sh run.sh\n    on: [ci]\n    partition: { by: dir, roots: ['packages/*'] }\n";
    let (repo, observed, plain) = pair(
        "on_crash: warn\n",
        gate,
        &[
            ("packages/a/run.sh", "exit 1\n"),
            ("packages/b/run.sh", "exit 1\n"),
        ],
        &[
            ("packages/a/run.sh", "exit 0\n"),
            ("packages/b/run.sh", "kill -9 $$\n"),
        ],
    );
    assert_eq!(check(&observed, "gate").status, CheckStatus::Warn);
    let found = risk_findings(&observed);
    assert_eq!(found.len(), 1, "{:#?}", observed.findings);
    assert!(
        found[0].message.contains("`gate` (fail)"),
        "{}",
        found[0].message
    );
    assert_inert(&repo, &observed, &plain);
}

#[test]
fn a_named_run_of_the_failing_required_check_lists_only_it() {
    let other = "  other:\n    run: sh other.sh\n    on: [ci]\n";
    let base = cfg(OBSERVED, "", &format!("{GATE_SH}{other}"));
    let repo = branched(
        &base,
        &[("gate.sh", "exit 1\n"), ("other.sh", "exit 0\n")],
        None,
        &[("gate.sh", "exit 1\n# h\n")],
    );
    let out = repo.run_named(Trigger::Ci, &["gate"]);
    let found = risk_findings(&out.report);
    assert_eq!(found.len(), 1, "{:#?}", out.report.findings);
    assert!(
        found[0].message.contains("`gate` (fail)"),
        "{}",
        found[0].message
    );
    assert!(
        !found[0].message.contains("`other`"),
        "{}",
        found[0].message
    );
    assert_eq!(out.report.exit_code(), 1);
}

#[test]
fn an_unreadable_base_policy_reports_no_risk_finding() {
    let broken = "schema_version: 1\nrisk:\n  classes: [{ name: core, requires: 1 }]\nchecks: {}\n";
    let head = cfg(OBSERVED, "", GATE_SH);
    let repo = branched(broken, &[], Some(&head), &[("gate.sh", "exit 1\n")]);
    let out = repo.run_at(Trigger::Ci).report;
    assert!(risk_findings(&out).is_empty(), "{:#?}", out.findings);
    assert_eq!(out.exit_code(), 1);
}

#[test]
fn a_commit_run_with_no_base_ref_reports_no_risk_finding() {
    let repo = Repo::with_branch("work");
    repo.config(&format!(
        "schema_version: 1\n{OBSERVED}checks:\n  gate:\n    run: sh gate.sh\n    on: [commit]\n"
    ));
    repo.write("gate.sh", "exit 1\n");
    repo.stage(&[".garita/config.yaml", "gate.sh", ".gitignore"]);
    let out = repo.run().report;
    assert!(risk_findings(&out).is_empty(), "{:#?}", out.findings);
    assert_eq!(out.exit_code(), 1);
}

#[test]
fn a_required_check_skipped_for_want_of_a_file_is_not_named_beside_a_failure() {
    let gate = "  gate:\n    run: sh gate.sh {files}\n    on: [ci]\n    globs: ['src/**']\n  \
                lint:\n    run: sh gate.sh\n    on: [ci]\n";
    let top = "triggers:\n  ci: { scope: changed }\n";
    let repo = branched(
        &cfg(OBSERVED, top, gate),
        &[("gate.sh", "exit 1\n"), ("src/a", "a\n")],
        None,
        &[("README", "x\n")],
    );
    let out = repo.run_at(Trigger::Ci).report;
    assert_eq!(check(&out, "gate").status, CheckStatus::Skipped, "{out:#?}");
    assert_eq!(met(&out), Some(false));
    let found = risk_findings(&out);
    assert_eq!(found.len(), 1, "{:#?}", out.findings);
    assert!(
        found[0].message.ends_with("`lint` (fail)"),
        "{}",
        found[0].message
    );
    assert!(!found[0].message.contains("`gate`"), "{}", found[0].message);
    assert_eq!(out.exit_code(), 1);
}

#[test]
fn a_required_check_demoted_at_commit_is_left_to_its_later_trigger() {
    let repo = Repo::new();
    let delay = repo.base().join("delay");
    fs::write(&delay, "0.4").unwrap();
    let tool = repo.tool("slow", &format!("sleep \"$(cat '{}')\"", delay.display()));
    repo.config(&format!(
        "schema_version: 1\n{OBSERVED}budgets: {{ on_exceed: demote }}\nchecks:\n  slow:\n    run: {tool}\n    budget: {{ duration: 150ms }}\n    on: [commit, ci]\n"
    ));
    repo.write("a.txt", "a\n");
    repo.commit_all("base");
    repo.write("a.txt", "b\n");
    repo.stage(&["a.txt"]);
    assert_eq!(check(&repo.run().report, "slow").status, CheckStatus::Warn);
    fs::write(&delay, "0").unwrap();
    let second = repo.run().report;
    assert_eq!(check(&second, "slow").status, CheckStatus::Skipped);
    assert_eq!(met(&second), None);
    assert!(risk_findings(&second).is_empty(), "{:#?}", second.findings);
    assert_eq!(second.exit_code(), 0);
    assert_eq!(repo.receipt_of(&second).report.findings, second.findings);
}
