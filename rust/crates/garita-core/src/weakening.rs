//! The `test-weakening` builtin: what a test file's diff deletes, skips or stops asserting (RFC-7).
//!
//! Known limitation: an early `return` (or a language's equivalent) added to the top of a test
//! body makes the rest unreachable without touching any skip marker or assertion line, so it is
//! not detected. Disabling a test that way is caught only by review, not by this builtin.

use std::collections::{BTreeSet, HashMap};
use std::num::NonZeroU64;
use std::sync::LazyLock;

use regex::Regex;

use crate::adapter::ToolFinding;
use crate::glob;
use crate::report::{Finding, Severity};

pub const BUILTIN: &str = "test-weakening";

const QUOTED_CHARS: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rule {
    DeletedFile,
    DeletedTest,
    SkipAdded,
    AssertionRemoved,
    BinaryChanged,
    Unavailable,
}

impl Rule {
    pub const ALL: [Rule; 6] = [
        Rule::DeletedFile,
        Rule::DeletedTest,
        Rule::SkipAdded,
        Rule::AssertionRemoved,
        Rule::BinaryChanged,
        Rule::Unavailable,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Rule::DeletedFile => "deleted-file",
            Rule::DeletedTest => "deleted-test",
            Rule::SkipAdded => "skip-added",
            Rule::AssertionRemoved => "assertion-removed",
            Rule::BinaryChanged => "binary-changed",
            Rule::Unavailable => "unavailable",
        }
    }

    /// The finding's rule, `test-weakening/<id>`.
    pub fn rule_id(self) -> String {
        format!("{BUILTIN}/{}", self.id())
    }
}

/// A regular expression matched against one diff line; equal when written the same.
#[derive(Debug, Clone)]
pub struct Pattern {
    source: String,
    regex: Regex,
}

impl Pattern {
    pub fn new(source: &str) -> Result<Self, String> {
        Regex::new(source)
            .map(|regex| Self {
                source: source.to_string(),
                regex,
            })
            .map_err(|e| format!("`{source}` is not a regular expression garita reads: {e}"))
    }

    pub fn as_str(&self) -> &str {
        &self.source
    }

    pub fn is_match(&self, line: &str) -> bool {
        self.regex.is_match(line)
    }
}

impl PartialEq for Pattern {
    fn eq(&self, other: &Self) -> bool {
        self.source == other.source
    }
}

impl Eq for Pattern {}

/// The settings of a `test-weakening` escalation or check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub tests: Vec<String>,
    pub expected: Vec<String>,
    /// Added to the defaults of the file's language.
    pub skip_markers: Vec<Pattern>,
    pub assertions: Vec<Pattern>,
}

impl Settings {
    /// Whether the pass reads `path`: it matches `tests` or `expected`.
    pub fn reads(&self, path: &str) -> bool {
        self.is_test(path) || self.is_expected(path)
    }

    fn is_test(&self, path: &str) -> bool {
        glob::any_matches_folded(&self.tests, path)
    }

    fn is_expected(&self, path: &str) -> bool {
        glob::any_matches_folded(&self.expected, path)
    }
}

/// How one file read by the pass changed.
#[derive(Debug, Clone, Copy)]
pub enum Change<'a> {
    /// Git reports the file as binary.
    Binary,
    /// A submodule's commit, on either side.
    Gitlink,
    /// The file's `git diff -U0` output, header included.
    Patch(&'a str),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Weakening {
    pub rule: Rule,
    pub file: Option<String>,
    /// On the merge base's side for a removed line, else on the head's.
    pub line: Option<NonZeroU64>,
    pub message: String,
}

impl Weakening {
    /// A finding about the run, at `info`: the class, not the status, carries its weight.
    pub fn finding(&self) -> Finding {
        self.tool_finding().into_run_finding()
    }

    /// The finding before it is given to a check or to the run.
    pub fn tool_finding(&self) -> ToolFinding {
        ToolFinding {
            severity: Severity::Info,
            rule: self.rule.rule_id(),
            file: self.file.clone(),
            line: self.line,
            column: None,
            message: self.message.clone(),
            fix: None,
        }
    }
}

/// The finding of a pass that could not run.
pub fn unavailable(why: &str) -> Weakening {
    Weakening {
        rule: Rule::Unavailable,
        file: None,
        line: None,
        message: format!(
            "the {BUILTIN} pass could not run, so the change escalates as if it weakened a test: {why}"
        ),
    }
}

