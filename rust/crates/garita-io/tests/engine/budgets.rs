use std::fs;

use garita_core::report::{CheckStatus, RunStatus, Severity, Trigger};

use crate::support::{Repo, check, finding, rules, run_rules};

/// A check that sleeps for as long as the `delay` file says.
fn sleeper(repo: &Repo, check_extra: &str, top_extra: &str) {
    let delay = repo.base().join("delay");
    fs::write(&delay, "0.4").unwrap();
    let tool = repo.tool("slow", &format!("sleep \"$(cat '{}')\"", delay.display()));
    repo.config(&format!(
        "schema_version: 1\n{top_extra}checks:\n  slow:\n    run: {tool}\n{check_extra}"
    ));
}

fn set_delay(repo: &Repo, seconds: &str) {
    fs::write(repo.base().join("delay"), seconds).unwrap();
}

#[test]
fn over_budget_with_warn_is_a_budget_warning() {
    let repo = Repo::new();
    sleeper(&repo, "    budget: { duration: 150ms }\n", "");
    let out = repo.run();
    let f = finding(&out.report, "budget");
    assert_eq!(f.severity, Severity::Warning);
    assert!(
        f.message.contains("over its budget of 150ms"),
        "{}",
        f.message
    );
    assert_eq!(out.exit_code(), 0);
}

#[test]
fn over_budget_with_fail_is_an_error() {
    let repo = Repo::new();
    sleeper(
        &repo,
        "    budget: { duration: 150ms }\n    on_exceed: fail\n",
        "",
    );
    let out = repo.run();
    assert_eq!(finding(&out.report, "budget").severity, Severity::Error);
    assert_eq!(out.exit_code(), 1);
}

#[test]
fn demote_reports_then_skips_until_a_fast_forced_run() {
    let repo = Repo::new();
    sleeper(
        &repo,
        "    budget: { duration: 150ms }\n    on: [commit, ci]\n",
        "budgets: { on_exceed: demote }\n",
    );
    let first = repo.run();
    assert_eq!(finding(&first.report, "budget").severity, Severity::Warning);
    assert_eq!(check(&first.report, "slow").status, CheckStatus::Warn);

    set_delay(&repo, "0");
    let second = repo.run();
    assert_eq!(check(&second.report, "slow").status, CheckStatus::Skipped);
    let f = finding(&second.report, "demoted");
    assert_eq!(f.severity, Severity::Info);
    assert!(f.message.contains("demoted to ci"), "{}", f.message);
    assert!(
        f.message.contains("over its budget of 150ms"),
        "{}",
        f.message
    );

    let third = repo.run();
    assert_eq!(check(&third.report, "slow").status, CheckStatus::Skipped);

    let forced = repo.run_named(Trigger::Commit, &["slow"]);
    assert_eq!(check(&forced.report, "slow").status, CheckStatus::Pass);
    assert!(rules(&forced.report, "slow").is_empty());

    let after = repo.run();
    assert_eq!(check(&after.report, "slow").status, CheckStatus::Pass);
}

#[test]
fn a_forced_run_ignores_demotion_and_the_on_list() {
    let repo = Repo::new();
    sleeper(&repo, "    budget: { duration: 150ms }\n    on: [ci]\n", "");
    assert!(repo.run().report.checks.is_empty());
    set_delay(&repo, "0");
    let forced = repo.run_named(Trigger::Commit, &["slow"]);
    assert_eq!(check(&forced.report, "slow").status, CheckStatus::Pass);
}

#[test]
fn demote_without_a_later_trigger_acts_as_warn() {
    let repo = Repo::new();
    sleeper(
        &repo,
        "    budget: { duration: 150ms }\n    on: [commit]\n    on_exceed: demote\n",
        "",
    );
    repo.run();
    set_delay(&repo, "0");
    let second = repo.run();
    assert_eq!(check(&second.report, "slow").status, CheckStatus::Pass);
}

#[test]
fn a_trigger_over_its_budget_is_a_garita_budget_finding() {
    let repo = Repo::new();
    sleeper(
        &repo,
        "",
        "triggers:\n  commit: { budget: { duration: 150ms } }\n",
    );
    let out = repo.run();
    let f = finding(&out.report, "budget");
    assert_eq!((f.check.as_deref(), f.severity), (None, Severity::Warning));
    assert!(f.message.contains("commit trigger"), "{}", f.message);
    assert_eq!(out.exit_code(), 0);
}

