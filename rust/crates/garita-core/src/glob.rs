//! Globs over repository-relative paths: `*`, `**`, `?`, `[a-z]`, `[!a]` and `{a,b}`.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::OnceLock;

use caseless::Caseless;
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::{canonical_combining_class, compose, decompose_canonical};

#[cfg(test)]
use crate::mutation::Mutation;

const MAX_ALTERNATIVES: usize = 1024;
const MAX_PATTERN_BYTES: usize = 4096;
const MAX_COMPILED_BYTES: usize = 65_536;

/// Whether `pattern` is too long, or expands to too much, to match in bounded time; config
/// rejects it.
pub fn too_large(pattern: &str) -> bool {
    if pattern.len() > MAX_PATTERN_BYTES {
        return true;
    }
    let alternatives = expand_braces(pattern);
    alternatives.len() >= MAX_ALTERNATIVES
        || alternatives
            .iter()
            .map(String::len)
            .try_fold(0usize, |total, n| {
                Some(total + n).filter(|t| *t <= MAX_COMPILED_BYTES)
            })
            .is_none()
}

/// How a path is compared with a pattern (RFC-12 §3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arm {
    Exact,
    /// Path and pattern in their canonical caseless form (Unicode D145), fully case-folded.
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

/// A path split and, in the folded arm, spelled out once, to match against many patterns.
pub struct Prepared {
    arm: Arm,
    segments: Vec<Text>,
}

/// `path` prepared for matching under `arm`.
pub fn prepare(arm: Arm, path: &str) -> Prepared {
    let folded = match arm {
        Arm::Exact => Cow::Borrowed(path),
        Arm::Folded => Cow::Owned(fold(path)),
    };
    let mut budget = MAX_PATH_NODES;
    let segments = segments(path)
        .into_iter()
        .zip(segments(&folded))
        .map(|(raw, segment)| text(arm, raw, segment, &mut budget))
        .collect();
    Prepared { arm, segments }
}

/// Whether `pattern` matches the whole of a prepared path, under the arm it was prepared for.
pub fn matches_prepared(pattern: &str, path: &Prepared) -> bool {
    compile(
        path.arm,
        pattern,
        #[cfg(test)]
        Mutation::None,
    )
    .matches_prepared(path)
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
    let alternatives = expand_braces(pattern)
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
        self.matches_prepared(&prepare(self.arm, path))
    }

    fn matches_prepared(&self, path: &Prepared) -> bool {
        let work = Work::new(self.arm);
        self.alternatives
            .iter()
            .any(|segments| match_segments(self.arm, segments, &path.segments, &work))
            || work.spent()
    }
}

/// A path segment: its characters, or in the folded arm every canonically equivalent spelling.
enum Text {
    Chars(Vec<char>),
    Spellings(Lattice),
    /// Too many marks to spell out; the folded arm fails closed and takes it as matched.
    Unbounded,
}

/// Spellings as a graph whose edges each carry one character, from node 0 to `end`.
struct Lattice {
    edges: Vec<Vec<(char, usize)>>,
    end: usize,
}

/// The stream-safe limit on non-starters in a row (UAX #15).
const MAX_NON_STARTERS: usize = 30;
const MAX_CLUSTER_NODES: usize = 4096;
const MAX_SEGMENT_NODES: usize = 16_384;
const MAX_PATH_NODES: usize = 32_768;

/// One way to start a cluster: its first character, possibly with marks composed in, the
/// leftovers up to the last starter in order, then the marks after it, grouped so only marks of
/// different classes trade places.
struct Variant {
    head: Option<char>,
    fixed: Vec<char>,
    groups: Vec<Vec<char>>,
}

impl Variant {
    fn nodes(&self) -> usize {
        self.groups
            .iter()
            .fold(1usize, |n, g| n.saturating_mul(g.len() + 1))
            .saturating_add(self.fixed.len())
    }
}

