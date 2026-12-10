use garita_core::report::{
    CheckStatus, Report, RequiredCheck, RiskSource, RunStatus, Severity, Trigger,
};

use crate::support::{Repo, check, finding, rules, run_rules};

const POLICY: &str = "risk:\n  classes:\n    - { name: core }\n";
const FROM_BASE: &str = "risk/check-from-base";

/// A config with `top` before `checks`, an `ok` check that passes and `rest` after it.
fn config(repo: &Repo, top: &str, rest: &str) -> String {
    let ok = repo.tool("ok", "exit 0");
    format!("schema_version: 1\n{top}checks:\n  ok:\n    run: {ok}\n{rest}")
}

/// A required `gate` that fails at `ci`, as `main` defines it.
fn failing_gate(repo: &Repo) -> String {
    let fail = repo.tool("fail", "exit 1");
    format!("  gate:\n    run: {fail}\n    on: [ci]\n")
}

/// `main` holds `base`; the checked-out `feature` branch holds `head`, committed.
fn branched(base: impl Fn(&Repo) -> String, head: impl Fn(&Repo) -> String) -> Repo {
    let repo = Repo::new();
    repo.config(&base(&repo));
    repo.write("README.md", "r\n");
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.config(&head(&repo));
    repo.commit_all("head");
    repo
}

fn base_gate(repo: &Repo) -> String {
    config(repo, POLICY, &failing_gate(repo))
}

fn names(report: &Report) -> Vec<&str> {
    let risk = report.risk.as_ref().unwrap().as_ref().unwrap();
    risk.required.iter().map(|r| r.check.as_str()).collect()
}

fn met(report: &Report) -> Option<bool> {
    report.risk.clone().unwrap().unwrap().met
}

/// The gate failed as `main` defines it, is required, and a finding says the head's was not used.
fn assert_base_gate_ran(report: &Report) {
    assert_eq!(
        check(report, "gate").status,
        CheckStatus::Fail,
        "{report:#?}"
    );
    assert_eq!(names(report), ["ok", "gate"]);
    assert_eq!(met(report), Some(false));
    assert_eq!(report.status, RunStatus::Fail);
    let f = finding(report, FROM_BASE);
    assert!(f.message.contains("`gate`"), "{}", f.message);
    assert_eq!(f.file.as_deref(), Some(".garita/config.yaml"));
}

#[test]
fn a_required_check_the_head_drops_still_runs_and_leaves_the_class_unmet() {
    let repo = branched(base_gate, |r| config(r, POLICY, ""));
    let out = repo.run_at(Trigger::Ci);
    assert_base_gate_ran(&out.report);
}

#[test]
fn garita_risk_lists_a_required_check_the_head_drops() {
    let repo = branched(base_gate, |r| config(r, POLICY, ""));
    let report = garita_io::engine::risk(&repo.root(), "0.1.0", None);
    let risk = report.risk.unwrap().unwrap();
    let gate = RequiredCheck {
        check: "gate".into(),
        system: 0,
        status: None,
        met_by: None,
    };
    assert!(risk.required.contains(&gate), "{risk:?}");
    assert_eq!(risk.met, None);
}

#[test]
fn a_required_check_whose_command_always_passes_on_the_head_runs_as_the_base_defines_it() {
    let repo = branched(base_gate, |r| {
        let ok = r.tool("ok", "exit 0");
        config(
            r,
            POLICY,
            &format!("  gate:\n    run: {ok}\n    on: [ci]\n"),
        )
    });
    assert_base_gate_ran(&repo.run_at(Trigger::Ci).report);
}

#[test]
fn a_required_check_made_advisory_on_the_head_is_still_required() {
    let repo = branched(base_gate, |r| {
        config(
            r,
            POLICY,
            &format!("{}    advisory: true\n", failing_gate(r)),
        )
    });
    assert_base_gate_ran(&repo.run_at(Trigger::Ci).report);
}

#[test]
fn a_required_check_the_head_takes_off_ci_still_runs_at_ci() {
    let repo = branched(base_gate, |r| {
        let gate = failing_gate(r).replace("on: [ci]", "on: [commit]");
        config(r, POLICY, &gate)
    });
    assert_base_gate_ran(&repo.run_at(Trigger::Ci).report);
}

