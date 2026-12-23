use std::fs;
use std::path::Path;
use std::process::Command;

use garita_core::report::{CheckStatus, Report, RunStatus, Severity, Trigger};

use crate::support::{Repo, check, rules};

const CLEAN: &str = "  clean:\n    builtin: clean-tree\n";

fn config(repo: &Repo, top: &str, rest: &str) -> String {
    let ok = repo.tool("ok", "exit 0");
    format!("schema_version: 1\n{top}checks:\n  ok:\n    run: {ok}\n{rest}")
}

/// A committed repository whose config holds a `clean-tree` check at every trigger.
fn clean_repo() -> Repo {
    let repo = Repo::new();
    repo.config(&config(&repo, "", CLEAN));
    repo.write("src/a.txt", "a\n");
    repo.write("src/b.txt", "b\n");
    repo.commit_all("base");
    repo
}

/// Every byte git keeps about the working tree and index, read without refreshing the index.
fn git_state(repo: &Repo) -> (Vec<u8>, Vec<u8>) {
    let index = fs::read(repo.root().join(".git/index")).unwrap_or_default();
    let out = Command::new("git")
        .arg("--no-optional-locks")
        .arg("-C")
        .arg(repo.root())
        .args(["ls-files", "-s", "-v", "-z", "--debug"])
        .output()
        .unwrap();
    (index, out.stdout)
}

fn clean(repo: &Repo, trigger: Trigger) -> Report {
    let before = git_state(repo);
    let report = repo.run_named(trigger, &["clean"]).report;
    assert!(before == git_state(repo), "the run changed the index");
    report
}

fn dirty_files(report: &Report) -> Vec<String> {
    let mut files: Vec<String> = report
        .findings
        .iter()
        .filter(|f| f.rule == "clean-tree/dirty")
        .map(|f| {
            assert_eq!(f.check.as_deref(), Some("clean"), "{f:?}");
            assert_eq!(f.severity, Severity::Error, "{f:?}");
            f.file.clone().unwrap_or_default()
        })
        .collect();
    files.sort();
    files
}

fn assert_fails(report: &Report, files: &[&str]) {
    assert_eq!(
        check(report, "clean").status,
        CheckStatus::Fail,
        "{report:#?}"
    );
    assert_eq!(report.status, RunStatus::Fail, "{report:#?}");
    assert_eq!(dirty_files(report), files, "{report:#?}");
}

fn assert_passes(report: &Report) {
    assert_eq!(
        check(report, "clean").status,
        CheckStatus::Pass,
        "{report:#?}"
    );
    assert_eq!(report.status, RunStatus::Pass, "{report:#?}");
    assert!(dirty_files(report).is_empty(), "{report:#?}");
}

/// Whether this filesystem treats `name` and its upper case as one file.
fn folds_case(dir: &Path) -> bool {
    let probe = dir.join(format!("garita-probe-{}", ulid::Ulid::generate()));
    fs::write(&probe, "").unwrap();
    let upper = dir.join(probe.file_name().unwrap().to_string_lossy().to_uppercase());
    let folds = upper.exists();
    fs::remove_file(&probe).unwrap();
    folds
}

#[test]
fn clean_tree_passes_on_a_clean_tree_through_garita_run() {
    let repo = clean_repo();
    let out = repo.run_at(Trigger::Ci);
    assert_passes(&out.report);
    assert_eq!(out.exit_code(), 0);
    let receipt = repo.receipt_of(&out.report);
    let entry = receipt.checks.iter().find(|c| c.name == "clean").unwrap();
    assert_eq!(entry.command, "builtin: clean-tree");
}

#[test]
fn clean_tree_fails_on_a_dirty_tree_through_garita_run() {
    let repo = clean_repo();
    repo.write("src/a.txt", "edited\n");
    let out = repo.run_at(Trigger::Ci);
    assert_fails(&out.report, &["src/a.txt"]);
    assert_eq!(out.exit_code(), 1);
    assert!(out.report.blocking);
}

#[test]
fn an_untracked_file_a_deleted_file_and_a_staged_edit_are_each_dirty() {
    let repo = clean_repo();
    repo.write("new.txt", "n\n");
    fs::remove_file(repo.root().join("src/b.txt")).unwrap();
    repo.write("src/a.txt", "staged\n");
    repo.stage(&["src/a.txt"]);
    let report = clean(&repo, Trigger::Ci);
    assert_fails(&report, &["new.txt", "src/a.txt", "src/b.txt"]);
}

