use std::fs;

use garita_core::receipt::ResultWord;
use garita_core::report::{
    CheckStatus, MetBy, Report, RequiredCheck, RunStatus, Severity, Trigger,
};

use crate::support::{Repo, assert_contract, check, rules, run_rules};

const ENFORCED: &str = "risk:\n  classes:\n    - { name: core }\n";
const OBSERVED: &str = "risk:\n  enforce: false\n  classes:\n    - { name: core }\n";
const BROKEN: &str = "risk:\n  classes: [{ name: core, requires: 1 }]\n";

/// A `rust` check at `ci` that fails whenever it runs, given the `.rs` files under `globs`.
fn rust_check(repo: &Repo, globs: &str, extra: &str) -> String {
    let fail = repo.tool("fail", "exit 1");
    format!("  rust:\n    run: {fail} {{files}}\n    globs: {globs}\n    on: [ci]\n{extra}")
}

/// A `rust` check at `ci` that fails whenever it runs and takes no `{files}`, though it declares `globs`.
fn globbed_check(repo: &Repo, globs: &str) -> String {
    let fail = repo.tool("fail", "exit 1");
    format!("  rust:\n    run: {fail}\n    globs: {globs}\n    on: [ci]\n")
}

/// A config whose `ci` trigger sees only the change's files.
fn config(top: &str, checks: &str) -> String {
    format!("schema_version: 1\n{top}triggers:\n  ci: {{ scope: changed }}\nchecks:\n{checks}")
}

/// `main` holds `src/a.rs` and `base`; the `feature` branch commits `head` and edits `edit`.
fn branched(base: impl Fn(&Repo) -> String, head: impl Fn(&Repo) -> String, edit: &str) -> Repo {
    let repo = Repo::new();
    repo.config(&base(&repo));
    repo.write("src/a.rs", "a\n");
    repo.write("docs/a.md", "a\n");
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.config(&head(&repo));
    repo.write(edit, "edited\n");
    repo.commit_all("head");
    repo
}

/// A docs-only change under `policy`, which requires the base's `rust` check over `src/**`.
fn docs_only(policy: &str) -> Repo {
    let both = |r: &Repo| config(policy, &rust_check(r, "['src/**']", ""));
    branched(both, both, "docs/a.md")
}

fn risk(report: &Report) -> garita_core::report::Risk {
    report.risk.clone().unwrap().unwrap()
}

fn required<'a>(risk: &'a garita_core::report::Risk, name: &str) -> &'a RequiredCheck {
    risk.required.iter().find(|r| r.check == name).unwrap()
}

fn assert_receipt_agrees(repo: &Repo, report: &Report) {
    assert_contract(report);
    assert_eq!(repo.receipt_of(report).report, *report);
}

/// The run fails on a `risk` error that names `name`, whose re-run is `argv`.
fn assert_blocks_on(repo: &Repo, report: &Report, name: &str, argv: &[&str]) {
    let risk: Vec<_> = report
        .findings
        .iter()
        .filter(|f| f.rule == "risk")
        .collect();
    assert_eq!(risk.len(), 1, "{:#?}", report.findings);
    assert_eq!(risk[0].severity, Severity::Error);
    assert_eq!(risk[0].check.as_deref(), Some(name));
    assert!(risk[0].message.contains("`core`"), "{}", risk[0].message);
    assert_eq!(report.status, RunStatus::Fail, "{report:#?}");
    assert_eq!(report.exit_code(), 1);
    let want: Vec<String> = argv.iter().map(|a| (*a).to_string()).collect();
    assert_eq!(report.next_action_argv, Some(want));
    assert_eq!(repo.receipt_of(report).result, ResultWord::Failed);
}

/// The run reports one `risk` finding at `info` about the run and passes.
fn assert_observed_miss(report: &Report) {
    let risk: Vec<_> = report
        .findings
        .iter()
        .filter(|f| f.rule == "risk")
        .collect();
    assert_eq!(risk.len(), 1, "{:#?}", report.findings);
    assert_eq!(
        (risk[0].severity, risk[0].check.as_deref()),
        (Severity::Info, None)
    );
    assert_eq!(report.status, RunStatus::Pass, "{report:#?}");
    assert_eq!(report.next_action_argv, None);
}

