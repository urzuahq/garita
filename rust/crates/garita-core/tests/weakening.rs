use std::num::NonZeroU64;

use garita_core::report::Severity;
use garita_core::weakening::{Change, Pattern, Rule, Settings, Weakening, examine, unavailable};

fn settings() -> Settings {
    Settings {
        tests: vec!["**/tests/**".into(), "**/test_*.py".into()],
        expected: vec!["**/golden/**".into()],
        skip_markers: Vec::new(),
        assertions: Vec::new(),
    }
}

fn patterns(list: &[&str]) -> Vec<Pattern> {
    list.iter().map(|p| Pattern::new(p).unwrap()).collect()
}

fn patch(path: &str, hunks: &str) -> String {
    format!(
        "diff --git a/{path} b/{path}\nindex 1111111..2222222 100644\n--- a/{path}\n+++ b/{path}\n{hunks}"
    )
}

fn found(path: &str, hunks: &str) -> Vec<(Rule, Option<u64>)> {
    found_with(&settings(), path, hunks)
}

fn found_with(settings: &Settings, path: &str, hunks: &str) -> Vec<(Rule, Option<u64>)> {
    examine(settings, path, Change::Patch(&patch(path, hunks)))
        .into_iter()
        .map(|w| (w.rule, w.line.map(NonZeroU64::get)))
        .collect()
}

#[test]
fn a_removed_rust_assertion_is_reported_on_the_base_line() {
    let path = "tests/a.rs";
    let all = examine(
        &settings(),
        path,
        Change::Patch(&patch(path, "@@ -3 +2,0 @@\n-    assert_eq!(1 + 1, 2);\n")),
    );
    assert_eq!(all.len(), 1, "{all:?}");
    let w = &all[0];
    assert_eq!(w.rule, Rule::AssertionRemoved);
    assert_eq!(w.file.as_deref(), Some(path));
    assert_eq!(w.line, NonZeroU64::new(3));
    assert!(w.message.contains("assert_eq!(1 + 1, 2);"), "{}", w.message);
}

#[test]
fn an_edited_assertion_is_one_removed_assertion() {
    let hunks = "@@ -7 +7 @@\n-    assert!(x > 1);\n+    assert!(x > 0);\n";
    assert_eq!(
        found("tests/a.rs", hunks),
        [(Rule::AssertionRemoved, Some(7))]
    );
}

#[test]
fn every_removed_rust_test_attribute_is_a_deleted_test() {
    let hunks =
        "@@ -1,2 +0,0 @@\n-#[test]\n-fn adds() {}\n@@ -9,0 +8,2 @@\n+#[test]\n+fn other() {}\n";
    assert_eq!(found("tests/a.rs", hunks), [(Rule::DeletedTest, Some(1))]);
    let hunks = "@@ -4 +3,0 @@\n-  #[tokio::test]\n";
    assert_eq!(found("tests/a.rs", hunks), [(Rule::DeletedTest, Some(4))]);
}

#[test]
fn a_javascript_test_removed_and_added_back_under_its_name_is_not_deleted() {
    let hunks = "@@ -2 +2 @@\n-it('adds', () => {\n+it('adds', async () => {\n";
    assert!(found("tests/a.test.ts", hunks).is_empty());
    let hunks = "@@ -2 +1,0 @@\n-test(\"subtracts\", () => {\n";
    assert_eq!(
        found("tests/a.test.ts", hunks),
        [(Rule::DeletedTest, Some(2))]
    );
    let hunks = "@@ -2 +2 @@\n-it('adds', () => {\n+it('adds up', () => {\n";
    assert_eq!(
        found("tests/a.test.js", hunks),
        [(Rule::DeletedTest, Some(2))]
    );
}

#[test]
fn a_call_ending_in_it_or_test_is_not_a_test_definition() {
    let hunks = "@@ -2,3 +1,0 @@\n-commit('x');\n-submit(\"y\");\n-latest('z');\n";
    assert!(found("tests/a.test.ts", hunks).is_empty());
}

#[test]
fn a_python_test_is_paired_by_its_name() {
    let hunks = "@@ -5 +5 @@\n-def test_adds():\n+def test_adds(tmp_path):\n";
    assert!(found("tests/test_a.py", hunks).is_empty());
    let hunks = "@@ -5 +4,0 @@\n-    async def test_gone(self):\n";
    assert_eq!(
        found("tests/test_a.py", hunks),
        [(Rule::DeletedTest, Some(5))]
    );
}

