//! RFC-10 style exhaustive suites for RFC-13 §1 and §2: combining the two sides' definitions,
//! routing paths to checks, and the strictest verdict, each against a reference stated directly.

use std::time::Duration;

use super::*;
use crate::policy::PathSource;

const PATHS: [&str; 5] = ["docs/a.md", "docs/x/b.md", "src/c.rs", "adr/1.md", "README"];
const GLOBS: [&[&str]; 3] = [&[], &["docs/**"], &["src/**"]];
const EXCLUDES: [&[&str]; 2] = [&[], &["docs/x/**"]];
const TOOLS: [&str; 2] = ["urzua", "other"];
const SESSIONS: [Option<u64>; 3] = [None, Some(1), Some(3)];
const SEVERITIES: [Severity; 2] = [Severity::Error, Severity::Info];

struct Covers(Vec<(&'static str, usize)>);

impl Covers {
    fn new(names: &[&'static str]) -> Self {
        Self(names.iter().map(|n| (*n, 0)).collect())
    }

    fn hit(&mut self, name: &str, reached: bool) {
        match self.0.iter_mut().find(|(n, _)| *n == name) {
            Some((_, count)) => *count += usize::from(reached),
            None => panic!("no cover named {name}"),
        }
    }

    fn assert_reached(&self, suite: &str) {
        for (name, count) in &self.0 {
            assert!(*count > 0, "{suite} never reached {name}");
        }
    }
}

fn definitions() -> Vec<Option<Check>> {
    let mut out = vec![None];
    for tool in TOOLS {
        for session in SESSIONS {
            for globs in GLOBS {
                for exclude in EXCLUDES {
                    for min_severity in SEVERITIES {
                        out.push(Some(Check {
                            name: "c".into(),
                            form: CheckForm::Native { tool: tool.into() },
                            globs: globs.iter().map(|g| (*g).to_string()).collect(),
                            exclude: exclude.iter().map(|g| (*g).to_string()).collect(),
                            partition: None,
                            via: None,
                            cwd: None,
                            kind: None,
                            budget: None,
                            on_exceed: None,
                            stage: None,
                            on: Vec::new(),
                            advisory: false,
                            min_severity,
                            session: session.map(Duration::from_secs),
                        }));
                    }
                }
            }
        }
    }
    out
}

fn config_of(check: &Option<Check>) -> Config {
    let mut config = Config::parse("schema_version: 1\n").unwrap();
    config.checks.extend(check.clone());
    config
}

fn hits(patterns: &[String], path: &str) -> bool {
    patterns.iter().any(|p| glob::matches(p, path))
}

fn selected(check: &Check, path: &str) -> bool {
    (check.globs.is_empty() || hits(&check.globs, path)) && !hits(&check.exclude, path)
}

/// What one session check is, seen from outside: its side, tool, paths, timeout and floor.
type Seen = (Side, String, Vec<&'static str>, Duration, Severity);

fn tool(form: &CheckForm) -> String {
    match form {
        CheckForm::Native { tool } => tool.clone(),
        other => format!("{other:?}"),
    }
}

/// RFC-13 §2 stated directly.
fn reference(base: &Option<Check>, tip: &Option<Check>) -> Vec<Seen> {
    match (base, tip) {
        (Some(b), Some(t)) if b.form == t.form => {
            let Some(timeout) = [b.session, t.session].into_iter().flatten().min() else {
                return Vec::new();
            };
            let owned = PATHS
                .into_iter()
                .filter(|p| {
                    let wanted = b.globs.is_empty()
                        || t.globs.is_empty()
                        || hits(&b.globs, p)
                        || hits(&t.globs, p);
                    let dropped = hits(&b.exclude, p) && hits(&t.exclude, p);
                    wanted && !dropped
                })
                .collect();
            let floor = if b.min_severity == Severity::Info || t.min_severity == Severity::Info {
                Severity::Info
            } else {
                Severity::Error
            };
            vec![(Side::Both, tool(&b.form), owned, timeout, floor)]
        }
        _ => [(Side::MergeBase, base), (Side::Tip, tip)]
            .into_iter()
            .filter_map(|(side, c)| {
                let c = c.as_ref()?;
                let owned = PATHS.into_iter().filter(|p| selected(c, p)).collect();
                Some((side, tool(&c.form), owned, c.session?, c.min_severity))
            })
            .collect(),
    }
}

const COMBINE_COVERS: [&str; 5] = [
    "one definition, marked",
    "alike on both sides, one marked",
    "alike on both sides, globs wider than either",
    "alike on both sides, an exclude on one side only keeps the path",
    "different tools, both marked",
];

fn combining(mutation: Mutation) -> usize {
    let defs = definitions();
    assert_eq!(defs.len(), 73);
    let mut covers = Covers::new(&COMBINE_COVERS);
    let mut cases = 0;
    for base in &defs {
        for tip in &defs {
            let (b, t) = (config_of(base), config_of(tip));
            let actual: Vec<Seen> = combine_in(Some(&b), Some(&t), mutation)
                .iter()
                .map(|c| {
                    let owned = PATHS.into_iter().filter(|p| c.owns(p)).collect();
                    (c.side, tool(&c.form), owned, c.timeout, c.min_severity)
                })
                .collect();
            let expected = reference(base, tip);
            assert_eq!(actual, expected, "combine disagrees: {base:?} {tip:?}");
            if let (Some(b), Some(t)) = (base, tip) {
                let alike = b.form == t.form;
                let marked = usize::from(b.session.is_some()) + usize::from(t.session.is_some());
                covers.hit(COMBINE_COVERS[1], alike && marked == 1);
                let wider = expected.first().is_some_and(|(_, _, owned, _, _)| {
                    owned.iter().any(|p| !selected(b, p)) && owned.iter().any(|p| !selected(t, p))
                });
                covers.hit(COMBINE_COVERS[2], alike && wider);
                covers.hit(
                    COMBINE_COVERS[3],
                    alike
                        && marked > 0
                        && PATHS.iter().any(|p| {
                            hits(&b.exclude, p)
                                && !hits(&t.exclude, p)
                                && !b.globs.is_empty()
                                && hits(&b.globs, p)
                        }),
                );
                covers.hit(COMBINE_COVERS[4], !alike && marked == 2);
            } else {
                covers.hit(COMBINE_COVERS[0], !expected.is_empty());
            }
            cases += 1;
        }
    }
    covers.assert_reached("combine");
    cases
}

#[test]
fn combining_the_two_sides_agrees_with_the_reference() {
    assert_eq!(combining(Mutation::None), 5_329);
}

#[test]
#[should_panic(expected = "combine disagrees")]
fn twin_intersecting_the_globs_disagrees() {
    combining(Mutation::IntersectGlobs);
}

const REASONS: [Reason; 7] = [
    Reason::NotCanonical,
    Reason::GitDir,
    Reason::Unreadable,
    Reason::BuiltInProtected,
    Reason::NeedsPerson,
    Reason::Ask,
    Reason::NoPersonNeeded,
];

fn answer_with(path: &str, reason: Reason) -> PathAnswer {
    PathAnswer {
        path: path.to_string(),
        kind: match reason {
            Reason::NoPersonNeeded => Kind::Allow,
            Reason::Ask => Kind::Ask,
            _ => Kind::Refuse,
        },
        needs_person: reason != Reason::NoPersonNeeded,
        reason,
        whom: None,
        class: None,
        source: PathSource::NoPolicy,
        matched_by: Vec::new(),
    }
}

const VERDICT_COVERS: [&str; 5] = [
    "a path rows 1 to 3 refuse that the check owns",
    "a path refused by mode alone, routed to the check",
    "a cause about the whole call beside an allowed path",
    "every source allows",
    "one path refused while another is allowed",
];

fn verdicts(mutation: Mutation) -> usize {
    let check = {
        let mut c = config_of(&None);
        c.checks.push(Check {
            globs: vec!["docs/**".into()],
            ..definitions()
                .into_iter()
                .flatten()
                .find(|c| c.session.is_some())
                .unwrap()
        });
        combine(Some(&c), None).remove(0)
    };
    let base: ObjectId = "5d41402abc4b2a76b9719d911017c592a3f0b2c1".parse().unwrap();
    let names = [["docs/a.md", "src/b.rs"], ["src/a.rs", "docs/b.md"]];
    let mut covers = Covers::new(&VERDICT_COVERS);
    let mut cases = 0;
    for count in 1..=2 {
        for names in names {
            let names = &names[..count];
            let combos = REASONS.len().pow(count as u32);
            for r in 0..combos {
                let reasons: Vec<Reason> = (0..count)
                    .map(|i| REASONS[r / REASONS.len().pow(i as u32) % REASONS.len()])
                    .collect();
                let answers: Vec<PathAnswer> = names
                    .iter()
                    .zip(&reasons)
                    .map(|(p, r)| answer_with(p, *r))
                    .collect();
                let routed = &route_in(std::slice::from_ref(&check), &answers, mutation)[0];
                let expected_route: Vec<String> = answers
                    .iter()
                    .filter(|a| {
                        a.path.starts_with("docs/")
                            && !matches!(
                                a.reason,
                                Reason::NotCanonical | Reason::GitDir | Reason::Unreadable
                            )
                    })
                    .map(|a| a.path.clone())
                    .collect();
                assert_eq!(routed, &expected_route, "route disagrees: {answers:?}");
                for a in &answers {
                    covers.hit(
                        VERDICT_COVERS[0],
                        a.path.starts_with("docs/") && refused_before_checks(a.reason),
                    );
                    covers.hit(
                        VERDICT_COVERS[1],
                        routed.contains(&a.path) && a.kind != Kind::Allow,
                    );
                }
                for causes in 0..(1 << (count + 1)) {
                    let mut given = Vec::new();
                    for (i, p) in names.iter().enumerate() {
                        if causes & (1 << i) != 0 {
                            given.push(cause("t/e", Some(p), format!("e {p}")));
                        }
                    }
                    let call = causes & (1 << count) != 0;
                    if call {
                        given.push(cause("garita/x", None, "call".into()));
                    }
                    let asked: Vec<Asked> = answers
                        .iter()
                        .map(|a| Asked {
                            sha256: "0".repeat(64),
                            policy: a.clone(),
                        })
                        .collect();
                    let (verdict, paths) = decide_in(&base, None, &asked, given, mutation);
                    let expected: Vec<Kind> = (0..count)
                        .map(|i| {
                            let refused = reasons[i] != Reason::NoPersonNeeded
                                || causes & (1 << i) != 0
                                || call;
                            if refused { Kind::Refuse } else { Kind::Allow }
                        })
                        .collect();
                    let got: Vec<Kind> = paths.iter().map(|p| p.verdict).collect();
                    assert_eq!(got, expected, "decide disagrees: {reasons:?} {causes:b}");
                    let top = expected.iter().copied().max().unwrap();
                    assert_eq!(
                        verdict.kind, top,
                        "decide disagrees on the call: {reasons:?} {causes:b}"
                    );
                    assert!(verdict.well_formed(), "RFC-7 §2: {verdict:?}");
                    assert!(paths.iter().all(|p| p.verdict <= verdict.kind));
                    assert_eq!(verdict.bound.len(), count);
                    covers.hit(
                        VERDICT_COVERS[2],
                        call && reasons.iter().all(|r| *r == Reason::NoPersonNeeded),
                    );
                    covers.hit(VERDICT_COVERS[3], top == Kind::Allow);
                    covers.hit(
                        VERDICT_COVERS[4],
                        expected.contains(&Kind::Refuse) && expected.contains(&Kind::Allow),
                    );
                    cases += 1;
                }
            }
        }
    }
    covers.assert_reached("verdicts");
    cases
}

#[test]
fn routing_and_the_verdict_agree_with_the_reference() {
    assert_eq!(verdicts(Mutation::None), 2 * (7 * 4 + 49 * 8));
}

#[test]
#[should_panic(expected = "route disagrees")]
fn twin_routing_refused_paths_to_checks_disagrees() {
    verdicts(Mutation::RouteRefusedPaths);
}

#[test]
#[should_panic(expected = "decide disagrees")]
fn twin_skipping_causes_about_the_whole_call_disagrees() {
    verdicts(Mutation::SkipCallCauses);
}