/// Two warnings from oxlint, which a `min_severity` of `error` drops.
fn warning_lint(repo: &Repo, floor: &str) -> String {
    let diag = |rule: &str| {
        format!(
            "{{\"message\":\"m\",\"code\":\"eslint({rule})\",\"severity\":\"warning\",\
             \"filename\":\"a.ts\",\"labels\":[{{\"span\":{{\"line\":1,\"column\":1}}}}]}}"
        )
    };
    let report = format!(
        "{{\"diagnostics\":[{},{}],\"number_of_files\":1}}",
        diag("eqeqeq"),
        diag("no-var")
    );
    let tool = repo.tool("oxlint", &format!("printf '%s' '{report}'\nexit 0"));
    let lint = format!("  lint:\n    run: {tool}\n    parser: oxlint\n    on: [ci]\n{floor}");
    config(repo, POLICY, &lint)
}

#[test]
fn a_required_check_whose_min_severity_the_head_raises_keeps_the_base_floor() {
    let repo = branched(
        |r| warning_lint(r, ""),
        |r| warning_lint(r, "    min_severity: error\n"),
    );
    let out = repo.run_at(Trigger::Ci);
    assert_eq!(check(&out.report, "lint").status, CheckStatus::Warn);
    assert!(check(&out.report, "lint").suppressed.is_empty());
    assert!(run_rules(&out.report).contains(&FROM_BASE));
}

/// A `slow` check over its budget, which `budgets.on_exceed` makes an error or a warning.
fn slow(repo: &Repo, on_exceed: &str) -> String {
    let tool = repo.tool("slow", "sleep 0.3");
    let top = format!("{POLICY}budgets: {{ on_exceed: {on_exceed} }}\n");
    let rest = format!("  slow:\n    run: {tool}\n    budget: {{ duration: 50ms }}\n");
    config(repo, &top, &rest)
}

#[test]
fn a_required_check_keeps_the_top_level_keys_it_inherits_from_the_base() {
    let repo = branched(|r| slow(r, "fail"), |r| slow(r, "warn"));
    let out = repo.run_at(Trigger::Ci);
    assert_eq!(check(&out.report, "slow").status, CheckStatus::Fail);
    assert_eq!(met(&out.report), Some(false));
    let edited: Vec<&str> = out
        .report
        .findings
        .iter()
        .filter(|f| f.rule == FROM_BASE)
        .map(|f| f.message.as_str())
        .collect();
    assert!(edited.iter().any(|m| m.contains("`slow`")), "{edited:?}");
}

#[test]
fn without_a_policy_at_the_base_the_head_checks_run() {
    let repo = branched(
        |r| config(r, "", &failing_gate(r)),
        |r| config(r, POLICY, ""),
    );
    let out = repo.run_at(Trigger::Ci);
    assert_eq!(out.report.status, RunStatus::Pass);
    assert_eq!(out.report.risk, Some(None));
    assert!(out.report.checks.iter().all(|c| c.name != "gate"));
    assert!(!run_rules(&out.report).contains(&FROM_BASE));
}

#[test]
fn with_an_unreadable_base_policy_the_head_checks_run() {
    let broken = "risk:\n  classes: [{ name: core, requires: 1 }]\n";
    let repo = branched(
        |r| config(r, broken, &failing_gate(r)),
        |r| config(r, POLICY, ""),
    );
    let out = repo.run_at(Trigger::Ci);
    assert_eq!(out.report.status, RunStatus::Pass);
    let risk = out.report.risk.clone().unwrap().unwrap();
    assert_eq!(
        (risk.source, risk.class),
        (RiskSource::BaseUnreadable, None)
    );
    assert!(out.report.checks.iter().all(|c| c.name != "gate"));
    assert!(!run_rules(&out.report).contains(&FROM_BASE));
}

#[test]
fn a_check_only_on_the_head_runs_but_is_not_required() {
    let repo = branched(
        |r| config(r, POLICY, ""),
        |r| {
            let fail = r.tool("fail", "exit 1");
            config(r, POLICY, &format!("  extra:\n    run: {fail}\n"))
        },
    );
    let out = repo.run_at(Trigger::Ci);
    assert_eq!(check(&out.report, "extra").status, CheckStatus::Fail);
    assert_eq!(names(&out.report), ["ok"]);
    assert_eq!(met(&out.report), Some(true));
    assert!(!run_rules(&out.report).contains(&FROM_BASE));
}

#[test]
fn an_unchanged_required_check_gets_no_finding() {
    let repo = branched(base_gate, base_gate_again);
    let out = repo.run_at(Trigger::Ci);
    assert_eq!(names(&out.report), ["ok", "gate"]);
    assert!(!run_rules(&out.report).contains(&FROM_BASE));
}

