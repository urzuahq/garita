use garita_core::report::{CheckStatus, Report, RunStatus, Severity, Trigger};

use crate::support::{Repo, assert_contract, check, finding};

const REQUIRES_0: &str = "risk:\n  classes:\n    - { name: core, approvals: 0 }\n";
const REQUIRES_1: &str = "risk:\n  classes:\n    - { name: core, approvals: 0, requires: 1 }\n";

fn printing(score: f64) -> String {
    format!(
        "printf '%s' '{{\"score\": {score}, \"decision\": \"x\", \"provider\": \"prov\", \"model\": \"mod\", \"latency_ms\": 5, \"reasons\": [\"why\"], \"more\": 1}}'"
    )
}

/// A branch whose `ci` run has a System 1 `scorer` running `body`, with `settings` added to its
/// entry, beside the checks in `rest`, under `policy`.
fn scored(policy: &str, body: &str, settings: &str, rest: &str) -> Repo {
    scored_in(Repo::new(), policy, body, settings, rest)
}

fn scored_in(repo: Repo, policy: &str, body: &str, settings: &str, rest: &str) -> Repo {
    let tool = repo.tool("scorer", body);
    repo.config(&format!(
        "schema_version: 1\n{policy}checks:\n  scorer:\n    run: {tool}\n    system: 1\n    threshold: 0.8\n    on: [ci]\n{settings}{rest}"
    ));
    repo.write("README.md", "r\n");
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.write("README.md", "s\n");
    repo.commit_all("head");
    repo
}

const ENFORCE: &str = "    observe: false\n";

fn required(report: &Report, name: &str) -> Option<(u8, Option<CheckStatus>)> {
    let risk = report.risk.clone().unwrap().unwrap();
    let r = risk.required.iter().find(|r| r.check == name)?;
    Some((r.system, r.status))
}

fn risk_of(report: &Report) -> (Option<bool>, Option<u8>) {
    let risk = report.risk.clone().unwrap().unwrap();
    (risk.met, risk.reached)
}

#[test]
fn an_observed_hold_is_info_and_never_blocks() {
    for policy in ["", REQUIRES_0] {
        let repo = scored(policy, &printing(0.95), "", "");
        let out = repo.run_at(Trigger::Ci);
        let r = &out.report;
        assert_eq!(check(r, "scorer").status, CheckStatus::Pass, "{r:#?}");
        let f = finding(r, "system1/observed");
        assert_eq!(f.severity, Severity::Info);
        for part in [
            "score 0.95",
            "threshold 0.8",
            "would be hold",
            "provider prov, model mod",
        ] {
            assert!(f.message.contains(part), "{}", f.message);
        }
        assert_eq!(r.status, RunStatus::Pass);
        assert_eq!(out.exit_code(), 0);
        assert_contract(r);
    }
}

#[test]
fn an_observed_check_is_not_required_even_where_the_class_requires_system_1() {
    let repo = Repo::new();
    let gate = repo.tool("gate", &printing(0.1));
    let enforced = format!(
        "  gate:\n    run: {gate}\n    system: 1\n    threshold: 0.8\n    observe: false\n    on: [ci]\n"
    );
    let repo = scored_in(repo, REQUIRES_1, &printing(0.95), "", &enforced);
    let out = repo.run_at(Trigger::Ci);
    let r = &out.report;
    assert_eq!(
        finding(r, "system1/observed").severity,
        Severity::Info,
        "{r:#?}"
    );
    assert_eq!(required(r, "scorer"), None);
    assert_eq!(required(r, "gate"), Some((1, Some(CheckStatus::Pass))));
    assert_eq!(risk_of(r), (Some(true), Some(1)));
    assert_eq!(out.exit_code(), 0);
}

#[test]
fn an_enforced_hold_blocks_where_the_class_requires_system_1() {
    let repo = scored(REQUIRES_1, &printing(0.8), ENFORCE, "");
    let out = repo.run_at(Trigger::Ci);
    let r = &out.report;
    assert_eq!(check(r, "scorer").status, CheckStatus::Fail, "{r:#?}");
    let f = finding(r, "system1/hold");
    assert_eq!(f.severity, Severity::Error);
    assert!(f.message.contains("the decision is hold"), "{}", f.message);
    assert_eq!(required(r, "scorer"), Some((1, Some(CheckStatus::Fail))));
    assert_eq!(risk_of(r), (Some(false), Some(0)));
    assert_eq!(r.status, RunStatus::Fail);
    assert_eq!(out.exit_code(), 1);
    assert_contract(r);
}

#[test]
fn an_enforced_score_below_the_threshold_meets_system_1() {
    let repo = scored(REQUIRES_1, &printing(0.79), ENFORCE, "");
    let out = repo.run_at(Trigger::Ci);
    let r = &out.report;
    assert_eq!(check(r, "scorer").status, CheckStatus::Pass, "{r:#?}");
    assert_eq!(finding(r, "system1/pass").severity, Severity::Info);
    assert_eq!(required(r, "scorer"), Some((1, Some(CheckStatus::Pass))));
    assert_eq!(risk_of(r), (Some(true), Some(1)));
    assert_eq!(out.exit_code(), 0);
}

