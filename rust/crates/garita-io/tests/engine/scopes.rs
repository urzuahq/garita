use garita_core::report::{CheckStatus, ScopeKind, Severity, Trigger};

use crate::support::{Repo, check, finding, git_in, run_rules};

fn recorder_config(repo: &Repo, extra: &str) -> String {
    let tool = repo.recorder("tool");
    format!("schema_version: 1\nchecks:\n  tool:\n    run: {tool} {{files}}\n{extra}")
}

fn files_seen(repo: &Repo) -> Vec<String> {
    let log = repo.log("tool");
    let mut files: Vec<String> = log
        .iter()
        .flat_map(|line| {
            line.split_once('|')
                .unwrap()
                .1
                .split(' ')
                .map(str::to_string)
        })
        .filter(|w| !w.is_empty())
        .collect();
    files.sort();
    files
}

#[test]
fn staged_scope_sees_only_staged_files() {
    let repo = Repo::new();
    repo.config(&recorder_config(&repo, ""));
    repo.write("a.ts", "a\n");
    repo.write("b.ts", "b\n");
    repo.stage(&["a.ts"]);
    let out = repo.run();
    assert_eq!(files_seen(&repo), ["a.ts"]);
    let scope = out.report.scope.as_ref().unwrap();
    assert_eq!(scope.kind, ScopeKind::Staged);
    assert_eq!(scope.files.as_deref(), Some(&["a.ts".to_string()][..]));
    assert_eq!(out.report.commit, None);
}

#[test]
fn changed_scope_sees_the_files_changed_against_the_base() {
    let repo = Repo::new();
    repo.config(&recorder_config(&repo, ""));
    repo.write("old.ts", "o\n");
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.write("new.ts", "n\n");
    repo.commit_all("change");
    let mut request = repo.request(Trigger::Push);
    request.base = Some("main".into());
    let out = repo.run_request(&request);
    assert_eq!(files_seen(&repo), ["new.ts"]);
    assert_eq!(out.report.scope.as_ref().unwrap().kind, ScopeKind::Changed);
    assert!(out.report.commit.is_some());
    assert!(!run_rules(&out.report).contains(&"scope-widened"));
}

#[test]
fn changed_scope_finds_a_default_base_without_being_told() {
    let repo = Repo::new();
    repo.config(&recorder_config(&repo, ""));
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.write("new.ts", "n\n");
    repo.commit_all("change");
    repo.run_at(Trigger::Push);
    assert_eq!(files_seen(&repo), ["new.ts"]);
}

#[test]
fn a_missing_base_widens_to_all_with_scope_widened() {
    let repo = Repo::with_branch("trunk");
    repo.config(&recorder_config(&repo, "    globs: ['*.ts']\n"));
    repo.write("a.ts", "a\n");
    repo.commit_all("one");
    let out = repo.run_at(Trigger::Push);
    let f = finding(&out.report, "scope-widened");
    assert_eq!((f.severity, f.check.as_deref()), (Severity::Info, None));
    assert!(f.message.contains("no base ref"), "{}", f.message);
    assert_eq!(out.report.scope.as_ref().unwrap().kind, ScopeKind::All);
    assert_eq!(files_seen(&repo), ["a.ts"]);
}

#[test]
fn a_shallow_clone_widens_to_all_with_scope_widened() {
    let origin = Repo::new();
    origin.write("a.ts", "a\n");
    origin.commit_all("one");
    origin.write("b.ts", "b\n");
    origin.commit_all("two");
    origin.git(&["switch", "-q", "-c", "feature", "HEAD~1"]);
    origin.write("c.ts", "c\n");
    origin.commit_all("three");
    origin.git(&["switch", "-q", "main"]);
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
    let repo = origin.adopt("clone");
    repo.config(&recorder_config(&repo, "    globs: ['*.ts']\n"));
    let out = repo.run_at(Trigger::Push);
    let f = finding(&out.report, "scope-widened");
    assert!(f.message.contains("shallow"), "{}", f.message);
    assert_eq!(files_seen(&repo), ["a.ts", "c.ts"]);
}