#[test]
fn a_required_check_renamed_on_the_head_is_required_by_its_base_name() {
    let repo = branched(base_gate, |r| {
        let ok = r.tool("ok", "exit 0");
        config(
            r,
            POLICY,
            &format!("  renamed:\n    run: {ok}\n    on: [ci]\n"),
        )
    });
    let out = repo.run_at(Trigger::Ci);
    assert_base_gate_ran(&out.report);
    assert_eq!(check(&out.report, "renamed").status, CheckStatus::Pass);
}

#[test]
fn a_named_run_uses_the_base_definition_of_a_required_check() {
    let repo = branched(base_gate, |r| {
        let ok = r.tool("ok", "exit 0");
        config(
            r,
            POLICY,
            &format!("  gate:\n    run: {ok}\n    on: [ci]\n"),
        )
    });
    let out = repo.run_named(Trigger::Ci, &["gate"]);
    assert_eq!(check(&out.report, "gate").status, CheckStatus::Fail);
    assert_eq!(names(&out.report), ["ok", "gate"]);
    assert_eq!(met(&out.report), Some(false));
}

#[test]
fn at_commit_without_a_base_ref_a_staged_edit_to_a_required_check_runs_as_head_defines_it() {
    let repo = Repo::new();
    let fail = repo.tool("fail", "exit 1");
    let ok = repo.tool("ok", "exit 0");
    repo.config(&config(
        &repo,
        POLICY,
        &format!("  gate:\n    run: {fail}\n"),
    ));
    repo.commit_all("base");
    repo.config(&config(&repo, POLICY, &format!("  gate:\n    run: {ok}\n")));
    repo.stage(&[".garita/config.yaml"]);
    let out = repo.run();
    assert_eq!(check(&out.report, "gate").status, CheckStatus::Fail);
    assert_eq!(names(&out.report), ["ok", "gate"]);
    assert!(run_rules(&out.report).contains(&FROM_BASE));
}

#[test]
fn at_commit_on_a_branch_a_committed_edit_does_not_define_a_required_check() {
    let repo = branched(
        |r| {
            config(
                r,
                POLICY,
                &failing_gate(r).replace("on: [ci]", "on: [commit]"),
            )
        },
        |r| config(r, POLICY, ""),
    );
    repo.write("src/b.rs", "b\n");
    repo.stage(&["src/b.rs"]);
    let out = repo.run();
    assert_eq!(check(&out.report, "gate").status, CheckStatus::Fail);
    assert_eq!(met(&out.report), Some(false));
}

#[test]
fn a_named_run_that_leaves_out_a_required_check_has_no_answer() {
    let repo = branched(base_gate, base_gate_again);
    let out = repo.run_named(Trigger::Ci, &["ok"]);
    let risk = out.report.risk.clone().unwrap().unwrap();
    let gate = risk.required.iter().find(|r| r.check == "gate").unwrap();
    assert_eq!(gate.status, None);
    assert_eq!((risk.met, risk.reached), (None, None));
}

#[test]
fn a_named_run_with_an_unknown_name_has_no_answer() {
    let repo = branched(base_gate, |r| config(r, POLICY, ""));
    let out = repo.run_named(Trigger::Ci, &["ok", "nope"]);
    assert_eq!(out.report.status, RunStatus::NotRun);
    assert_eq!(names(&out.report), ["ok", "gate"]);
    assert_eq!(met(&out.report), None);
}

#[test]
fn a_failed_required_check_leaves_the_class_unmet_though_another_did_not_run() {
    let repo = branched(base_gate, |r| {
        config(
            r,
            POLICY,
            &format!("{}    advisory: true\n", failing_gate(r)),
        )
    });
    let out = repo.run_named(Trigger::Ci, &["gate"]);
    assert_eq!(check(&out.report, "gate").status, CheckStatus::Fail);
    assert_eq!(met(&out.report), Some(false));
}

#[test]
fn a_run_that_stops_before_any_check_has_no_answer_and_no_base_finding() {
    let repo = branched(base_gate, |r| {
        config(r, &format!("requires: '>=99.0.0'\n{POLICY}"), "")
    });
    let out = repo.run_at(Trigger::Ci);
    assert_eq!(out.report.status, RunStatus::NotRun);
    assert_eq!(names(&out.report), ["ok", "gate"]);
    assert_eq!(met(&out.report), None);
    assert!(!run_rules(&out.report).contains(&FROM_BASE));
}