/// `segment` as its arm matches it; `raw` is its spelling before folding, and `budget` the
/// lattice nodes the rest of the path may still use.
fn text(arm: Arm, raw: &str, segment: &str, budget: &mut usize) -> Text {
    if arm == Arm::Exact || segment.is_ascii() {
        return Text::Chars(segment.chars().collect());
    }
    if reorders_when_folded(raw) || reorders_when_folded(segment) {
        return Text::Unbounded;
    }
    let mut clusters = Vec::new();
    let mut total = 0usize;
    let mut last: Option<char> = None;
    for cluster in clusters_of(segment) {
        let decomposed: Vec<char> = cluster.iter().copied().nfd().collect();
        let joins = |a: char, b: char| canonical_combining_class(b) == 0 && compose(a, b).is_some();
        let across = last
            .zip(decomposed.first())
            .is_some_and(|(a, &b)| joins(a, b));
        let within = decomposed
            .windows(2)
            .skip(1)
            .any(|w| matches!(w, [a, b] if joins(*a, *b)));
        last = decomposed.last().copied();
        let Some(v) = variants(&cluster).filter(|_| !across && !within) else {
            return Text::Unbounded;
        };
        let nodes = v.iter().map(Variant::nodes).sum::<usize>();
        total = total.saturating_add(nodes);
        if nodes > MAX_CLUSTER_NODES || total > MAX_SEGMENT_NODES || total > *budget {
            *budget = 0;
            return Text::Unbounded;
        }
        clusters.push(v);
    }
    *budget -= total;
    let single = |v: &[Variant]| v.len() == 1 && v.iter().all(|v| v.groups.len() <= 1);
    if clusters.iter().all(|v| single(v)) {
        return Text::Chars(
            clusters
                .iter()
                .flatten()
                .flat_map(|v| {
                    v.head
                        .into_iter()
                        .chain(v.fixed.iter().copied())
                        .chain(v.groups.iter().flatten().copied())
                })
                .collect(),
        );
    }
    let end = clusters.len();
    let mut edges: Vec<Vec<(char, usize)>> = vec![Vec::new(); end + 1];
    for (i, variants) in clusters.iter().enumerate() {
        for variant in variants {
            spell(&mut edges, i, variant);
        }
    }
    Text::Spellings(Lattice { edges, end })
}

/// Adds `variant`'s spellings from node `i` to node `i + 1`: its head and fixed run, then its marks in every
/// order that keeps each group's own order.
fn spell(edges: &mut Vec<Vec<(char, usize)>>, i: usize, variant: &Variant) {
    let done: Vec<usize> = variant.groups.iter().map(Vec::len).collect();
    let mut nodes: HashMap<Vec<usize>, usize> = HashMap::new();
    let mut node = |edges: &mut Vec<Vec<(char, usize)>>, counts: &Vec<usize>| {
        if *counts == done {
            return i + 1;
        }
        *nodes.entry(counts.clone()).or_insert_with(|| {
            edges.push(Vec::new());
            edges.len() - 1
        })
    };
    let start = vec![0; done.len()];
    let prefix: Vec<char> = variant
        .head
        .into_iter()
        .chain(variant.fixed.iter().copied())
        .collect();
    let mut first = i;
    for (k, &c) in prefix.iter().enumerate() {
        let to = if k + 1 == prefix.len() {
            node(edges, &start)
        } else {
            edges.push(Vec::new());
            edges.len() - 1
        };
        if let Some(out) = edges.get_mut(first) {
            out.push((c, to));
        }
        first = to;
    }
    let mut queue = vec![(start, first)];
    let mut seen = std::collections::HashSet::new();
    while let Some((counts, from)) = queue.pop() {
        if !seen.insert(counts.clone()) {
            continue;
        }
        for (g, group) in variant.groups.iter().enumerate() {
            let Some(&mark) = counts.get(g).and_then(|&n| group.get(n)) else {
                continue;
            };
            let mut next = counts.clone();
            if let Some(n) = next.get_mut(g) {
                *n += 1;
            }
            let to = node(edges, &next);
            if let Some(out) = edges.get_mut(from) {
                out.push((mark, to));
            }
            queue.push((next, to));
        }
    }
}