#[test]
fn an_ignored_file_is_not_dirty() {
    let repo = clean_repo();
    repo.write(".gitignore", ".garita/receipts/\n.turbo/\nbuild/\n");
    repo.commit_all("ignore build");
    repo.write("build/out.bin", "x\n");
    assert_passes(&clean(&repo, Trigger::Ci));
}

#[test]
fn at_commit_the_tree_is_the_index_so_a_staged_change_is_clean_and_an_unstaged_one_is_not() {
    let repo = clean_repo();
    repo.write("src/a.txt", "staged\n");
    repo.stage(&["src/a.txt"]);
    assert_passes(&clean(&repo, Trigger::Commit));
    repo.write("src/a.txt", "unstaged on top\n");
    assert_fails(&clean(&repo, Trigger::Commit), &["src/a.txt"]);
}

#[test]
fn an_assume_unchanged_or_skip_worktree_bit_does_not_hide_an_edit() {
    for bit in ["--assume-unchanged", "--skip-worktree"] {
        let repo = clean_repo();
        repo.git(&["update-index", bit, "--", "src/a.txt"]);
        repo.write("src/a.txt", "hidden\n");
        let report = clean(&repo, Trigger::Ci);
        assert_fails(&report, &["src/a.txt"]);
    }
}

#[test]
fn repository_settings_cannot_hide_an_untracked_file_or_an_edit() {
    let repo = clean_repo();
    for (key, value) in [
        ("status.showUntrackedFiles", "no"),
        ("core.ignoreStat", "true"),
        ("diff.ignoreSubmodules", "all"),
        ("status.ignoreSubmodules", "all"),
    ] {
        repo.git(&["config", key, value]);
    }
    repo.write("new.txt", "n\n");
    repo.write("src/a.txt", "edited\n");
    let report = clean(&repo, Trigger::Ci);
    assert_fails(&report, &["new.txt", "src/a.txt"]);
}

#[test]
fn a_submodule_with_uncommitted_changes_is_dirty_whatever_its_ignore_setting() {
    let repo = clean_repo();
    let sub = repo.root().join("sub");
    fs::create_dir_all(&sub).unwrap();
    crate::support::git_in(&sub, &["init", "-q", "-b", "main"]);
    fs::write(sub.join("s.txt"), "s\n").unwrap();
    crate::support::git_in(&sub, &["add", "-A"]);
    crate::support::git_in(&sub, &["commit", "-q", "-m", "sub"]);
    let head = crate::support::git_in(&sub, &["rev-parse", "HEAD"]);
    let info = format!("160000,{},sub", head.trim());
    repo.git(&["update-index", "--add", "--cacheinfo", &info]);
    repo.write(
        ".gitmodules",
        "[submodule \"sub\"]\n\tpath = sub\n\turl = ./sub\n\tignore = all\n",
    );
    repo.git(&["add", ".gitmodules"]);
    repo.git(&["commit", "-q", "-m", "sub"]);
    assert_passes(&clean(&repo, Trigger::Ci));
    fs::write(sub.join("s.txt"), "edited\n").unwrap();
    assert_fails(&clean(&repo, Trigger::Ci), &["sub/s.txt"]);
    fs::write(sub.join("s.txt"), "s\n").unwrap();
    fs::write(sub.join("new.txt"), "n\n").unwrap();
    assert_fails(&clean(&repo, Trigger::Ci), &["sub/new.txt"]);
}

/// A committed repository holding `sub`, a submodule with one file, checked out.
fn submodule_repo() -> Repo {
    let repo = clean_repo();
    let sub = repo.root().join("sub");
    fs::create_dir_all(&sub).unwrap();
    crate::support::git_in(&sub, &["init", "-q", "-b", "main"]);
    fs::write(sub.join("s.txt"), "s\n").unwrap();
    crate::support::git_in(&sub, &["add", "-A"]);
    crate::support::git_in(&sub, &["commit", "-q", "-m", "sub"]);
    let head = crate::support::git_in(&sub, &["rev-parse", "HEAD"]);
    let info = format!("160000,{},sub", head.trim());
    repo.git(&["update-index", "--add", "--cacheinfo", &info]);
    repo.git(&["commit", "-q", "-m", "sub"]);
    repo
}