/// `rust` was skipped for no input and still meets the class, without a `risk` finding.
fn assert_counted(repo: &Repo, report: &Report) {
    assert_eq!(
        check(report, "rust").status,
        CheckStatus::Skipped,
        "{report:#?}"
    );
    assert_eq!(rules(report, "rust"), ["no-input"]);
    let risk = risk(report);
    assert_eq!(required(&risk, "rust").status, Some(CheckStatus::Skipped));
    assert_eq!(required(&risk, "rust").met_by, Some(MetBy::NoInput));
    assert_eq!((risk.met, risk.reached), (Some(true), Some(0)), "{risk:#?}");
    assert!(
        !run_rules(report).contains(&"risk"),
        "{:#?}",
        report.findings
    );
    assert_eq!(report.status, RunStatus::Pass);
    assert_eq!(report.exit_code(), 0);
    assert_receipt_agrees(repo, report);
}

#[test]
fn an_enforced_docs_only_change_meets_a_class_whose_base_rust_check_has_no_input() {
    let repo = docs_only(ENFORCED);
    assert_counted(&repo, &repo.run_at(Trigger::Ci).report);
}

#[test]
fn a_globbed_check_without_files_skipped_for_no_input_meets_the_class() {
    let both = |r: &Repo| config(ENFORCED, &globbed_check(r, "['src/**']"));
    let repo = branched(both, both, "docs/a.md");
    assert_counted(&repo, &repo.run_at(Trigger::Ci).report);
}

#[test]
fn a_globbed_check_without_files_still_fails_the_class_when_a_matching_file_changes() {
    let both = |r: &Repo| config(ENFORCED, &globbed_check(r, "['src/**']"));
    let repo = branched(both, both, "src/a.rs");
    let out = repo.run_at(Trigger::Ci);
    let r = &out.report;
    assert_eq!(check(r, "rust").status, CheckStatus::Fail, "{r:#?}");
    assert_eq!(risk(r).met, Some(false));
    assert_eq!(out.exit_code(), 1);
}

#[test]
fn a_globbed_check_without_files_is_not_narrowed_by_cwd_when_the_class_needs_it() {
    let both = |r: &Repo| {
        let fail = r.tool("fail", "exit 1");
        config(
            ENFORCED,
            &format!(
                "  rust:\n    run: {fail}\n    cwd: src\n    globs: ['src/**', 'toolchain']\n    on: [ci]\n"
            ),
        )
    };
    let repo = branched(both, both, "toolchain");
    let out = repo.run_at(Trigger::Ci);
    let r = &out.report;
    assert_eq!(check(r, "rust").status, CheckStatus::Fail, "{r:#?}");
    assert_eq!(risk(r).met, Some(false));
}

#[test]
fn an_observed_docs_only_change_meets_a_class_whose_base_rust_check_has_no_input() {
    let repo = docs_only(OBSERVED);
    assert_counted(&repo, &repo.run_at(Trigger::Ci).report);
}

#[test]
fn a_partitioned_base_check_with_no_input_in_any_root_meets_the_class() {
    let both = |r: &Repo| {
        let extra = "    partition: { by: dir, roots: ['crates/*'] }\n";
        config(ENFORCED, &rust_check(r, "['**/*.rs']", extra))
    };
    let repo = branched(both, both, "docs/a.md");
    assert_counted(&repo, &repo.run_at(Trigger::Ci).report);
}

#[test]
fn a_head_that_edits_the_check_to_skip_it_still_runs_the_base_definition() {
    for head_globs in ["['none/**']", "['src/**']\n    cwd: docs"] {
        let repo = branched(
            |r| config(ENFORCED, &rust_check(r, "['src/**']", "")),
            |r| {
                let ok = r.tool("ok", "exit 0");
                let edited = format!(
                    "  rust:\n    run: {ok} {{files}}\n    globs: {head_globs}\n    on: [ci]\n"
                );
                config(ENFORCED, &edited)
            },
            "src/a.rs",
        );
        let out = repo.run_at(Trigger::Ci);
        let r = &out.report;
        assert_eq!(check(r, "rust").status, CheckStatus::Fail, "{r:#?}");
        assert_eq!(risk(r).met, Some(false));
        assert!(run_rules(r).contains(&"risk/check-from-base"));
        assert_eq!(out.exit_code(), 1);
        assert_receipt_agrees(&repo, r);
    }
}