#[test]
fn files_replace_the_triggers_scope() {
    let repo = Repo::new();
    repo.config(&recorder_config(&repo, ""));
    repo.write("a.ts", "a\n");
    repo.write("b.ts", "b\n");
    repo.stage(&["a.ts"]);
    let mut request = repo.request(Trigger::Commit);
    request.files = Some(vec!["./b.ts".into()]);
    let out = repo.run_request(&request);
    assert_eq!(files_seen(&repo), ["b.ts"]);
    assert_eq!(
        out.report.scope.as_ref().unwrap().files.as_deref(),
        Some(&["b.ts".to_string()][..])
    );
}

#[test]
fn files_outside_the_repository_are_not_run() {
    let repo = Repo::new();
    repo.config(&recorder_config(&repo, ""));
    let mut request = repo.request(Trigger::Commit);
    request.files = Some(vec!["../x.ts".into()]);
    let out = repo.run_request(&request);
    assert_eq!(out.exit_code(), 2);
    assert!(repo.log("tool").is_empty());
}

#[test]
fn a_partly_staged_file_is_a_warning_once() {
    let repo = Repo::new();
    repo.config(&recorder_config(&repo, ""));
    repo.write("a.ts", "a\n");
    repo.stage(&["a.ts"]);
    repo.write("a.ts", "a changed\n");
    let out = repo.run();
    let found: Vec<_> = out
        .report
        .findings
        .iter()
        .filter(|f| f.rule == "partly-staged")
        .collect();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].check, None);
    assert_eq!(found[0].severity, Severity::Warning);
    assert_eq!(found[0].file.as_deref(), Some("a.ts"));
    assert_eq!(out.exit_code(), 0);
}

#[test]
fn globs_and_exclude_choose_a_checks_files() {
    let repo = Repo::new();
    repo.config(&recorder_config(
        &repo,
        "    globs: ['**/*.{ts,tsx}']\n    exclude: ['gen/**']\n",
    ));
    for f in ["a.ts", "src/b.tsx", "c.js", "gen/d.ts"] {
        repo.write(f, "x\n");
    }
    repo.stage(&["."]);
    repo.run();
    assert_eq!(files_seen(&repo), ["a.ts", "src/b.tsx"]);
}

fn partition_repo() -> Repo {
    let repo = Repo::new();
    let log = repo.log_path("lint");
    let dirty = crate::support::replay_body("oxlint@1.94.0/one-error-in-package-json");
    let clean = crate::support::replay_body("oxlint@1.94.0/clean-json");
    let tool = repo.tool(
        "oxlint",
        &format!(
            "printf '%s|%s\\n' \"$PWD\" \"$*\" >> '{}'\ncase \"$PWD\" in\n*/packages/app) {dirty};;\n*) {clean};;\nesac",
            log.display()
        ),
    );
    repo.config(&format!(
        "schema_version: 1\nchecks:\n  lint:\n    run: {tool} {{files}}\n    parser: oxlint\n    \
         partition: {{ by: dir, roots: ['packages/*'] }}\n    exclude: ['packages/docs/**']\n"
    ));
    let files = [
        "packages/app/src/lint-error.ts",
        "packages/lib/src/b.ts",
        "packages/docs/c.ts",
        "tools/d.ts",
    ];
    for f in files {
        repo.write(f, "x\n");
    }
    repo.stage(&files);
    repo
}