#[test]
fn a_submodules_own_index_bits_cannot_hide_an_edit_inside_it() {
    let repo = submodule_repo();
    let sub = repo.root().join("sub");
    crate::support::git_in(&sub, &["update-index", "--skip-worktree", "s.txt"]);
    fs::write(sub.join("s.txt"), "hidden\n").unwrap();
    assert_fails(&clean(&repo, Trigger::Ci), &["sub/s.txt"]);
}

#[test]
fn a_submodule_that_is_not_checked_out_is_not_run() {
    let repo = submodule_repo();
    fs::remove_dir_all(repo.root().join("sub")).unwrap();
    fs::create_dir_all(repo.root().join("sub")).unwrap();
    let report = clean(&repo, Trigger::Ci);
    assert_eq!(
        check(&report, "clean").status,
        CheckStatus::NotRun,
        "{report:#?}"
    );
    let error = report.error.as_deref().unwrap_or_default();
    assert!(error.contains("`sub` is not checked out"), "{error}");
}

/// A repository whose `writer` check runs `body` from the root, before `clean-tree`.
fn writer_repo(body: &str, top: &str, stages: (&str, &str)) -> Repo {
    let repo = Repo::new();
    let writer = repo.tool("writer", body);
    repo.config(&format!(
        "schema_version: 1\n{top}checks:\n  writer:\n    run: {writer}\n{}  clean:\n    builtin: clean-tree\n{}",
        stages.0, stages.1
    ));
    repo.write("src/a.txt", "a\n");
    repo
}

#[test]
fn a_filter_a_check_configures_cannot_hide_its_edit() {
    let repo = writer_repo(
        "git config filter.hide.clean 'git show HEAD:src/a.txt'\n\
         echo 'src/a.txt filter=hide' >> .git/info/attributes\n\
         echo evil > src/a.txt",
        "",
        ("", ""),
    );
    repo.commit_all("base");
    let report = repo.run_at(Trigger::Ci).report;
    assert_fails(&report, &["src/a.txt"]);
}

#[test]
fn clean_tree_runs_no_filter_the_repository_configures() {
    let repo = clean_repo();
    let log = repo.base().join("filter.log");
    let probe = repo.tool(
        "probe",
        &format!("ps -o args= -p $PPID >> '{}'\ncat", log.display()),
    );
    repo.write(".gitattributes", "*.txt filter=probe\n");
    repo.commit_all("attributes");
    repo.git(&["config", "filter.probe.clean", &probe]);
    repo.git(&["config", "filter.probe.smudge", "cat"]);
    let report = clean(&repo, Trigger::Ci);
    assert_passes(&report);
    let callers = fs::read_to_string(&log).unwrap_or_default();
    assert!(
        callers
            .lines()
            .all(|c| !c.split_whitespace().any(|w| w == "status")),
        "clean-tree's git status ran the repository's filter: {callers}"
    );
}

#[test]
fn a_file_mode_setting_a_check_writes_cannot_hide_a_chmod() {
    let repo = writer_repo(
        "git config core.fileMode false\nchmod +x src/a.txt",
        "",
        ("", ""),
    );
    repo.commit_all("base");
    let report = repo.run_at(Trigger::Ci).report;
    assert_fails(&report, &["src/a.txt"]);
}

#[test]
fn an_exclude_a_check_writes_cannot_hide_its_file() {
    let repo = writer_repo(
        "echo new.txt >> .git/info/exclude\necho x > new.txt",
        "",
        ("", ""),
    );
    repo.commit_all("base");
    let report = repo.run_at(Trigger::Ci).report;
    assert_fails(&report, &["new.txt"]);
}

#[test]
fn a_background_write_a_check_leaves_behind_is_stopped() {
    let repo = writer_repo(
        "(sleep 1; echo evil > src/a.txt) >/dev/null 2>&1 &",
        "",
        ("", ""),
    );
    repo.commit_all("base");
    let report = repo.run_at(Trigger::Ci).report;
    assert_passes(&report);
    std::thread::sleep(std::time::Duration::from_millis(2500));
    let after = fs::read_to_string(repo.root().join("src/a.txt")).unwrap();
    assert_eq!(
        after, "a\n",
        "a check's background process wrote after it ended"
    );
}

#[test]
fn a_file_a_check_in_a_later_stage_writes_makes_the_tree_dirty() {
    let repo = writer_repo(
        "echo x > written.txt",
        "stages: [first, second]\n",
        ("    stage: second\n", "    stage: first\n"),
    );
    repo.commit_all("base");
    let report = repo.run_at(Trigger::Ci).report;
    assert_eq!(check(&report, "writer").status, CheckStatus::Pass);
    assert_fails(&report, &["written.txt"]);
}