#[test]
fn a_no_input_skip_with_an_unreadable_base_policy_leaves_the_class_unmet() {
    let repo = branched(
        |r| config(BROKEN, &rust_check(r, "['src/**']", "")),
        |r| config(ENFORCED, &rust_check(r, "['src/**']", "")),
        "docs/a.md",
    );
    let out = repo.run_at(Trigger::Ci);
    let r = &out.report;
    assert_eq!(check(r, "rust").status, CheckStatus::Skipped, "{r:#?}");
    assert_eq!(rules(r, "rust"), ["no-input"]);
    let risk = risk(r);
    assert_eq!(required(&risk, "rust").status, Some(CheckStatus::Skipped));
    assert_eq!((risk.met, risk.reached), (Some(false), None));
    assert!(risk.required.iter().all(|c| c.met_by.is_none()));
    assert_receipt_agrees(&repo, r);
}

#[test]
fn a_demoted_required_check_leaves_the_class_unmet() {
    let both = |r: &Repo| {
        let slow = r.tool("slow", "sleep 0.4");
        config(
            &format!("{ENFORCED}budgets: {{ on_exceed: demote }}\n"),
            &format!(
                "  slow:\n    run: {slow}\n    budget: {{ duration: 150ms }}\n    on: [ci, merge]\n"
            ),
        )
    };
    let repo = branched(both, both, "docs/a.md");
    repo.run_at(Trigger::Ci);
    let out = repo.run_at(Trigger::Ci);
    let r = &out.report;
    assert_eq!(check(r, "slow").status, CheckStatus::Skipped, "{r:#?}");
    assert_eq!(rules(r, "slow"), ["demoted", "risk"]);
    let risk = risk(r);
    assert_eq!(required(&risk, "slow").status, Some(CheckStatus::Skipped));
    assert_eq!((risk.met, risk.reached), (Some(false), None));
    assert!(risk.required.iter().all(|c| c.met_by.is_none()));
    assert_blocks_on(
        &repo,
        r,
        "slow",
        &["garita", "run", "--trigger", "ci", "slow"],
    );
    assert_receipt_agrees(&repo, r);
}

/// A config whose `slow` check goes over its budget under `demote`, at `on`, with `top`.
fn demoting(top: &str, on: &str) -> impl Fn(&Repo) -> String {
    move |r: &Repo| {
        let slow = r.tool("slow", "sleep 0.4");
        config(
            &format!("{top}budgets: {{ on_exceed: demote }}\n"),
            &format!(
                "  slow:\n    run: {slow}\n    budget: {{ duration: 150ms }}\n    on: [{on}]\n"
            ),
        )
    }
}

#[test]
fn a_demoted_required_check_of_an_observed_class_reports_an_info_finding() {
    let both = demoting(OBSERVED, "ci, merge");
    let repo = branched(&both, &both, "docs/a.md");
    repo.run_at(Trigger::Ci);
    let out = repo.run_at(Trigger::Ci);
    let r = &out.report;
    assert_eq!(rules(r, "slow"), ["demoted"]);
    assert_eq!(risk(r).met, Some(false));
    assert_observed_miss(r);
    assert_receipt_agrees(&repo, r);
}

#[test]
fn a_required_check_demoted_from_commit_is_left_to_its_later_trigger() {
    let both = demoting(ENFORCED, "commit, ci");
    let repo = branched(&both, &both, "docs/a.md");
    repo.run_at(Trigger::Commit);
    let out = repo.run_at(Trigger::Commit);
    let r = &out.report;
    assert_eq!(check(r, "slow").status, CheckStatus::Skipped, "{r:#?}");
    assert_eq!(rules(r, "slow"), ["demoted"]);
    let risk = risk(r);
    assert!(risk.required.iter().all(|c| c.check != "slow"), "{risk:#?}");
    assert_ne!(risk.met, Some(false));
    assert!(r.findings.iter().all(|f| f.rule != "risk"), "{r:#?}");
    assert_eq!(r.status, RunStatus::Pass);
    assert_receipt_agrees(&repo, r);
}