#[test]
fn partition_runs_once_per_root_with_paths_rebased_and_findings_mapped_back() {
    let repo = partition_repo();
    let out = repo.run();
    let root = repo.root();
    let mut log = repo.log("lint");
    log.sort();
    assert_eq!(
        log,
        [
            format!(
                "{}/packages/app|src/lint-error.ts --format=json",
                root.display()
            ),
            format!("{}/packages/lib|src/b.ts --format=json", root.display()),
        ]
    );
    let f = out
        .report
        .findings
        .iter()
        .find(|f| f.severity == Severity::Error)
        .unwrap();
    assert_eq!(f.file.as_deref(), Some("packages/app/src/lint-error.ts"));
    assert_eq!(f.line.map(|l| l.get()), Some(2));
    let outside = finding(&out.report, "outside-root");
    assert_eq!(outside.severity, Severity::Info);
    assert!(
        outside.message.starts_with("1 file in scope lies outside"),
        "{}",
        outside.message
    );
    assert_eq!(check(&out.report, "lint").status, CheckStatus::Fail);
    let receipt = repo.receipt_of(&out.report);
    assert!(
        receipt.checks[0].command.contains("(cd packages/app && "),
        "{}",
        receipt.checks[0].command
    );
    assert!(receipt.checks[0].command.contains("; (cd packages/lib && "));
}

#[test]
fn cwd_runs_the_check_inside_that_directory() {
    let repo = Repo::new();
    let tool = repo.recorder("tool");
    repo.config(&format!(
        "schema_version: 1\nchecks:\n  tool:\n    run: {tool} {{files}}\n    cwd: web\n"
    ));
    repo.write("web/a.ts", "a\n");
    repo.write("b.ts", "b\n");
    repo.stage(&["web/a.ts", "b.ts"]);
    let out = repo.run();
    assert_eq!(
        repo.log("tool"),
        [format!("{}/web|a.ts", repo.root().display())]
    );
    assert_eq!(
        finding(&out.report, "outside-root").severity,
        Severity::Info
    );
}

#[test]
fn outside_root_counts_files_in_plural_only_for_a_check_given_files() {
    let repo = Repo::new();
    let tool = repo.recorder("tool");
    let whole = repo.recorder("whole");
    repo.config(&format!(
        "schema_version: 1\nchecks:\n  tool:\n    run: {tool} {{files}}\n    cwd: web\n  \
         whole:\n    run: {whole}\n    cwd: web\n"
    ));
    repo.write("web/a.ts", "a\n");
    repo.write("b.ts", "b\n");
    repo.write("c.ts", "c\n");
    repo.stage(&["web/a.ts", "b.ts", "c.ts"]);
    let out = repo.run();
    let outside: Vec<_> = out
        .report
        .findings
        .iter()
        .filter(|f| f.rule == "outside-root")
        .collect();
    assert_eq!(outside.len(), 1, "{:#?}", out.report.findings);
    assert_eq!(outside[0].check.as_deref(), Some("tool"));
    assert!(
        outside[0]
            .message
            .starts_with("2 files in scope lie outside"),
        "{}",
        outside[0].message
    );
    assert_eq!(repo.log("whole").len(), 1);
}

#[test]
fn a_missing_cwd_is_not_run() {
    let repo = Repo::new();
    let tool = repo.recorder("tool");
    repo.config(&format!(
        "schema_version: 1\nchecks:\n  tool:\n    run: {tool}\n    cwd: nowhere\n"
    ));
    let out = repo.run();
    assert_eq!(out.exit_code(), 2);
    assert!(out.report.error.as_deref().unwrap().contains("nowhere"));
}

#[test]
fn partly_staged_follows_the_staged_scope_not_the_trigger() {
    let repo = Repo::new();
    let config = recorder_config(&repo, "");
    repo.config(&config.replacen(
        "checks:",
        "triggers:\n  push: { scope: staged }\nchecks:",
        1,
    ));
    repo.write("a.ts", "a\n");
    repo.stage(&["a.ts"]);
    repo.write("a.ts", "a changed\n");
    let at_push = repo.run_at(Trigger::Push);
    assert_eq!(run_rules(&at_push.report), ["partly-staged"]);
    let at_ci = repo.run_at(Trigger::Ci);
    assert!(!run_rules(&at_ci.report).contains(&"partly-staged"));
    let mut request = repo.request(Trigger::Commit);
    request.files = Some(vec!["a.ts".into()]);
    let explicit = repo.run_request(&request);
    assert!(run_rules(&explicit.report).is_empty());
}