/// A `gate` over `src/**` that fails only when it is given `src/b.rs`, which the change leaves.
fn cross_file(repo: &Repo, top: &str) -> String {
    let lint = repo.tool(
        "lint",
        "for f in \"$@\"; do [ \"$f\" = src/b.rs ] && exit 1; done; exit 0",
    );
    let gate = format!("  gate:\n    run: {lint} {{files}}\n    globs: ['src/**']\n    on: [ci]\n");
    config(repo, &format!("{top}{POLICY}"), &gate)
}

#[test]
fn a_head_that_narrows_the_trigger_scope_does_not_narrow_a_required_check() {
    let repo = Repo::new();
    repo.config(&cross_file(&repo, ""));
    repo.write("src/a.rs", "a\n");
    repo.write("src/b.rs", "uses a\n");
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.config(&cross_file(&repo, "triggers:\n  ci: { scope: changed }\n"));
    repo.write("src/a.rs", "a2\n");
    repo.commit_all("head");
    let out = repo.run_at(Trigger::Ci);
    assert_eq!(check(&out.report, "gate").status, CheckStatus::Fail);
    assert_eq!(met(&out.report), Some(false));
    assert!(run_rules(&out.report).contains(&FROM_BASE));
}

#[test]
fn a_partitioned_required_check_with_no_directory_left_is_skipped_not_passed() {
    let repo = Repo::new();
    let fail = repo.tool("fail", "exit 1");
    let gate = format!(
        "  gate:\n    run: {fail}\n    on: [ci]\n    partition: {{ by: dir, roots: ['packages/*'] }}\n"
    );
    repo.config(&config(&repo, POLICY, &gate));
    repo.write("packages/a/x.rs", "x\n");
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.git(&["mv", "packages", "pkgs"]);
    repo.commit_all("move");
    let out = repo.run_at(Trigger::Ci);
    assert_eq!(check(&out.report, "gate").status, CheckStatus::Skipped);
    assert_eq!(rules(&out.report, "gate"), ["no-input", "risk"]);
    assert_eq!(met(&out.report), Some(false));
    assert_eq!(out.report.status, RunStatus::Fail);
}

/// A `slow` check at `ci`, with `trigger` as the `ci` trigger's settings.
fn slow_trigger(repo: &Repo, trigger: &str) -> String {
    let tool = repo.tool("slow", "sleep 0.3");
    let top = format!("{POLICY}budgets: {{ on_exceed: fail }}\ntriggers:\n  ci: {{ {trigger} }}\n");
    config(
        repo,
        &top,
        &format!("  slow:\n    run: {tool}\n    on: [ci]\n"),
    )
}

#[test]
fn a_head_that_drops_the_trigger_budget_is_held_to_the_base_one() {
    let repo = branched(
        |r| slow_trigger(r, "budget: { duration: 50ms }"),
        |r| slow_trigger(r, "scope: all"),
    );
    let out = repo.run_at(Trigger::Ci);
    assert_eq!(out.report.status, RunStatus::Fail);
    assert!(run_rules(&out.report).contains(&"budget"));
}

fn base_gate_again(repo: &Repo) -> String {
    format!("{}# same checks\n", base_gate(repo))
}

/// `main` requires `gate`, `sh gate.sh` at `ci` with `extra` after it in its entry and `top`
/// before `checks`; the `feature` branch leaves the config alone and makes `gate.sh` run `script`.
fn script_gate(top: &str, extra: &str, script: &str) -> Repo {
    let repo = Repo::new();
    repo.config(&format!(
        "schema_version: 1\n{POLICY}{top}checks:\n  gate:\n    run: sh gate.sh\n    on: [ci]\n{extra}"
    ));
    repo.write("gate.sh", "exit 1\n");
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.write("gate.sh", script);
    repo.commit_all("head");
    repo
}

/// `gate` gave no verdict, and that failed the class whatever `on_crash` says.
fn assert_crash_fails_the_class(repo: &Repo) {
    let out = repo.run_at(Trigger::Ci);
    assert_eq!(finding(&out.report, "crash").severity, Severity::Error);
    assert_eq!(check(&out.report, "gate").status, CheckStatus::Fail);
    assert_eq!(met(&out.report), Some(false));
    assert_eq!(out.report.status, RunStatus::Fail);
    assert_eq!(out.report.exit_code(), 1);
    let receipt = repo.receipt_of(&out.report);
    assert_eq!(receipt.report.risk, out.report.risk);
}

#[test]
fn a_required_check_that_kills_itself_fails_the_class() {
    let repo = script_gate("on_crash: warn\n", "", "kill -9 $$\n");
    assert_crash_fails_the_class(&repo);
}