#[test]
fn a_trigger_over_budget_with_fail_blocks_and_reruns_the_trigger() {
    let repo = Repo::new();
    sleeper(
        &repo,
        "",
        "triggers:\n  commit: { budget: { duration: 150ms } }\nbudgets: { on_exceed: fail }\n",
    );
    let out = repo.run();
    assert_eq!(finding(&out.report, "budget").severity, Severity::Error);
    assert_eq!(out.exit_code(), 1);
    assert_eq!(out.report.next_action.as_deref(), Some("garita run"));
}

#[test]
fn a_trigger_over_budget_with_a_failing_check_reruns_a_command_that_runs() {
    let repo = Repo::new();
    let tool = repo.tool("bad", "exit 1");
    repo.config(&format!(
        "schema_version: 1\nbudgets: {{ on_exceed: fail }}\n\
         triggers:\n  commit: {{ budget: {{ duration: 1ms }} }}\nchecks:\n  a:\n    run: {tool}\n"
    ));
    let out = repo.run();
    let next = out.report.next_action.clone().unwrap_or_default();
    assert_eq!(next, "garita run");
    assert_eq!(
        out.report.next_action_reason.as_deref(),
        Some("2 errors: 1 in 1 check, 1 for the run")
    );
    let words: Vec<&str> = next.split_whitespace().collect();
    assert_eq!(words.get(..2), Some(&["garita", "run"][..]));
    let mut request = repo.request(Trigger::Commit);
    let mut rest = words.iter().skip(2);
    while let Some(word) = rest.next() {
        if *word == "--trigger" {
            let name = rest.next().copied().unwrap_or_default();
            request = repo.request(Trigger::from_name(name).unwrap());
        } else {
            request.checks.push((*word).to_string());
        }
    }
    let again = repo.run_request(&request);
    assert_ne!(
        again.report.status,
        RunStatus::NotRun,
        "{:#?}",
        again.report
    );
    assert_eq!(check(&again.report, "a").status, CheckStatus::Fail);
}

#[test]
fn a_slow_failing_check_is_not_demoted_and_keeps_gating() {
    let repo = Repo::new();
    let tool = repo.tool("slowfail", "sleep 0.4; exit 1");
    repo.config(&format!(
        "schema_version: 1\nbudgets: {{ on_exceed: demote }}\nchecks:\n  slow:\n    run: {tool}\n    \
         budget: {{ duration: 150ms }}\n    on: [commit, ci]\n"
    ));
    for _ in 0..2 {
        let out = repo.run();
        assert_eq!(out.exit_code(), 1);
        assert_eq!(check(&out.report, "slow").status, CheckStatus::Fail);
        assert!(rules(&out.report, "slow").contains(&"budget"));
        assert!(!rules(&out.report, "slow").contains(&"demoted"));
    }
}

#[test]
fn a_slow_passing_check_is_still_demoted() {
    let repo = Repo::new();
    sleeper(
        &repo,
        "    budget: { duration: 150ms }\n    on: [commit, ci]\n    on_exceed: demote\n",
        "",
    );
    assert_eq!(check(&repo.run().report, "slow").status, CheckStatus::Warn);
    let second = repo.run();
    assert_eq!(check(&second.report, "slow").status, CheckStatus::Skipped);
    assert!(rules(&second.report, "slow").contains(&"demoted"));
}

#[test]
fn a_check_that_timed_out_is_not_demoted_and_runs_again() {
    let repo = Repo::new();
    sleeper(
        &repo,
        "    budget: { duration: 100ms }\n    on: [commit, ci]\n    on_exceed: demote\n",
        "timeout: { factor: 2 }\n",
    );
    set_delay(&repo, "5");
    let first = repo.run();
    assert!(rules(&first.report, "slow").contains(&"crash"));
    let second = repo.run();
    assert_ne!(check(&second.report, "slow").status, CheckStatus::Skipped);
    assert!(rules(&second.report, "slow").contains(&"crash"));
    assert!(!rules(&second.report, "slow").contains(&"demoted"));
}

fn demoting(repo: &Repo, on: &str) {
    sleeper(
        repo,
        &format!("    budget: {{ duration: 150ms }}\n    on: [{on}]\n    on_exceed: demote\n"),
        "",
    );
}

/// Rewrites one field of the receipt `report` names.
fn forge(repo: &Repo, report: &garita_core::report::Report, field: &str, value: &str) {
    let path = repo.root().join(report.receipt.as_deref().unwrap());
    let mut json: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    json[field] = serde_json::Value::String(value.to_string());
    fs::write(&path, serde_json::to_string_pretty(&json).unwrap()).unwrap();
}

fn ignored(report: &garita_core::report::Report) -> &garita_core::report::Finding {
    let f = finding(report, "receipt-ignored");
    assert_eq!((f.severity, f.check.as_deref()), (Severity::Info, None));
    assert!(f.message.contains("`slow`"), "{}", f.message);
    f
}

