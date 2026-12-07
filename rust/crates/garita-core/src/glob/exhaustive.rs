//! RFC-10 §3: `matches` never panics and answers the same twice, exactly and folded, over every
//! pattern and path of 0–3 characters from a 16-character alphabet. Each pattern is compiled once
//! per arm and matched against every path, as `matches` does for one.

use std::num::NonZeroUsize;
use std::panic::{catch_unwind, resume_unwind};

use super::{Arm, MAX_ALTERNATIVES, Token, compile, expand_braces, first_group, matches, segments};
use crate::mutation::Mutation;

const ALPHABET: [char; 16] = [
    'a', 'b', 'A', '/', '.', '*', '?', '[', ']', '!', '^', '-', '{', '}', ',', '\\',
];

fn strings() -> Vec<String> {
    let mut out = vec![String::new()];
    let mut last = vec![String::new()];
    for _ in 0..3 {
        last = last
            .iter()
            .flat_map(|s| ALPHABET.iter().map(move |c| format!("{s}{c}")))
            .collect();
        out.extend(last.iter().cloned());
    }
    out
}

fn has_class(pattern: &str) -> bool {
    segments(pattern).iter().any(|s| {
        super::tokens(s, Mutation::None)
            .iter()
            .any(|t| matches!(t, Token::Class { .. }))
    })
}

const COVERS: [&str; 11] = [
    "an escape",
    "a closed class",
    "an unclosed [",
    "a brace group",
    "an unbalanced {",
    "a trailing \\",
    "a ** with nothing after it",
    "a ./ prefix",
    "a match",
    "no match",
    "a match only folding finds",
];

fn pattern_covers(pattern: &str) -> [bool; 8] {
    [
        pattern.contains('\\') && !pattern.ends_with('\\'),
        has_class(pattern),
        pattern.contains('[') && !pattern.contains(']') && !pattern.contains('\\'),
        first_group(pattern).is_some(),
        pattern.contains('{') && !pattern.contains('}'),
        pattern.chars().rev().take_while(|c| *c == '\\').count() % 2 == 1,
        segments(pattern).last() == Some(&"**"),
        pattern.starts_with("./"),
    ]
}

/// The patterns are split across threads; a thread's panic is resumed with its own message.
fn run(mutation: Mutation) -> (usize, [usize; 11]) {
    let all = strings();
    let threads = std::thread::available_parallelism().map_or(1, NonZeroUsize::get);
    std::thread::scope(|scope| {
        let handles: Vec<_> = all
            .chunks(all.len().div_ceil(threads))
            .map(|patterns| scope.spawn(|| run_patterns(patterns, &all, mutation)))
            .collect();
        let mut pairs = 0;
        let mut covers = [0usize; 11];
        for handle in handles {
            let (p, c) = handle
                .join()
                .unwrap_or_else(|payload| resume_unwind(payload));
            pairs += p;
            for (total, count) in covers.iter_mut().zip(c) {
                *total += count;
            }
        }
        (pairs, covers)
    })
}

fn run_patterns(patterns: &[String], paths: &[String], mutation: Mutation) -> (usize, [usize; 11]) {
    let mut pairs = 0;
    let mut covers = [0usize; 11];
    for pattern in patterns {
        for (count, hit) in covers.iter_mut().zip(pattern_covers(pattern)) {
            *count += usize::from(hit);
        }
        let compiled = Arm::BOTH.map(|arm| {
            catch_unwind(|| compile(arm, pattern, mutation))
                .unwrap_or_else(|_| panic!("glob::matches panicked on {arm:?} {pattern:?}"))
        });
        for path in paths {
            let [exact, folded] = compiled.each_ref().map(|compiled| {
                let call = || catch_unwind(|| compiled.matches(path));
                let (Ok(first), Ok(again)) = (call(), call()) else {
                    panic!("glob::matches panicked on {pattern:?} {path:?}");
                };
                assert_eq!(first, again, "glob::matches answered twice differently");
                first
            });
            assert!(
                folded || !exact,
                "an ASCII match was lost to folding: {pattern:?} {path:?}"
            );
            covers[if exact { 8 } else { 9 }] += 1;
            covers[10] += usize::from(folded && !exact);
            pairs += 1;
        }
    }
    (pairs, covers)
}

#[test]
fn matching_never_panics_and_answers_the_same_twice() {
    assert_eq!(strings().len(), 4_369);
    let (pairs, covers) = run(Mutation::None);
    assert_eq!(pairs, 19_088_161);
    for (name, count) in COVERS.iter().zip(covers) {
        assert!(count > 0, "the glob suite never reached {name}");
    }
}

#[test]
#[should_panic(expected = "glob::matches panicked")]
fn twin_an_unclosed_class_that_indexes_past_the_end_panics() {
    run(Mutation::UnclosedClass);
}

#[test]
fn more_brace_alternatives_than_the_cap_return_without_a_panic() {
    let pattern = "{a,b}".repeat(11);
    assert_eq!(expand_braces(&pattern).len(), MAX_ALTERNATIVES);
    assert!(matches(&pattern, &"a".repeat(11)));
}

#[test]
fn a_caret_negates_a_class_like_a_bang() {
    assert!(matches("[^a].ts", "b.ts"));
    assert!(!matches("[^a].ts", "a.ts"));
}