#[test]
fn a_no_input_skip_in_a_check_the_class_does_not_require_changes_nothing() {
    let both = |r: &Repo| {
        let ok = r.tool("ok", "exit 0");
        let rust = rust_check(r, "['src/**']", "    advisory: true\n");
        config(
            ENFORCED,
            &format!("  ok:\n    run: {ok}\n    on: [ci]\n{rust}"),
        )
    };
    let repo = branched(both, both, "docs/a.md");
    let out = repo.run_at(Trigger::Ci);
    let r = &out.report;
    assert_eq!(check(r, "rust").status, CheckStatus::Skipped, "{r:#?}");
    let risk = risk(r);
    let names: Vec<&str> = risk.required.iter().map(|c| c.check.as_str()).collect();
    assert_eq!(names, ["ok"]);
    assert_eq!(required(&risk, "ok").status, Some(CheckStatus::Pass));
    assert_eq!((risk.met, risk.reached), (Some(true), Some(0)));
    assert_receipt_agrees(&repo, r);
}

#[test]
fn a_no_input_skip_without_a_policy_changes_nothing() {
    let both = |r: &Repo| config("", &rust_check(r, "['src/**']", ""));
    let repo = branched(both, both, "docs/a.md");
    let out = repo.run_at(Trigger::Ci);
    let r = &out.report;
    assert_eq!(r.risk, Some(None));
    assert_eq!(check(r, "rust").status, CheckStatus::Skipped, "{r:#?}");
    assert_eq!(rules(r, "rust"), ["no-input"]);
    assert!(!run_rules(r).contains(&"risk"));
    assert_eq!(r.status, RunStatus::Pass);
    assert_receipt_agrees(&repo, r);
}

/// A config whose `rust` check runs at `on` over `src/**` with `extra`, the `ci` trigger seeing
/// the change's files and `commit` the staged ones.
fn rust_at(repo: &Repo, on: &str, extra: &str) -> String {
    let fail = repo.tool("fail", "exit 1");
    let rust = format!(
        "  rust:\n    run: {fail} {{files}}\n    globs: ['src/**']\n    on: [{on}]\n{extra}"
    );
    config(ENFORCED, &rust)
}

/// `main` holds `src/a.rs` and `docs/a.md` under `rust_at(on, extra)`; the `feature` branch
/// commits what `head` writes.
fn feature(on: &str, extra: &str, head: impl Fn(&Repo)) -> Repo {
    let repo = Repo::new();
    repo.config(&rust_at(&repo, on, extra));
    repo.write("src/a.rs", "a\n");
    repo.write("docs/a.md", "a\n");
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    head(&repo);
    repo.commit_all("head");
    repo
}

fn assert_not_counted(repo: &Repo, report: &Report) {
    let risk = risk(report);
    assert_eq!(required(&risk, "rust").met_by, None, "{risk:#?}");
    assert_eq!((risk.met, risk.reached), (Some(false), None));
    assert_eq!(report.status, RunStatus::Fail, "{report:#?}");
    assert_eq!(repo.receipt_of(report).result, ResultWord::Failed);
    assert_receipt_agrees(repo, report);
}

#[test]
fn files_flag_cannot_narrow_a_covered_change_into_a_no_input_pass() {
    let repo = feature("ci", "", |r| r.write("src/a.rs", "edited\n"));
    let mut request = repo.request(Trigger::Ci);
    request.files = Some(vec!["docs/a.md".into()]);
    let out = repo.run_request(&request);
    assert_eq!(rules(&out.report, "rust"), ["no-input", "risk"]);
    assert_not_counted(&repo, &out.report);
}