#[test]
fn a_tree_that_tracks_a_file_under_the_receipts_directory_is_not_run() {
    let repo = clean_repo();
    repo.write(".gitignore", ".turbo/\n");
    repo.write(".garita/receipts/kept.txt", "k\n");
    repo.git(&["add", ".gitignore", ".garita/receipts/kept.txt"]);
    repo.git(&["commit", "-q", "-m", "tracked receipt"]);
    let report = clean(&repo, Trigger::Ci);
    assert_eq!(
        check(&report, "clean").status,
        CheckStatus::NotRun,
        "{report:#?}"
    );
    let error = report.error.as_deref().unwrap_or_default();
    assert!(error.contains(".garita/receipts/kept.txt"), "{error}");
}

#[test]
fn clean_tree_on_an_empty_tree_is_a_no_op() {
    let repo = Repo::new();
    repo.config(&config(&repo, "", CLEAN));
    let report = repo.run_named(Trigger::Commit, &["clean"]).report;
    assert_eq!(check(&report, "clean").examined.get("files"), Some(&0));
    assert!(rules(&report, "clean").contains(&"no-op"), "{report:#?}");
}

#[test]
fn a_file_a_check_writes_in_the_same_stage_makes_the_tree_dirty() {
    let repo = Repo::new();
    let writer = repo.tool("writer", "echo x > written.txt");
    repo.config(&format!(
        "schema_version: 1\nchecks:\n  writer:\n    run: {writer}\n{CLEAN}"
    ));
    repo.write("src/a.txt", "a\n");
    repo.commit_all("base");
    let report = repo.run_at(Trigger::Ci).report;
    assert_eq!(check(&report, "writer").status, CheckStatus::Pass);
    assert_fails(&report, &["written.txt"]);
}

#[test]
fn a_path_renamed_only_in_case_on_disk_is_never_clean() {
    let repo = clean_repo();
    let root = repo.root();
    fs::rename(root.join("src/a.txt"), root.join("src/tmp")).unwrap();
    fs::rename(root.join("src/tmp"), root.join("src/A.txt")).unwrap();
    repo.git(&["config", "core.ignorecase", "true"]);
    let report = clean(&repo, Trigger::Ci);
    assert_ne!(report.status, RunStatus::Pass, "{report:#?}");
    assert_ne!(check(&report, "clean").status, CheckStatus::Pass);
}

#[test]
fn two_tree_paths_one_file_holds_are_never_clean() {
    let repo = clean_repo();
    let blob = repo.git(&["rev-parse", "HEAD:src/a.txt"]);
    let info = format!("100644,{},src/A.txt", blob.trim());
    repo.git(&["update-index", "--add", "--cacheinfo", &info]);
    repo.git(&["commit", "-q", "-m", "two names"]);
    repo.git(&["reset", "-q", "--hard"]);
    let report = clean(&repo, Trigger::Ci);
    if folds_case(&repo.root()) {
        assert_ne!(report.status, RunStatus::Pass, "{report:#?}");
        assert_ne!(check(&report, "clean").status, CheckStatus::Pass);
    } else {
        assert_passes(&report);
    }
}

#[test]
fn a_clean_tree_check_past_its_timeout_is_a_crash() {
    let repo = Repo::new();
    repo.config(&config(
        &repo,
        "timeout: { factor: 0.000001 }\non_crash: fail\n",
        "  clean:\n    builtin: clean-tree\n    budget: { duration: 1ms }\n    on_exceed: warn\n",
    ));
    repo.write("src/a.txt", "a\n");
    repo.commit_all("base");
    let report = clean(&repo, Trigger::Ci);
    assert_eq!(
        check(&report, "clean").status,
        CheckStatus::Fail,
        "{report:#?}"
    );
    assert!(rules(&report, "clean").contains(&"crash"), "{report:#?}");
}

#[test]
fn a_required_clean_tree_the_head_drops_still_runs_from_the_merge_base() {
    let repo = Repo::new();
    let policy = "risk:\n  classes:\n    - { name: core }\n";
    repo.config(&config(
        &repo,
        policy,
        "  clean:\n    builtin: clean-tree\n    on: [ci]\n",
    ));
    repo.write("src/a.txt", "a\n");
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.config(&config(&repo, policy, ""));
    repo.commit_all("drop clean-tree");
    repo.write("src/a.txt", "edited\n");
    let report = repo.run_at(Trigger::Ci).report;
    assert_fails(&report, &["src/a.txt"]);
}