/// Where a definition line names its test.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Name {
    /// It does not, so every removed definition is a deleted test.
    Unnamed,
    Group(usize),
    /// The group holds the quote that opens the name.
    QuotedAfter(usize),
}

struct Row {
    definition: Regex,
    name: Name,
    /// A line that starts a comment holds no definition.
    comment: Option<Regex>,
    /// Indentation is scope, so a definition at another indent is another test.
    indent_is_scope: bool,
    skip_markers: Vec<Regex>,
    assertions: Vec<Regex>,
}

fn regexes(sources: &[&str]) -> Vec<Regex> {
    sources
        .iter()
        .map(|s| Regex::new(s).expect("a default pattern compiles"))
        .collect()
}

static RUST: LazyLock<Row> = LazyLock::new(|| Row {
    definition: Regex::new(r"^\s*#\[(tokio::)?test\b").expect("a default pattern compiles"),
    name: Name::Unnamed,
    comment: None,
    indent_is_scope: false,
    skip_markers: regexes(&[
        r"#\[ignore\b",
        r"#\[cfg_attr\(.*\bignore\b",
        r"#\[should_panic\b",
        r"#\[cfg_attr\(.*\bshould_panic\b",
        // Predicates that are never true, so the item they mark is never compiled.
        r"#!?\[cfg\(\s*(any\(\s*\)|not\(\s*all\(\s*\)\s*\)|false)\s*\)\]",
        r"\b(todo|unimplemented)!\s*\(",
    ]),
    assertions: regexes(&[r"\b(debug_)?assert(_eq|_ne|_matches)?!\s*\("]),
});

static SCRIPT: LazyLock<Row> = LazyLock::new(|| Row {
    definition: Regex::new(r#"(^|[^\w.$])(it|test)\s*\(\s*(['"`])"#)
        .expect("a default pattern compiles"),
    name: Name::QuotedAfter(3),
    comment: Some(Regex::new(r"^\s*(//|/\*)").expect("a default pattern compiles")),
    indent_is_scope: false,
    skip_markers: regexes(&[
        r"\.(skip|only|todo|fixme)\s*\(",
        r"(^|[^\w.$])(it|test)\.(failing|fails)\b",
        r"(^|[^\w.$])(xit|xdescribe|fit|fdescribe)\s*\(",
        // Bracket access, such as `it["skip"](...)`, reaches the same modifiers as `it.skip`.
        r#"(^|[^\w.$])(it|test|describe|suite)\s*\[\s*['"](skip|only|todo|fixme|failing|fails)['"]"#,
    ]),
    assertions: regexes(&[r"(^|[^\w.$])expect\s*\(", r"(^|[^\w.$])assert(\.\w+)?\s*\("]),
});

static PYTHON: LazyLock<Row> = LazyLock::new(|| Row {
    definition: Regex::new(r"^\s*(async\s+)?def\s+(test_\w+)").expect("a default pattern compiles"),
    name: Name::Group(2),
    comment: None,
    indent_is_scope: true,
    skip_markers: regexes(&[
        r"\bpytest\.mark\.(skip|skipif|xfail)\b",
        r"^\s*collect_ignore(_glob)?\b",
        r"\bpytest\.(skip|xfail)\s*\(",
        r"@unittest\.(skip\w*|expectedFailure)\b",
        r"^\s*(if|while)\s*\(*\s*(False|0)\s*\)*\s*:",
    ]),
    assertions: regexes(&[
        r"^\s*assert\b",
        r"\bself\.assert\w+\s*\(",
        r"\bpytest\.raises\s*\(",
    ]),
});

fn row(path: &str) -> Option<&'static Row> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let extension = name.rsplit_once('.').map(|(_, e)| e)?;
    match extension {
        "rs" => Some(&RUST),
        "js" | "jsx" | "mjs" | "cjs" | "ts" | "tsx" | "mts" | "cts" => Some(&SCRIPT),
        "py" => Some(&PYTHON),
        _ => None,
    }
}

impl Row {
    /// The test a definition line names: its name for a language that has one, else the line.
    fn test_name(&self, line: &str) -> Option<String> {
        if self.comment.as_ref().is_some_and(|c| c.is_match(line)) {
            return None;
        }
        let captures = self.definition.captures(line)?;
        match self.name {
            Name::Unnamed => Some(String::new()),
            Name::Group(group) => Some(captures.get(group)?.as_str().to_string()),
            Name::QuotedAfter(group) => {
                let quote = captures.get(group)?;
                let rest = line.get(quote.end()..).unwrap_or_default();
                Some(
                    rest.split(quote.as_str())
                        .next()
                        .unwrap_or(rest)
                        .to_string(),
                )
            }
        }
    }
}

