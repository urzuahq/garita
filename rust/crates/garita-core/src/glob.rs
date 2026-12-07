//! Globs over repository-relative paths: `*`, `**`, `?`, `[a-z]`, `[!a]` and `{a,b}`.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::OnceLock;

use caseless::Caseless;
use unicode_normalization::UnicodeNormalization;

#[cfg(test)]
use crate::mutation::Mutation;

const MAX_ALTERNATIVES: usize = 1024;

/// How a path is compared with a pattern (RFC-12 §3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arm {
    Exact,
    /// Path and pattern NFC-normalised, then fully case-folded.
    Folded,
}

impl Arm {
    pub const BOTH: [Arm; 2] = [Arm::Exact, Arm::Folded];
}

/// Whether `pattern` matches the whole of `path`; both use `/` separators.
pub fn matches(pattern: &str, path: &str) -> bool {
    matches_by(Arm::Exact, pattern, path)
}

/// Whether `pattern` matches the whole of `path` under `arm`.
pub fn matches_by(arm: Arm, pattern: &str, path: &str) -> bool {
    matches_in(
        arm,
        pattern,
        path,
        #[cfg(test)]
        Mutation::None,
    )
}

fn matches_in(arm: Arm, pattern: &str, path: &str, #[cfg(test)] mutation: Mutation) -> bool {
    compile(
        arm,
        pattern,
        #[cfg(test)]
        mutation,
    )
    .matches(path)
}

enum Segment {
    Globstar,
    Tokens(Vec<Token>),
}

/// A pattern parsed for one arm: each brace alternative as its segments.
struct Compiled {
    arm: Arm,
    alternatives: Vec<Vec<Segment>>,
}

fn compile(arm: Arm, pattern: &str, #[cfg(test)] mutation: Mutation) -> Compiled {
    let pattern = match arm {
        Arm::Folded if !pattern.is_ascii() => Cow::Owned(pattern.nfc().collect()),
        _ => Cow::Borrowed(pattern),
    };
    let alternatives = expand_braces(&pattern)
        .iter()
        .map(|alternative| {
            segments(alternative)
                .into_iter()
                .map(|segment| {
                    if segment == "**" {
                        return Segment::Globstar;
                    }
                    let tokens = tokens(
                        segment,
                        #[cfg(test)]
                        mutation,
                    );
                    Segment::Tokens(match arm {
                        Arm::Exact => tokens,
                        Arm::Folded => fold_tokens(tokens),
                    })
                })
                .collect()
        })
        .collect();
    Compiled { arm, alternatives }
}

impl Compiled {
    fn matches(&self, path: &str) -> bool {
        let path = match self.arm {
            Arm::Exact => Cow::Borrowed(path),
            Arm::Folded if path.is_ascii() => Cow::Owned(path.to_ascii_lowercase()),
            Arm::Folded => Cow::Owned(fold(path)),
        };
        let path: Vec<Vec<char>> = segments(&path)
            .iter()
            .map(|s| s.chars().collect())
            .collect();
        self.alternatives
            .iter()
            .any(|segments| match_segments(self.arm, segments, &path))
    }
}

/// `text` NFC-normalised, then with Unicode full case folding.
fn fold(text: &str) -> String {
    text.nfc().default_case_fold().collect()
}

/// The fold of `c` when it is one character; `ß` folds to two.
fn single_fold(c: char) -> Option<char> {
    let mut folded = std::iter::once(c).default_case_fold();
    let first = folded.next()?;
    folded.next().is_none().then_some(first)
}

/// The characters other than itself that fold to a character, ASCII ones by index.
struct Unfold {
    ascii: Vec<Vec<char>>,
    rest: HashMap<char, Vec<char>>,
}

/// Every character whose fold is `c` alone.
fn same_fold(c: char) -> impl Iterator<Item = char> {
    let folds_to_itself = if c.is_ascii() {
        !c.is_ascii_uppercase()
    } else {
        single_fold(c) == Some(c)
    };
    static OTHERS: OnceLock<Unfold> = OnceLock::new();
    let Unfold { ascii, rest } = OTHERS.get_or_init(|| {
        let mut ascii = vec![Vec::new(); 128];
        let mut rest: HashMap<char, Vec<char>> = HashMap::new();
        for x in (0..=u32::from(char::MAX)).filter_map(char::from_u32) {
            match single_fold(x).filter(|f| *f != x) {
                Some(f) if f.is_ascii() => ascii[usize::from(f as u8)].push(x),
                Some(f) => rest.entry(f).or_default().push(x),
                None => {}
            }
        }
        Unfold { ascii, rest }
    });
    let others = if c.is_ascii() {
        ascii.get(usize::from(c as u8))
    } else {
        rest.get(&c)
    };
    folds_to_itself
        .then_some(c)
        .into_iter()
        .chain(others.into_iter().flatten().copied())
}