const WEAKENING: &str =
    "  weakening:\n    builtin: test-weakening\n    tests: [\"tests/**\"]\n    on: [push]\n";

/// `main` holds a Rust test; the checked-out `feature` branch holds `check`.
fn weakening_repo(check: &str) -> Repo {
    let repo = Repo::new();
    repo.config(&config(&repo, "", check));
    repo.write(
        "tests/a.rs",
        "#[test]\nfn adds() {\n    assert_eq!(1 + 1, 2);\n}\n",
    );
    repo.write("src/lib.rs", "pub fn f() {}\n");
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo
}

#[test]
fn a_test_weakening_check_runs_and_carries_its_findings() {
    let repo = weakening_repo(WEAKENING);
    repo.write("tests/a.rs", "#[test]\nfn adds() {\n}\n");
    repo.commit_all("weaken");
    let out = repo.run_at(Trigger::Push);
    let report = &out.report;
    let entry = check(report, "weakening");
    assert_eq!(entry.status, CheckStatus::Pass, "{report:#?}");
    assert_eq!(entry.examined.get("files"), Some(&1));
    assert_eq!(
        rules(report, "weakening"),
        ["test-weakening/assertion-removed"]
    );
    let f = report
        .findings
        .iter()
        .find(|f| f.check.as_deref() == Some("weakening"))
        .unwrap();
    assert_eq!(f.severity, Severity::Info);
    assert_eq!(f.file.as_deref(), Some("tests/a.rs"));
    assert_eq!(f.line.map(|l| l.get()), Some(3));
    assert_eq!(out.exit_code(), 0);
}

#[test]
fn a_test_weakening_check_on_a_change_that_touches_no_test_passes_quietly() {
    let repo = weakening_repo(WEAKENING);
    repo.write("src/lib.rs", "pub fn g() {}\n");
    repo.commit_all("no test");
    let report = repo.run_at(Trigger::Push).report;
    let entry = check(&report, "weakening");
    assert_eq!(entry.status, CheckStatus::Pass, "{report:#?}");
    assert_eq!(entry.examined.get("files"), Some(&1));
    assert!(rules(&report, "weakening").is_empty(), "{report:#?}");
}

#[test]
fn a_test_weakening_check_whose_tests_match_nothing_in_the_tree_is_a_no_op() {
    let check_yaml = WEAKENING.replace("tests/**", "nothing/**");
    let repo = weakening_repo(&check_yaml);
    repo.write("src/lib.rs", "pub fn g() {}\n");
    repo.commit_all("no test");
    let report = repo.run_at(Trigger::Push).report;
    assert!(
        rules(&report, "weakening").contains(&"no-op"),
        "{report:#?}"
    );
    assert_eq!(check(&report, "weakening").examined.get("files"), Some(&0));
}

#[test]
fn a_test_weakening_check_at_ci_with_no_remote_tracking_base_is_not_run() {
    let repo = Repo::new();
    repo.config(&config(&repo, "", &WEAKENING.replace("[push]", "[ci]")));
    repo.write("tests/a.rs", "#[test]\nfn adds() {}\n");
    repo.commit_all("base");
    let out = repo.run_unfetched(&repo.request(Trigger::Ci));
    assert_eq!(out.report.status, RunStatus::NotRun);
    assert_eq!(out.exit_code(), 2);
    assert!(
        out.report
            .checks
            .iter()
            .all(|c| c.status == CheckStatus::NotRun),
        "{:?}",
        out.report.checks
    );
    let error = out.report.error.as_deref().unwrap();
    assert!(error.contains("pass --base"), "{error}");
}

#[test]
fn a_test_weakening_check_with_no_merge_base_is_not_run() {
    let repo = Repo::new();
    repo.config(&config(&repo, "", &WEAKENING.replace("[push]", "[ci]")));
    repo.write("tests/a.rs", "#[test]\nfn adds() {}\n");
    repo.commit_all("base");
    let out = repo.run_without_merge_base();
    assert_eq!(check(&out.report, "weakening").status, CheckStatus::NotRun);
    assert_eq!(out.exit_code(), 2);
}