fn failing_files_check(repo: &Repo) {
    let tool = repo.tool("lint", "echo \"bad: $*\" >&2; exit 1");
    repo.config(&format!(
        "schema_version: 1\nchecks:\n  lint:\n    run: {tool} {{files}}\n    globs: ['*.ts']\n"
    ));
}

#[test]
fn on_main_with_no_remote_the_push_scope_widens_instead_of_passing_on_nothing() {
    let repo = Repo::new();
    failing_files_check(&repo);
    repo.write("a.ts", "a\n");
    repo.commit_all("one");
    let out = repo.run_at(Trigger::Push);
    let f = finding(&out.report, "scope-widened");
    assert!(f.message.contains("passed over"), "{}", f.message);
    assert_eq!(out.report.scope.as_ref().unwrap().kind, ScopeKind::All);
    assert_eq!(check(&out.report, "lint").status, CheckStatus::Fail);
    assert_eq!(out.exit_code(), 1);
}

#[test]
fn a_local_main_behind_a_feature_branch_is_still_the_base() {
    let repo = Repo::new();
    failing_files_check(&repo);
    repo.write("old.ts", "o\n");
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.write("new.ts", "n\n");
    repo.commit_all("change");
    let out = repo.run_at(Trigger::Push);
    assert_eq!(out.report.scope.as_ref().unwrap().kind, ScopeKind::Changed);
    assert_eq!(
        out.report.scope.as_ref().unwrap().files.as_deref(),
        Some(&["new.ts".to_string()][..])
    );
    assert!(!run_rules(&out.report).contains(&"scope-widened"));
}

#[test]
fn a_remote_base_equal_to_head_is_an_empty_change_and_checks_skip_with_no_input() {
    let origin = Repo::new();
    origin.write("a.ts", "a\n");
    origin.commit_all("one");
    let url = format!("file://{}", origin.root().display());
    let clone = origin.base().join("clone");
    git_in(
        origin.base(),
        &["clone", "-q", &url, clone.to_str().unwrap()],
    );
    let repo = origin.adopt("clone");
    failing_files_check(&repo);
    let out = repo.run_at(Trigger::Push);
    assert_eq!(out.report.scope.as_ref().unwrap().kind, ScopeKind::Changed);
    assert_eq!(check(&out.report, "lint").status, CheckStatus::Skipped);
    assert_eq!(finding(&out.report, "no-input").severity, Severity::Info);
    assert_eq!(out.exit_code(), 0);
}

#[test]
fn an_explicit_base_equal_to_head_is_honoured_and_says_the_change_is_empty() {
    let repo = Repo::new();
    failing_files_check(&repo);
    repo.write("a.ts", "a\n");
    repo.commit_all("one");
    let mut request = repo.request(Trigger::Push);
    request.base = Some("HEAD".into());
    let out = repo.run_request(&request);
    let f = finding(&out.report, "base-is-head");
    assert_eq!(f.severity, Severity::Info);
    assert_eq!(out.report.scope.as_ref().unwrap().kind, ScopeKind::Changed);
    assert_eq!(check(&out.report, "lint").status, CheckStatus::Skipped);
}

/// `main` with one commit, and the checked-out `feature` one commit past it; no remote.
fn feature_off_local_main() -> Repo {
    let repo = Repo::new();
    repo.config(&recorder_config(&repo, "    on: [commit, push, ci]\n"));
    repo.write("old.ts", "o\n");
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.write("new.ts", "n\n");
    repo.commit_all("change");
    repo
}

#[test]
fn ci_without_base_never_falls_back_on_a_local_branch() {
    let repo = feature_off_local_main();
    let out = repo.run_unfetched(&repo.request(Trigger::Ci));
    assert_eq!(out.exit_code(), 2);
    assert!(out.report.checks.is_empty());
    let error = out.report.error.as_deref().unwrap();
    assert!(
        error.contains("origin/HEAD, origin/main, origin/master"),
        "{error}"
    );
    assert!(error.contains("pass --base"), "{error}");
    assert!(repo.log("tool").is_empty());
}