#[test]
fn an_enforced_hold_is_a_warning_where_the_class_does_not_require_system_1() {
    for policy in ["", REQUIRES_0] {
        let repo = scored(policy, &printing(0.9), ENFORCE, "");
        let out = repo.run_at(Trigger::Ci);
        let r = &out.report;
        assert_eq!(check(r, "scorer").status, CheckStatus::Warn, "{r:#?}");
        assert_eq!(finding(r, "system1/hold").severity, Severity::Warning);
        if !policy.is_empty() {
            assert_eq!(required(r, "scorer"), None);
        }
        assert_eq!(r.status, RunStatus::Warn);
        assert_eq!(out.exit_code(), 0);
    }
}

#[test]
fn a_scorer_that_cannot_run_warns_when_observed() {
    for body in [
        "echo 'no key' >&2; exit 2",
        "printf 'not json'",
        "printf '{\"decision\": \"hold\"}'",
    ] {
        let repo = scored(REQUIRES_0, body, "", "");
        let out = repo.run_at(Trigger::Ci);
        let r = &out.report;
        assert_eq!(
            check(r, "scorer").status,
            CheckStatus::Warn,
            "{body}: {r:#?}"
        );
        assert_eq!(finding(r, "crash").severity, Severity::Warning);
        assert_eq!(out.exit_code(), 0, "{body}");
    }
}

#[test]
fn a_required_scorer_that_cannot_run_fails_its_class() {
    for body in ["echo 'no key' >&2; exit 2", "printf 'not json'", "exit 7"] {
        let repo = scored(REQUIRES_1, body, ENFORCE, "");
        let out = repo.run_at(Trigger::Ci);
        let r = &out.report;
        assert_eq!(
            check(r, "scorer").status,
            CheckStatus::Fail,
            "{body}: {r:#?}"
        );
        let f = finding(r, "crash");
        assert_eq!(f.severity, Severity::Error);
        assert!(f.message.contains("gave no verdict"), "{}", f.message);
        assert_eq!(required(r, "scorer"), Some((1, Some(CheckStatus::Fail))));
        assert_eq!(risk_of(r).0, Some(false));
        assert_eq!(out.exit_code(), 1, "{body}");
    }
}

#[test]
fn a_push_run_without_a_system_1_verdict_does_not_meet_a_class_that_requires_it() {
    let repo = Repo::new();
    let lint = repo.tool("lint", "true");
    let rest = format!("  lint:\n    run: {lint}\n    on: [push, ci]\n");
    let repo = scored_in(repo, REQUIRES_1, &printing(0.1), ENFORCE, &rest);
    let out = repo.run_at(Trigger::Push);
    let r = &out.report;
    assert_eq!(
        required(r, "lint"),
        Some((0, Some(CheckStatus::Pass))),
        "{r:#?}"
    );
    assert_eq!(required(r, "scorer"), None);
    assert_eq!(risk_of(r), (Some(false), Some(0)));
    let observed = REQUIRES_1.replace("risk:\n", "risk:\n  enforce: false\n");
    let repo = Repo::new();
    let lint = repo.tool("lint", "true");
    let rest = format!("  lint:\n    run: {lint}\n    on: [push, ci]\n");
    let repo = scored_in(repo, &observed, &printing(0.1), ENFORCE, &rest);
    let r = &repo.run_at(Trigger::Push).report;
    let f = finding(r, "risk");
    assert_eq!(f.severity, Severity::Info);
    assert!(
        f.message.contains("no required check reached system 1"),
        "{}",
        f.message
    );
}

#[test]
fn a_ci_run_whose_base_requires_the_scorer_only_at_merge_does_not_meet_system_1() {
    let repo = Repo::new();
    let lint = repo.tool("lint", "true");
    let scorer = repo.tool("scorer", &printing(0.1));
    repo.config(&format!(
        "schema_version: 1\n{REQUIRES_1}checks:\n  lint:\n    run: {lint}\n    on: [ci]\n  scorer:\n    run: {scorer}\n    system: 1\n    threshold: 0.8\n    on: [merge]\n{ENFORCE}"
    ));
    repo.write("README.md", "r\n");
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.write("README.md", "s\n");
    repo.commit_all("head");
    let out = repo.run_at(Trigger::Ci);
    let r = &out.report;
    assert_eq!(
        required(r, "lint"),
        Some((0, Some(CheckStatus::Pass))),
        "{r:#?}"
    );
    assert_eq!(required(r, "scorer"), None);
    let risk = r.risk.clone().unwrap().unwrap();
    assert_eq!(risk.requires, Some(1));
    assert_eq!((risk.met, risk.reached), (Some(false), Some(0)));
}

#[test]
fn an_observed_check_over_budget_warns_under_on_exceed_fail() {
    let budget = "    budget: { duration: 150ms }\n    on_exceed: fail\n";
    let body = format!("sleep 0.4; {}", printing(0.1));
    for (settings, severity) in [
        (budget.to_string(), Severity::Warning),
        (format!("{budget}{ENFORCE}"), Severity::Error),
    ] {
        let repo = scored(REQUIRES_0, &body, &settings, "");
        let out = repo.run_at(Trigger::Ci);
        let r = &out.report;
        assert_eq!(
            finding(r, "budget").severity,
            severity,
            "{settings}: {r:#?}"
        );
        if severity == Severity::Warning {
            assert_eq!(check(r, "scorer").status, CheckStatus::Warn);
            assert_eq!(out.exit_code(), 0);
        }
    }
}
