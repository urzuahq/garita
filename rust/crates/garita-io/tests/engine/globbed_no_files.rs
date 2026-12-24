use garita_core::report::{CheckStatus, RunStatus, Trigger};

use crate::support::{Repo, check, rules};

fn config(repo: &Repo, extra: &str) -> String {
    let tool = repo.recorder("tool");
    format!(
        "schema_version: 1\ntriggers:\n  ci: {{ scope: changed }}\nchecks:\n  tool:\n    run: {tool}\n    on: [commit, push, ci]\n{extra}"
    )
}

fn feature(repo: &Repo, edit: &str) {
    repo.write("records/a.json", "a\n");
    repo.write("docs/a.md", "a\n");
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.write(edit, "edited\n");
    repo.commit_all("head");
}

fn assert_skipped(repo: &Repo, trigger: Trigger) {
    let out = repo.run_at(trigger);
    let r = &out.report;
    assert_eq!(check(r, "tool").status, CheckStatus::Skipped, "{r:#?}");
    assert_eq!(rules(r, "tool"), ["no-input"]);
    assert_eq!(r.status, RunStatus::Pass);
    assert_eq!(out.exit_code(), 0);
    assert!(repo.log("tool").is_empty());
}

fn assert_ran(repo: &Repo, trigger: Trigger) {
    let out = repo.run_at(trigger);
    let r = &out.report;
    assert_eq!(check(r, "tool").status, CheckStatus::Pass, "{r:#?}");
    assert!(rules(r, "tool").is_empty());
    assert_eq!(repo.log("tool").len(), 1);
}

#[test]
fn a_globbed_check_without_files_is_skipped_at_commit_when_nothing_staged_matches() {
    let repo = Repo::new();
    repo.config(&config(&repo, "    globs: ['records/**']\n"));
    repo.write("docs/a.md", "a\n");
    repo.stage(&["docs/a.md"]);
    assert_skipped(&repo, Trigger::Commit);
}

#[test]
fn a_globbed_check_without_files_runs_at_commit_when_a_staged_file_matches() {
    let repo = Repo::new();
    repo.config(&config(&repo, "    globs: ['records/**']\n"));
    repo.write("records/a.json", "a\n");
    repo.stage(&["records/a.json"]);
    assert_ran(&repo, Trigger::Commit);
}

#[test]
fn a_globbed_check_without_files_is_skipped_at_push_when_the_change_matches_nothing() {
    let repo = Repo::new();
    repo.config(&config(&repo, "    globs: ['records/**']\n"));
    feature(&repo, "docs/a.md");
    assert_skipped(&repo, Trigger::Push);
}

#[test]
fn a_globbed_check_without_files_runs_at_push_when_the_change_matches() {
    let repo = Repo::new();
    repo.config(&config(&repo, "    globs: ['records/**']\n"));
    feature(&repo, "records/a.json");
    assert_ran(&repo, Trigger::Push);
}

#[test]
fn at_ci_with_scope_all_a_globbed_check_runs_whenever_a_matching_file_exists() {
    let repo = Repo::new();
    let tool = repo.recorder("tool");
    repo.config(&format!(
        "schema_version: 1\nchecks:\n  tool:\n    run: {tool}\n    globs: ['records/**']\n    on: [ci]\n"
    ));
    repo.write("records/a.json", "a\n");
    repo.write("docs/a.md", "a\n");
    repo.commit_all("base");
    assert_ran(&repo, Trigger::Ci);
}

#[test]
fn at_ci_with_scope_all_a_globbed_check_is_skipped_when_no_file_matches() {
    let repo = Repo::new();
    repo.config(&config(&repo, "    globs: ['records/**']\n"));
    repo.write("docs/a.md", "a\n");
    repo.commit_all("base");
    let out = repo.run_at(Trigger::Ci);
    assert_eq!(
        check(&out.report, "tool").status,
        CheckStatus::Skipped,
        "{:#?}",
        out.report
    );
}

