//! The `test-weakening` builtin: what a test file's diff deletes, skips or stops asserting (RFC-7).

use std::collections::BTreeSet;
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
        glob::any_matches(&self.tests, path) || glob::any_matches(&self.expected, path)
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
    skip_markers: regexes(&[
        r"#\[ignore\b",
        r"#\[cfg_attr\(.*\bignore\b",
        r"\b(todo|unimplemented)!\s*\(",
    ]),
    assertions: regexes(&[r"\b(debug_)?assert(_eq|_ne|_matches)?!\s*\("]),
});

static SCRIPT: LazyLock<Row> = LazyLock::new(|| Row {
    definition: Regex::new(r#"(^|[^\w.$])(it|test)\s*\(\s*(['"`])"#)
        .expect("a default pattern compiles"),
    name: Name::QuotedAfter(3),
    skip_markers: regexes(&[
        r"\.(skip|only|todo|fixme)\s*\(",
        r"(^|[^\w.$])(xit|xdescribe|fit|fdescribe)\s*\(",
    ]),
    assertions: regexes(&[r"(^|[^\w.$])expect\s*\(", r"(^|[^\w.$])assert(\.\w+)?\s*\("]),
});

static PYTHON: LazyLock<Row> = LazyLock::new(|| Row {
    definition: Regex::new(r"^\s*(async\s+)?def\s+(test_\w+)").expect("a default pattern compiles"),
    name: Name::Group(2),
    skip_markers: regexes(&[
        r"@pytest\.mark\.(skip|skipif|xfail)\b",
        r"\bpytest\.(skip|xfail)\s*\(",
        r"@unittest\.(skip\w*|expectedFailure)\b",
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Removed,
    Added,
}

struct Line<'a> {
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
        test: glob::any_matches(&settings.tests, path),
        expected: glob::any_matches(&settings.expected, path),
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
                .filter_map(|l| row.test_name(l.text))
                .collect(),
            None => BTreeSet::new(),
        };
        let mut out = Vec::new();
        for line in lines {
            match line.side {
                Side::Removed => self.removed(line, &added_names, &mut out),
                Side::Added => self.added(line, &mut out),
            }
        }
        out
    }

    fn removed(&self, line: &Line<'_>, added_names: &BTreeSet<String>, out: &mut Vec<Weakening>) {
        if self.test {
            let deleted = self
                .row
                .and_then(|row| row.test_name(line.text))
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
    let (mut old, mut new) = (0u64, 0u64);
    let mut lines = Vec::new();
    for text in patch.lines() {
        if let Some(header) = text.strip_prefix("@@ ") {
            (old, new) = hunk_starts(header);
            in_hunk = true;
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
                side: Side::Removed,
                number: NonZeroU64::new(old),
                text: rest,
            });
            old += 1;
        } else if let Some(rest) = text.strip_prefix('+') {
            lines.push(Line {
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

    #[test]
    fn a_hunk_header_gives_both_starts() {
        assert_eq!(hunk_starts("-3,2 +2 @@"), (3, 2));
        assert_eq!(hunk_starts("-3 +2,0 @@ fn x()"), (3, 2));
    }
}