#[test]
fn ci_has_no_later_trigger_so_it_never_demotes() {
    let repo = Repo::new();
    demoting(&repo, "commit, ci");
    repo.write("a.txt", "a\n");
    repo.commit_all("base");
    let first = repo.run_at(Trigger::Ci);
    assert_eq!(check(&first.report, "slow").status, CheckStatus::Warn);
    set_delay(&repo, "0");
    let second = repo.run_at(Trigger::Ci);
    assert_eq!(check(&second.report, "slow").status, CheckStatus::Pass);
    assert!(!rules(&second.report, "slow").contains(&"demoted"));
}

#[test]
fn a_receipt_git_tracks_does_not_demote() {
    let repo = Repo::new();
    demoting(&repo, "commit, ci");
    repo.write("a.txt", "a\n");
    repo.commit_all("base");
    let first = repo.run();
    assert_eq!(check(&first.report, "slow").status, CheckStatus::Warn);
    let receipt = first.report.receipt.clone().unwrap();
    repo.write(".gitignore", "");
    repo.commit_all("commit the receipt");
    assert!(!repo.git(&["ls-files", "--", &receipt]).is_empty());
    set_delay(&repo, "0");
    let second = repo.run();
    assert_eq!(check(&second.report, "slow").status, CheckStatus::Pass);
    let f = ignored(&second.report);
    assert_eq!(f.file.as_deref(), Some(receipt.as_str()));
    assert!(f.message.contains("git tracks it"), "{}", f.message);
}

#[test]
fn a_commit_receipt_naming_a_tree_not_in_the_repository_does_not_demote() {
    let repo = Repo::new();
    demoting(&repo, "commit, ci");
    repo.write("a.txt", "a\n");
    repo.commit_all("base");
    let first = repo.run();
    forge(&repo, &first.report, "tree", &"1".repeat(40));
    set_delay(&repo, "0");
    let second = repo.run();
    assert_eq!(check(&second.report, "slow").status, CheckStatus::Pass);
    assert!(
        ignored(&second.report)
            .message
            .contains("not in this repository")
    );
}

#[test]
fn a_commit_receipt_naming_a_commit_id_as_its_tree_does_not_demote() {
    let repo = Repo::new();
    demoting(&repo, "commit, ci");
    repo.write("a.txt", "a\n");
    repo.commit_all("base");
    let first = repo.run();
    let head = repo.git(&["rev-parse", "HEAD"]);
    forge(&repo, &first.report, "tree", head.trim());
    set_delay(&repo, "0");
    let second = repo.run();
    assert_eq!(check(&second.report, "slow").status, CheckStatus::Pass);
    ignored(&second.report);
}

#[test]
fn a_push_receipt_from_an_earlier_commit_still_demotes() {
    let repo = Repo::new();
    demoting(&repo, "push, ci");
    repo.write("a.txt", "a\n");
    repo.commit_all("base");
    let first = repo.run_at(Trigger::Push);
    assert_eq!(check(&first.report, "slow").status, CheckStatus::Warn);
    repo.write("a.txt", "b\n");
    repo.commit_all("next");
    set_delay(&repo, "0");
    let second = repo.run_at(Trigger::Push);
    assert_eq!(check(&second.report, "slow").status, CheckStatus::Skipped);
    assert!(!run_rules(&second.report).contains(&"receipt-ignored"));
}

#[test]
fn a_push_receipt_naming_a_commit_off_heads_history_does_not_demote() {
    let repo = Repo::new();
    demoting(&repo, "push, ci");
    repo.write("a.txt", "a\n");
    repo.commit_all("base");
    let first = repo.run_at(Trigger::Push);
    forge(&repo, &first.report, "commit", &repo.unrelated());
    set_delay(&repo, "0");
    let second = repo.run_at(Trigger::Push);
    assert_eq!(check(&second.report, "slow").status, CheckStatus::Pass);
    assert!(
        ignored(&second.report)
            .message
            .contains("not HEAD or an ancestor")
    );
}

#[test]
fn a_push_receipt_naming_a_commit_not_in_the_repository_does_not_demote() {
    let repo = Repo::new();
    demoting(&repo, "push, ci");
    repo.write("a.txt", "a\n");
    repo.commit_all("base");
    let first = repo.run_at(Trigger::Push);
    forge(&repo, &first.report, "commit", &"2".repeat(40));
    set_delay(&repo, "0");
    let second = repo.run_at(Trigger::Push);
    assert_eq!(check(&second.report, "slow").status, CheckStatus::Pass);
    assert!(
        ignored(&second.report)
            .message
            .contains("not in this repository")
    );
}