/// Whether `text`'s decomposition holds U+0345, which folds to a starter, or the decomposition of
/// a composition-excluded character with lower-class marks allowed between its parts; the
/// lattice would miss spellings of either.
fn reorders_when_folded(text: &str) -> bool {
    if text.is_ascii() {
        return false;
    }
    static EXCLUDED: OnceLock<HashMap<char, Vec<Vec<char>>>> = OnceLock::new();
    let excluded = EXCLUDED.get_or_init(|| {
        let mut out: HashMap<char, Vec<Vec<char>>> = HashMap::new();
        for c in (0x80..=u32::from(char::MAX)).filter_map(char::from_u32) {
            if undecomposed(c) {
                continue;
            }
            let decomposed: Vec<char> = std::iter::once(c).nfd().collect();
            if let Some(&first) = decomposed.first().filter(|_| decomposed.len() > 1) {
                if decomposed.iter().copied().nfc().nth(1).is_some() {
                    out.entry(first).or_default().push(decomposed);
                }
            }
        }
        out
    });
    let decomposed: Vec<char> = text.nfd().collect();
    let ccc = canonical_combining_class;
    decomposed.iter().enumerate().any(|(i, c)| {
        let after = decomposed.get(i + 1..).unwrap_or_default();
        *c == '\u{345}'
            || excluded.get(c).is_some_and(|all| {
                all.iter().any(|d| {
                    let parts = d.get(1..).unwrap_or_default();
                    let marks = after.iter().take_while(|m| ccc(**m) != 0).count();
                    let window = if parts.iter().all(|p| ccc(*p) != 0) {
                        after.get(..marks).unwrap_or_default()
                    } else {
                        after
                    };
                    let mut rest = window.iter();
                    parts.iter().all(|p| rest.any(|m| m == p))
                })
            })
    })
}

/// Each character with the non-starters after it.
fn clusters_of(segment: &str) -> Vec<Vec<char>> {
    let mut out: Vec<Vec<char>> = Vec::new();
    for c in segment.chars() {
        match out.last_mut() {
            Some(cluster) if canonical_combining_class(c) != 0 => cluster.push(c),
            _ => out.push(vec![c]),
        }
    }
    out
}

/// A cluster's variants: its decomposition, with any marks that compose with the first
/// character composed into it; `None` past the stream-safe limit.
fn variants(cluster: &[char]) -> Option<Vec<Variant>> {
    let decomposed: Vec<char> = cluster.iter().copied().nfd().collect();
    let ccc = canonical_combining_class;
    if decomposed.iter().filter(|c| ccc(**c) != 0).count() > MAX_NON_STARTERS {
        return None;
    }
    let (head, marks) = match decomposed.split_first() {
        Some((&first, marks)) if ccc(first) == 0 => (Some(first), marks),
        _ => (None, decomposed.as_slice()),
    };
    let mut out: Vec<(Option<char>, Vec<bool>)> = Vec::new();
    let mut heads = vec![(head, vec![false; marks.len()])];
    while let Some((head, used)) = heads.pop() {
        if out.iter().any(|(h, u)| *h == head && *u == used) {
            continue;
        }
        out.push((head, used.clone()));
        let Some(head) = head else { continue };
        for (j, &mark) in marks.iter().enumerate() {
            // A mark moves past an earlier one only when both are non-starters of different classes.
            let blocked = marks
                .iter()
                .zip(&used)
                .take(j)
                .any(|(&skipped, &u)| !u && (ccc(skipped) == 0 || ccc(skipped) == ccc(mark)));
            if used.get(j) == Some(&false) && !blocked {
                if let Some(composed) = compose(head, mark) {
                    let mut used = used.clone();
                    if let Some(u) = used.get_mut(j) {
                        *u = true;
                    }
                    heads.push((Some(composed), used));
                }
            }
        }
    }
    let variants = out.into_iter().map(|(head, used)| {
        let rest: Vec<char> = marks
            .iter()
            .zip(&used)
            .filter(|(_, u)| !**u)
            .map(|(m, _)| *m)
            .collect();
        let split = rest.iter().rposition(|m| ccc(*m) == 0).map_or(0, |i| i + 1);
        let (fixed, trailing) = rest.split_at(split);
        let mut groups: Vec<Vec<char>> = Vec::new();
        for &m in trailing {
            match groups
                .iter_mut()
                .find(|g| g.first().is_some_and(|f| ccc(*f) == ccc(m)))
            {
                Some(group) => group.push(m),
                None => groups.push(vec![m]),
            }
        }
        Variant {
            head,
            fixed: fixed.to_vec(),
            groups,
        }
    });
    Some(variants.collect())
}