#[test]
fn exclude_narrows_what_counts_as_a_match() {
    let repo = Repo::new();
    repo.config(&config(
        &repo,
        "    globs: ['records/**']\n    exclude: ['records/gen/**']\n",
    ));
    repo.write("records/gen/a.json", "a\n");
    repo.stage(&["records/gen/a.json"]);
    assert_skipped(&repo, Trigger::Commit);
}

#[test]
fn cwd_does_not_narrow_what_counts_as_a_match() {
    let repo = Repo::new();
    repo.config(&config(&repo, "    globs: ['records/**']\n    cwd: docs\n"));
    repo.write("records/a.json", "a\n");
    repo.write("docs/a.md", "a\n");
    repo.stage(&["records/a.json"]);
    assert_ran(&repo, Trigger::Commit);
}

#[test]
fn a_staged_deletion_matching_the_globs_runs_the_check() {
    let repo = Repo::new();
    repo.config(&config(&repo, "    globs: ['records/**']\n"));
    repo.write("records/a.json", "a\n");
    repo.commit_all("base");
    repo.git(&["rm", "-q", "records/a.json"]);
    assert_ran(&repo, Trigger::Commit);
}

#[test]
fn a_staged_deletion_matching_nothing_is_skipped() {
    let repo = Repo::new();
    repo.config(&config(&repo, "    globs: ['records/**']\n"));
    repo.write("docs/a.md", "a\n");
    repo.commit_all("base");
    repo.git(&["rm", "-q", "docs/a.md"]);
    assert_skipped(&repo, Trigger::Commit);
}

#[test]
fn a_rename_away_from_the_globs_runs_the_check() {
    let repo = Repo::new();
    repo.config(&config(&repo, "    globs: ['records/**']\n"));
    repo.write("records/a.json", "a\n");
    repo.write("docs/a.md", "a\n");
    repo.commit_all("base");
    repo.git(&["mv", "records/a.json", "docs/a.json"]);
    assert_ran(&repo, Trigger::Commit);
}

#[test]
fn a_deletion_in_the_change_matching_the_globs_runs_the_check_at_push() {
    let repo = Repo::new();
    repo.config(&config(&repo, "    globs: ['records/**']\n"));
    feature(&repo, "docs/a.md");
    repo.git(&["rm", "-q", "records/a.json"]);
    repo.commit_all("delete");
    assert_ran(&repo, Trigger::Push);
}

#[test]
fn a_check_without_globs_and_without_files_always_runs() {
    let repo = Repo::new();
    repo.config(&config(&repo, ""));
    repo.write("docs/a.md", "a\n");
    repo.stage(&["docs/a.md"]);
    assert_ran(&repo, Trigger::Commit);
}

#[test]
fn a_check_without_globs_and_without_files_runs_at_push_on_a_change_touching_nothing_of_its_own() {
    let repo = Repo::new();
    repo.config(&config(&repo, ""));
    feature(&repo, "docs/a.md");
    assert_ran(&repo, Trigger::Push);
}

/// Replaces `records/a.json` with a symlink, the change's only edit under the globs.
fn retype(repo: &Repo) {
    let path = repo.root().join("records/a.json");
    std::fs::remove_file(&path).unwrap();
    std::os::unix::fs::symlink("../docs/a.md", path).unwrap();
}

#[test]
fn a_type_change_matching_the_globs_runs_the_check_at_push() {
    let repo = Repo::new();
    repo.config(&config(&repo, "    globs: ['records/**']\n"));
    feature(&repo, "docs/a.md");
    retype(&repo);
    repo.commit_all("retype");
    assert_ran(&repo, Trigger::Push);
}

#[test]
fn a_staged_type_change_matching_the_globs_runs_the_check() {
    let repo = Repo::new();
    repo.config(&config(&repo, "    globs: ['records/**']\n"));
    feature(&repo, "docs/a.md");
    retype(&repo);
    repo.stage(&["records/a.json"]);
    assert_ran(&repo, Trigger::Commit);
}