/// Whether any of `patterns` matches `path`.
pub fn any_matches(patterns: &[String], path: &str) -> bool {
    patterns.iter().any(|p| matches(p, path))
}

fn segments(text: &str) -> Vec<&str> {
    let text = text.strip_prefix("./").unwrap_or(text);
    text.split('/').filter(|s| !s.is_empty()).collect()
}

fn match_segments(arm: Arm, pattern: &[Segment], path: &[Vec<char>]) -> bool {
    match pattern.split_first() {
        None => path.is_empty(),
        Some((Segment::Globstar, rest)) => {
            let rest = skip_globstars(rest);
            (0..=path.len()).any(|i| path.get(i..).is_some_and(|p| match_segments(arm, rest, p)))
        }
        Some((Segment::Tokens(tokens), rest)) => path.split_first().is_some_and(|(first, tail)| {
            match_segment(arm, tokens, first) && match_segments(arm, rest, tail)
        }),
    }
}

fn skip_globstars(mut pattern: &[Segment]) -> &[Segment] {
    while let Some((Segment::Globstar, rest)) = pattern.split_first() {
        pattern = rest;
    }
    pattern
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Literal(char),
    AnyOne,
    AnyRun,
    Class {
        negated: bool,
        ranges: Vec<(char, char)>,
    },
}

impl Token {
    fn accepts(&self, arm: Arm, c: char) -> bool {
        match self {
            Token::Literal(l) => *l == c,
            Token::AnyOne => true,
            Token::AnyRun => false,
            Token::Class { .. } if arm == Arm::Folded => same_fold(c).any(|x| self.in_class(x)),
            Token::Class { .. } => self.in_class(c),
        }
    }

    fn in_class(&self, c: char) -> bool {
        match self {
            Token::Class { negated, ranges } => {
                ranges.iter().any(|(lo, hi)| (*lo..=*hi).contains(&c)) != *negated
            }
            _ => false,
        }
    }
}

/// The folded arm's tokens: each literal becomes the characters it folds to.
fn fold_tokens(tokens: Vec<Token>) -> Vec<Token> {
    let mut out = Vec::with_capacity(tokens.len());
    for token in tokens {
        match token {
            Token::Literal(c) if c.is_ascii() => out.push(Token::Literal(c.to_ascii_lowercase())),
            Token::Literal(c) => {
                out.extend(std::iter::once(c).default_case_fold().map(Token::Literal))
            }
            other => out.push(other),
        }
    }
    out
}

fn tokens(segment: &str, #[cfg(test)] mutation: Mutation) -> Vec<Token> {
    let chars: Vec<char> = segment.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(&c) = chars.get(i) {
        i += 1;
        match c {
            '*' => out.push(Token::AnyRun),
            '?' => out.push(Token::AnyOne),
            '\\' => {
                if let Some(&next) = chars.get(i) {
                    out.push(Token::Literal(next));
                    i += 1;
                } else {
                    out.push(Token::Literal('\\'));
                }
            }
            '[' => match class(
                &chars,
                i,
                #[cfg(test)]
                mutation,
            ) {
                Some((token, next)) => {
                    out.push(token);
                    i = next;
                }
                None => out.push(Token::Literal('[')),
            },
            other => out.push(Token::Literal(other)),
        }
    }
    out
}

/// A character class starting just after `[`; `None` when it is never closed.
fn class(chars: &[char], start: usize, #[cfg(test)] mutation: Mutation) -> Option<(Token, usize)> {
    let mut i = start;
    let negated = matches!(chars.get(i), Some('!' | '^'));
    if negated {
        i += 1;
    }
    let mut ranges = Vec::new();
    let mut first = true;
    loop {
        #[cfg(test)]
        let c = if mutation == Mutation::UnclosedClass {
            chars[i]
        } else {
            *chars.get(i)?
        };
        #[cfg(not(test))]
        let c = *chars.get(i)?;
        if c == ']' && !first {
            return Some((Token::Class { negated, ranges }, i + 1));
        }
        first = false;
        let hi = match (chars.get(i + 1), chars.get(i + 2)) {
            (Some('-'), Some(&hi)) if hi != ']' => {
                i += 2;
                hi
            }
            _ => c,
        };
        ranges.push((c, hi));
        i += 1;
    }
}