impl Row {
    /// What pairs a removed definition with an added one: the test's name, and its indent where
    /// indentation is scope.
    fn test_key(&self, line: &str) -> Option<String> {
        let name = self.test_name(line)?;
        if !self.indent_is_scope {
            return Some(name);
        }
        let indent = &line[..line.len() - line.trim_start().len()];
        Some(format!("{indent}\0{name}"))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Removed,
    Added,
}

struct Line<'a> {
    hunk: usize,
    side: Side,
    number: Option<NonZeroU64>,
    text: &'a str,
}

/// What a file's change weakens; nothing when the file matches neither `tests` nor `expected`.
pub fn examine(settings: &Settings, path: &str, change: Change<'_>) -> Vec<Weakening> {
    if !settings.reads(path) {
        return Vec::new();
    }
    let at = |rule: Rule, message: String| Weakening {
        rule,
        file: Some(path.to_string()),
        line: None,
        message,
    };
    let patch = match change {
        Change::Binary => {
            let message =
                format!("{path} changed and git reports it as binary, so the pass cannot read it");
            return vec![at(Rule::BinaryChanged, message)];
        }
        Change::Gitlink => {
            let message = format!(
                "{path} is a submodule whose commit changed, so the pass cannot read its tests"
            );
            return vec![at(Rule::BinaryChanged, message)];
        }
        Change::Patch(patch) => patch,
    };
    let (deleted, lines) = parse(patch);
    if deleted {
        return vec![at(Rule::DeletedFile, format!("{path} is deleted"))];
    }
    File {
        settings,
        path,
        row: row(path),
        test: settings.is_test(path),
        expected: settings.is_expected(path),
    }
    .weakenings(&lines)
}

struct File<'a> {
    settings: &'a Settings,
    path: &'a str,
    row: Option<&'static Row>,
    test: bool,
    expected: bool,
}

impl File<'_> {
    fn weakenings(&self, lines: &[Line<'_>]) -> Vec<Weakening> {
        let added_names: BTreeSet<String> = match self.row.filter(|r| r.name != Name::Unnamed) {
            Some(row) => lines
                .iter()
                .filter(|l| l.side == Side::Added)
                .filter_map(|l| row.test_key(l.text))
                .collect(),
            None => BTreeSet::new(),
        };
        let quiet = self.whitespace_edits(lines);
        let mut out = Vec::new();
        for (line, _) in lines.iter().zip(&quiet).filter(|(_, quiet)| !**quiet) {
            match line.side {
                Side::Removed => self.removed(line, &added_names, &mut out),
                Side::Added => self.added(line, &mut out),
            }
        }
        out
    }

    /// Which lines are one half of an edit that only changes whitespace: a removed and an added
    /// line of one hunk that read the same once whitespace runs are one space. Where indentation
    /// is scope, a test definition is never one.
    fn whitespace_edits(&self, lines: &[Line<'_>]) -> Vec<bool> {
        let scoped = |line: &Line<'_>| {
            self.row
                .is_some_and(|r| r.indent_is_scope && r.test_name(line.text).is_some())
        };
        let normal = |line: &Line<'_>| line.text.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut counts: HashMap<(usize, String), (usize, usize)> = HashMap::new();
        let keys: Vec<Option<(usize, String)>> = lines
            .iter()
            .map(|l| (!scoped(l)).then(|| (l.hunk, normal(l))))
            .collect();
        for (line, key) in lines.iter().zip(&keys) {
            if let Some(key) = key {
                let entry = counts.entry(key.clone()).or_default();
                match line.side {
                    Side::Removed => entry.0 += 1,
                    Side::Added => entry.1 += 1,
                }
            }
        }
        let mut added_left: HashMap<(usize, String), usize> = counts
            .into_iter()
            .map(|(key, (removed, added))| (key, removed.min(added)))
            .collect();
        let mut removed_left = added_left.clone();
        lines
            .iter()
            .zip(&keys)
            .map(|(line, key)| {
                let Some(key) = key else { return false };
                let pool = match line.side {
                    Side::Removed => &mut removed_left,
                    Side::Added => &mut added_left,
                };
                match pool.get_mut(key) {
                    Some(n) if *n > 0 => {
                        *n -= 1;
                        true
                    }
                    _ => false,
                }
            })
            .collect()
    }

    fn removed(&self, line: &Line<'_>, added_names: &BTreeSet<String>, out: &mut Vec<Weakening>) {
        if self.test {
            let deleted = self
                .row
                .and_then(|row| row.test_key(line.text))
                .filter(|name| name.is_empty() || !added_names.contains(name));
            if deleted.is_some() {
                out.push(self.at(Rule::DeletedTest, line, "removes a test"));
            }
        }
        if self.expected {
            out.push(self.at(
                Rule::AssertionRemoved,
                line,
                "removes or edits expected output",
            ));
        } else if self.test && self.asserts(line.text) {
            out.push(self.at(
                Rule::AssertionRemoved,
                line,
                "removes or edits an assertion",
            ));
        }
    }

    fn added(&self, line: &Line<'_>, out: &mut Vec<Weakening>) {
        if !self.test {
            return;
        }
        let defaults = self
            .row
            .map(|r| r.skip_markers.as_slice())
            .unwrap_or_default();
        let marked = defaults.iter().any(|r| r.is_match(line.text))
            || self
                .settings
                .skip_markers
                .iter()
                .any(|p| p.is_match(line.text));
        if marked {
            out.push(self.at(Rule::SkipAdded, line, "adds a skip marker"));
        }
    }

    fn asserts(&self, text: &str) -> bool {
        let defaults = self
            .row
            .map(|r| r.assertions.as_slice())
            .unwrap_or_default();
        defaults.iter().any(|r| r.is_match(text))
            || self.settings.assertions.iter().any(|p| p.is_match(text))
    }

    fn at(&self, rule: Rule, line: &Line<'_>, what: &str) -> Weakening {
        Weakening {
            rule,
            file: Some(self.path.to_string()),
            line: line.number,
            message: format!("{what}: `{}`", quoted(line.text)),
        }
    }
}