#[test]
fn added_skip_markers_are_reported_on_the_head_line() {
    for (path, line) in [
        ("tests/a.rs", "#[ignore]"),
        ("tests/a.rs", "#[cfg_attr(windows, ignore)]"),
        ("tests/a.rs", "    todo!();"),
        ("tests/a.rs", "    unimplemented!(\"later\")"),
        ("tests/a.test.ts", "it.skip('adds', () => {"),
        ("tests/a.test.ts", "describe.only('math', () => {"),
        ("tests/a.test.tsx", "xit('adds', () => {"),
        ("tests/a.test.mjs", "fdescribe('math', () => {"),
        ("tests/test_a.py", "@pytest.mark.skip(reason=\"flaky\")"),
        ("tests/test_a.py", "@pytest.mark.xfail"),
        ("tests/test_a.py", "    pytest.skip(\"later\")"),
        ("tests/test_a.py", "@unittest.skipIf(True, \"x\")"),
        ("tests/test_a.py", "@unittest.expectedFailure"),
    ] {
        let hunks = format!("@@ -3,0 +4 @@\n+{line}\n");
        assert_eq!(
            found(path, &hunks),
            [(Rule::SkipAdded, Some(4))],
            "{path}: {line}"
        );
    }
}

#[test]
fn removed_assertions_in_each_language_are_reported() {
    for (path, line) in [
        ("tests/a.rs", "    debug_assert_ne!(a, b);"),
        ("tests/a.rs", "    assert_matches!(x, Some(_));"),
        ("tests/a.test.ts", "  expect(sum(1, 1)).toBe(2);"),
        ("tests/a.test.ts", "  assert.equal(a, b);"),
        ("tests/a.test.ts", "  assert(ok);"),
        ("tests/test_a.py", "    assert total == 2"),
        ("tests/test_a.py", "        self.assertEqual(a, b)"),
        ("tests/test_a.py", "    with pytest.raises(ValueError):"),
    ] {
        let hunks = format!("@@ -6 +5,0 @@\n-{line}\n");
        assert_eq!(
            found(path, &hunks),
            [(Rule::AssertionRemoved, Some(6))],
            "{path}: {line}"
        );
    }
}

#[test]
fn every_removed_line_of_an_expected_file_is_an_edited_assertion() {
    let hunks = "@@ -2,2 +2 @@\n-  \"status\": \"fail\",\n-\n+  \"status\": \"pass\",\n@@ -9,0 +9 @@\n+#[ignore]\n";
    assert_eq!(
        found("docs/golden/out.json", hunks),
        [
            (Rule::AssertionRemoved, Some(2)),
            (Rule::AssertionRemoved, Some(3)),
        ]
    );
}

#[test]
fn a_file_matched_by_neither_list_is_not_read() {
    let hunks = "@@ -3 +2,0 @@\n-    assert!(ok);\n";
    assert!(found("src/lib.rs", hunks).is_empty());
}

#[test]
fn a_deleted_file_is_reported_once() {
    let path = "tests/a.rs";
    let text = format!(
        "diff --git a/{path} b/{path}\ndeleted file mode 100644\nindex 1111111..0000000\n--- a/{path}\n+++ /dev/null\n@@ -1,3 +0,0 @@\n-#[test]\n-fn adds() {{\n-    assert!(true);\n"
    );
    let all = examine(&settings(), path, Change::Patch(&text));
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!(all[0].rule, Rule::DeletedFile);
    assert_eq!(all[0].file.as_deref(), Some(path));
    assert_eq!(all[0].line, None);
}

#[test]
fn a_binary_change_is_reported() {
    let all = examine(&settings(), "tests/data.bin", Change::Binary);
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].rule, Rule::BinaryChanged);
    assert_eq!(all[0].file.as_deref(), Some("tests/data.bin"));
}

#[test]
fn a_submodule_change_is_reported_as_unreadable() {
    let all = examine(&settings(), "tests/sub", Change::Gitlink);
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].rule, Rule::BinaryChanged);
    assert!(all[0].message.contains("submodule"), "{}", all[0].message);
}

#[test]
fn another_extension_gets_only_the_repository_patterns() {
    let hunks = "@@ -3 +3 @@\n-    assert(x)\n+    t.Skip()\n";
    assert!(found("tests/a_test.go", hunks).is_empty());
    let mut s = settings();
    s.assertions = patterns(&[r"\bassert\("]);
    s.skip_markers = patterns(&[r"\bt\.Skip\(\)"]);
    assert_eq!(
        found_with(&s, "tests/a_test.go", hunks),
        [
            (Rule::AssertionRemoved, Some(3)),
            (Rule::SkipAdded, Some(3))
        ]
    );
}