/// Matches one path segment; `*` never crosses a `/`, since segments hold none.
fn match_segment(arm: Arm, pattern: &[Token], text: &[char]) -> bool {
    let (mut p, mut t) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while t < text.len() {
        let c = text.get(t).copied().unwrap_or_default();
        match pattern.get(p) {
            Some(Token::AnyRun) => {
                star = Some((p, t));
                p += 1;
            }
            Some(token) if token.accepts(arm, c) => {
                p += 1;
                t += 1;
            }
            _ => match star {
                Some((sp, st)) => {
                    p = sp + 1;
                    t = st + 1;
                    star = Some((sp, st + 1));
                }
                None => return false,
            },
        }
    }
    pattern
        .get(p..)
        .is_some_and(|rest| rest.iter().all(|t| *t == Token::AnyRun))
}

/// `a{b,c{d,e}}` becomes `ab`, `acd`, `ace`; a brace group with no top-level comma is literal.
fn expand_braces(pattern: &str) -> Vec<String> {
    let mut out = Vec::new();
    expand_into(pattern, &mut out);
    out
}

fn expand_into(pattern: &str, out: &mut Vec<String>) {
    if out.len() >= MAX_ALTERNATIVES {
        return;
    }
    let Some((open, close, options)) = first_group(pattern) else {
        out.push(pattern.to_string());
        return;
    };
    let head = pattern.get(..open).unwrap_or_default();
    let tail = pattern.get(close + 1..).unwrap_or_default();
    for option in options {
        expand_into(&format!("{head}{option}{tail}"), out);
    }
}

/// The first `{...}` group that has a top-level comma: its byte span and its options.
fn first_group(pattern: &str) -> Option<(usize, usize, Vec<&str>)> {
    let bytes = pattern.as_bytes();
    let mut search = 0;
    while let Some(offset) = pattern.get(search..)?.find('{') {
        let open = search + offset;
        let mut depth = 0usize;
        let mut commas = Vec::new();
        let mut close = None;
        let mut i = open;
        while let Some(&b) = bytes.get(i) {
            match b {
                b'\\' => i += 1,
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        close = Some(i);
                        break;
                    }
                }
                b',' if depth == 1 => commas.push(i),
                _ => {}
            }
            i += 1;
        }
        match close {
            Some(close) if !commas.is_empty() => {
                let mut options = Vec::new();
                let mut start = open + 1;
                for comma in commas.into_iter().chain([close]) {
                    options.push(pattern.get(start..comma)?);
                    start = comma + 1;
                }
                return Some((open, close, options));
            }
            _ => search = open + 1,
        }
    }
    None
}