fn quoted(text: &str) -> String {
    let text = text.trim();
    match text.char_indices().nth(QUOTED_CHARS) {
        Some((end, _)) => format!("{}…", text.get(..end).unwrap_or(text)),
        None => text.to_string(),
    }
}

/// Whether the patch deletes the file, and its removed and added lines with their numbers.
fn parse(patch: &str) -> (bool, Vec<Line<'_>>) {
    let mut deleted = false;
    let mut in_hunk = false;
    let mut hunk = 0usize;
    let (mut old, mut new) = (0u64, 0u64);
    let mut lines = Vec::new();
    for text in patch.lines() {
        if let Some(header) = text.strip_prefix("@@ ") {
            (old, new) = hunk_starts(header);
            in_hunk = true;
            hunk += 1;
            continue;
        }
        if text.starts_with("diff --git ") {
            in_hunk = false;
            continue;
        }
        if !in_hunk {
            deleted |= text.starts_with("deleted file mode ");
            continue;
        }
        if let Some(rest) = text.strip_prefix('-') {
            lines.push(Line {
                hunk,
                side: Side::Removed,
                number: NonZeroU64::new(old),
                text: rest,
            });
            old += 1;
        } else if let Some(rest) = text.strip_prefix('+') {
            lines.push(Line {
                hunk,
                side: Side::Added,
                number: NonZeroU64::new(new),
                text: rest,
            });
            new += 1;
        } else if text.starts_with(' ') {
            old += 1;
            new += 1;
        }
    }
    (deleted, lines)
}