#[test]
fn repository_patterns_add_to_the_defaults() {
    let mut s = settings();
    s.assertions = patterns(&[r"\bensure!\("]);
    s.skip_markers = patterns(&[r"#\[cfg\(any\(\)\)\]"]);
    let hunks = "@@ -3,2 +3 @@\n-    ensure!(ok);\n-    assert!(ok);\n+#[cfg(any())]\n";
    assert_eq!(
        found_with(&s, "tests/a.rs", hunks),
        [
            (Rule::AssertionRemoved, Some(3)),
            (Rule::AssertionRemoved, Some(4)),
            (Rule::SkipAdded, Some(3)),
        ]
    );
}

#[test]
fn a_pattern_with_a_backreference_or_look_around_does_not_compile() {
    assert!(Pattern::new(r"(a)\1").is_err());
    assert!(Pattern::new(r"a(?=b)").is_err());
    assert!(Pattern::new(r"(").is_err());
    assert!(Pattern::new(r"\bassert\(").is_ok());
}

#[test]
fn a_finding_is_a_run_finding_at_info() {
    let w = Weakening {
        rule: Rule::SkipAdded,
        file: Some("tests/a.rs".into()),
        line: NonZeroU64::new(4),
        message: "adds a skip marker".into(),
    };
    let f = w.finding();
    assert_eq!(f.check, None);
    assert_eq!(f.severity, Severity::Info);
    assert_eq!(f.rule, "test-weakening/skip-added");
    assert_eq!(f.file.as_deref(), Some("tests/a.rs"));
    assert_eq!(f.line, NonZeroU64::new(4));
    assert!(f.fingerprint.is_some());
}

#[test]
fn unavailable_names_why() {
    let w = unavailable("git failed");
    assert_eq!(w.rule, Rule::Unavailable);
    assert_eq!(w.finding().rule, "test-weakening/unavailable");
    assert!(w.message.contains("git failed"), "{}", w.message);
}

#[test]
fn rule_ids_are_the_six_of_rfc_7() {
    let ids: Vec<&str> = Rule::ALL.iter().map(|r| r.id()).collect();
    assert_eq!(
        ids,
        [
            "deleted-file",
            "deleted-test",
            "skip-added",
            "assertion-removed",
            "binary-changed",
            "unavailable",
        ]
    );
}

/// The test-file diff of #23 against its merge base, recorded with the pass's own `git diff`.
const PR_23: &str = include_str!("fixtures/weakening/pr-23.diff");

#[test]
fn the_diff_of_pr_23_weakens_its_tests() {
    let s = Settings {
        tests: vec!["**/tests/**".into()],
        expected: vec!["**/tests/contract/examples/**".into()],
        skip_markers: Vec::new(),
        assertions: Vec::new(),
    };
    let mut all = Vec::new();
    for file in PR_23.split("diff --git ").filter(|f| !f.is_empty()) {
        let header = file.lines().next().unwrap();
        let path = header.split(" b/").nth(1).unwrap();
        let text = format!("diff --git {file}");
        all.extend(examine(&s, path, Change::Patch(&text)));
    }
    let removed = all
        .iter()
        .filter(|w| w.rule == Rule::AssertionRemoved)
        .count();
    assert_eq!(removed, 29, "RFC-7 counts 29 for #23: {all:#?}");
    assert!(all.iter().all(|w| w.file.is_some() && w.line.is_some()));
}

#[test]
fn a_test_or_expected_file_is_read_whatever_its_case() {
    let gone = "@@ -3 +2,0 @@\n-    assert_eq!(1 + 1, 2);\n";
    for path in ["tests/a.rs", "Tests/a.rs", "x/TESTS/a.rs"] {
        assert!(settings().reads(path), "{path}");
        assert_eq!(
            found(path, gone),
            [(Rule::AssertionRemoved, Some(3))],
            "{path}"
        );
    }
    let expected = "@@ -2 +1,0 @@\n-two\n";
    assert_eq!(
        found("Golden/out.txt", expected),
        found("golden/out.txt", expected)
    );
    assert!(!found("Golden/out.txt", expected).is_empty());
    assert!(!settings().reads("src/latests/a.rs"));
}
