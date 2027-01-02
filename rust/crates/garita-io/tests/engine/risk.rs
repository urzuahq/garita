use garita_core::report::{
    CheckStatus, MatchedBy, Report, RequiredCheck, Risk, RiskSource, RunStatus, Severity, Trigger,
};

use crate::support::{Repo, finding, git_in};

const POLICY: &str = "risk:
  classes:
    - { name: routine, approvals: 0 }
    - { name: core }
    - { name: guarded, author_counts: true }
  default: core
  match:
    - { paths: [\"docs/**\"], class: routine }
    - { paths: [\"crates/core/**\"], class: core }
    - { paths: [\"crates/signing/**\"], class: guarded }
";

fn config(repo: &Repo, risk: &str) -> String {
    let ok = repo.tool("ok", "exit 0");
    format!("schema_version: 1\n{risk}checks:\n  ok:\n    run: {ok}\n")
}

/// `main` holds `base_risk`; the checked-out `feature` branch adds `files`.
fn branched(base_risk: &str, files: &[&str]) -> Repo {
    let repo = Repo::new();
    repo.config(&config(&repo, base_risk));
    repo.write("README.md", "r\n");
    repo.write("crates/signing/k.rs", "k\n");
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    for file in files {
        repo.write(file, "x\n");
    }
    repo
}

fn push(repo: &Repo) -> (RunStatus, Option<Risk>) {
    repo.commit_all("change");
    let out = repo.run_at(Trigger::Push);
    let risk = out.report.risk.clone().expect("a run report carries risk");
    let receipt = repo.receipt_of(&out.report);
    assert_eq!(receipt.report.risk, out.report.risk, "the receipt holds it");
    (out.report.status, risk)
}

fn by(path: &str, pattern: &str, class: &str) -> MatchedBy {
    MatchedBy {
        rule: None,
        path: path.into(),
        line: None,
        pattern: pattern.into(),
        class: class.into(),
    }
}

#[test]
fn a_case_variant_of_a_protected_path_takes_the_highest_class_in_ci() {
    let policy = POLICY.replace(
        "  default: core\n",
        "  default: core\n  protected: [\".agent/**\"]\n",
    );
    let repo = branched(&policy, &[".Agent/x"]);
    let (_, risk) = push(&repo);
    let risk = risk.unwrap();
    assert_eq!(risk.class.as_deref(), Some("guarded"));
    assert!(risk.needs_person);
    assert_eq!(risk.matched_by, [by(".Agent/x", ".agent/**", "guarded")]);
}

#[cfg(unix)]
const LINKS: &str = "risk:
  classes:
    - { name: routine, approvals: 0 }
    - { name: protected, approvals: 1 }
  default: routine
  protected: [\"crates/*/Cargo.toml\"]
";

#[cfg(unix)]
fn link(repo: &Repo, target: &str, at: &str) {
    let at = repo.root().join(at);
    let _ = std::fs::remove_file(&at);
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(target, at).unwrap();
}

/// The links a person must read, by `risk-link` entry, for a change `edit` makes on `base`.
#[cfg(unix)]
fn opened(base: impl Fn(&Repo), edit: impl Fn(&Repo)) -> Vec<String> {
    let repo = Repo::new();
    repo.config(&config(&repo, LINKS));
    repo.write("docs/i.md", "i\n");
    repo.write("docs/pkg/r.md", "r\n");
    base(&repo);
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    edit(&repo);
    let (_, risk) = push(&repo);
    let risk = risk.unwrap();
    let links: Vec<String> = risk
        .matched_by
        .iter()
        .filter(|m| m.rule.as_deref() == Some("risk-link"))
        .map(|m| m.path.clone())
        .collect();
    assert_eq!(risk.needs_person, !links.is_empty(), "{risk:#?}");
    assert_eq!(
        risk.class.as_deref() == Some("protected"),
        !links.is_empty()
    );
    links
}

#[cfg(unix)]
#[test]
fn a_link_that_does_not_lead_in_one_step_to_a_file_needs_a_person() {
    for target in [
        "../docs/pkg",
        "../docs/pkg/",
        "../docs/hop",
        "../d/pkg",
        "../docs/nowhere",
        "../docs/../docs/i.md",
        "../../r/docs/i.md",
        "/docs/i.md",
        "..",
        "pkg",
    ] {
        let found = opened(
            |r| {
                link(r, "pkg", "docs/hop");
                link(r, "docs", "d");
            },
            |r| link(r, target, "crates/pkg"),
        );
        assert_eq!(found, ["crates/pkg"], "{target}");
    }
}

#[cfg(unix)]
#[test]
fn a_link_to_a_file_or_one_the_change_leaves_alone_needs_no_person() {
    let none = |_: &Repo| {};
    assert!(opened(none, |r| link(r, "../docs/i.md", "crates/i.md")).is_empty());
    let folder = |r: &Repo| link(r, "../docs/pkg", "crates/pkg");
    assert!(opened(folder, |r| r.write("docs/pkg/new.md", "n\n")).is_empty());
    assert!(
        opened(folder, |r| {
            std::fs::remove_file(r.root().join("crates/pkg")).unwrap();
        })
        .is_empty()
    );
    assert_eq!(
        opened(folder, |r| link(r, "../docs", "crates/pkg")),
        ["crates/pkg"]
    );
}

#[cfg(unix)]
#[test]
fn a_link_whose_file_the_change_takes_away_needs_a_person() {
    let base = |r: &Repo| link(r, "../docs/i.md", "crates/pkg");
    let gone = |r: &Repo| std::fs::remove_file(r.root().join("docs/i.md")).unwrap();
    assert_eq!(opened(base, gone), ["crates/pkg"]);
    let folder = |r: &Repo| {
        gone(r);
        r.write("docs/i.md/Cargo.toml", "[package]\n");
    };
    assert_eq!(opened(base, folder), ["crates/pkg"]);
}

/// The links a person must read in `change`, cut from the same base as `first`, which has since
/// been merged into `main`.
#[cfg(unix)]
fn opened_after(first: impl Fn(&Repo), change: impl Fn(&Repo)) -> Vec<String> {
    let repo = Repo::new();
    repo.config(&config(&repo, LINKS));
    repo.write("docs/i.md", "i\n");
    repo.commit_all("base");
    repo.git(&["branch", "feature"]);
    first(&repo);
    repo.commit_all("first");
    repo.git(&["switch", "-q", "feature"]);
    change(&repo);
    let (_, risk) = push(&repo);
    let risk = risk.unwrap();
    risk.matched_by.into_iter().map(|m| m.path).collect()
}

#[cfg(unix)]
#[test]
fn a_link_is_judged_by_what_the_merge_with_the_target_holds() {
    let to_folder = |r: &Repo| {
        std::fs::remove_file(r.root().join("docs/i.md")).unwrap();
        r.write("docs/i.md/Cargo.toml", "[package]\n");
    };
    let to_file = |r: &Repo| link(r, "../docs/i.md", "crates/pkg");
    assert_eq!(opened_after(to_folder, to_file), ["crates/pkg"]);
    assert_eq!(opened_after(to_file, to_folder), ["crates/pkg"]);
    let edit = |r: &Repo| r.write("docs/other.md", "o\n");
    assert!(opened_after(to_file, edit).is_empty());
    let folder_link = |r: &Repo| link(r, "../docs", "crates/pkg");
    assert!(opened_after(folder_link, edit).is_empty());
    assert!(opened_after(edit, to_file).is_empty());
}

#[cfg(unix)]
#[test]
fn an_added_or_changed_submodule_needs_a_person() {
    let at = |commit: &'static str| {
        move |r: &Repo| {
            let entry = format!("160000,{},crates/pkg", commit.repeat(40));
            r.git(&["update-index", "--add", "--cacheinfo", &entry]);
            std::fs::create_dir_all(r.root().join("crates/pkg")).unwrap();
        }
    };
    let none = |_: &Repo| {};
    assert_eq!(opened(none, at("1")), ["crates/pkg"]);
    assert_eq!(opened(at("1"), at("2")), ["crates/pkg"]);
    assert!(opened(at("1"), |r| r.write("docs/n.md", "n\n")).is_empty());
}

#[test]
fn risk_is_null_when_the_base_declares_no_policy() {
    let repo = branched("", &["crates/core/a.rs"]);
    let (status, risk) = push(&repo);
    assert_eq!((status, risk), (RunStatus::Pass, None));
    let json = garita_io::engine::to_json(&repo.run_at(Trigger::Push).report);
    assert!(json.contains("\"risk\":null"), "{json}");
}

#[test]
fn risk_is_null_without_a_config_at_the_base() {
    let repo = Repo::new();
    repo.write("a.ts", "a\n");
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.config(&config(&repo, POLICY));
    let (_, risk) = push(&repo);
    assert_eq!(risk, None);
}

#[test]
fn a_matched_class_reports_its_properties_and_required_checks() {
    let repo = branched(POLICY, &["crates/core/a.rs", "docs/a.md"]);
    let (status, risk) = push(&repo);
    assert_eq!(status, RunStatus::Pass);
    let risk = risk.unwrap();
    assert_eq!(risk.class.as_deref(), Some("core"));
    assert_eq!(risk.source, RiskSource::Matched);
    assert_eq!(risk.enforced, Some(true));
    assert_eq!(risk.requires, Some(0));
    assert_eq!((risk.reached, risk.met), (Some(0), Some(true)));
    assert_eq!((risk.approvals, risk.author_counts), (Some(1), Some(false)));
    assert!(risk.needs_person);
    assert_eq!(risk.approved, None);
    assert_eq!(
        risk.matched_by,
        [by("crates/core/a.rs", "crates/core/**", "core")]
    );
    assert_eq!(
        risk.required,
        [RequiredCheck {
            check: "ok".into(),
            system: 0,
            status: Some(CheckStatus::Pass),
            met_by: None,
        }]
    );
}

#[test]
fn a_routine_change_needs_no_person() {
    let repo = branched(POLICY, &["docs/a.md"]);
    let risk = push(&repo).1.unwrap();
    assert_eq!(risk.class.as_deref(), Some("routine"));
    assert_eq!(risk.approvals, Some(0));
    assert!(!risk.needs_person);
}

#[test]
fn an_unmatched_change_gets_the_default() {
    let repo = branched(POLICY, &["src/a.ts"]);
    let risk = push(&repo).1.unwrap();
    assert_eq!(risk.class.as_deref(), Some("core"));
    assert_eq!(risk.source, RiskSource::Default);
    assert_eq!(risk.approved, None);
    assert!(risk.matched_by.is_empty());
}

#[test]
fn a_failing_required_check_leaves_the_class_unmet() {
    let repo = Repo::new();
    let fail = repo.tool("fail", "exit 1");
    let mut base = config(&repo, POLICY);
    base.push_str(&format!(
        "  fail:\n    run: {fail}\n  advice:\n    run: {fail}\n    advisory: true\n"
    ));
    repo.config(&base);
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.write("docs/a.md", "x\n");
    let risk = push(&repo).1.unwrap();
    assert_eq!((risk.reached, risk.met), (None, Some(false)));
    let names: Vec<&str> = risk.required.iter().map(|r| r.check.as_str()).collect();
    assert_eq!(names, ["ok", "fail"]);
}

#[test]
fn a_head_that_deletes_the_policy_is_still_judged_by_the_base() {
    let repo = branched(POLICY, &["docs/a.md"]);
    repo.config(&config(&repo, ""));
    let risk = push(&repo).1.unwrap();
    assert_eq!(risk.class.as_deref(), Some("guarded"));
    assert_eq!(
        risk.matched_by,
        [by(".garita/config.yaml", ".garita/**", "guarded")]
    );
}

#[test]
fn a_head_that_lowers_its_class_is_still_judged_by_the_base() {
    let repo = branched(POLICY, &[]);
    repo.git(&["mv", "crates/signing/k.rs", "k.rs"]);
    let lowered = "risk:\n  classes: [{ name: routine, approvals: 0 }]\n";
    repo.config(&config(&repo, lowered));
    repo.commit_all("lower");
    let mut request = repo.request(Trigger::Push);
    request.base = Some("main".into());
    let risk = repo.run_request(&request).report.risk.unwrap().unwrap();
    assert_eq!(risk.class.as_deref(), Some("guarded"));
    assert!(
        risk.matched_by
            .contains(&by("crates/signing/k.rs", "crates/signing/**", "guarded")),
        "{risk:?}"
    );
}

#[test]
fn at_commit_the_staged_change_is_judged() {
    let repo = branched(POLICY, &["docs/a.md", "crates/core/a.rs"]);
    repo.stage(&["docs/a.md"]);
    let risk = repo.run().report.risk.unwrap().unwrap();
    assert_eq!(risk.class.as_deref(), Some("routine"));
    repo.stage(&["crates/core/a.rs"]);
    let risk = repo.run().report.risk.unwrap().unwrap();
    assert_eq!(risk.class.as_deref(), Some("core"));
}

#[test]
fn an_invalid_base_policy_is_unreadable_and_the_run_goes_on() {
    let broken = "risk:\n  classes: [{ name: core, requires: 1 }]\n";
    let repo = branched(broken, &["docs/a.md"]);
    repo.config(&config(&repo, POLICY));
    repo.commit_all("repair");
    let out = repo.run_at(Trigger::Push);
    assert_eq!(out.report.status, RunStatus::Pass);
    assert_eq!(out.report.checks.len(), 1);
    let risk = out.report.risk.clone().unwrap().unwrap();
    assert_eq!(risk.class, None);
    assert_eq!(risk.source, RiskSource::BaseUnreadable);
    assert!(risk.needs_person);
    assert_eq!(risk.approved, None);
    assert_eq!((risk.reached, risk.met), (Some(0), Some(true)));
    let f = finding(&out.report, "risk-unreadable");
    assert_eq!(f.severity, Severity::Info);
    assert!(f.message.contains("requires"), "{}", f.message);
    assert!(f.message.contains("a person must approve"), "{}", f.message);
}

/// A depth-1 clone of `feature`, whose head declares `head_risk`, so the merge base with `main`
/// is not fetched; the origin is returned too, since the clone's checks run its tools.
fn shallow(head_risk: &str) -> (Repo, Repo) {
    let origin = branched(POLICY, &["crates/core/a.rs"]);
    origin.config(&config(&origin, head_risk));
    origin.commit_all("change");
    origin.git(&["switch", "-q", "main"]);
    origin.write("docs/b.md", "b\n");
    origin.commit_all("ahead");
    let url = format!("file://{}", origin.root().display());
    let clone = origin.base().join("clone");
    git_in(
        origin.base(),
        &[
            "clone",
            "-q",
            "--depth",
            "1",
            "--no-single-branch",
            "--branch",
            "feature",
            &url,
            clone.to_str().unwrap(),
        ],
    );
    let clone = origin.adopt("clone");
    (origin, clone)
}

/// `main` holds the policy; the checked-out `feature` shares no history with it.
fn unrelated(head_risk: &str) -> Repo {
    let repo = Repo::new();
    repo.config(&config(&repo, POLICY));
    repo.commit_all("base");
    repo.git(&["switch", "-q", "--orphan", "feature"]);
    repo.config(&config(&repo, head_risk));
    repo.write("crates/core/a.rs", "x\n");
    repo
}

fn assert_unreadable(repo: &Repo) {
    let out = repo.run_at(Trigger::Push);
    let risk = out.report.risk.clone().unwrap().unwrap();
    assert_eq!(risk.class, None);
    assert_eq!(risk.source, RiskSource::BaseUnreadable);
    assert!(risk.needs_person);
    let f = finding(&out.report, "risk-unreadable");
    assert_eq!(f.severity, Severity::Info);
    assert!(f.message.contains("no merge base"), "{}", f.message);
    assert_eq!(out.report.status, RunStatus::Pass);
}

#[test]
fn a_shallow_clone_without_the_merge_base_is_unreadable() {
    assert_unreadable(&shallow(POLICY).1);
}

#[test]
fn a_shallow_clone_whose_head_deletes_the_policy_is_unreadable() {
    assert_unreadable(&shallow("").1);
}

#[test]
fn an_unrelated_history_is_unreadable() {
    let repo = unrelated(POLICY);
    repo.commit_all("change");
    assert_unreadable(&repo);
}

#[test]
fn an_unrelated_history_whose_head_has_no_policy_is_unreadable() {
    let repo = unrelated("");
    repo.commit_all("change");
    assert_unreadable(&repo);
}

#[test]
fn with_no_base_ref_a_head_without_a_policy_is_unreadable() {
    let repo = Repo::new();
    repo.config(&config(&repo, ""));
    repo.commit_all("only");
    assert_unreadable(&repo);
}

#[test]
fn with_no_base_ref_a_head_with_a_policy_is_unreadable() {
    let repo = Repo::new();
    repo.config(&config(&repo, POLICY));
    repo.commit_all("only");
    assert_unreadable(&repo);
}

#[test]
fn with_no_base_ref_a_staged_deletion_is_judged_by_head() {
    let repo = Repo::new();
    repo.config(&config(&repo, POLICY));
    repo.write("crates/signing/k.rs", "k\n");
    repo.commit_all("only");
    repo.config(&config(&repo, ""));
    repo.write("crates/signing/k.rs", "changed\n");
    repo.stage(&[".garita/config.yaml", "crates/signing/k.rs"]);
    let risk = repo.run().report.risk.unwrap().unwrap();
    assert_eq!(risk.class.as_deref(), Some("guarded"));
}

#[test]
fn with_no_commit_at_all_there_is_no_policy() {
    let repo = Repo::new();
    repo.config(&config(&repo, ""));
    repo.stage(&[".garita/config.yaml"]);
    let out = repo.run();
    assert_eq!(out.report.risk, Some(None));
    assert!(
        out.report
            .findings
            .iter()
            .all(|f| f.rule != "risk-unreadable")
    );
}

#[test]
fn with_no_commit_at_all_a_declared_policy_is_none() {
    let repo = Repo::new();
    repo.config(&config(&repo, POLICY));
    repo.stage(&[".garita/config.yaml"]);
    let out = repo.run();
    assert_eq!(out.report.risk, Some(None));
    assert!(
        out.report
            .findings
            .iter()
            .all(|f| f.rule != "risk-unreadable")
    );
}

#[test]
fn with_no_merge_base_and_no_policy_nothing_is_required() {
    let repo = Repo::new();
    repo.config(&config(&repo, ""));
    repo.commit_all("only");
    let ran = repo.run_at(Trigger::Push).report.risk.unwrap().unwrap();
    let read = garita_io::engine::risk(&repo.root(), "0.1.0", None)
        .risk
        .unwrap()
        .unwrap();
    for risk in [ran, read] {
        assert!(risk.needs_person);
        assert_eq!(risk.required, []);
        assert_eq!((risk.reached, risk.met), (None, None));
    }
}

#[test]
fn with_no_merge_base_a_declared_policy_requires_its_checks() {
    let repo = Repo::new();
    repo.config(&config(&repo, POLICY));
    repo.commit_all("only");
    let ran = repo.run_at(Trigger::Push).report.risk.unwrap().unwrap();
    let read = garita_io::engine::risk(&repo.root(), "0.1.0", None)
        .risk
        .unwrap()
        .unwrap();
    assert_eq!(ran.required.len(), 1);
    assert_eq!(ran.met, Some(true));
    assert_eq!(read.required.len(), 1);
}

#[test]
fn a_report_that_could_not_start_carries_no_risk() {
    let repo = Repo::new();
    repo.config("schema_version: 9\n");
    let out = repo.run_at(Trigger::Push);
    assert_eq!(out.report.status, RunStatus::NotRun);
    assert_eq!(out.report.risk, None);
    let json = garita_io::engine::to_json(&out.report);
    assert!(!json.contains("\"risk\""), "{json}");
}

/// `feature` is cut from `main` holding `base_risk` and commits `files`; `main` then moves on to
/// `tip_risk`, adding a check for each of `tip_checks`, a name and its script.
fn cut_before(
    base_risk: &str,
    tip_risk: &str,
    tip_checks: &[(&str, &str)],
    files: &[&str],
) -> Repo {
    let repo = branched(base_risk, files);
    repo.commit_all("change");
    repo.git(&["switch", "-q", "main"]);
    let mut tip = config(&repo, tip_risk);
    for (name, script) in tip_checks {
        let tool = repo.tool(name, script);
        tip.push_str(&format!("  {name}:\n    run: {tool}\n"));
    }
    repo.config(&tip);
    repo.commit_all("tip");
    repo.git(&["switch", "-q", "feature"]);
    repo
}

fn judged(repo: &Repo) -> (Risk, Risk) {
    let ran = repo.run_at(Trigger::Push).report.risk.unwrap().unwrap();
    let read = garita_io::engine::risk(&repo.root(), "0.1.0", None)
        .risk
        .unwrap()
        .unwrap();
    (ran, read)
}

#[test]
fn a_branch_cut_before_the_policy_existed_is_unreadable() {
    let repo = cut_before("", POLICY, &[], &["docs/a.md"]);
    let out = repo.run_at(Trigger::Push);
    let risk = out.report.risk.clone().unwrap().unwrap();
    assert_eq!(risk.class, None);
    assert_eq!(risk.source, RiskSource::BaseUnreadable);
    assert!(risk.needs_person);
    let f = finding(&out.report, "risk-unreadable");
    assert_eq!(f.severity, Severity::Info);
    assert!(f.message.contains("the target branch"), "{}", f.message);
    let names: Vec<&str> = risk.required.iter().map(|r| r.check.as_str()).collect();
    assert_eq!(names, ["ok"]);
}

#[test]
fn a_branch_cut_before_the_config_existed_is_unreadable() {
    let repo = Repo::new();
    repo.write("README.md", "r\n");
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.config(&config(&repo, ""));
    repo.commit_all("change");
    repo.git(&["switch", "-q", "main"]);
    repo.config(&config(&repo, POLICY));
    repo.commit_all("tip");
    repo.git(&["switch", "-q", "feature"]);
    for risk in <[Risk; 2]>::from(judged(&repo)) {
        assert_eq!(risk.source, RiskSource::BaseUnreadable);
        assert!(risk.needs_person);
    }
}

#[test]
fn a_branch_cut_before_approvals_were_raised_gets_the_raise() {
    let raised = POLICY.replace("routine, approvals: 0", "routine, approvals: 1");
    let repo = cut_before(POLICY, &raised, &[], &["docs/a.md"]);
    for risk in <[Risk; 2]>::from(judged(&repo)) {
        assert_eq!(risk.class.as_deref(), Some("routine"));
        assert_eq!(risk.approvals, Some(1));
        assert!(risk.needs_person);
    }
}

#[test]
fn a_branch_cut_before_enforce_was_turned_on_is_enforced() {
    let observed = format!("{POLICY}  enforce: false\n");
    let repo = cut_before(&observed, POLICY, &[], &["docs/a.md"]);
    for risk in <[Risk; 2]>::from(judged(&repo)) {
        assert_eq!(risk.enforced, Some(true));
    }
}

#[test]
fn a_tip_that_deletes_the_policy_keeps_the_merge_bases() {
    let repo = cut_before(POLICY, "", &[], &["docs/a.md"]);
    for risk in <[Risk; 2]>::from(judged(&repo)) {
        assert_eq!(risk.class.as_deref(), Some("routine"));
        assert_eq!(risk.source, RiskSource::Matched);
        assert!(!risk.needs_person);
    }
}

#[test]
fn the_tips_higher_class_is_reported() {
    let moved = POLICY.replace(
        "\"docs/**\"], class: routine",
        "\"docs/**\"], class: guarded",
    );
    let repo = cut_before(POLICY, &moved, &[], &["docs/a.md"]);
    for risk in <[Risk; 2]>::from(judged(&repo)) {
        assert_eq!(risk.class.as_deref(), Some("guarded"));
        assert_eq!(risk.matched_by, [by("docs/a.md", "docs/**", "guarded")]);
        assert_eq!((risk.approvals, risk.author_counts), (Some(1), Some(false)));
    }
}

#[test]
fn a_class_the_tip_no_longer_has_is_unreadable() {
    let renamed = POLICY
        .replace("name: routine", "name: docs")
        .replace("class: routine", "class: docs");
    let repo = cut_before(POLICY, &renamed, &[], &["docs/a.md"]);
    let out = repo.run_at(Trigger::Push);
    let risk = out.report.risk.clone().unwrap().unwrap();
    assert_eq!(risk.source, RiskSource::BaseUnreadable);
    let f = finding(&out.report, "risk-unreadable");
    assert!(f.message.contains("`routine`"), "{}", f.message);
}

#[test]
fn a_check_only_the_tip_requires_is_required() {
    let repo = cut_before(POLICY, POLICY, &[("extra", "exit 1")], &["docs/a.md"]);
    let out = repo.run_at(Trigger::Push);
    assert_eq!(out.report.status, RunStatus::Fail);
    let (ran, read) = judged(&repo);
    for risk in [ran, read] {
        let names: Vec<&str> = risk.required.iter().map(|r| r.check.as_str()).collect();
        assert_eq!(names, ["ok", "extra"]);
    }
    assert_from_tip(&out.report, "extra");
}

#[test]
fn a_git_error_finding_the_merge_base_is_unreadable_not_exempt() {
    let repo = Repo::new();
    repo.config(&config(&repo, ""));
    repo.commit_all("root");
    repo.write("README.md", "r\n");
    repo.commit_all("base");
    let lost = git_in(&repo.root(), &["rev-parse", "HEAD"]);
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.write("docs/a.md", "x\n");
    repo.commit_all("change");
    repo.git(&["switch", "-q", "main"]);
    repo.write("docs/b.md", "b\n");
    repo.commit_all("tip");
    repo.git(&["switch", "-q", "feature"]);
    let lost = lost.trim();
    let object = repo
        .root()
        .join(".git/objects")
        .join(&lost[..2])
        .join(&lost[2..]);
    std::fs::remove_file(object).unwrap();
    let out = garita_io::engine::risk(&repo.root(), "0.1.0", None);
    let risk = out.risk.clone().unwrap().unwrap();
    assert_eq!(risk.source, RiskSource::BaseUnreadable);
    assert!(risk.needs_person);
    assert_eq!(risk.required.len(), 1, "{risk:?}");
    let f = finding(&out, "risk-unreadable");
    assert!(!f.message.contains("no merge base"), "{}", f.message);
}

/// `feature` is cut from `main` holding `base` and changes `src/a.rs`; `main` then moves on to
/// `tip`. Each config is built with the repo, so its tools exist.
fn moved_on(base: impl Fn(&Repo) -> String, tip: impl Fn(&Repo) -> String) -> Repo {
    let repo = Repo::new();
    repo.config(&base(&repo));
    repo.write("src/a.rs", "a\n");
    repo.write("src/b.rs", "uses a\n");
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.write("src/a.rs", "a2\n");
    repo.commit_all("change");
    repo.git(&["switch", "-q", "main"]);
    repo.config(&tip(&repo));
    repo.commit_all("tip");
    repo.git(&["switch", "-q", "feature"]);
    repo
}

/// A config whose `gate` runs `tool`, a script named for what it does.
fn gate(repo: &Repo, tool: &str, script: &str) -> String {
    let tool = repo.tool(tool, script);
    format!("{}  gate:\n    run: {tool}\n", config(repo, POLICY))
}

#[test]
fn a_check_the_tip_tightened_runs_as_the_tip_defines_it() {
    let repo = moved_on(|r| gate(r, "pass", "exit 0"), |r| gate(r, "fail", "exit 1"));
    let out = repo.run_at(Trigger::Push);
    assert_eq!(out.report.status, RunStatus::Fail, "{:#?}", out.report);
    let risk = out.report.risk.clone().unwrap().unwrap();
    assert_eq!(risk.met, Some(false));
    assert_from_tip(&out.report, "gate");
}

/// A `gate` over `src/**` that fails only when it is given `src/b.rs`, which the change leaves.
fn cross_file(repo: &Repo, top: &str) -> String {
    let lint = repo.tool(
        "lint",
        "for f in \"$@\"; do [ \"$f\" = src/b.rs ] && exit 1; done; exit 0",
    );
    let gate = format!("  gate:\n    run: {lint} {{files}}\n    globs: ['src/**']\n");
    format!("{}{gate}", config(repo, &format!("{top}{POLICY}")))
}

#[test]
fn a_trigger_scope_the_tip_widened_is_used() {
    let repo = moved_on(
        |r| cross_file(r, ""),
        |r| cross_file(r, "triggers:\n  push: { scope: all }\n"),
    );
    let out = repo.run_at(Trigger::Push);
    assert_eq!(out.report.status, RunStatus::Fail, "{:#?}", out.report);
    assert_from_tip(&out.report, "gate");
}

#[test]
fn a_check_only_the_merge_base_requires_is_edited_only_when_its_settings_match_neither_policy() {
    let with_gate = |repo: &Repo, top: &str| {
        let tool = repo.tool("pass", "exit 0");
        let top = format!("{top}{POLICY}");
        format!("{}  gate:\n    run: {tool}\n", config(repo, &top))
    };
    let budget = |secs: u32| format!("triggers:\n  push: {{ budget: {{ duration: {secs}s }} }}\n");
    let factor = |n: u32| format!("{}timeout: {{ factor: {n} }}\n", budget(60));
    let cases = [
        (
            String::new(),
            "triggers:\n  push: { scope: all }\n".to_string(),
            Some("triggers:\n  push: { scope: affected }\n".to_string()),
        ),
        (String::new(), budget(90), Some(budget(80))),
        (
            String::new(),
            "budgets: { on_exceed: fail }\n".to_string(),
            Some("budgets: { on_exceed: demote }\n".to_string()),
        ),
        (String::new(), "on_crash: fail\n".to_string(), None),
        (factor(2), factor(3), Some(factor(4))),
        (
            String::new(),
            format!("{}on_crash: fail\n", budget(90)),
            Some(format!("{}on_crash: fail\n", budget(80))),
        ),
    ];
    for (base, tip, own) in &cases {
        let heads = [(base, false), (tip, false)];
        let own = own.iter().map(|own| (own, true));
        for (head, edited) in heads.into_iter().chain(own) {
            let repo = moved_on(
                |r| with_gate(r, base),
                |r| config(r, &format!("{tip}{POLICY}")),
            );
            repo.config(&with_gate(&repo, head));
            repo.write("src/a.rs", "a3\n");
            repo.commit_all("head");
            let report = repo.run_at(Trigger::Push).report;
            assert!(
                report.checks.iter().any(|c| c.name == "gate"),
                "{report:#?}"
            );
            let says = report.findings.iter().any(|f| {
                f.rule == "risk/check-from-base"
                    && f.message.contains("the merge base requires `gate`")
            });
            assert_eq!(
                says, edited,
                "target {tip:?}, head {head:?}: {:#?}",
                report.findings
            );
        }
    }
}

fn assert_from_tip(report: &Report, check: &str) {
    let says = format!("the target branch requires `{check}`");
    assert!(
        report
            .findings
            .iter()
            .any(|f| f.rule == "risk/check-from-base" && f.message.contains(&says)),
        "{:#?}",
        report.findings
    );
}
