use std::fs;
use std::path::Path;

use garita_core::report::{Report, RunStatus, Severity, Trigger};
use serde_json::{Value, json};

use crate::support::{Repo, git_in};

const RISK: &str = "risk:
  classes:
    - { name: routine, approvals: 0 }
    - { name: standard, approvals: 0 }
    - { name: guarded, approvals: 1 }
  default: standard
  match:
    - { paths: [\"docs/**\"], class: routine }
    - { paths: [\"src/**\", \"tests/**\"], class: standard }
  escalate:
    - rule: test-weakening
      class: guarded
      tests: [\"tests/**\"]
      expected: [\"golden/**\"]
";

const RUST_TEST: &str = "#[test]\nfn adds() {\n    assert_eq!(1 + 1, 2);\n}\n";

fn config(repo: &Repo, risk: &str, check: &str) -> String {
    let ok = repo.tool("ok", "exit 0");
    format!("schema_version: 1\n{risk}checks:\n  ok:\n    run: {ok}\n{check}")
}

/// `main` holds the policy and a test of each kind; the checked-out `feature` branch is the change.
fn repo_with(check: &str) -> Repo {
    let repo = Repo::new();
    repo.config(&config(&repo, RISK, check));
    repo.write("tests/a.rs", RUST_TEST);
    repo.write(
        "tests/b.test.ts",
        "it('adds', () => {\n  expect(1 + 1).toBe(2);\n});\n",
    );
    repo.write("golden/out.txt", "one\ntwo\n");
    repo.write("src/lib.rs", "pub fn f() {}\n");
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo
}

fn repo() -> Repo {
    repo_with("")
}

fn push(repo: &Repo) -> Report {
    repo.commit_all("change");
    repo.run_at(Trigger::Push).report
}

fn risk(report: &Report) -> Value {
    serde_json::to_value(report.risk.clone().flatten().expect("a class")).unwrap()
}

fn weakenings(report: &Report) -> Vec<(String, Option<String>, Option<u64>)> {
    report
        .findings
        .iter()
        .filter(|f| f.rule.starts_with("test-weakening/"))
        .map(|f| {
            assert_eq!(f.check, None, "{f:?}");
            assert_eq!(f.severity, Severity::Info, "{f:?}");
            (f.rule.clone(), f.file.clone(), f.line.map(|l| l.get()))
        })
        .collect()
}

fn w(rule: &str, file: &str, line: Option<u64>) -> (String, Option<String>, Option<u64>) {
    (format!("test-weakening/{rule}"), Some(file.into()), line)
}

fn assert_escalated(report: &Report, rule: &str, path: &str, line: Option<u64>) {
    let risk = risk(report);
    assert_eq!(risk["class"], "guarded", "{risk}");
    let mut entry = json!({
        "rule": format!("test-weakening/{rule}"),
        "path": path,
        "pattern": "test-weakening",
        "class": "guarded",
    });
    if let Some(line) = line {
        entry["line"] = json!(line);
    }
    let listed = risk["matched_by"].as_array().unwrap();
    assert!(listed.contains(&entry), "{entry} not in {risk}");
}

#[test]
fn a_change_that_only_adds_tests_does_not_escalate() {
    let repo = repo();
    repo.write(
        "tests/a.rs",
        &format!("{RUST_TEST}\n#[test]\nfn more() {{\n    assert!(true);\n}}\n"),
    );
    repo.write(
        "tests/c.test.ts",
        "it('new', () => {\n  expect(1).toBe(1);\n});\n",
    );
    let report = push(&repo);
    assert_eq!(report.status, RunStatus::Pass);
    assert!(weakenings(&report).is_empty(), "{:?}", report.findings);
    let risk = risk(&report);
    assert_eq!(risk["class"], "standard");
    assert_eq!(risk["source"], "matched");
}

#[test]
fn a_removed_assertion_escalates_and_the_run_still_passes() {
    let repo = repo();
    repo.write("tests/a.rs", "#[test]\nfn adds() {\n}\n");
    let report = push(&repo);
    assert_eq!(report.status, RunStatus::Pass);
    assert_eq!(
        weakenings(&report),
        [w("assertion-removed", "tests/a.rs", Some(3))]
    );
    let risk = risk(&report);
    assert_eq!(risk["source"], "escalated");
    assert_eq!(risk["needs_person"], true);
    assert_eq!(
        risk["matched_by"],
        json!([{
            "rule": "test-weakening/assertion-removed",
            "path": "tests/a.rs",
            "line": 3,
            "pattern": "test-weakening",
            "class": "guarded",
        }])
    );
    let receipt = repo.receipt_of(&report);
    assert_eq!(receipt.report.risk, report.risk, "the receipt holds it");
}

#[test]
fn a_test_weakened_under_another_case_of_the_folder_escalates() {
    let repo = repo();
    repo.git(&["switch", "-q", "main"]);
    repo.write("Tests/z.rs", RUST_TEST);
    repo.commit_all("another case");
    repo.git(&["switch", "-q", "-C", "feature"]);
    repo.write("Tests/z.rs", "#[test]\nfn adds() {\n}\n");
    let report = push(&repo);
    let found = weakenings(&report);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, "test-weakening/assertion-removed");
    assert_eq!(risk(&report)["class"], "guarded");
}

#[test]
fn each_kind_of_weakening_is_reported() {
    let repo = repo();
    fs::remove_file(repo.root().join("tests/b.test.ts")).unwrap();
    repo.write(
        "tests/a.rs",
        "#[ignore]\nfn adds() {\n    assert_eq!(1 + 1, 2);\n}\n",
    );
    repo.write("golden/out.txt", "one\n2\n");
    let report = push(&repo);
    assert_eq!(
        sorted(weakenings(&report)),
        sorted(vec![
            w("deleted-test", "tests/a.rs", Some(1)),
            w("skip-added", "tests/a.rs", Some(1)),
            w("assertion-removed", "golden/out.txt", Some(2)),
            w("deleted-file", "tests/b.test.ts", None),
        ])
    );
    assert_escalated(&report, "deleted-file", "tests/b.test.ts", None);
}

fn sorted<T: Ord>(mut v: Vec<T>) -> Vec<T> {
    v.sort();
    v
}

#[test]
fn a_reindented_assertion_is_not_an_edit() {
    let repo = repo();
    repo.write(
        "tests/a.rs",
        "#[test]\nfn adds() {\n        assert_eq!(1 + 1,  2);\n}\n",
    );
    let report = push(&repo);
    assert!(weakenings(&report).is_empty(), "{:?}", report.findings);
    assert_eq!(risk(&report)["class"], "standard");
}

#[test]
fn a_rename_shows_the_deleted_file() {
    let repo = repo();
    repo.git(&["mv", "tests/a.rs", "tests/moved.rs"]);
    let report = push(&repo);
    assert!(
        weakenings(&report).contains(&w("deleted-file", "tests/a.rs", None)),
        "{:?}",
        report.findings
    );
}

#[test]
fn a_test_file_git_calls_binary_escalates() {
    let repo = repo();
    repo.write(".gitattributes", "tests/a.rs -diff\n");
    repo.write("tests/a.rs", &format!("{RUST_TEST}// more\n"));
    let report = push(&repo);
    assert_eq!(
        weakenings(&report),
        [w("binary-changed", "tests/a.rs", None)]
    );
    assert_escalated(&report, "binary-changed", "tests/a.rs", None);
}

#[test]
fn a_head_config_that_drops_the_escalation_and_the_check_still_escalates() {
    let base_check =
        "  weakening:\n    builtin: test-weakening\n    tests: [\"tests/**\"]\n    on: [ci]\n";
    let repo = repo_with(base_check);
    let risk_only = RISK.split("  escalate:").next().unwrap();
    repo.config(&config(&repo, risk_only, ""));
    repo.write("tests/a.rs", "#[test]\nfn adds() {\n}\n");
    let report = push(&repo);
    assert_eq!(
        weakenings(&report),
        [w("assertion-removed", "tests/a.rs", Some(3))]
    );
    assert_escalated(&report, "assertion-removed", "tests/a.rs", Some(3));
}

#[test]
fn a_head_config_that_narrows_tests_or_quiets_the_check_still_escalates() {
    let base_check =
        "  weakening:\n    builtin: test-weakening\n    tests: [\"tests/**\"]\n    on: [ci]\n";
    let repo = repo_with(base_check);
    let narrowed = RISK.replace("tests: [\"tests/**\"]", "tests: [\"nothing/**\"]");
    assert_ne!(narrowed, RISK);
    let quiet = "  weakening:\n    builtin: test-weakening\n    tests: [\"nothing/**\"]\n    min_severity: error\n    advisory: true\n    on: [ci]\n";
    repo.config(&config(&repo, &narrowed, quiet));
    repo.write("tests/a.rs", "#[test]\nfn adds() {\n}\n");
    let report = push(&repo);
    assert_escalated(&report, "assertion-removed", "tests/a.rs", Some(3));
}

#[test]
fn a_named_run_still_escalates() {
    let repo = repo();
    repo.write("tests/a.rs", "#[test]\nfn adds() {\n}\n");
    repo.commit_all("change");
    let report = repo.run_named(Trigger::Push, &["ok"]).report;
    assert_escalated(&report, "assertion-removed", "tests/a.rs", Some(3));
}

#[test]
fn garita_risk_runs_the_pass_and_answers_pass() {
    let repo = repo();
    repo.write("tests/a.rs", "#[test]\nfn adds() {\n}\n");
    repo.commit_all("change");
    let report = garita_io::engine::risk(&repo.root(), "0.1.0", None);
    assert_eq!(report.status, RunStatus::Pass);
    assert_eq!(
        weakenings(&report),
        [w("assertion-removed", "tests/a.rs", Some(3))]
    );
    assert_escalated(&report, "assertion-removed", "tests/a.rs", Some(3));
}

#[test]
fn at_commit_the_pass_reads_the_index() {
    let repo = repo();
    repo.write("tests/a.rs", "#[test]\nfn adds() {\n}\n");
    repo.stage(&["tests/a.rs"]);
    repo.write("tests/a.rs", RUST_TEST);
    let report = repo.run_at(Trigger::Commit).report;
    assert_escalated(&report, "assertion-removed", "tests/a.rs", Some(3));

    let unstaged = repo_with("");
    unstaged.write("tests/a.rs", "#[test]\nfn adds() {\n}\n");
    let report = unstaged.run_at(Trigger::Commit).report;
    assert!(weakenings(&report).is_empty(), "{:?}", report.findings);
}

#[test]
fn a_pass_that_cannot_read_a_blob_escalates_as_unavailable() {
    let repo = repo();
    let changed = "#[test]\nfn adds() {\n    assert_eq!(2, 2);\n}\n";
    repo.write("tests/a.rs", changed);
    repo.commit_all("change");
    let blob = repo.git(&["rev-parse", "HEAD:tests/a.rs"]);
    let blob = blob.trim();
    let object = repo
        .root()
        .join(".git/objects")
        .join(&blob[..2])
        .join(&blob[2..]);
    fs::remove_file(object).unwrap();
    let report = garita_io::engine::risk(&repo.root(), "0.1.0", None);
    assert_eq!(report.status, RunStatus::Pass);
    let rules: Vec<String> = weakenings(&report).into_iter().map(|w| w.0).collect();
    assert_eq!(rules, ["test-weakening/unavailable"]);
    let risk = risk(&report);
    assert_eq!(risk["class"], "guarded");
    assert_eq!(risk["source"], "escalated");
    assert_eq!(
        risk["matched_by"],
        json!([{
            "rule": "test-weakening/unavailable",
            "pattern": "test-weakening",
            "class": "guarded",
        }])
    );
}

/// A blob-less clone of `feature` whose base blobs only a lazy fetch could read.
fn partial_clone(origin: &Repo) -> Repo {
    origin.git(&["config", "uploadpack.allowFilter", "true"]);
    let url = format!("file://{}", origin.root().display());
    let clone = origin.base().join("clone");
    git_in(
        origin.base(),
        &[
            "clone",
            "-q",
            "--filter=blob:none",
            "--branch",
            "feature",
            &url,
            clone.to_str().unwrap(),
        ],
    );
    origin.adopt("clone")
}

/// Whether git honours `GIT_NO_LAZY_FETCH`, which git 2.44 added.
fn refuses_lazy_fetch() -> bool {
    let out = git_in(Path::new("."), &["--version"]);
    let mut parts = out
        .trim_start_matches("git version ")
        .split('.')
        .map(|p| p.trim().parse::<u32>().unwrap_or(0));
    (parts.next().unwrap_or(0), parts.next().unwrap_or(0)) >= (2, 44)
}

#[test]
fn a_partial_clone_escalates_as_unavailable_without_fetching() {
    if !refuses_lazy_fetch() {
        eprintln!("skipped: git before 2.44 ignores GIT_NO_LAZY_FETCH");
        return;
    }
    let origin = repo();
    origin.write(
        "tests/a.rs",
        "#[test]\nfn adds() {\n    assert_eq!(2, 2);\n}\n",
    );
    origin.commit_all("change");
    let base_blob = origin.git(&["rev-parse", "main:tests/a.rs"]);
    let repo = partial_clone(&origin);
    let report = garita_io::engine::risk(&repo.root(), "0.1.0", Some("origin/main"));
    let rules: Vec<String> = weakenings(&report).into_iter().map(|w| w.0).collect();
    assert_eq!(rules, ["test-weakening/unavailable"]);
    assert_eq!(risk(&report)["class"], "guarded");
    let missing = repo.git(&["rev-list", "--objects", "--missing=print", "origin/main"]);
    assert!(
        missing.contains(&format!("?{}", base_blob.trim())),
        "the pass fetched the base blob"
    );
}

#[test]
fn a_rule_scoped_escalation_reports_every_finding_but_escalates_on_its_own() {
    let repo = Repo::new();
    let scoped = RISK.replace(
        "rule: test-weakening\n",
        "rule: test-weakening/skip-added\n",
    );
    repo.config(&config(&repo, &scoped, ""));
    repo.write("tests/a.rs", RUST_TEST);
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.write("tests/a.rs", "#[test]\nfn adds() {\n}\n");
    let report = push(&repo);
    assert_eq!(
        weakenings(&report),
        [w("assertion-removed", "tests/a.rs", Some(3))]
    );
    assert_eq!(risk(&report)["class"], "standard");
    repo.write("tests/a.rs", "#[test]\n#[ignore]\nfn adds() {\n}\n");
    let report = push(&repo);
    assert_eq!(
        risk(&report)["matched_by"],
        json!([{
            "rule": "test-weakening/skip-added",
            "path": "tests/a.rs",
            "line": 2,
            "pattern": "test-weakening/skip-added",
            "class": "guarded",
        }])
    );
}

#[test]
fn without_a_merge_base_no_pass_runs() {
    let repo = repo();
    repo.write("tests/a.rs", "#[test]\nfn adds() {\n}\n");
    repo.commit_all("change");
    let mut request = repo.request(Trigger::Push);
    request.base = Some("nope".into());
    let report = repo.run_request(&request).report;
    assert!(weakenings(&report).is_empty(), "{:?}", report.findings);
    assert_eq!(risk(&report)["source"], "base-unreadable");
}

const SUB_BASE: &str = "1111111111111111111111111111111111111111";
const SUB_HEAD: &str = "2222222222222222222222222222222222222222";

fn set_gitlink(repo: &Repo, commit: &str) {
    let info = format!("160000,{commit},tests/sub");
    repo.git(&["update-index", "--add", "--cacheinfo", &info]);
}

/// `main` records `tests/sub` as a submodule at one commit; `feature` bumps it, after `head`.
fn bumped(head: impl Fn(&Repo)) -> Report {
    let repo = Repo::new();
    repo.config(&config(&repo, RISK, ""));
    repo.write("tests/a.rs", RUST_TEST);
    repo.commit_all("base");
    set_gitlink(&repo, SUB_BASE);
    repo.git(&["commit", "-q", "-m", "sub"]);
    repo.git(&["switch", "-q", "-c", "feature"]);
    head(&repo);
    set_gitlink(&repo, SUB_HEAD);
    repo.git(&["commit", "-q", "-m", "bump"]);
    garita_io::engine::risk(&repo.root(), "0.1.0", None)
}

fn assert_gitlink_escalates(report: &Report) {
    assert_eq!(
        weakenings(report),
        [w("binary-changed", "tests/sub", None)],
        "{:?}",
        report.findings
    );
    assert_escalated(report, "binary-changed", "tests/sub", None);
}

#[test]
fn a_submodule_bump_under_tests_escalates() {
    assert_gitlink_escalates(&bumped(|_| {}));
}

#[test]
fn a_submodule_the_head_says_to_ignore_still_escalates() {
    assert_gitlink_escalates(&bumped(|repo| {
        repo.write(
            ".gitmodules",
            "[submodule \"sub\"]\n\tpath = tests/sub\n\turl = ./sub\n\tignore = all\n",
        );
        repo.stage(&[".gitmodules"]);
    }));
}

#[test]
fn a_submodule_the_repository_config_ignores_still_escalates() {
    assert_gitlink_escalates(&bumped(|repo| {
        repo.git(&["config", "diff.ignoreSubmodules", "all"]);
    }));
}

/// Stages `content` at `path`, which need not be UTF-8, without touching the working tree.
fn stage_bytes(repo: &Repo, path: &[u8], content: &str) {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let piped = |args: &[&str], input: &[u8]| {
        let mut child = Command::new("git")
            .arg("-C")
            .arg(repo.root())
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(input).unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "git {args:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    let blob = piped(&["hash-object", "-w", "--stdin"], content.as_bytes());
    let mut entry = format!("100644 {}\t", blob.trim()).into_bytes();
    entry.extend_from_slice(path);
    entry.push(b'\n');
    piped(&["update-index", "--index-info"], &entry);
}

#[test]
fn a_test_file_whose_name_is_not_utf8_is_read() {
    let repo = Repo::new();
    repo.config(&config(&repo, RISK, ""));
    repo.commit_all("config");
    stage_bytes(&repo, b"tests/\xff.rs", RUST_TEST);
    repo.git(&["commit", "-q", "-m", "base"]);
    repo.git(&["switch", "-q", "-c", "feature"]);
    stage_bytes(&repo, b"tests/\xff.rs", "#[test]\nfn adds() {\n}\n");
    repo.git(&["commit", "-q", "-m", "strip"]);
    let report = garita_io::engine::risk(&repo.root(), "0.1.0", None);
    assert_eq!(
        weakenings(&report),
        [w("assertion-removed", "tests/\u{fffd}.rs", Some(3))],
        "{:?}",
        report.findings
    );
    assert_eq!(risk(&report)["class"], "guarded");
}

const PYTHON_TEST: &str = "class TestMath:\n    def test_adds(self):\n        assert 1 + 1 == 2\n\n    def test_subtracts(self):\n        assert 2 - 1 == 1\n";

fn python_repo() -> Repo {
    let repo = Repo::new();
    repo.config(&config(&repo, RISK, ""));
    repo.write("tests/test_math.py", PYTHON_TEST);
    repo.write("src/lib.rs", "pub fn f() {}\n");
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo
}

#[test]
fn a_python_test_re_indented_out_of_its_class_is_a_deleted_test() {
    let repo = python_repo();
    repo.write(
        "tests/test_math.py",
        &PYTHON_TEST.replace("    def test_adds(self):", "def test_adds(self):"),
    );
    let report = push(&repo);
    assert_eq!(
        weakenings(&report),
        [w("deleted-test", "tests/test_math.py", Some(2))]
    );
    assert_escalated(&report, "deleted-test", "tests/test_math.py", Some(2));
}

#[test]
fn a_python_test_re_indented_into_another_scope_is_a_deleted_test() {
    let repo = python_repo();
    let nested = PYTHON_TEST.replace(
        "    def test_subtracts(self):\n        assert 2 - 1 == 1\n",
        "    if flag:\n        def test_subtracts(self):\n            assert 2 - 1 == 1\n",
    );
    repo.write("tests/test_math.py", &nested);
    let report = push(&repo);
    assert_eq!(
        weakenings(&report),
        [w("deleted-test", "tests/test_math.py", Some(5))]
    );
}

#[test]
fn a_python_assertion_wrapped_in_a_block_that_never_runs_is_a_skip() {
    let repo = python_repo();
    let wrapped = PYTHON_TEST.replace(
        "        assert 1 + 1 == 2\n",
        "        if False:\n            assert 1 + 1 == 2\n",
    );
    repo.write("tests/test_math.py", &wrapped);
    let report = push(&repo);
    assert_eq!(
        weakenings(&report),
        [w("skip-added", "tests/test_math.py", Some(3))]
    );
    assert_escalated(&report, "skip-added", "tests/test_math.py", Some(3));
}

#[test]
fn a_python_assertion_wrapped_in_a_real_block_is_not_an_edit() {
    for header in [
        "with pytest.raises(ValueError):",
        "for x in cases:",
        "if flag:",
    ] {
        let repo = python_repo();
        let wrapped = PYTHON_TEST.replace(
            "        assert 1 + 1 == 2\n",
            &format!("        {header}\n            assert 1 + 1 == 2\n"),
        );
        repo.write("tests/test_math.py", &wrapped);
        let report = push(&repo);
        assert!(
            weakenings(&report).is_empty(),
            "{header}: {:?}",
            report.findings
        );
        assert_eq!(risk(&report)["class"], "standard", "{header}");
    }
}