#[test]
fn a_no_input_skip_under_explicit_files_fails_an_enforced_class() {
    let repo = docs_only(ENFORCED);
    let mut request = repo.request(Trigger::Ci);
    request.files = Some(vec!["docs/a.md".into()]);
    let out = repo.run_request(&request);
    let r = &out.report;
    assert_eq!(check(r, "rust").status, CheckStatus::Skipped, "{r:#?}");
    assert_eq!(risk(r).met, Some(false));
    assert_blocks_on(
        &repo,
        r,
        "rust",
        &["garita", "run", "--trigger", "ci", "rust"],
    );
    assert_receipt_agrees(&repo, r);
}

#[test]
fn a_no_input_skip_under_explicit_files_of_an_observed_class_reports_an_info_finding() {
    let repo = docs_only(OBSERVED);
    let mut request = repo.request(Trigger::Ci);
    request.files = Some(vec!["docs/a.md".into()]);
    let out = repo.run_request(&request);
    let r = &out.report;
    assert_eq!(rules(r, "rust"), ["no-input"]);
    assert_eq!(risk(r).met, Some(false));
    assert_observed_miss(r);
    assert_receipt_agrees(&repo, r);
}

#[test]
fn a_staged_covered_edit_whose_working_file_is_removed_does_not_meet_at_commit() {
    let repo = feature("commit", "", |r| r.write("docs/b.md", "b\n"));
    repo.write("src/a.rs", "staged\n");
    repo.stage(&["src/a.rs"]);
    std::fs::remove_file(repo.root().join("src/a.rs")).unwrap();
    let out = repo.run_at(Trigger::Commit);
    assert_eq!(rules(&out.report, "rust"), ["no-input", "risk"]);
    assert_not_counted(&repo, &out.report);
}

#[test]
fn a_committed_covered_edit_missing_from_the_worktree_does_not_meet_at_ci() {
    let repo = feature("ci", "", |r| r.write("src/a.rs", "edited\n"));
    std::fs::remove_file(repo.root().join("src/a.rs")).unwrap();
    let out = repo.run_at(Trigger::Ci);
    assert_eq!(rules(&out.report, "rust"), ["no-input", "risk"]);
    assert_not_counted(&repo, &out.report);
}

#[test]
fn a_staged_docs_change_beside_an_unstaged_rust_edit_meets_at_commit() {
    let repo = feature("commit", "", |r| r.write("docs/b.md", "b\n"));
    repo.write("docs/a.md", "staged\n");
    repo.stage(&["docs/a.md"]);
    repo.write("src/a.rs", "unstaged\n");
    assert_counted(&repo, &repo.run_at(Trigger::Commit).report);
}

#[test]
fn files_only_in_a_directory_the_base_excludes_meet_the_class() {
    let repo = feature("ci", "    exclude: ['src/gen/**']\n", |r| {
        r.write("src/gen/x.rs", "x\n");
    });
    assert_counted(&repo, &repo.run_at(Trigger::Ci).report);
}

#[test]
fn a_stage_blocked_files_check_that_would_have_no_input_stays_unmet() {
    let both = |r: &Repo| {
        let fail = r.tool("fail", "exit 1");
        let lint = format!("  lint:\n    run: {fail}\n    on: [ci]\n    stage: static\n");
        let rust = rust_check(r, "['src/**']", "    stage: test\n");
        config(
            &format!("{ENFORCED}stages: [static, test]\n"),
            &format!("{lint}{rust}"),
        )
    };
    let repo = branched(both, both, "docs/a.md");
    let out = repo.run_at(Trigger::Ci);
    let r = &out.report;
    assert_eq!(check(r, "rust").status, CheckStatus::Skipped, "{r:#?}");
    assert_eq!(rules(r, "rust"), ["stage-blocked"]);
    assert_not_counted(&repo, r);
}

#[test]
fn deleting_the_only_covered_file_leaves_the_class_unmet() {
    let repo = feature("ci", "", |r| {
        r.git(&["rm", "-q", "src/a.rs"]);
    });
    let out = repo.run_at(Trigger::Ci);
    assert_eq!(rules(&out.report, "rust"), ["no-input", "risk"]);
    assert_not_counted(&repo, &out.report);
}