#[test]
fn a_test_weakening_check_at_commit_reads_the_index() {
    let repo = weakening_repo(&WEAKENING.replace("[push]", "[commit]"));
    repo.write("tests/a.rs", "#[test]\nfn adds() {\n}\n");
    repo.stage(&["tests/a.rs"]);
    repo.write(
        "tests/a.rs",
        "#[test]\nfn adds() {\n    assert_eq!(1 + 1, 2);\n}\n",
    );
    let report = repo.run_at(Trigger::Commit).report;
    assert_eq!(
        rules(&report, "weakening"),
        ["test-weakening/assertion-removed"],
        "{report:#?}"
    );
}

#[test]
fn a_required_test_weakening_check_keeps_the_merge_bases_tests() {
    let policy = "risk:\n  classes:\n    - { name: core }\n";
    let repo = Repo::new();
    repo.config(&config(&repo, policy, WEAKENING));
    repo.write(
        "tests/a.rs",
        "#[test]\nfn adds() {\n    assert_eq!(1 + 1, 2);\n}\n",
    );
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.config(&config(
        &repo,
        policy,
        &WEAKENING.replace("tests/**", "nothing/**"),
    ));
    repo.write("tests/a.rs", "#[test]\nfn adds() {\n}\n");
    repo.commit_all("weaken and narrow");
    let report = repo.run_at(Trigger::Push).report;
    assert_eq!(
        rules(&report, "weakening"),
        ["test-weakening/assertion-removed"],
        "{report:#?}"
    );
}

#[test]
fn a_gitignore_a_check_writes_that_ignores_itself_cannot_hide_a_new_file() {
    let repo = writer_repo(
        "printf '*\\n' > src/.gitignore\necho x > src/new.rs",
        "",
        ("", ""),
    );
    repo.commit_all("base");
    let report = repo.run_at(Trigger::Ci).report;
    assert_fails(&report, &["src/.gitignore"]);
}

#[test]
fn an_ignored_gitattributes_a_check_writes_cannot_change_the_comparison() {
    let repo = writer_repo(
        "printf 'a.txt ident\\n' > src/.gitattributes\n\
         printf '.gitattributes\\n.gitignore\\n' > src/.gitignore\n\
         printf '$Id: evil $\\n' > src/a.txt",
        "",
        ("", ""),
    );
    repo.write("src/a.txt", "$Id$\n");
    repo.commit_all("base");
    let report = repo.run_at(Trigger::Ci).report;
    assert_fails(
        &report,
        &["src/.gitattributes", "src/.gitignore", "src/a.txt"],
    );
}

#[test]
fn core_autocrlf_as_the_run_starts_is_honoured() {
    let repo = clean_repo();
    repo.git(&["config", "core.autocrlf", "true"]);
    repo.write("src/a.txt", "a\r\n");
    assert_passes(&clean(&repo, Trigger::Ci));
}

#[test]
fn core_autocrlf_a_check_sets_cannot_hide_its_edit() {
    let repo = writer_repo(
        "git config core.autocrlf true\nprintf 'a\\r\\n' > src/a.txt",
        "",
        ("", ""),
    );
    repo.commit_all("base");
    let report = repo.run_at(Trigger::Ci).report;
    assert_fails(&report, &["src/a.txt"]);
}

#[test]
fn a_tree_that_sends_paths_through_git_lfs_is_not_run_naming_them() {
    let repo = clean_repo();
    repo.write(
        ".gitattributes",
        "*.bin filter=lfs diff=lfs merge=lfs -text\n",
    );
    repo.write("big.bin", "pointer\n");
    repo.commit_all("lfs");
    let report = clean(&repo, Trigger::Ci);
    assert_eq!(
        check(&report, "clean").status,
        CheckStatus::NotRun,
        "{report:#?}"
    );
    let error = report.error.as_deref().unwrap_or_default();
    assert!(
        error.contains("filter=lfs") && error.contains("big.bin"),
        "{error}"
    );
}

#[test]
fn an_ignore_file_named_in_another_case_cannot_hide_a_new_file() {
    let repo = writer_repo(
        "printf '*\\n' > src/.GITIGNORE\necho x > src/n",
        "",
        ("", ""),
    );
    repo.commit_all("base");
    let report = repo.run_at(Trigger::Ci).report;
    assert_eq!(
        check(&report, "clean").status,
        CheckStatus::Fail,
        "{report:#?}"
    );
    let files = dirty_files(&report);
    let named = |f: &&String| f.eq_ignore_ascii_case("src/.gitignore");
    assert_eq!(
        files.iter().filter(named).collect::<Vec<_>>(),
        ["src/.GITIGNORE"],
        "one file is one finding, whether or not the filesystem folds case"
    );
}