/// `text` in its canonical caseless form (Unicode D145), composed so `?` takes a whole letter.
fn fold(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    text.nfd().default_case_fold().nfc().collect()
}

/// The fold of `c` when it is one character; `ß` folds to two.
fn single_fold(c: char) -> Option<char> {
    let mut simple = std::iter::once(c).default_case_fold();
    let first = simple.next()?;
    if simple.next().is_none() && undecomposed(c) && undecomposed(first) {
        return Some(first);
    }
    let mut buf = [0; 4];
    let folded = fold(c.encode_utf8(&mut buf));
    let mut chars = folded.chars();
    let first = chars.next()?;
    chars.next().is_none().then_some(first)
}

fn undecomposed(c: char) -> bool {
    let mut same = true;
    decompose_canonical(c, |x| same &= x == c);
    same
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

/// Whether any pattern matches `path` exactly or folded, as risk rules match (RFC-12 §3).
pub fn any_matches_folded(patterns: &[String], path: &str) -> bool {
    Arm::BOTH.into_iter().any(|arm| {
        let path = prepare(arm, path);
        patterns.iter().any(|p| matches_prepared(p, &path))
    })
}

fn segments(text: &str) -> Vec<&str> {
    let text = text.strip_prefix("./").unwrap_or(text);
    text.split('/').filter(|s| !s.is_empty()).collect()
}

/// Whether `pattern` matches all of `path`. With one globstar the recursion compares each pair
/// of segments at most once; with more, a table over the pairs keeps that bound.
fn match_segments(arm: Arm, pattern: &[Segment], path: &[Text], work: &Work) -> bool {
    if pattern
        .iter()
        .filter(|s| matches!(s, Segment::Globstar))
        .count()
        <= 1
    {
        return match_recursive(arm, pattern, path, work);
    }
    let n = path.len();
    let mut next: Vec<bool> = (0..=n).map(|j| j == n).collect();
    for segment in pattern.iter().rev() {
        if !work.take(n + 1) {
            return true;
        }
        next = match segment {
            Segment::Globstar => {
                let mut any = false;
                let mut here: Vec<bool> = next
                    .iter()
                    .rev()
                    .map(|&m| {
                        any |= m;
                        any
                    })
                    .collect();
                here.reverse();
                here
            }
            Segment::Tokens(tokens) => (0..=n)
                .map(|j| {
                    next.get(j + 1) == Some(&true)
                        && path
                            .get(j)
                            .is_some_and(|text| match_text(arm, tokens, text, work))
                })
                .collect(),
        };
    }
    next.first() == Some(&true)
}

fn match_recursive(arm: Arm, pattern: &[Segment], path: &[Text], work: &Work) -> bool {
    match pattern.split_first() {
        None => path.is_empty(),
        Some((Segment::Globstar, rest)) => (0..=path.len()).any(|i| {
            path.get(i..)
                .is_some_and(|p| match_recursive(arm, rest, p, work))
        }),
        Some((Segment::Tokens(tokens), rest)) => path.split_first().is_some_and(|(first, tail)| {
            match_text(arm, tokens, first, work) && match_recursive(arm, rest, tail, work)
        }),
    }
}

/// Steps of matching one pattern may take; past it the folded arm fails closed and matches.
const MAX_WORK: usize = 2_000_000;

struct Work(std::cell::Cell<usize>);

impl Work {
    fn new(arm: Arm) -> Self {
        Self(std::cell::Cell::new(match arm {
            Arm::Exact => usize::MAX,
            Arm::Folded => MAX_WORK,
        }))
    }

    /// Takes `steps` from the budget; `false` once it is spent.
    fn take(&self, steps: usize) -> bool {
        let left = self.0.get();
        self.0.set(left.saturating_sub(steps));
        left >= steps
    }

    fn spent(&self) -> bool {
        self.0.get() == 0
    }
}

fn match_text(arm: Arm, tokens: &[Token], text: &Text, work: &Work) -> bool {
    if work.spent() {
        return true;
    }
    match text {
        Text::Chars(chars) => {
            if !work.take(tokens.len().saturating_mul(chars.len()).max(1)) {
                return true;
            }
            match_segment(arm, tokens, chars)
        }
        Text::Spellings(lattice) => match_lattice(arm, tokens, lattice, work),
        Text::Unbounded => true,
    }
}

/// Whether some path through `lattice` matches `pattern`, each token stepping one edge.
fn match_lattice(arm: Arm, pattern: &[Token], lattice: &Lattice, work: &Work) -> bool {
    let width = pattern.len() + 1;
    if !work.take(width.saturating_mul(lattice.edges.len())) {
        return true;
    }
    let mut seen = vec![false; width * lattice.edges.len()];
    let mut stack = vec![(0, 0)];
    while let Some((p, node)) = stack.pop() {
        match seen.get_mut(node * width + p) {
            Some(slot) if !*slot => *slot = true,
            _ => continue,
        }
        if !work.take(1 + lattice.edges.get(node).map_or(0, Vec::len)) {
            return true;
        }
        let token = pattern.get(p);
        if token == Some(&Token::AnyRun) {
            stack.push((p + 1, node));
        }
        for &(c, next) in lattice.edges.get(node).into_iter().flatten() {
            match token {
                Some(Token::AnyRun) => stack.push((p, next)),
                Some(t) if t.accepts(arm, c) => stack.push((p + 1, next)),
                _ => {}
            }
        }
    }
    seen.get(lattice.end * width + pattern.len()) == Some(&true)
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

/// The folded arm's tokens: each run of literals folded as the path is.
fn fold_tokens(tokens: Vec<Token>) -> Vec<Token> {
    let mut out = Vec::with_capacity(tokens.len());
    let mut run = String::new();
    for token in tokens {
        match token {
            Token::Literal(c) => run.push(c),
            other => {
                out.extend(fold(&run).chars().map(Token::Literal));
                run.clear();
                out.push(other);
            }
        }
    }
    out.extend(fold(&run).chars().map(Token::Literal));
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
    use std::time::Duration;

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
    fn greek_letters_with_two_marks_match_their_capital_with_marks() {
        for c in [
            '\u{390}', '\u{3b0}', '\u{1fd2}', '\u{1fd3}', '\u{1fd7}', '\u{1fe2}', '\u{1fe3}',
            '\u{1fe7}',
        ] {
            let decomposed: String = c.to_string().nfd().flat_map(char::to_uppercase).collect();
            let composed: String = decomposed.nfc().collect();
            assert_ne!(composed, c.to_string());
            for upper in [decomposed, composed] {
                assert!(
                    folded(&format!(".{c}/**"), &format!(".{upper}/x")),
                    "{c} {upper}"
                );
                assert!(
                    folded(&format!(".{upper}/**"), &format!(".{c}/x")),
                    "{upper} {c}"
                );
            }
        }
    }

    #[test]
    fn a_mark_composes_across_a_brace_and_an_escape() {
        assert!(folded("caf{e,x}\u{301}/**", "caf\u{e9}/x"));
        assert!(folded("caf{e,x}\u{301}/**", "CAF\u{c9}/x"));
        assert!(folded("caf{e\u{301},x}/**", "caf\u{e9}/x"));
        assert!(folded("caf\\e\u{301}/**", "caf\u{e9}/x"));
        assert!(!folded("caf{e,x}\u{301}/**", "cafe/x"));
    }

    #[test]
    fn a_mark_after_a_wildcard_matches_the_precomposed_letter() {
        for pattern in [
            "caf[e]\u{301}/**",
            "caf[E]\u{301}/**",
            "caf?\u{301}/**",
            "caf*\u{301}/**",
        ] {
            assert!(folded(pattern, "caf\u{e9}/x"), "{pattern}");
            assert!(folded(pattern, "cafe\u{301}/x"), "{pattern}");
            assert!(!folded(pattern, "cafe/x"), "{pattern}");
        }
    }

    #[test]
    fn a_mark_merged_into_the_last_letter_of_a_literal_run_still_matches() {
        let cases = [
            (".git*/**", ".GI\u{164}/x"),
            (".git*/**", ".gi\u{165}/x"),
            ("cafe?/**", "CAF\u{c9}/x"),
            ("\u{ac00}*/**", "\u{ac01}/y"),
            ("\u{3b9}*/**", "\u{390}x/y"),
            ("\u{3b9}*/**", "\u{1fd3}x/y"),
            ("\u{3b9}\u{308}*/**", "\u{390}x/y"),
        ];
        for (pattern, path) in cases {
            assert!(folded(pattern, path), "{pattern} {path}");
        }
        assert!(!folded("cafe?/**", "cafe/x"));
        assert!(!folded(".git*/**", ".gi/x"));
    }

    #[test]
    fn a_wildcard_takes_a_letter_with_some_of_its_marks() {
        let ee = "caf\u{1e17}/x";
        assert!(folded("caf?\u{301}/**", ee));
        assert!(folded("caf[\u{113}]\u{301}/**", ee));
        assert!(folded("caf[\u{112}]\u{301}/**", ee));
        assert!(folded("caf??\u{301}/**", ee));
        assert!(!folded("caf[\u{e9}]\u{301}/**", ee));
        for path in [
            "\u{1eb9}\u{301}/x",
            "e\u{323}\u{301}/x",
            "e\u{301}\u{323}/x",
        ] {
            assert!(folded("[\u{e9}x]\u{323}/**", path), "{path}");
            assert!(folded("[\u{1eb9}x]\u{301}/**", path), "{path}");
            assert!(!folded("[\u{e9}x]\u{301}/**", path), "{path}");
        }
    }

    #[test]
    fn a_question_mark_takes_a_whole_hangul_syllable_or_one_jamo() {
        assert!(folded("?/**", "\u{ac01}/y"));
        assert!(folded("???/**", "\u{ac01}/y"));
        assert!(folded("??/**", "\u{ac01}/y"));
        assert!(folded("\u{1100}*/**", "\u{ac01}/y"));
        assert!(!folded("????/**", "\u{ac01}/y"));
    }

    #[test]
    fn marks_after_a_wildcard_match_in_any_equivalent_order() {
        assert!(folded("x\u{301}*/**", "x\u{323}\u{301}/y"));
        assert!(folded("\u{301}?\u{e9}/**", "\u{323}\u{301}\u{c9}/y"));
        assert!(folded("a\u{301}\u{301}?/**", "a\u{301}\u{323}\u{301}/y"));
        assert!(folded("a\u{301}?\u{301}/**", "a\u{301}\u{301}\u{323}/y"));
        assert!(!folded("a\u{301}*/**", "a\u{300}\u{301}/y"));
    }

    #[test]
    fn class_members_keep_their_spelling() {
        assert!(matches("[e\u{301}]x/**", "ex/y"));
        assert!(folded("[e\u{301}]x/**", "Ex/y"));
        assert!(folded("[e\u{301}]x/**", "ex/y"));
    }

    #[test]
    fn a_segment_past_the_stream_safe_limit_fails_closed() {
        let path = format!("a{}/y", "\u{301}\u{323}".repeat(16));
        assert!(folded("zzz/**", &path));
        assert!(!folded("zzz/**", "a\u{301}\u{323}/y"));
    }

    /// How long `run` was on a CPU, which other work on the machine barely changes; wall-clock time
    /// where Linux's per-thread count is missing.
    fn time_on_cpu(run: impl FnOnce()) -> Duration {
        let on_cpu = || {
            let stat = std::fs::read_to_string("/proc/thread-self/schedstat").ok()?;
            let nanos = stat.split_whitespace().next()?.parse().ok()?;
            Some(Duration::from_nanos(nanos))
        };
        let (before, start) = (on_cpu(), std::time::Instant::now());
        run();
        match (before, on_cpu()) {
            (Some(before), Some(after)) => after.saturating_sub(before),
            _ => start.elapsed(),
        }
    }

    #[test]
    fn globstars_over_many_segments_stay_fast() {
        for (pattern, segment) in [
            ("**/*/**/*/**/x", "\u{e9}"),
            ("**/?\u{323}/**/?\u{323}/**/?\u{323}/z", "\u{1eb9}\u{301}"),
        ] {
            let path = vec![segment; 1000].join("/");
            let took = time_on_cpu(|| {
                assert!(!folded(pattern, &path));
                assert!(!matches(pattern, &path));
            });
            assert!(took < Duration::from_secs(1), "{pattern}: {took:?}");
        }
    }

    #[test]
    fn marks_after_a_starter_in_the_leftovers_still_reorder() {
        for path in [
            "\u{ac01}\u{323}\u{301}/y",
            "\u{1100}\u{1161}\u{11a8}\u{301}\u{323}/y",
        ] {
            assert!(folded("\u{1100}*\u{301}?/**", path), "{path}");
        }
        assert!(folded("\u{bc6}*\u{301}?/**", "\u{bca}\u{323}\u{301}/y"));
        assert!(!folded("\u{bc6}*\u{301}??/**", "\u{bca}\u{323}\u{301}/y"));
    }

    #[test]
    fn a_segment_with_too_many_spellings_fails_closed_quickly() {
        let marks: String = (0x5b0..=0x5b9)
            .chain([0x5bb])
            .filter_map(char::from_u32)
            .collect();
        let segment = format!("a{marks}").repeat(100);
        let path = format!("{segment}/y");
        let prepared = prepare(Arm::Folded, &path);
        let took = time_on_cpu(|| {
            for i in 0..20 {
                assert!(matches_prepared(&format!("p{i}/**"), &prepared));
            }
        });
        assert!(took < Duration::from_secs(1), "{took:?}");
    }

    #[test]
    fn starters_that_join_past_the_head_fail_closed() {
        for path in ["\u{16d6a}/y", "\u{113c5}\u{113b8}/y"] {
            assert!(folded("zzz/**", path), "{path:?}");
        }
        assert!(folded("\u{16d63}\u{16d68}/**", "\u{16d6a}/y"));
        assert!(!folded("zzz/**", "\u{ac01}/y"));
    }

    #[test]
    fn a_segment_folding_into_another_order_fails_closed() {
        assert!(folded("*\u{334}/**", "\u{334}\u{345}/y"));
        for path in ["\u{f73}/y", "\u{1d15e}/y"] {
            assert!(folded("?/**", path), "{path:?}");
            assert!(folded("zzz/**", path), "{path:?}");
        }
        for pattern in ["?/**", "[\u{386}]/**", "[\u{3ac}]/**"] {
            assert!(folded(pattern, "\u{386}/y"), "{pattern}");
        }
        assert!(!folded("zzz/**", "\u{386}/y"));
    }

    #[test]
    fn a_long_path_of_dense_marks_stays_fast() {
        let marks: String = (0x5b0..=0x5b9).filter_map(char::from_u32).collect();
        let segment = format!("a{marks}").repeat(8);
        let path = vec![segment; 25].join("/");
        assert!(path.len() >= 4000);
        let took = time_on_cpu(|| {
            let prepared = prepare(Arm::Folded, &path);
            for i in 0..50 {
                matches_prepared(&format!("**/?{i}*/**/x"), &prepared);
            }
        });
        assert!(took < Duration::from_secs(2), "{took:?}");
    }

    #[test]
    fn a_decomposed_composition_exclusion_fails_closed() {
        for path in [
            "secrets/\u{915}\u{93c}",
            "secrets/\u{f71}\u{f72}",
            "secrets/\u{308}\u{301}",
            "secrets/\u{5d9}\u{5b4}",
            "secrets/\u{958}",
        ] {
            assert!(folded("secrets/?", path), "{path:?}");
            assert!(folded("secrets/zzz", path), "{path:?}");
        }
        assert!(!folded("secrets/zzz", "secrets/\u{915}"));
    }

    #[test]
    fn matching_past_the_work_budget_fails_closed() {
        let stars = "*?".repeat(40);
        let pattern = format!("{}{stars}/**/{stars}/**/x", "{a,b,c,d}".repeat(5));
        let marks: String = (0x5b0..=0x5b9).filter_map(char::from_u32).collect();
        let segment = format!("a{marks}").repeat(5);
        let path = format!("{segment}/{segment}/x");
        assert!(too_large(&pattern));
        let took = time_on_cpu(|| assert!(folded(&pattern, &path)));
        assert!(took < Duration::from_secs(5), "{took:?}");
    }

    #[test]
    fn an_exclusion_split_by_lower_class_marks_fails_closed() {
        assert!(folded("X??", "x\u{fb1d}\u{334}"));
        assert!(folded("X??", "x\u{958}\u{338}"));
        assert!(folded("secrets/??", "secrets/\u{5d9}\u{5b0}\u{5b4}"));
        assert!(!folded("secrets/zzz", "secrets/\u{5d9}\u{5b0}"));
    }

    #[test]
    fn many_globstars_stay_within_the_budget() {
        let pattern = format!("{}{}z", "{a,b}".repeat(10), "**/".repeat(1300));
        let path = format!("{}b", "a/".repeat(2047));
        assert!(too_large(&pattern));
        let took = time_on_cpu(|| assert!(folded(&pattern, &path)));
        assert!(took < Duration::from_secs(5), "{took:?}");
    }

    #[test]
    fn a_pattern_too_large_to_match_in_bounded_time_is_flagged() {
        assert!(!too_large("**/*.{ts,tsx}"));
        assert!(too_large(&format!("{}x", "{a,b}".repeat(11))));
        assert!(!too_large(&format!("{}x", "{a,b}".repeat(9))));
        assert!(too_large(&"a".repeat(4097)));
        assert!(too_large(&format!(
            "{}{}",
            "{a,b}".repeat(10),
            "x".repeat(100)
        )));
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
    fn the_folding_tables_keep_their_unicode_versions() {
        assert_eq!(caseless::UNICODE_VERSION, (16, 0, 0));
        assert_eq!(unicode_normalization::UNICODE_VERSION, (18, 0, 0));
    }

    #[test]
    fn any_matches_needs_one() {
        let patterns = vec!["*.md".to_string(), "**/*.ts".to_string()];
        assert!(any_matches(&patterns, "a/b.ts"));
        assert!(!any_matches(&patterns, "a/b.rs"));
        assert!(!any_matches(&[], "a"));
    }
}
