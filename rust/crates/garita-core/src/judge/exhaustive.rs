//! RFC-10 style exhaustive suites for RFC-13 §1 and §2: the checks the target ref marks, routing
//! paths to checks, and the strictest verdict, each against a reference stated directly.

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
                            system1: None,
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

/// What one session check is, seen from outside: its tool, paths, timeout and floor.
type Seen = (String, Vec<&'static str>, Duration, Severity);

fn tool(form: &CheckForm) -> String {
    match form {
        CheckForm::Native { tool } => tool.clone(),
        other => format!("{other:?}"),
    }
}

/// RFC-13 §2 stated directly: a check marked at the target ref runs as it is defined there.
fn reference(check: &Option<Check>) -> Vec<Seen> {
    check
        .iter()
        .filter_map(|c| {
            let owned = PATHS.into_iter().filter(|p| selected(c, p)).collect();
            Some((tool(&c.form), owned, c.session?, c.min_severity))
        })
        .collect()
}

#[test]
fn the_session_checks_agree_with_the_reference() {
    let defs = definitions();
    assert_eq!(defs.len(), 73);
    let mut marked = 0;
    for def in &defs {
        let actual: Vec<Seen> = session_checks(&config_of(def))
            .iter()
            .map(|c| {
                let owned = PATHS.into_iter().filter(|p| c.owns(p)).collect();
                (tool(&c.form), owned, c.timeout, c.min_severity)
            })
            .collect();
        let expected = reference(def);
        assert_eq!(actual, expected, "session_checks disagrees: {def:?}");
        marked += expected.len();
    }
    assert_eq!(marked, 48);
}

const REASONS: [Reason; 8] = [
    Reason::NotCanonical,
    Reason::GitDir,
    Reason::Unreadable,
    Reason::BuiltInProtected,
    Reason::NeedsPerson,
    Reason::Ask,
    Reason::NotRead,
    Reason::NoPersonNeeded,
];

fn allowed(reason: Reason) -> bool {
    matches!(reason, Reason::NoPersonNeeded | Reason::NotRead)
}

fn answer_with(path: &str, reason: Reason) -> PathAnswer {
    PathAnswer {
        path: path.to_string(),
        kind: match reason {
            r if allowed(r) => Kind::Allow,
            Reason::Ask => Kind::Ask,
            _ => Kind::Refuse,
        },
        needs_person: !allowed(reason),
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
        session_checks(&c).remove(0)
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
                            let refused = !allowed(reasons[i]) || causes & (1 << i) != 0 || call;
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
                        call && reasons.iter().all(|r| allowed(*r)),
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
    assert_eq!(verdicts(Mutation::None), 2 * (8 * 4 + 64 * 8));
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