#[test]
fn renaming_a_covered_file_out_of_the_glob_leaves_the_class_unmet() {
    let repo = feature("ci", "", |r| {
        fs::create_dir_all(r.root().join("lib")).unwrap();
        r.git(&["mv", "src/a.rs", "lib/a.rs"]);
    });
    let out = repo.run_at(Trigger::Ci);
    assert_eq!(rules(&out.report, "rust"), ["no-input", "risk"]);
    assert_not_counted(&repo, &out.report);
}

#[test]
fn a_partitioned_check_whose_covered_file_moves_out_of_every_root_leaves_the_class_unmet() {
    let both = |r: &Repo| {
        let extra = "    partition: { by: dir, roots: ['src'] }\n";
        config(ENFORCED, &rust_check(r, "['**/*.rs']", extra))
    };
    let repo = Repo::new();
    repo.config(&both(&repo));
    repo.write("src/x/a.rs", "a\n");
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    fs::create_dir_all(repo.root().join("other")).unwrap();
    repo.git(&["mv", "src/x/a.rs", "other/a.rs"]);
    repo.write("other/a.rs", "edited\n");
    repo.commit_all("head");
    let out = repo.run_at(Trigger::Ci);
    assert_eq!(
        rules(&out.report, "rust"),
        ["outside-root", "no-input", "risk"]
    );
    assert_not_counted(&repo, &out.report);
}

/// Replaces `link` with a symlink to `target`, which git records as a typechange.
fn symlink(repo: &Repo, target: &str, link: &str) {
    let path = repo.root().join(link);
    fs::remove_file(&path).unwrap();
    std::os::unix::fs::symlink(target, &path).unwrap();
}

#[test]
fn a_covered_file_turned_into_a_symlink_leaves_the_class_unmet_at_ci() {
    let repo = feature("ci", "", |r| {
        r.write("docs/evil.md", "x\n");
        symlink(r, "../docs/evil.md", "src/a.rs");
    });
    assert_not_counted(&repo, &repo.run_at(Trigger::Ci).report);
}

#[test]
fn a_staged_typechange_of_a_covered_file_leaves_the_class_unmet_at_commit() {
    let repo = feature("commit", "", |r| r.write("docs/b.md", "b\n"));
    repo.write("docs/evil.md", "x\n");
    symlink(&repo, "../docs/evil.md", "src/a.rs");
    repo.stage(&["src/a.rs", "docs/evil.md"]);
    assert_not_counted(&repo, &repo.run_at(Trigger::Commit).report);
}

#[test]
fn a_staged_covered_edit_under_a_changed_commit_scope_leaves_the_class_unmet() {
    let repo = Repo::new();
    let fail = repo.tool("fail", "exit 1");
    repo.config(&format!(
        "schema_version: 1\n{ENFORCED}triggers:\n  commit: {{ scope: changed }}\nchecks:\n  \
         rust:\n    run: {fail} {{files}}\n    globs: ['src/**']\n    on: [commit]\n"
    ));
    repo.write("src/a.rs", "a\n");
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.write("docs/b.md", "b\n");
    repo.commit_all("head");
    repo.write("src/a.rs", "staged\n");
    repo.stage(&["src/a.rs"]);
    let out = repo.run_at(Trigger::Commit);
    assert_eq!(rules(&out.report, "rust"), ["no-input", "risk"]);
    assert_not_counted(&repo, &out.report);
}

#[test]
fn a_staged_deletion_of_the_only_covered_file_leaves_the_class_unmet_at_commit() {
    let repo = feature("commit", "", |r| r.write("docs/b.md", "b\n"));
    repo.git(&["rm", "-q", "src/a.rs"]);
    assert_not_counted(&repo, &repo.run_at(Trigger::Commit).report);
}

#[test]
fn a_staged_rename_out_of_the_glob_leaves_the_class_unmet_at_commit() {
    let repo = feature("commit", "", |r| r.write("docs/b.md", "b\n"));
    fs::create_dir_all(repo.root().join("lib")).unwrap();
    repo.git(&["mv", "src/a.rs", "lib/a.rs"]);
    assert_not_counted(&repo, &repo.run_at(Trigger::Commit).report);
}