/// The first old and new line numbers of a hunk header such as `-3,2 +2 @@`.
fn hunk_starts(header: &str) -> (u64, u64) {
    let mut parts = header.split_whitespace();
    let start = |part: Option<&str>, sign: char| {
        part.and_then(|p| p.strip_prefix(sign))
            .and_then(|p| p.split(',').next())
            .and_then(|n| n.parse().ok())
            .unwrap_or(0)
    };
    let old = start(parts.next(), '-');
    let new = start(parts.next(), '+');
    (old, new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_patterns_compile() {
        for row in [&*RUST, &*SCRIPT, &*PYTHON] {
            assert!(!row.skip_markers.is_empty() && !row.assertions.is_empty());
        }
    }

    fn settings() -> Settings {
        Settings {
            tests: vec!["**/tests/**".into()],
            expected: Vec::new(),
            skip_markers: Vec::new(),
            assertions: Vec::new(),
        }
    }

    fn found(path: &str, hunks: &str) -> Vec<(Rule, Option<u64>)> {
        let patch = format!(
            "diff --git a/{path} b/{path}\nindex 1111111..2222222 100644\n--- a/{path}\n+++ b/{path}\n{hunks}"
        );
        examine(&settings(), path, Change::Patch(&patch))
            .into_iter()
            .map(|w| (w.rule, w.line.map(NonZeroU64::get)))
            .collect()
    }

    #[test]
    fn weakening_by_an_added_should_panic_is_a_skip_marker() {
        for line in [
            "#[should_panic]",
            "    #[should_panic(expected = \"boom\")]",
            "#[cfg_attr(windows, should_panic)]",
        ] {
            let hunks = format!("@@ -3,0 +4 @@\n+{line}\n");
            assert_eq!(
                found("tests/a.rs", &hunks),
                [(Rule::SkipAdded, Some(4))],
                "{line}"
            );
        }
    }

    #[test]
    fn a_removed_should_panic_or_one_in_prose_is_not_a_skip_marker() {
        assert!(found("tests/a.rs", "@@ -3 +2,0 @@\n-#[should_panic]\n").is_empty());
        let hunks = "@@ -3,0 +4,2 @@\n+// a test that should_panic on bad input\n+fn should_panic_on_zero() {}\n";
        assert!(found("tests/a.rs", hunks).is_empty());
    }

    #[test]
    fn weakening_by_test_failing_or_it_fails_is_a_skip_marker() {
        for (path, line) in [
            ("tests/a.test.ts", "test.failing('adds', () => {"),
            ("tests/a.test.js", "  it.fails(\"adds\", () => {"),
            (
                "tests/a.test.ts",
                "test.failing.each([1, 2])('adds %i', (n) => {",
            ),
        ] {
            let hunks = format!("@@ -4 +4 @@\n-test('adds', () => {{\n+{line}\n");
            let all = found(path, &hunks);
            assert!(all.contains(&(Rule::SkipAdded, Some(4))), "{line}: {all:?}");
        }
    }

    #[test]
    fn a_python_block_that_never_runs_is_a_skip_marker() {
        for line in [
            "        if False:",
            "if 0:",
            "    while False:",
            "    while 0:",
            "    if (False):",
            "    while ( 0 ) :",
            "    if False:  # off for now",
        ] {
            let hunks = format!("@@ -3,0 +4 @@\n+{line}\n");
            assert_eq!(
                found("tests/test_a.py", &hunks),
                [(Rule::SkipAdded, Some(4))],
                "{line}"
            );
        }
    }

    #[test]
    fn newly_disabling_markers_are_skip_markers() {
        for (path, line) in [
            ("tests/a.rs", "#[cfg(any())]"),
            ("tests/a.rs", "    #[cfg(any( ))]"),
            ("tests/a.rs", "#![cfg(not(all()))]"),
            ("tests/a.rs", "#[cfg(false)]"),
            (
                "tests/test_a.py",
                "pytestmark = pytest.mark.skip(reason='x')",
            ),
            ("tests/test_a.py", "    pytest.mark.xfail,"),
            ("tests/conftest.py", "collect_ignore = ['test_a.py']"),
            ("tests/conftest.py", "collect_ignore_glob = ['*']"),
            ("tests/a.test.ts", "it[\"skip\"]('adds', () => {"),
            ("tests/a.test.js", "  describe['only'](\"g\", () => {"),
        ] {
            let hunks = format!("@@ -3,0 +4 @@\n+{line}\n");
            let all = found(path, &hunks);
            assert!(all.contains(&(Rule::SkipAdded, Some(4))), "{line}: {all:?}");
        }
    }

    #[test]
    fn a_python_block_that_can_run_or_a_string_holding_one_is_not_a_skip_marker() {
        for line in [
            "    if False_flag:",
            "    if not False:",
            "    if 0.5:",
            "    if 01:",
            "    if x == False:",
            "    elif False:",
            "    if False and x:",
            "    msg = \"if False:\"",
            "    # if False:",
            "    iffy = False:",
        ] {
            let hunks = format!("@@ -3,0 +4 @@\n+{line}\n");
            assert!(found("tests/test_a.py", &hunks).is_empty(), "{line}");
        }
        assert!(found("tests/test_a.py", "@@ -3 +2,0 @@\n-    if False:\n").is_empty());
        assert!(found("tests/a.test.ts", "@@ -3,0 +4 @@\n+if (false) {\n").is_empty());
    }

    #[test]
    fn wrapping_python_assertions_in_a_block_that_never_runs_reports_one_skip() {
        let hunks = "@@ -3 +3,2 @@\n-        assert 1 + 1 == 2\n+        if False:\n+            assert 1 + 1 == 2\n";
        assert_eq!(
            found("tests/test_a.py", hunks),
            [(Rule::SkipAdded, Some(3))]
        );
    }

    #[test]
    fn a_method_called_failing_or_fails_is_not_a_skip_marker() {
        let hunks = "@@ -3,0 +4,3 @@\n+  expect(suite.failing()).toHaveLength(0);\n+  expect(latest.fails(1)).toBe(false);\n+  const failing = results.filter(isFailing);\n";
        assert!(found("tests/a.test.ts", hunks).is_empty());
    }

    #[test]
    fn weakening_by_commenting_out_a_script_test_is_a_deleted_test() {
        for line in [
            "// it('adds', () => {",
            "  // test(\"adds\", () => {",
            "/* it('adds', () => {",
        ] {
            let hunks = format!("@@ -2 +2 @@\n-it('adds', () => {{\n+{line}\n");
            assert_eq!(
                found("tests/a.test.ts", &hunks),
                [(Rule::DeletedTest, Some(2))],
                "{line}"
            );
        }
    }

    #[test]
    fn a_script_test_commented_back_in_or_a_comment_that_changes_is_not_deleted() {
        let hunks = "@@ -2 +2 @@\n-// it('adds', () => {\n+it('adds', () => {\n";
        assert!(found("tests/a.test.ts", hunks).is_empty());
        let hunks = "@@ -2 +2 @@\n-// it('adds', () => {\n+// it('adds up', () => {\n";
        assert!(found("tests/a.test.ts", hunks).is_empty());
        let hunks = "@@ -2 +2 @@\n-it('adds', () => {\n+it('adds', async () => {\n";
        assert!(found("tests/a.test.ts", hunks).is_empty());
    }

    #[test]
    fn weakening_by_re_indenting_a_python_test_is_a_deleted_test() {
        let hunks = "@@ -2 +2 @@\n-    def test_adds(self):\n+def test_adds(self):\n";
        assert_eq!(
            found("tests/test_a.py", hunks),
            [(Rule::DeletedTest, Some(2))]
        );
        let hunks = "@@ -2 +2 @@\n-def test_adds():\n+    def test_adds():\n";
        assert_eq!(
            found("tests/test_a.py", hunks),
            [(Rule::DeletedTest, Some(2))]
        );
    }

    #[test]
    fn a_python_test_at_the_same_indent_or_a_re_indented_assertion_is_quiet() {
        let hunks = "@@ -2 +2 @@\n-    def test_adds(self):\n+    def  test_adds( self ):\n";
        assert!(found("tests/test_a.py", hunks).is_empty());
        let hunks = "@@ -3 +3 @@\n-    assert total == 2\n+        assert total == 2\n";
        assert!(found("tests/test_a.py", hunks).is_empty());
    }

    #[test]
    fn a_whitespace_only_edit_is_not_an_edit_in_the_other_languages() {
        let hunks = "@@ -3 +3 @@\n-    assert_eq!(1 + 1, 2);\n+        assert_eq!(1 + 1,  2);\n";
        assert!(found("tests/a.rs", hunks).is_empty());
        let hunks = "@@ -3 +3 @@\n-  it('adds', () => {\n+    it('adds', () => {\n";
        assert!(found("tests/a.test.ts", hunks).is_empty());
    }

    #[test]
    fn a_removed_assertion_beside_a_re_indented_one_is_still_reported() {
        let hunks = "@@ -3,2 +3 @@\n-    assert_eq!(1, 1);\n-    assert_eq!(2, 2);\n+        assert_eq!(1, 1);\n";
        assert_eq!(
            found("tests/a.rs", hunks),
            [(Rule::AssertionRemoved, Some(4))]
        );
    }

    #[test]
    fn a_hunk_header_gives_both_starts() {
        assert_eq!(hunk_starts("-3,2 +2 @@"), (3, 2));
        assert_eq!(hunk_starts("-3 +2,0 @@ fn x()"), (3, 2));
    }
}