#[test]
fn a_required_check_killed_at_its_timeout_fails_the_class() {
    let repo = script_gate(
        "timeout: { factor: 1 }\n",
        "    budget: { duration: 200ms }\n",
        "exec sleep 5\n",
    );
    assert_crash_fails_the_class(&repo);
}

#[test]
fn with_an_unreadable_base_policy_a_crashed_head_check_fails_the_class() {
    let broken = "risk:\n  classes: [{ name: core, requires: 1 }]\n";
    let repo = branched(
        |r| config(r, broken, ""),
        |r| {
            let dies = r.tool("dies", "kill -9 $$");
            config(
                r,
                POLICY,
                &format!("  gate:\n    run: {dies}\n    on: [ci]\n"),
            )
        },
    );
    assert_crash_fails_the_class(&repo);
}

#[test]
fn a_crashed_check_the_class_does_not_require_keeps_its_on_crash() {
    let repo = branched(
        |r| config(r, POLICY, ""),
        |r| {
            let dies = r.tool("dies", "kill -9 $$");
            config(r, POLICY, &format!("  extra:\n    run: {dies}\n"))
        },
    );
    let out = repo.run_at(Trigger::Ci);
    assert_eq!(finding(&out.report, "crash").severity, Severity::Warning);
    assert_eq!(check(&out.report, "extra").status, CheckStatus::Warn);
    assert_eq!(names(&out.report), ["ok"]);
    assert_eq!(met(&out.report), Some(true));
    assert_eq!(out.report.exit_code(), 0);
}

/// `main` declares a policy whose only blocking check runs at `merge`, not `ci`.
fn gate_at_merge(repo: &Repo) -> String {
    let fail = repo.tool("fail", "exit 1");
    format!("schema_version: 1\n{POLICY}checks:\n  gate:\n    run: {fail}\n    on: [merge]\n")
}

#[test]
fn a_base_policy_with_no_required_check_at_the_trigger_leaves_met_null() {
    let repo = branched(gate_at_merge, |r| format!("{}# edited\n", gate_at_merge(r)));
    let out = repo.run_at(Trigger::Ci);
    let risk = out.report.risk.clone().unwrap().unwrap();
    assert!(risk.required.is_empty(), "{risk:?}");
    assert_eq!((risk.met, risk.reached), (None, None));
}

#[test]
fn garita_risk_with_no_required_check_at_ci_leaves_met_and_reached_null() {
    let repo = branched(gate_at_merge, |r| format!("{}# edited\n", gate_at_merge(r)));
    let report = garita_io::engine::risk(&repo.root(), "0.1.0", None);
    let risk = report.risk.unwrap().unwrap();
    assert!(risk.required.is_empty(), "{risk:?}");
    assert_eq!((risk.met, risk.reached), (None, None));
}

#[test]
fn garita_risk_and_run_list_the_same_required_checks() {
    let repo = script_gate("", "", "exit 0\n");
    let read = garita_io::engine::risk(&repo.root(), "0.1.0", None);
    let ran = repo.run_at(Trigger::Ci).report;
    assert_eq!(names(&read), names(&ran));
    let read = read.risk.unwrap().unwrap();
    assert_eq!((read.met, read.reached), (None, None));
    assert_eq!(met(&ran), Some(true));
}

const OBSERVED: &str = "risk:\n  enforce: false\n  classes:\n    - { name: core }\n";

/// `main` observes its class and requires `gate`, which the `feature` branch makes kill itself.
fn observed_crash() -> Repo {
    let repo = Repo::new();
    repo.config(&format!(
        "schema_version: 1\n{OBSERVED}on_crash: warn\nchecks:\n  gate:\n    run: sh gate.sh\n    on: [ci]\n"
    ));
    repo.write("gate.sh", "exit 1\n");
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.write("gate.sh", "kill -9 $$\n");
    repo.commit_all("head");
    repo
}

#[test]
fn with_enforce_false_a_required_crash_does_not_fail_the_run() {
    let out = observed_crash().run_at(Trigger::Ci);
    assert_eq!(finding(&out.report, "crash").severity, Severity::Warning);
    assert_eq!(check(&out.report, "gate").status, CheckStatus::Warn);
    assert_eq!(out.report.exit_code(), 0);
}

#[test]
fn with_enforce_false_a_required_crash_leaves_the_class_unmet() {
    let repo = observed_crash();
    let out = repo.run_at(Trigger::Ci);
    assert_eq!(met(&out.report), Some(false));
    assert_eq!(repo.receipt_of(&out.report).report.risk, out.report.risk);
}