#[cfg(test)]
mod exhaustive;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn star_stays_within_a_segment() {
        assert!(matches("*.ts", "a.ts"));
        assert!(!matches("*.ts", "src/a.ts"));
        assert!(matches("src/*.ts", "src/a.ts"));
        assert!(matches("src/*", "src/a.ts"));
        assert!(!matches("src/*", "src"));
        assert!(matches("a*b*c", "aXbYc"));
        assert!(!matches("a*b*c", "aXbY"));
    }

    #[test]
    fn globstar_spans_any_number_of_segments_including_none() {
        assert!(matches("**/*.ts", "a.ts"));
        assert!(matches("**/*.ts", "x/y/z/a.ts"));
        assert!(matches("src/**/a.ts", "src/a.ts"));
        assert!(matches("src/**/a.ts", "src/x/y/a.ts"));
        assert!(matches("src/**", "src/x/y"));
        assert!(matches("**", "anything/at/all"));
        assert!(!matches("src/**/a.ts", "lib/a.ts"));
        assert!(matches("**/**/a", "a"));
    }

    #[test]
    fn question_mark_and_classes() {
        assert!(matches("a?.ts", "ab.ts"));
        assert!(!matches("a?.ts", "a.ts"));
        assert!(matches("[abc].ts", "b.ts"));
        assert!(!matches("[abc].ts", "d.ts"));
        assert!(matches("[a-z][0-9].ts", "q7.ts"));
        assert!(!matches("[a-z][0-9].ts", "Q7.ts"));
        assert!(matches("[!a].ts", "b.ts"));
        assert!(!matches("[!a].ts", "a.ts"));
        assert!(matches("[]].ts", "].ts"));
        assert!(matches("[a-].ts", "-.ts"));
        assert!(matches("[.ts", "[.ts"));
    }

    #[test]
    fn braces_are_alternatives_and_nest() {
        assert!(matches("**/*.{ts,tsx}", "src/a.tsx"));
        assert!(matches("**/*.{ts,tsx}", "src/a.ts"));
        assert!(!matches("**/*.{ts,tsx}", "src/a.js"));
        assert!(matches("{src,lib/{a,b}}/x", "lib/b/x"));
        assert!(matches("{a}.ts", "{a}.ts"));
        assert!(matches("{packages/*,apps/*}", "apps/web"));
    }

    #[test]
    fn patterns_match_the_whole_path() {
        assert!(!matches("a.ts", "src/a.ts"));
        assert!(!matches("src", "src/a.ts"));
        assert!(matches("./src/a.ts", "src/a.ts"));
        assert!(matches(r"\*.ts", "*.ts"));
        assert!(!matches(r"\*.ts", "a.ts"));
    }

    fn folded(pattern: &str, path: &str) -> bool {
        matches_by(Arm::Folded, pattern, path)
    }

    #[test]
    fn a_precomposed_and_a_decomposed_e_acute_fold_alike() {
        let (precomposed, decomposed) = ("caf\u{e9}/x", "cafe\u{301}/x");
        assert!(!matches(precomposed, decomposed));
        assert!(!matches(decomposed, precomposed));
        assert!(folded(precomposed, decomposed));
        assert!(folded(decomposed, precomposed));
        assert!(folded("CAF\u{c9}/**", decomposed));
        assert!(folded("caf?/x", decomposed));
        assert!(folded("caf[\u{c9}]/x", decomposed));
    }

    #[test]
    fn the_kelvin_sign_folds_to_k() {
        assert!(!matches("\u{212a}ey", "key"));
        assert!(folded("\u{212a}ey", "key"));
        assert!(folded("key", "\u{212a}ey"));
        assert!(folded("KEY", "\u{212a}ey"));
        assert!(folded("[\u{212a}]ey", "key"));
        assert!(folded("[k]ey", "\u{212a}ey"));
        assert!(
            folded("[!k]ey", "\u{212a}ey"),
            "a negated class accepts K, which folds to k"
        );
    }

    #[test]
    fn sharp_s_folds_to_two_characters() {
        for path in ["strasse", "STRASSE", "Stra\u{df}e", "STRA\u{1e9e}E"] {
            assert!(folded("stra\u{df}e", path), "{path}");
            assert!(folded("strasse", path), "{path}");
            assert!(folded("STRASSE", path), "{path}");
        }
        assert!(!matches("strasse", "stra\u{df}e"));
        assert!(matches("stra?e", "stra\u{df}e"));
        assert!(!folded("stra?e", "stra\u{df}e"));
        assert!(folded("stra??e", "stra\u{df}e"));
        assert!(!folded("stra[\u{df}]e", "strasse"));
    }

    #[test]
    fn escaped_literals_fold_like_any_other() {
        assert!(folded(r"\A\*", "a*"));
        assert!(!folded(r"\A\*", "ab"));
    }

    #[test]
    fn the_built_in_spec_classes_fold_to_the_plain_extension() {
        let paths = [
            "Gate.tla",
            "m/Gate.TLA",
            "m/Gate.Tla",
            "m/Gate.tLa",
            "m/Gate.tla.md",
            "m/tla",
            "Gate.qnt",
        ];
        for path in paths {
            assert_eq!(
                folded("**/*.[tT][lL][aA]", path),
                folded("**/*.tla", path),
                "{path}"
            );
            assert_eq!(
                folded("**/*.[tT][lL][aA]", path),
                matches("**/*.[tT][lL][aA]", path),
                "{path}"
            );
        }
    }

    #[test]
    fn any_matches_needs_one() {
        let patterns = vec!["*.md".to_string(), "**/*.ts".to_string()];
        assert!(any_matches(&patterns, "a/b.ts"));
        assert!(!any_matches(&patterns, "a/b.rs"));
        assert!(!any_matches(&[], "a"));
    }
}
