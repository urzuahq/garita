//! RFC-10 §3: `matches` never panics and answers the same twice, over every pattern and path of
//! 0–3 characters from a 15-character alphabet.

use std::panic::catch_unwind;

use super::{MAX_ALTERNATIVES, Token, expand_braces, first_group, matches, matches_in, segments};
use crate::mutation::Mutation;

const ALPHABET: [char; 15] = [
    'a', 'b', '/', '.', '*', '?', '[', ']', '!', '^', '-', '{', '}', ',', '\\',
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

const COVERS: [&str; 10] = [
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

fn run(mutation: Mutation) -> (usize, [usize; 10]) {
    let all = strings();
    let mut pairs = 0;
    let mut covers = [0usize; 10];
    for pattern in &all {
        for (count, hit) in covers.iter_mut().zip(pattern_covers(pattern)) {
            *count += usize::from(hit);
        }
        for path in &all {
            let call = || catch_unwind(|| matches_in(pattern, path, mutation));
            let (Ok(first), Ok(again)) = (call(), call()) else {
                panic!("glob::matches panicked on {pattern:?} {path:?}");
            };
            assert_eq!(first, again, "glob::matches answered twice differently");
            covers[if first { 8 } else { 9 }] += 1;
            pairs += 1;
        }
    }
    (pairs, covers)
}

#[test]
fn matching_never_panics_and_answers_the_same_twice() {
    assert_eq!(strings().len(), 3_616);
    let (pairs, covers) = run(Mutation::None);
    assert_eq!(pairs, 13_075_456);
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
