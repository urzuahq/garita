use garita_core::report::{CheckStatus, Report, RunStatus, Severity, Trigger};

use crate::support::{Repo, check, finding, run_rules};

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

fn assert_one_info_finding(repo: &Repo, report: &Report) {
    let found = risk_findings(report);
    assert_eq!(found.len(), 1, "{report:#?}");
    let f = finding(report, "risk");
    assert_eq!(f.severity, Severity::Info);
    assert_eq!(f.check, None);
    assert!(f.message.contains("`core`"), "{}", f.message);
    assert!(f.message.contains("`gate`"), "{}", f.message);
    assert!(run_rules(report).contains(&"risk"));
    let receipt = repo.receipt_of(report);
    assert_eq!(receipt.report.findings, report.findings);
}

#[test]
fn an_observed_class_whose_required_check_fails_reports_a_risk_finding() {
    let repo = gated(OBSERVED, "exit 1\n");
    let out = repo.run_at(Trigger::Ci);
    assert_eq!(met(&out.report), Some(false));
    assert_one_info_finding(&repo, &out.report);
    assert_eq!(out.report.status, RunStatus::Fail);
    assert_eq!(out.report.exit_code(), 1);
}

#[test]
fn an_observed_class_whose_required_check_crashes_reports_a_risk_finding() {
    let repo = gated(&format!("{OBSERVED}on_crash: warn\n"), "kill -9 $$\n");
    let out = repo.run_at(Trigger::Ci);
    assert_eq!(finding(&out.report, "crash").severity, Severity::Warning);
    assert_eq!(met(&out.report), Some(false));
    assert_one_info_finding(&repo, &out.report);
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
    assert_one_info_finding(&repo, &out.report);
    assert_eq!(out.report.status, RunStatus::NotRun);
    assert_eq!(out.report.exit_code(), 2);
}

#[test]
fn an_enforced_class_that_misses_a_requirement_reports_no_risk_finding() {
    let repo = gated(ENFORCED, "exit 1\n");
    let out = repo.run_at(Trigger::Ci);
    assert_eq!(met(&out.report), Some(false));
    assert!(risk_findings(&out.report).is_empty(), "{:#?}", out.report);
    assert_eq!(out.report.exit_code(), 1);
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