#[test]
fn a_cwd_check_meets_for_an_edit_outside_its_cwd() {
    let repo = feature("ci", "    cwd: src\n", |r| r.write("docs/a.md", "e\n"));
    assert_counted(&repo, &repo.run_at(Trigger::Ci).report);
}

/// Points the gitlink at `path` to HEAD, in the index.
fn gitlink(repo: &Repo, path: &str) {
    let sha = repo.git(&["rev-parse", "HEAD"]);
    let info = format!("160000,{},{path}", sha.trim());
    repo.git(&["update-index", "--add", "--cacheinfo", &info]);
}

/// `main` has a gitlink at `src/vendor`; the `feature` branch writes `gitmodules`, when given,
/// and bumps the gitlink.
fn gitlink_bump(gitmodules: Option<&str>) -> Repo {
    let repo = Repo::new();
    repo.config(&config(ENFORCED, &rust_check(&repo, "['src/**']", "")));
    repo.write("docs/a.md", "a\n");
    repo.commit_all("base");
    gitlink(&repo, "src/vendor");
    repo.git(&["commit", "-qm", "gitlink"]);
    repo.git(&["switch", "-q", "-c", "feature"]);
    if let Some(text) = gitmodules {
        repo.write(".gitmodules", text);
        repo.git(&["add", ".gitmodules"]);
    }
    gitlink(&repo, "src/vendor");
    repo.git(&["commit", "-qm", "bump"]);
    repo
}

#[test]
fn a_gitlink_bump_under_a_covered_path_leaves_the_class_unmet() {
    let repo = gitlink_bump(None);
    assert_not_counted(&repo, &repo.run_at(Trigger::Ci).report);
}

#[test]
fn a_gitlink_bump_hidden_by_gitmodules_ignore_all_leaves_the_class_unmet() {
    let repo = gitlink_bump(Some(
        "[submodule \"v\"]\n\tpath = src/vendor\n\turl = ./v\n\tignore = all\n",
    ));
    assert_not_counted(&repo, &repo.run_at(Trigger::Ci).report);
}

#[test]
fn a_required_native_check_with_no_input_in_its_cwd_meets_an_enforced_class() {
    use crate::native::{fake, native_config, paths_only, report};
    let repo = Repo::new();
    fake(&repo, "urzua", "1.0", 0, &report(false, "", 1));
    paths_only(&repo, "urzua");
    let tool = repo.base().join("bin/urzua").to_string_lossy().into_owned();
    let body = native_config(
        &tool,
        "    cwd: docs\n    globs: ['docs/**']\n    on: [ci]\n",
    );
    let checks = body.split_once("checks:\n").unwrap().1.to_string();
    repo.config(&config(ENFORCED, &checks));
    repo.write("src/a.rs", "a\n");
    repo.write("docs/a.md", "a\n");
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.write("src/a.rs", "edited\n");
    repo.commit_all("head");
    let report = repo.run_at(Trigger::Ci).report;
    assert_eq!(
        check(&report, "records").status,
        CheckStatus::Skipped,
        "{report:#?}"
    );
    let risk = risk(&report);
    assert_eq!(
        required(&risk, "records").met_by,
        Some(MetBy::NoInput),
        "{risk:#?}"
    );
    assert_eq!(report.exit_code(), 0, "{report:#?}");
}

#[test]
fn a_type_change_gives_a_passing_check_no_input_and_leaves_the_class_unmet() {
    let passing = |r: &Repo| {
        let pass = r.tool("pass", "exit 0");
        config(
            ENFORCED,
            &format!("  rust:\n    run: {pass} {{files}}\n    globs: ['src/**']\n    on: [ci]\n"),
        )
    };
    let repo = branched(passing, passing, "docs/a.md");
    symlink(&repo, "../docs/a.md", "src/a.rs");
    repo.commit_all("retype");
    let out = repo.run_at(Trigger::Ci);
    assert!(
        rules(&out.report, "rust").contains(&"no-input"),
        "{:#?}",
        out.report
    );
    assert_not_counted(&repo, &out.report);
}