#[test]
fn ci_measures_against_a_remote_tracking_ref() {
    let repo = feature_off_local_main();
    repo.config(&format!(
        "triggers: {{ ci: {{ scope: changed }} }}\n{}",
        recorder_config(&repo, "    on: [ci]\n")
    ));
    repo.commit_all("ci scope");
    repo.git(&["update-ref", "refs/remotes/origin/main", "main"]);
    let out = repo.run_unfetched(&repo.request(Trigger::Ci));
    assert_eq!(out.exit_code(), 0, "{:?}", out.report.error);
    assert_eq!(files_seen(&repo), [".garita/config.yaml", "new.ts"]);
    assert!(!run_rules(&out.report).contains(&"base-local"));
}

#[test]
fn ci_with_base_may_name_a_local_branch() {
    let repo = feature_off_local_main();
    let mut request = repo.request(Trigger::Ci);
    request.base = Some("main".into());
    let out = repo.run_unfetched(&request);
    assert_eq!(out.exit_code(), 0, "{:?}", out.report.error);
    assert!(!run_rules(&out.report).contains(&"base-local"));
}

#[test]
fn ci_in_a_repository_with_no_commit_needs_no_base() {
    let repo = Repo::new();
    repo.config(&recorder_config(&repo, "    on: [ci]\n"));
    let out = repo.run_unfetched(&repo.request(Trigger::Ci));
    assert_eq!(out.exit_code(), 0, "{:?}", out.report.error);
}

#[test]
fn push_falling_back_on_a_local_branch_names_it() {
    let repo = feature_off_local_main();
    let out = repo.run_at(Trigger::Push);
    assert_eq!(out.exit_code(), 0, "{:?}", out.report.error);
    assert_eq!(files_seen(&repo), ["new.ts"]);
    let f = finding(&out.report, "base-local");
    assert_eq!((f.severity, f.check.as_deref()), (Severity::Info, None));
    assert!(f.message.contains("local branch `main`"), "{}", f.message);
}

#[test]
fn garita_risk_falling_back_on_a_local_branch_names_it() {
    let repo = feature_off_local_main();
    let report = garita_io::engine::risk(&repo.root(), "0.1.0", None);
    let f = finding(&report, "base-local");
    assert!(f.message.contains("local branch `main`"), "{}", f.message);
}

#[test]
fn a_remote_tracking_base_adds_no_local_finding_at_push() {
    let repo = feature_off_local_main();
    repo.git(&["update-ref", "refs/remotes/origin/main", "main"]);
    let out = repo.run_at(Trigger::Push);
    assert!(!run_rules(&out.report).contains(&"base-local"));
}

/// `main` two commits deep with `origin/main` at its tip, the checked-out `feature` one commit past
/// it, and `shadow` run to make a ref named `origin/main` at `main`'s first commit.
fn feature_with_a_shadowed_origin_main(shadow: &[&str]) -> Repo {
    let repo = Repo::new();
    repo.config(&format!(
        "triggers: {{ ci: {{ scope: changed }} }}\n{}",
        recorder_config(&repo, "    on: [ci]\n")
    ));
    repo.write("old.ts", "o\n");
    repo.commit_all("base");
    repo.write("mid.ts", "m\n");
    repo.commit_all("mid");
    repo.git(&["update-ref", "refs/remotes/origin/main", "main"]);
    let mut args = shadow.to_vec();
    args.extend(["origin/main", "main~1"]);
    repo.git(&args);
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.write("new.ts", "n\n");
    repo.commit_all("change");
    repo
}

#[test]
fn ci_measures_against_the_remote_tracking_ref_not_a_tag_or_branch_sharing_its_name() {
    for shadow in [&["tag"][..], &["branch"][..]] {
        let repo = feature_with_a_shadowed_origin_main(shadow);
        let out = repo.run_unfetched(&repo.request(Trigger::Ci));
        assert_eq!(out.exit_code(), 0, "{:?}", out.report.error);
        assert_eq!(files_seen(&repo), ["new.ts"], "{shadow:?}");
    }
}

