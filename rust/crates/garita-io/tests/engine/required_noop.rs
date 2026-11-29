use garita_core::report::{CheckStatus, Report, RunStatus, Severity, Trigger};

use crate::support::{Repo, assert_contract, check, finding, replay_body, run_rules};

const ENFORCED: &str = "risk:\n  classes:\n    - { name: core }\n";
const OBSERVED: &str = "risk:\n  enforce: false\n  classes:\n    - { name: core }\n";
const NO_FILES: &str = "oxlint@1.94.0/no-files-matched-allowed-json";

fn oxlint(repo: &Repo) -> String {
    repo.tool("oxlint", &replay_body(NO_FILES))
}

/// A branch whose `ci` run has an oxlint `gate` that exits 0 having examined no file, beside
/// the checks in `rest`, under `policy`.
fn no_op_gate(policy: &str, rest: &str) -> Repo {
    let repo = Repo::new();
    let tool = oxlint(&repo);
    repo.config(&format!(
        "schema_version: 1\n{policy}checks:\n  gate:\n    run: {tool} src\n    parser: oxlint\n    on: [ci]\n{rest}"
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
