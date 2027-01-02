use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use garita_core::forge::{Forge, Reply};
use garita_core::report::{Report, RunStatus, Severity};
use garita_io::needs_person::{Request, needs_person_with};
use serde_json::{Value, json};

use crate::support::Repo;

const PULL: &str = include_str!("../../../garita-core/tests/fixtures/forge/pull.json");
const REVIEWS: &str = "/repos/acme/widgets/pulls/7/reviews?per_page=100&page=1";
const PR: &str = "/repos/acme/widgets/pulls/7";
const RUST_TEST: &str = "#[test]\nfn adds() {\n    assert_eq!(1 + 1, 2);\n}\n";

const POLICY: &str = "risk:
  classes:
    - { name: routine, approvals: 0 }
    - { name: standard, approvals: 0 }
    - { name: guarded, approvals: 1 }
  default: routine
  protected: [\".urzua/config.yaml\"]
  match:
    - { paths: [\"docs/**\"], class: routine }
    - { paths: [\"src/**\", \"tests/**\"], class: standard }
    - { paths: [\"src/auth/**\"], class: guarded }
  escalate:
    - rule: test-weakening
      class: guarded
      tests: [\"tests/**\"]
";

/// A POST's path and its fields.
type Post = (String, Vec<(String, String)>);

/// GitHub's answers for pull request 7, recorded with its head set to the test's head commit; a
/// path nobody recorded fails as the network would. Posts are kept, never sent.
struct Recorded {
    get: BTreeMap<String, (u16, Value)>,
    asked: RefCell<Vec<String>>,
    posted: RefCell<Vec<Post>>,
    post_answer: u16,
}

impl Forge for Recorded {
    fn get(&self, path: &str) -> Reply {
        self.asked.borrow_mut().push(path.to_string());
        match self.get.get(path) {
            Some((status, body)) => Reply::Answered {
                status: *status,
                body: body.to_string(),
            },
            None => Reply::Failed(format!("nothing recorded for {path}")),
        }
    }

    fn get_raw(&self, path: &str) -> Reply {
        Reply::Failed(format!("nothing recorded for {path}"))
    }

    fn post(&self, path: &str, fields: &[(&str, &str)]) -> Reply {
        let fields = fields
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect();
        if self.post_answer == 201 {
            self.posted.borrow_mut().push((path.to_string(), fields));
        }
        Reply::Answered {
            status: self.post_answer,
            body: "{}".into(),
        }
    }
}

impl Recorded {
    fn at(head: &str) -> Self {
        let v: Value = serde_json::from_str(PULL).unwrap();
        let recorded = v["head"].as_str().unwrap();
        let get = v["get"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(path, r)| {
                let status = u16::try_from(r["status"].as_u64().unwrap()).unwrap();
                let body = r["body"].to_string().replace(recorded, head);
                (path.clone(), (status, serde_json::from_str(&body).unwrap()))
            })
            .collect();
        Self {
            get,
            asked: RefCell::new(Vec::new()),
            posted: RefCell::new(Vec::new()),
            post_answer: 201,
        }
    }

    fn approved_by(self, id: u64, login: &str, head: &str) -> Self {
        self.with_reviews(json!([{
            "id": 1,
            "user": { "id": id, "login": login, "type": "User" },
            "state": "APPROVED",
            "commit_id": head,
        }]))
    }

    fn with_reviews(mut self, reviews: Value) -> Self {
        self.get.insert(REVIEWS.to_string(), (200, reviews));
        self
    }

    fn read_reviews(&self) -> bool {
        self.asked.borrow().iter().any(|p| p.contains("/reviews"))
    }
}

/// A repository on GitHub's `acme/widgets` whose `origin/main` holds the policy, with a
/// `feature` branch checked out from it.
fn repo() -> Repo {
    repo_with("")
}

/// [`repo`] whose policy at `origin/main` also declares `extra` under `checks`.
fn repo_with(extra: &str) -> Repo {
    let repo = Repo::new();
    let ok = repo.tool("ok", "exit 0");
    repo.config(&format!(
        "schema_version: 1\n{POLICY}checks:\n  ok:\n    run: {ok}\n{extra}"
    ));
    repo.write("src/auth/login.rs", "fn login() {}\n");
    repo.write("src/lib.rs", "fn lib() {}\n");
    repo.write("tests/a.rs", RUST_TEST);
    repo.write("docs/index.md", "docs\n");
    repo.write(".urzua/config.yaml", "schema_version: 2\n");
    repo.commit_all("base");
    repo.git(&[
        "remote",
        "add",
        "origin",
        "https://github.com/acme/widgets.git",
    ]);
    repo.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    repo.git(&["checkout", "-q", "-b", "feature"]);
    repo
}

fn head(repo: &Repo) -> String {
    repo.git(&["rev-parse", "HEAD"]).trim().to_string()
}

fn request(repo: &Repo) -> Request {
    Request {
        dir: repo.root(),
        pr: 7,
        target: "origin/main".into(),
        post: true,
        only_failure: false,
        needs: None,
        path: None,
    }
}

fn judged(repo: &Repo, forge: &Recorded) -> Report {
    needs_person_with(&request(repo), forge).report
}

fn rules(report: &Report) -> Vec<&str> {
    report.findings.iter().map(|f| f.rule.as_str()).collect()
}

fn posted_state(forge: &Recorded) -> String {
    let posted = forge.posted.borrow();
    assert_eq!(posted.len(), 1, "{posted:?}");
    let fields = &posted[0].1;
    assert!(fields.contains(&("context".into(), "garita/needs-person".into())));
    fields.iter().find(|(k, _)| k == "state").unwrap().1.clone()
}

fn assert_fails_with(repo: &Repo, rule: &str) {
    assert_fails_at(repo, &head(repo), rule);
}

fn assert_fails_at(repo: &Repo, h: &str, rule: &str) {
    let forge = Recorded::at(h).approved_by(201, "decider", h);
    let report = judged(repo, &forge);
    assert_eq!(report.status, RunStatus::Fail, "{report:#?}");
    assert!(rules(&report).contains(&rule), "{report:#?}");
    assert_eq!(posted_state(&forge), "failure");
    assert_eq!(
        forge.posted.borrow()[0].0,
        format!("/repos/acme/widgets/statuses/{h}")
    );
}

#[test]
fn a_change_whose_only_need_has_a_static_path_passes_without_reading_approvals() {
    let repo = repo();
    repo.write("src/auth/login.rs", "fn login() { check(); }\n");
    repo.commit_all("auth");
    let forge = Recorded::at(&head(&repo));
    let report = judged(&repo, &forge);
    assert_eq!(report.status, RunStatus::Pass, "{report:#?}");
    assert_eq!(rules(&report), ["needs-person/forge-reviews"]);
    assert!(!forge.read_reviews(), "{:?}", forge.asked.borrow());
    assert_eq!(posted_state(&forge), "success");
}

#[test]
fn without_post_nothing_is_posted() {
    let repo = repo();
    repo.write("src/lib.rs", "fn lib() { 1; }\n");
    repo.commit_all("lib");
    let forge = Recorded::at(&head(&repo));
    let mut req = request(&repo);
    req.post = false;
    let report = needs_person_with(&req, &forge).report;
    assert_eq!(report.status, RunStatus::Pass);
    assert!(forge.posted.borrow().is_empty());
    assert_eq!(report.examined.get("posted"), Some(&0));
}

#[test]
fn an_escalation_keeps_the_status_failing_with_every_approval_in_place() {
    let repo = repo();
    repo.write("tests/a.rs", "#[test]\nfn adds() {\n}\n");
    repo.commit_all("weaken");
    assert_fails_with(&repo, "needs-person/escalation");
}

#[test]
fn a_class_garita_cannot_read_keeps_the_status_failing() {
    let repo = repo();
    repo.write("src/lib.rs", "fn lib() { 1; }\n");
    repo.commit_all("lib");
    repo.git(&["checkout", "-q", "main"]);
    repo.config("schema_version: 1\nrisk: [not, a, policy]\n");
    repo.commit_all("break the policy");
    repo.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    repo.git(&["checkout", "-q", "feature"]);
    assert_fails_with(&repo, "needs-person/class-unreadable");

    let h = head(&repo);
    let mut req = request(&repo);
    req.needs = Some(write_report(
        &repo,
        &json!({ "status": "pass", "commit": h, "findings": [] }),
    ));
    let forge = Recorded::at(&h).approved_by(201, "decider", &h);
    let report = needs_person_with(&req, &forge).report;
    assert_eq!(report.status, RunStatus::Fail, "{report:#?}");
    assert_eq!(rules(&report), ["needs-person/class-unreadable"]);
    assert_eq!(posted_state(&forge), "failure");
}

#[test]
fn a_change_with_no_merge_base_keeps_the_status_failing() {
    let repo = repo();
    repo.git(&["checkout", "-q", "--orphan", "unrelated"]);
    repo.write("docs/readme.md", "hello\n");
    repo.commit_all("unrelated");
    assert_fails_with(&repo, "needs-person/no-merge-base");
}

#[test]
fn a_rename_whose_old_path_alone_needs_a_person_keeps_the_status_failing() {
    let repo = repo();
    repo.git(&["mv", "src/auth/login.rs", "docs/login.rs"]);
    repo.commit_all("move");
    assert_fails_with(&repo, "needs-person/old-path");
}

#[test]
fn a_deletion_of_a_path_that_needs_a_person_keeps_the_status_failing() {
    let repo = repo();
    repo.git(&["rm", "-q", "src/auth/login.rs"]);
    repo.commit_all("delete");
    assert_fails_with(&repo, "needs-person/old-path");
}

#[test]
fn a_type_change_of_a_path_that_needs_a_person_is_judged_as_an_edit_of_it() {
    let judged = |change: &dyn Fn(&Repo)| {
        let repo = repo();
        change(&repo);
        repo.commit_all("change");
        let forge = Recorded::at(&head(&repo));
        let report = needs_person_with(&request(&repo), &forge).report;
        (
            report.status,
            rules(&report).join(","),
            posted_state(&forge),
        )
    };
    let edited = judged(&|r| r.write("src/auth/login.rs", "fn login() { check(); }\n"));
    let retyped = judged(&|r| {
        let path = r.root().join("src/auth/login.rs");
        std::fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink("../../tests/a.rs", path).unwrap();
    });
    assert!(!edited.1.contains("old-path"), "{edited:?}");
    assert_eq!(retyped, edited);
}

#[test]
fn a_merge_base_policy_stricter_than_the_tips_keeps_the_status_failing() {
    let repo = repo();
    repo.write("src/auth/login.rs", "fn login() { check(); }\n");
    repo.commit_all("auth");
    repo.git(&["checkout", "-q", "main"]);
    let ok = repo.tool("ok", "exit 0");
    let relaxed = POLICY.replace("    - { paths: [\"src/auth/**\"], class: guarded }\n", "");
    repo.config(&format!(
        "schema_version: 1\n{relaxed}checks:\n  ok:\n    run: {ok}\n"
    ));
    repo.commit_all("relax auth");
    repo.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    repo.git(&["checkout", "-q", "feature"]);
    assert_fails_with(&repo, "needs-person/base-stricter");
}

#[test]
fn a_head_commit_that_is_not_fetched_keeps_the_status_failing() {
    let repo = repo();
    let forge = Recorded::at("ab".repeat(20).as_str());
    let report = judged(&repo, &forge);
    assert_eq!(report.status, RunStatus::Fail);
    let f = report
        .findings
        .iter()
        .find(|f| f.rule == "needs-person/class-unreadable")
        .unwrap();
    assert!(f.message.contains("fetch it first"), "{}", f.message);
    assert_eq!(posted_state(&forge), "failure");
}

#[test]
fn the_head_runs_nothing_and_its_config_changes_nothing() {
    let repo = repo();
    let marker = repo.base().join("ran");
    let writes = repo.tool("writes", &format!("touch {}", marker.display()));
    repo.config(&format!(
        "schema_version: 1\nrisk:\n  classes: [{{ name: only, approvals: 0 }}]\nchecks:\n  ok:\n    run: {writes}\n"
    ));
    repo.write("tests/a.rs", "#[test]\nfn adds() {\n}\n");
    repo.commit_all("lower the policy and weaken a test");
    let h = head(&repo);
    repo.git(&["checkout", "-q", "main"]);
    assert_fails_at(&repo, &h, "needs-person/escalation");
    assert!(!marker.exists(), "a head check ran");
    let worktrees = repo.git(&["worktree", "list", "--porcelain"]);
    assert_eq!(worktrees.matches("worktree ").count(), 1, "{worktrees}");
}

fn needs_report(repo: &Repo, status: &str, commit: &str) -> PathBuf {
    let main = repo.git(&["rev-parse", "origin/main"]).trim().to_string();
    write_report(
        repo,
        &json!({
            "status": status,
            "commit": commit,
            "findings": [{
                "rule": "urzua/diff.decider-required",
                "severity": "info",
                "file": "docs/adr/ADR-1.md",
                "message": "ADR-1 Status Draft to Accepted needs deciders",
                "needs": { "group": "deciders", "logins": ["decider", "author"], "resolved_at": main },
            }],
        }),
    )
}

fn write_report(repo: &Repo, report: &Value) -> PathBuf {
    let n = fs::read_dir(repo.base()).unwrap().count();
    let path = repo.base().join(format!("needs-{n}.json"));
    fs::write(&path, report.to_string()).unwrap();
    path
}

const NATIVE: &str = "  records:\n    native: urzua\n";

#[test]
fn a_content_based_need_is_met_by_a_member_and_not_by_the_author() {
    let repo = repo();
    repo.write("docs/adr/ADR-1.md", "Status: Accepted\n");
    repo.commit_all("accept");
    let h = head(&repo);
    let mut req = request(&repo);
    req.needs = Some(needs_report(&repo, "pass", &h));

    let forge = Recorded::at(&h).approved_by(201, "decider", &h);
    let report = needs_person_with(&req, &forge).report;
    assert_eq!(report.status, RunStatus::Pass, "{report:#?}");
    assert_eq!(rules(&report), ["needs-person/group-met"]);
    assert_eq!(posted_state(&forge), "success");

    let forge = Recorded::at(&h).approved_by(101, "author", &h);
    let report = needs_person_with(&req, &forge).report;
    assert_eq!(report.status, RunStatus::Fail);
    assert_eq!(rules(&report), ["needs-person/group-unmet"]);
    assert_eq!(posted_state(&forge), "failure");
}

#[test]
fn a_needs_report_that_did_not_run_cannot_be_read_or_is_of_another_commit_keeps_the_status_failing()
{
    let repo = repo();
    repo.write("docs/a.md", "a\n");
    repo.commit_all("docs");
    let h = head(&repo);
    let base = repo.git(&["rev-parse", "origin/main"]).trim().to_string();
    let cases = [
        (
            "not-run",
            needs_report(&repo, "not-run", &h),
            "status `not-run`",
        ),
        (
            "missing",
            repo.base().join("missing.json"),
            "cannot be read",
        ),
        (
            "other commit",
            needs_report(&repo, "pass", &base),
            "not the head",
        ),
        (
            "no commit",
            write_report(&repo, &json!({ "status": "pass", "findings": [] })),
            "names no commit",
        ),
    ];
    for (case, file, says) in cases {
        let mut req = request(&repo);
        req.needs = Some(file);
        let forge = Recorded::at(&h).approved_by(201, "decider", &h);
        let report = needs_person_with(&req, &forge).report;
        assert_eq!(report.status, RunStatus::Fail, "{case}: {report:#?}");
        assert_eq!(rules(&report), ["needs-person/class-unreadable"], "{case}");
        assert!(
            report.findings[0].message.contains(says),
            "{case}: {report:#?}"
        );
    }
}

#[test]
fn a_decider_finding_that_names_no_group_keeps_the_status_failing() {
    let repo = repo_with(NATIVE);
    repo.write("docs/a.md", "a\n");
    repo.commit_all("docs");
    let h = head(&repo);
    for rule in ["diff.decider-required", "urzua/diff.decider-required"] {
        let mut req = request(&repo);
        req.needs = Some(write_report(
            &repo,
            &json!({
                "status": "findings-present",
                "commit": h,
                "blocking": true,
                "findings": [{
                    "rule": rule,
                    "severity": "error",
                    "file": "docs/rfc/RFC-1.md",
                    "message": "Status moved from 'Draft' to 'Accepted', but no --actors file was given",
                }],
            }),
        ));
        let forge = Recorded::at(&h).approved_by(201, "decider", &h);
        let report = needs_person_with(&req, &forge).report;
        assert_eq!(report.status, RunStatus::Fail, "{rule}: {report:#?}");
        assert_eq!(rules(&report), ["needs-person/class-unreadable"], "{rule}");
        assert!(
            report.findings[0].message.contains("names no group"),
            "{report:#?}"
        );
    }
}

/// What one error finding with no `needs` does to the status of a change to a document.
fn with_finding(finding: &Value) -> (Report, String) {
    let repo = repo_with(NATIVE);
    repo.write("docs/a.md", "a\n");
    repo.commit_all("docs");
    let h = head(&repo);
    let mut req = request(&repo);
    req.needs = Some(write_report(
        &repo,
        &json!({ "status": "findings-present", "commit": h, "findings": [finding] }),
    ));
    let forge = Recorded::at(&h).approved_by(201, "decider", &h);
    let report = needs_person_with(&req, &forge).report;
    let state = posted_state(&forge).to_string();
    (report, state)
}

#[test]
fn a_record_urzua_could_not_read_needs_a_person() {
    for finding in [
        json!({ "rule": "header.required-fields", "severity": "error", "file": "docs/rfc/RFC-2.md",
            "message": "no header-shaped region found -- YAML parse error: duplicate entry with key \"Status\"" }),
        json!({ "rule": "identity.record-symlink-escapes", "severity": "warning", "file": "docs/rfc/RFC-2.md",
            "message": "is a symlink" }),
    ] {
        let (report, state) = with_finding(&finding);
        assert!(
            rules(&report).contains(&"needs-person/class-unreadable"),
            "{report:#?}"
        );
        assert_eq!(state, "failure");
    }
}

#[test]
fn a_finding_on_a_record_urzua_read_asks_for_nobody() {
    for finding in [
        json!({ "rule": "section.required", "severity": "error", "file": "docs/rfc/RFC-2.md",
            "message": "required section `## Motivation` is missing" }),
        json!({ "rule": "header.required-fields", "severity": "error", "file": "docs/rfc/RFC-2.md",
            "message": "missing required header field 'Date'",
            "suggested_action": { "kind": "edit-field", "op": "set" } }),
    ] {
        let (report, state) = with_finding(&finding);
        assert_eq!(
            rules(&report),
            ["needs-person/forge-reviews"],
            "{report:#?}"
        );
        assert_eq!(state, "success");
    }
}

#[cfg(unix)]
#[test]
fn a_link_to_a_folder_keeps_the_status_failing() {
    let repo = repo();
    std::os::unix::fs::symlink("../src", repo.root().join("docs/src")).unwrap();
    repo.commit_all("link");
    assert_fails_with(&repo, "needs-person/escalation");
}

#[test]
fn a_target_shadowed_by_a_pushed_tag_does_not_run() {
    let repo = repo();
    repo.write("src/lib.rs", "fn lib() { 1; }\n");
    repo.commit_all("lib");
    let h = head(&repo);
    // `origin/main` now names both the remote-tracking branch and this tag; git would read the
    // tag, so the target is refused rather than judged against a pushable ref.
    repo.git(&["tag", "origin/main", "HEAD"]);
    let forge = Recorded::at(&h);
    let report = judged(&repo, &forge);
    assert_eq!(report.status, RunStatus::NotRun, "{report:#?}");
    assert!(forge.posted.borrow().is_empty());
}

#[test]
fn a_target_policy_with_a_native_check_and_no_needs_report_keeps_the_status_failing() {
    let repo = repo_with(NATIVE);
    repo.write("docs/a.md", "a\n");
    repo.commit_all("docs");
    let h = head(&repo);
    let forge = Recorded::at(&h).approved_by(201, "decider", &h);
    let report = judged(&repo, &forge);
    assert_eq!(report.status, RunStatus::Fail, "{report:#?}");
    assert_eq!(rules(&report), ["needs-person/class-unreadable"]);
    let message = &report.findings[0].message;
    assert!(message.contains("`records`"), "{message}");
    assert!(message.contains("--needs"), "{message}");
    assert_eq!(posted_state(&forge), "failure");
}

#[test]
fn a_target_policy_with_a_native_check_and_a_report_with_no_group_need_is_judged_on_the_rest() {
    let repo = repo_with(NATIVE);
    repo.write("docs/a.md", "a\n");
    repo.commit_all("docs");
    let h = head(&repo);
    let reports = [
        json!({ "status": "pass", "commit": h, "findings": [] }),
        json!({
            "status": "findings-present",
            "commit": h,
            "blocking": false,
            "findings": [{ "rule": "frontmatter.missing", "severity": "warning", "message": "m" }],
        }),
    ];
    for written in reports {
        let mut req = request(&repo);
        req.needs = Some(write_report(&repo, &written));
        let forge = Recorded::at(&h);
        let report = needs_person_with(&req, &forge).report;
        assert_eq!(report.status, RunStatus::Pass, "{written}: {report:#?}");
        assert_eq!(rules(&report), ["needs-person/forge-reviews"], "{written}");
        assert_eq!(posted_state(&forge), "success");
    }
}

#[test]
fn a_target_policy_with_no_native_check_is_judged_without_a_needs_report() {
    let repo = repo();
    repo.write("docs/a.md", "a\n");
    repo.commit_all("docs");
    let forge = Recorded::at(&head(&repo));
    let report = judged(&repo, &forge);
    assert_eq!(report.status, RunStatus::Pass, "{report:#?}");
    assert_eq!(rules(&report), ["needs-person/forge-reviews"]);
    assert_eq!(posted_state(&forge), "success");
}

#[test]
fn a_pull_request_into_another_branch_is_still_judged_against_the_posters_target() {
    let repo = repo();
    repo.write("tests/a.rs", "#[test]\nfn adds() {\n}\n");
    repo.commit_all("weaken");
    let h = head(&repo);
    let mut forge = Recorded::at(&h);
    let pr = &mut forge.get.get_mut(PR).unwrap().1;
    pr["base"]["ref"] = json!("release");
    let report = judged(&repo, &forge);
    let f = report
        .findings
        .iter()
        .find(|f| f.rule == "needs-person/base-differs")
        .unwrap();
    assert_eq!(f.severity, Severity::Info);
    assert!(f.message.contains("against `main`"), "{}", f.message);
    assert!(rules(&report).contains(&"needs-person/escalation"));
}

#[test]
fn a_pull_request_that_cannot_be_read_posts_nothing() {
    let repo = repo();
    let mut forge = Recorded::at(&head(&repo));
    forge.get.remove(PR);
    let report = judged(&repo, &forge);
    assert_eq!(report.status, RunStatus::NotRun);
    assert!(forge.posted.borrow().is_empty());
}

#[test]
fn a_status_that_cannot_be_posted_is_not_run_and_claims_nothing_posted() {
    let repo = repo();
    repo.write("src/lib.rs", "fn lib() { 1; }\n");
    repo.commit_all("lib");
    let passing = head(&repo);
    repo.write("tests/a.rs", "#[test]\nfn adds() {\n}\n");
    repo.commit_all("weaken");
    let failing = head(&repo);
    for (case, h) in [("success", &passing), ("failure", &failing)] {
        repo.git(&["checkout", "-q", h]);
        let mut forge = Recorded::at(h);
        forge.post_answer = 502;
        let report = judged(&repo, &forge);
        assert_eq!(report.status, RunStatus::NotRun, "{case}: {report:#?}");
        assert_eq!(report.exit_code(), 2, "{case}");
        assert!(forge.posted.borrow().is_empty(), "{case}");
        assert_eq!(report.examined.get("posted"), Some(&0), "{case}");
        let error = report.error.as_deref().unwrap_or_default();
        assert!(error.contains(h.as_str()), "{case}: {error}");
        assert!(error.contains("HTTP 502"), "{case}: {error}");
        assert!(error.contains(case), "{case}: {error}");
    }
}

#[test]
fn a_need_with_a_field_garita_does_not_understand_stays_unmet() {
    let repo = repo();
    repo.write("docs/adr/ADR-1.md", "Status: Accepted\n");
    repo.commit_all("accept");
    let h = head(&repo);
    let mut req = request(&repo);
    req.needs = Some(write_report(
        &repo,
        &json!({
            "status": "pass",
            "commit": h,
            "findings": [{
                "rule": "urzua/diff.decider-required",
                "file": "docs/adr/ADR-1.md",
                "needs": { "group": "deciders", "count": 2 },
            }],
        }),
    ));
    let forge = Recorded::at(&h).approved_by(201, "decider", &h);
    let report = needs_person_with(&req, &forge).report;
    assert_eq!(report.status, RunStatus::Fail, "{report:#?}");
    assert_eq!(rules(&report), ["needs-person/group-unmet"]);
    assert!(
        report.findings[0].message.contains("`count`"),
        "{report:#?}"
    );
    assert_eq!(posted_state(&forge), "failure");
}

/// The report of a change to garita's config, judged with one decider finding's `needs`.
fn judged_with_needs(needs: &dyn Fn(&str, &str) -> Value, approver: &str) -> (Report, String) {
    let repo = repo();
    let main = head(&repo);
    repo.write("docs/adr/ADR-1.md", "Status: Accepted\n");
    repo.commit_all("accept");
    let h = head(&repo);
    let mut req = request(&repo);
    req.needs = Some(write_report(
        &repo,
        &json!({
            "status": "fail",
            "commit": h,
            "findings": [{
                "rule": "diff.decider-required",
                "severity": "error",
                "file": ".garita/config.yaml",
                "needs": needs(&main, &h),
            }],
        }),
    ));
    let forge = Recorded::at(&h).approved_by(777, approver, &h);
    let report = needs_person_with(&req, &forge).report;
    let state = posted_state(&forge);
    (report, state.to_string())
}

fn listed(logins: Value, resolved_at: &str) -> Value {
    json!({ "group": "maintainers", "logins": logins, "resolved_at": resolved_at })
}

#[test]
fn a_login_listed_on_the_target_branch_meets_the_need() {
    let (report, state) =
        judged_with_needs(&|main, _| listed(json!(["maintainer"]), main), "Maintainer");
    assert_eq!(report.status, RunStatus::Pass, "{report:#?}");
    assert_eq!(rules(&report), ["needs-person/group-met"]);
    assert_eq!(state, "success");

    let (report, state) =
        judged_with_needs(&|main, _| listed(json!(["maintainer"]), main), "someone");
    assert_eq!(rules(&report), ["needs-person/group-unmet"], "{report:#?}");
    assert_eq!(state, "failure");
}

#[test]
fn a_list_not_read_from_the_target_branch_meets_nothing() {
    for (case, resolved_at) in [
        ("the pull request's own head", None),
        ("an unknown commit", Some(json!("0".repeat(40)))),
        ("a branch name", Some(json!("main"))),
        ("no commit", Some(Value::Null)),
    ] {
        let (report, state) = judged_with_needs(
            &|_, h| {
                let mut needs = listed(json!(["maintainer"]), h);
                if let Some(at) = &resolved_at {
                    needs["resolved_at"] = at.clone();
                }
                needs
            },
            "maintainer",
        );
        assert_eq!(
            rules(&report),
            ["needs-person/class-unreadable"],
            "{case}: {report:#?}"
        );
        assert_eq!(state, "failure", "{case}");
    }
}

const PROTECTED: &str = "  protected: [\".urzua/config.yaml\"]\n";

fn edit_policy(repo: &Repo, edits: &[(&str, &str)]) {
    let path = ".garita/config.yaml";
    let mut text = fs::read_to_string(repo.root().join(path)).unwrap();
    for (from, to) in edits {
        assert!(text.contains(from), "{from}");
        text = text.replace(from, to);
    }
    repo.write(path, &text);
}

#[test]
fn a_list_in_a_file_that_needs_no_person_meets_nothing() {
    let unprotected = |repo: &Repo| edit_policy(repo, &[(PROTECTED, "")]);
    let protected =
        |repo: &Repo| edit_policy(repo, &[("  match:\n", &format!("{PROTECTED}  match:\n"))]);
    // The class garita's own config always gets asks for nobody; the list's does.
    let policy_open = |repo: &Repo| {
        let guarded = "    - { name: guarded, approvals: 1 }\n";
        edit_policy(
            repo,
            &[
                (PROTECTED, ""),
                (
                    guarded,
                    &format!("{guarded}    - {{ name: top, approvals: 0 }}\n"),
                ),
                (
                    "  match:\n",
                    "  match:\n    - { paths: [\".urzua/config.yaml\"], class: guarded }\n",
                ),
            ],
        );
    };
    let removed = |repo: &Repo| fs::remove_file(repo.root().join(".urzua/config.yaml")).unwrap();
    let linked = |repo: &Repo| {
        removed(repo);
        repo.write("docs/people.yaml", "schema_version: 2\n");
        std::os::unix::fs::symlink(
            "../docs/people.yaml",
            repo.root().join(".urzua/config.yaml"),
        )
        .unwrap();
    };
    let none = |_: &Repo| {};
    type Step<'a> = &'a dyn Fn(&Repo);
    let set_up = Some("the list is not protected");
    let cases: [(&str, Step, Step, Option<&str>); 8] = [
        ("protected at both", &none, &none, None),
        ("unprotected at both", &unprotected, &none, set_up),
        ("unprotected since", &none, &unprotected, set_up),
        (
            "protected only since",
            &unprotected,
            &protected,
            Some("update it from the target branch"),
        ),
        ("a link to a file that is not", &linked, &none, set_up),
        ("made a link since", &none, &linked, set_up),
        ("no such file", &removed, &none, set_up),
        (
            "the policy itself needs no person",
            &policy_open,
            &none,
            set_up,
        ),
    ];
    for (case, first, then, refused) in cases {
        let repo = repo();
        repo.git(&["checkout", "-q", "--detach", "origin/main"]);
        first(&repo);
        repo.git(&["add", "-A"]);
        repo.git(&["commit", "-q", "--allow-empty", "-m", "first"]);
        let listed_at = head(&repo);
        then(&repo);
        repo.git(&["add", "-A"]);
        repo.git(&["commit", "-q", "--allow-empty", "-m", "then"]);
        let tip = head(&repo);
        repo.git(&["update-ref", "refs/remotes/origin/main", &tip]);
        repo.git(&["checkout", "-q", "-B", "feature", &listed_at]);
        repo.write("docs/adr/ADR-1.md", "Status: Accepted\n");
        repo.commit_all("accept");
        let h = head(&repo);
        let mut req = request(&repo);
        req.needs = Some(write_report(
            &repo,
            &json!({
                "status": "fail",
                "commit": h,
                "findings": [{
                    "rule": "diff.decider-required",
                    "needs": listed(json!(["maintainer"]), &listed_at),
                }],
            }),
        ));
        let forge = Recorded::at(&h).approved_by(777, "maintainer", &h);
        let report = needs_person_with(&req, &forge).report;
        assert_eq!(
            report.status == RunStatus::Pass,
            refused.is_none(),
            "{case}: {report:#?}"
        );
        if let Some(why) = refused {
            assert!(
                report.findings.iter().any(|f| f.message.contains(why)),
                "{case}: {report:#?}"
            );
        }
    }
}

#[test]
fn a_need_that_lists_nobody_stays_unmet() {
    for needs in [
        json!({ "group": "deciders" }),
        json!({ "group": "deciders", "logins": null }),
        json!({ "group": "deciders", "logins": [] }),
    ] {
        let (report, state) = judged_with_needs(
            &|main, _| {
                let mut needs = needs.clone();
                needs["resolved_at"] = json!(main);
                needs
            },
            "decider",
        );
        assert_eq!(
            rules(&report),
            ["needs-person/group-unmet"],
            "{needs}: {report:#?}"
        );
        assert_eq!(state, "failure", "{needs}");
    }
}

#[test]
fn a_list_from_a_commit_that_only_came_in_on_a_merged_branch_meets_nothing() {
    let repo = repo();
    repo.git(&["checkout", "-q", "-b", "side", "origin/main"]);
    repo.write("docs/side.md", "one\n");
    repo.commit_all("lists a friend");
    let inner = head(&repo);
    repo.write("docs/side.md", "two\n");
    repo.commit_all("takes them off");
    repo.git(&["checkout", "-q", "-b", "merged", "origin/main"]);
    repo.git(&["merge", "-q", "--no-ff", "-m", "merge side", "side"]);
    let merge = head(&repo);
    repo.git(&["update-ref", "refs/remotes/origin/main", &merge]);
    for (at, met) in [(&inner, false), (&merge, true)] {
        repo.git(&["checkout", "-q", "-B", "feature", at]);
        repo.write("docs/adr/ADR-1.md", "Status: Accepted\n");
        repo.commit_all("accept");
        let h = head(&repo);
        let mut req = request(&repo);
        req.needs = Some(write_report(
            &repo,
            &json!({
                "status": "fail",
                "commit": h,
                "findings": [{
                    "rule": "diff.decider-required",
                    "needs": listed(json!(["friend"]), at),
                }],
            }),
        ));
        let forge = Recorded::at(&h).approved_by(777, "friend", &h);
        let report = needs_person_with(&req, &forge).report;
        assert_eq!(report.status == RunStatus::Pass, met, "{report:#?}");
        assert_eq!(
            posted_state(&forge),
            if met { "success" } else { "failure" }
        );
    }
}

#[test]
fn a_list_that_is_not_of_logins_stays_unmet() {
    for logins in [
        json!("maintainer"),
        json!(["maintainer", 7]),
        json!(["maintainer", " "]),
    ] {
        let (report, state) =
            judged_with_needs(&|main, _| listed(logins.clone(), main), "maintainer");
        assert_eq!(
            rules(&report),
            ["needs-person/group-unmet"],
            "{logins}: {report:#?}"
        );
        assert!(
            report.findings[0].message.contains("`logins`"),
            "{report:#?}"
        );
        assert_eq!(state, "failure", "{logins}");
    }
}

#[test]
fn only_failure_withholds_a_success_and_still_posts_a_failure() {
    let repo = repo();
    repo.write("src/lib.rs", "fn lib() { 1; }\n");
    repo.commit_all("lib");
    let mut req = request(&repo);
    req.only_failure = true;
    let forge = Recorded::at(&head(&repo));
    let report = needs_person_with(&req, &forge).report;
    assert_eq!(report.status, RunStatus::Pass, "{report:#?}");
    assert!(forge.posted.borrow().is_empty());
    assert_eq!(report.examined.get("posted"), Some(&0));
    assert!(
        rules(&report).contains(&"needs-person/success-withheld"),
        "{report:#?}"
    );

    repo.write("tests/a.rs", "#[test]\nfn adds() {\n}\n");
    repo.commit_all("weaken");
    let forge = Recorded::at(&head(&repo));
    let report = needs_person_with(&req, &forge).report;
    assert_eq!(report.status, RunStatus::Fail, "{report:#?}");
    assert_eq!(posted_state(&forge), "failure");
    assert_eq!(report.examined.get("posted"), Some(&1));
}