/// `feature` with `origin/master` one commit behind `origin/main`, as after a rename, and
/// `origin/HEAD` pointing at `head` when given.
fn renamed_default(head: Option<&str>) -> Repo {
    let repo = feature_off_local_main();
    repo.config(&format!(
        "triggers: {{ ci: {{ scope: changed }} }}\n{}",
        recorder_config(&repo, "    on: [push, ci]\n")
    ));
    repo.commit_all("ci scope");
    repo.git(&["update-ref", "refs/remotes/origin/master", "main"]);
    repo.git(&["update-ref", "refs/remotes/origin/main", "feature~1"]);
    repo.git(&["update-ref", "refs/remotes/origin/develop", "feature~1"]);
    if let Some(head) = head {
        let to = format!("refs/remotes/origin/{head}");
        repo.git(&["symbolic-ref", "refs/remotes/origin/HEAD", &to]);
    }
    repo
}

#[test]
fn ci_without_base_stops_when_main_and_master_disagree() {
    for head in [None, Some("master"), Some("main")] {
        let repo = renamed_default(head);
        let out = repo.run_unfetched(&repo.request(Trigger::Ci));
        assert_eq!(out.exit_code(), 2, "{head:?}: {:#?}", out.report);
        assert!(out.report.checks.is_empty());
        let error = out.report.error.as_deref().unwrap();
        assert!(
            error.contains("origin/main and origin/master") && error.contains("pass --base"),
            "{error}"
        );
        assert!(repo.log("tool").is_empty());
    }
}

#[test]
fn ci_goes_on_when_the_default_branch_is_clear_beside_main_and_master() {
    let named = renamed_default(Some("master"));
    let mut request = named.request(Trigger::Ci);
    request.base = Some("origin/main".into());
    let out = named.run_unfetched(&request);
    assert_eq!(out.exit_code(), 0, "{:?}", out.report.error);
    assert_eq!(files_seen(&named), [".garita/config.yaml"]);

    let third = renamed_default(Some("develop"));
    let out = third.run_unfetched(&third.request(Trigger::Ci));
    assert_eq!(out.exit_code(), 0, "{:?}", out.report.error);

    let same = renamed_default(Some("master"));
    same.git(&[
        "update-ref",
        "refs/remotes/origin/master",
        "refs/remotes/origin/main",
    ]);
    let out = same.run_unfetched(&same.request(Trigger::Ci));
    assert_eq!(out.exit_code(), 0, "{:?}", out.report.error);
}

#[test]
fn push_measures_against_the_local_branch_not_a_tag_sharing_its_name() {
    let repo = feature_off_local_main();
    repo.git(&["switch", "-q", "main"]);
    repo.write("mid.ts", "m\n");
    repo.commit_all("mid");
    repo.git(&["tag", "main", "main~1"]);
    repo.git(&["switch", "-q", "feature"]);
    repo.git(&["rebase", "-q", "refs/heads/main"]);
    let out = repo.run_at(Trigger::Push);
    assert_eq!(out.exit_code(), 0, "{:?}", out.report.error);
    assert_eq!(files_seen(&repo), ["new.ts"]);
}

#[test]
fn ci_reports_an_unsatisfied_requires_before_a_missing_remote_base() {
    let repo = feature_off_local_main();
    repo.config(&format!(
        "requires: '>=9.0.0'\n{}",
        recorder_config(&repo, "    on: [ci]\n")
    ));
    repo.commit_all("requires");
    let out = repo.run_unfetched(&repo.request(Trigger::Ci));
    assert_eq!(out.exit_code(), 2);
    let error = out.report.error.as_deref().unwrap();
    assert!(error.contains(">=9.0.0"), "{error}");
    assert!(!error.contains("pass --base"), "{error}");
}
