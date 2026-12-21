//! RFC-10 §3 harnesses (i) and (ii), as exhaustive tests over the bounds of §2, and RFC-12 §3's
//! property that the combined result never asks for less than either arm.

use std::num::NonZeroUsize;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use super::{
    BUILTIN_PROTECTED, MatchRule, Matched, RELEASABLE, RiskClass, RiskPolicy, Session, Touched,
};
use crate::config::EvidenceAccept;
use crate::glob::{self, Arm};
use crate::mutation::Mutation;
use crate::report::RiskSource;

const P: [&str; 4] = ["Src/**", "docs/[a-c]*.md", "*.{yml,yaml}", ".github/**"];
const Q: [&str; 5] = [
    "src/a.rs",
    "docs/b.md",
    "ci.yml",
    ".github/workflows/ci.yml",
    "README",
];
const WIDENED: [&str; 12] = [
    ".garita/config.yaml",
    "spec/a.tla",
    "m.QNT",
    ".garita.bak/x",
    ".github/workflow/x.yml",
    "a/b.tla.bak",
    "tla",
    "a/b.qn",
    "qnt",
    ".Garita/config.yaml",
    ".GitHub/Workflows/ci.yml",
    "spec/a.Tl\u{e1}",
];
const NAMES: [&str; 3] = ["low", "mid", "high"];

/// Which pattern of P or the built-in list matches which path under each arm, computed once with
/// the real matcher.
struct Table {
    patterns: Vec<&'static str>,
    paths: Vec<&'static str>,
    hits: [Vec<bool>; 2],
}

impl Table {
    fn new() -> Self {
        let patterns: Vec<&str> = P.iter().chain(BUILTIN_PROTECTED.iter()).copied().collect();
        let paths: Vec<&str> = Q.iter().chain(WIDENED.iter()).copied().collect();
        let hits = Arm::BOTH.map(|arm| {
            patterns
                .iter()
                .flat_map(|p| paths.iter().map(move |path| glob::matches_by(arm, p, path)))
                .collect()
        });
        Self {
            patterns,
            paths,
            hits,
        }
    }

    fn matches(&self, arm: Arm, pattern: &str, path: &str) -> bool {
        let i = self.patterns.iter().position(|p| *p == pattern);
        let j = self.paths.iter().position(|p| *p == path);
        let (Some(i), Some(j)) = (i, j) else {
            panic!("{pattern:?} or {path:?} is outside the table");
        };
        let arm = usize::from(arm == Arm::Folded);
        self.hits[arm][i * self.paths.len() + j]
    }

    fn protected_by(&self, arm: Arm, policy: &RiskPolicy, builtin: &[&str], path: &str) -> bool {
        builtin
            .iter()
            .copied()
            .chain(policy.protected.iter().map(String::as_str))
            .any(|p| self.matches(arm, p, path))
    }

    fn protected(&self, policy: &RiskPolicy, builtin: &[&str], path: &str) -> bool {
        Arm::BOTH
            .iter()
            .any(|arm| self.protected_by(*arm, policy, builtin, path))
    }

    fn rule_classes<'a>(
        &'a self,
        arm: Arm,
        policy: &'a RiskPolicy,
        path: &'a str,
    ) -> impl Iterator<Item = usize> + 'a {
        policy
            .rules
            .iter()
            .filter(move |r| r.paths.iter().any(|p| self.matches(arm, p, path)))
            .map(|r| r.class)
    }

    /// RFC-3 §3 stated directly, for one arm.
    fn reference_path(&self, arm: Arm, policy: &RiskPolicy, builtin: &[&str], path: &str) -> usize {
        let highest = policy.classes.len() - 1;
        if self.protected_by(arm, policy, builtin, path) {
            return highest;
        }
        self.rule_classes(arm, policy, path)
            .max()
            .or(policy.default)
            .unwrap_or(highest)
    }

    fn reference_arm(
        &self,
        arm: Arm,
        policy: &RiskPolicy,
        builtin: &[&str],
        touched: &[Touched],
    ) -> usize {
        sides(touched)
            .map(|path| self.reference_path(arm, policy, builtin, path))
            .max()
            .unwrap_or_else(|| policy.default.unwrap_or(policy.classes.len() - 1))
    }

    /// RFC-12 §3: the class the order ranks higher of the two arms.
    fn reference_class(&self, policy: &RiskPolicy, builtin: &[&str], touched: &[Touched]) -> usize {
        Arm::BOTH
            .iter()
            .map(|arm| self.reference_arm(*arm, policy, builtin, touched))
            .max()
            .unwrap_or_default()
    }
}

/// The class the order ranks higher of the two arms.
fn class_of(matched: &Matched) -> usize {
    matched
        .folded
        .as_ref()
        .map_or(matched.class, |f| f.class.max(matched.class))
}

fn sides(touched: &[Touched]) -> impl Iterator<Item = &str> {
    touched
        .iter()
        .flat_map(|t| t.from.iter().chain(std::iter::once(&t.path)))
        .map(String::as_str)
}

fn rule_lists(classes: usize, max_rules: usize) -> Vec<Vec<MatchRule>> {
    let one: Vec<MatchRule> = P
        .iter()
        .flat_map(|p| {
            (0..classes).map(|class| MatchRule {
                paths: vec![(*p).to_string()],
                class,
            })
        })
        .collect();
    let mut out = vec![Vec::new()];
    let mut last = vec![Vec::new()];
    for _ in 0..max_rules {
        last = last
            .iter()
            .flat_map(|list: &Vec<MatchRule>| {
                one.iter().map(|rule| {
                    let mut list = list.clone();
                    list.push(rule.clone());
                    list
                })
            })
            .collect();
        out.extend(last.iter().cloned());
    }
    out
}

/// The fields are out of step with the order, so the higher class asks for less on some, as
/// RFC-12 §3 warns.
fn class(name: &str) -> RiskClass {
    let (requires, approvals, author_counts, evidence, session) = match name {
        "low" => (2, 1, false, Some(EvidenceAccept::Ci), Session::Refuse),
        "mid" => (0, 0, true, None, Session::Ask),
        _ => (1, 0, true, Some(EvidenceAccept::Local), Session::Ask),
    };
    RiskClass {
        name: name.to_string(),
        requires,
        approvals,
        author_counts,
        evidence,
        session,
    }
}

/// 1 to 3 classes, up to `max_rules` rules, no protected pattern or one of P, any `default`.
/// Most classes and the lowest default come first, so a twin that loses the class fails there.
fn policies(max_rules: usize) -> Vec<RiskPolicy> {
    let mut out = Vec::new();
    for classes in (1..=NAMES.len()).rev() {
        for rules in rule_lists(classes, max_rules) {
            for protected in std::iter::once(None).chain(P.iter().map(Some)) {
                for default in (0..classes).map(Some).chain(std::iter::once(None)) {
                    out.push(RiskPolicy {
                        classes: NAMES[..classes].iter().map(|n| class(n)).collect(),
                        default,
                        protected: protected.iter().map(|p| (**p).to_string()).collect(),
                        release_builtin: Vec::new(),
                        enforce: true,
                        rules: rules.clone(),
                        escalate: Vec::new(),
                        people: Vec::new(),
                    });
                }
            }
        }
    }
    out
}

/// No path, one path, one rename and, as asked, two distinct paths and a rename with one of its
/// own sides or `README`.
fn changes(paths: &[&str], pairs: bool, rename_plus: bool) -> Vec<Vec<Touched>> {
    let mut out = vec![Vec::new()];
    out.extend(paths.iter().map(|p| vec![Touched::path(p)]));
    if pairs {
        for (i, a) in paths.iter().enumerate() {
            for b in &paths[i + 1..] {
                out.push(vec![Touched::path(a), Touched::path(b)]);
            }
        }
    }
    for from in paths {
        for to in paths.iter().filter(|to| *to != from) {
            out.push(vec![Touched::renamed(from, to)]);
            if !rename_plus {
                continue;
            }
            let mut extra = vec![*from, *to];
            if !extra.contains(&"README") {
                extra.push("README");
            }
            for path in extra {
                out.push(vec![Touched::renamed(from, to), Touched::path(path)]);
            }
        }
    }
    out
}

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

    fn add(&mut self, other: &Covers) {
        for ((_, total), (_, count)) in self.0.iter_mut().zip(&other.0) {
            *total += count;
        }
    }

    fn assert_reached(&self, suite: &str) {
        for (name, count) in &self.0 {
            assert!(*count > 0, "{suite} never reached {name}");
        }
    }
}

const AGREEMENT_COVERS: [&str; 9] = [
    "a path that matches a protected pattern",
    "a path that matches only a rule",
    "a path that matches nothing",
    "a rename whose two sides get different classes",
    "a path that is also a side of a rename",
    "two rules where the later one is higher",
    "an unmatched path that gets default",
    "a change folding ranks higher",
    "a change folding alone would rank lower",
];

fn agreement_covers(
    covers: &mut Covers,
    table: &Table,
    policy: &RiskPolicy,
    touched: &[Touched],
    matched: &Matched,
) {
    let builtin = BUILTIN_PROTECTED.as_slice();
    for path in sides(touched) {
        let protected = table.protected_by(Arm::Exact, policy, builtin, path);
        let rules: Vec<usize> = table.rule_classes(Arm::Exact, policy, path).collect();
        covers.hit(AGREEMENT_COVERS[0], protected);
        covers.hit(AGREEMENT_COVERS[1], !protected && !rules.is_empty());
        covers.hit(AGREEMENT_COVERS[2], !protected && rules.is_empty());
        covers.hit(AGREEMENT_COVERS[5], matches!(rules[..], [a, b] if b > a));
    }
    if let Some(Touched {
        path,
        from: Some(from),
    }) = touched.first()
    {
        let sides_differ = table.reference_path(Arm::Exact, policy, builtin, from)
            != table.reference_path(Arm::Exact, policy, builtin, path);
        covers.hit(AGREEMENT_COVERS[3], sides_differ);
        let shared = touched
            .get(1)
            .is_some_and(|t| t.path == *path || t.path == *from);
        covers.hit(AGREEMENT_COVERS[4], shared);
    }
    covers.hit(
        AGREEMENT_COVERS[6],
        matched.source == RiskSource::Default
            && policy.default.is_some()
            && sides(touched).any(|path| {
                !table.protected(policy, builtin, path)
                    && Arm::BOTH
                        .iter()
                        .all(|arm| table.rule_classes(*arm, policy, path).next().is_none())
            }),
    );
    let [exact, folded] = Arm::BOTH.map(|arm| table.reference_arm(arm, policy, builtin, touched));
    covers.hit(AGREEMENT_COVERS[7], folded > exact);
    covers.hit(AGREEMENT_COVERS[8], folded < exact);
}

fn agreement(mutation: Mutation) -> usize {
    let table = Table::new();
    let policies = policies(2);
    let changes = changes(&Q, true, true);
    assert_eq!((policies.len(), changes.len()), (4_445, 88));
    let parts = in_parallel(&policies, |policies| {
        let mut covers = Covers::new(&AGREEMENT_COVERS);
        let mut cases = 0;
        for policy in policies {
            for touched in &changes {
                let expected = table.reference_class(policy, &BUILTIN_PROTECTED, touched);
                let matched = policy.match_change_in(&BUILTIN_PROTECTED, touched, mutation);
                assert_eq!(
                    class_of(&matched),
                    expected,
                    "match_change disagrees with the reference: {policy:?} {touched:?}"
                );
                agreement_covers(&mut covers, &table, policy, touched, &matched);
                let risk = policy.report(matched);
                assert_eq!(
                    risk.class.as_deref(),
                    Some(policy.classes[expected].name.as_str()),
                    "report names another class: {policy:?} {touched:?}"
                );
                cases += 1;
            }
        }
        (covers, cases)
    });
    let mut covers = Covers::new(&AGREEMENT_COVERS);
    let mut cases = 0;
    for (part, count) in parts {
        covers.add(&part);
        cases += count;
    }
    covers.assert_reached("(i)");
    cases
}

/// `run` over small chunks of `items` that threads take in turn; after a panic no chunk is
/// started, and the panic is resumed with its own message.
fn in_parallel<T: Sync, R: Send>(items: &[T], run: impl Fn(&[T]) -> R + Sync) -> Vec<R> {
    let chunks: Vec<&[T]> = items.chunks(32).collect();
    let next = AtomicUsize::new(0);
    let failed = AtomicBool::new(false);
    let threads = std::thread::available_parallelism().map_or(1, NonZeroUsize::get);
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(|| {
                    let mut out = Vec::new();
                    while !failed.load(Ordering::Relaxed) {
                        let Some(chunk) = chunks.get(next.fetch_add(1, Ordering::Relaxed)) else {
                            break;
                        };
                        match catch_unwind(AssertUnwindSafe(|| run(chunk))) {
                            Ok(part) => out.push(part),
                            Err(payload) => {
                                failed.store(true, Ordering::Relaxed);
                                resume_unwind(payload);
                            }
                        }
                    }
                    out
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().unwrap_or_else(|payload| resume_unwind(payload)))
            .collect()
    })
}

#[test]
fn matching_agrees_with_the_reference() {
    assert_eq!(agreement(Mutation::None), 391_160);
}

#[test]
#[should_panic(expected = "match_change disagrees with the reference")]
fn twin_keeping_the_first_matching_rule_disagrees() {
    agreement(Mutation::FirstRule);
}

/// Every protected path the change touches gets the highest class, set by a protected pattern.
fn assert_protected_wins(
    table: &Table,
    policy: &RiskPolicy,
    builtin: &[&str],
    touched: &[Touched],
    mutation: Mutation,
) {
    let matched = policy.match_change_in(builtin, touched, mutation);
    let highest = policy.classes.len() - 1;
    let class = class_of(&matched);
    let risk = policy.report(matched);
    let is_protected_pattern =
        |p: &str| builtin.contains(&p) || policy.protected.iter().any(|d| d == p);
    for path in sides(touched).filter(|p| table.protected(policy, builtin, p)) {
        let named = risk
            .matched_by
            .iter()
            .any(|m| m.path == path && is_protected_pattern(&m.pattern));
        assert_eq!(
            class, highest,
            "a protected path did not get the highest class: {path:?} {builtin:?} {policy:?} \
             {touched:?}"
        );
        assert!(
            risk.source == RiskSource::Matched && named,
            "a protected pattern did not set the class: {path:?} {builtin:?} {policy:?} \
             {touched:?} {risk:?}"
        );
    }
}

const INPUT_COVERS: [&str; 4] = [
    "a path a built-in pattern protects",
    "a path a declared pattern protects",
    "a protected path a rule names a lower class for",
    "a protected path with a lower default",
];

fn protected_with_the_list_as_an_input(mutation: Mutation) -> usize {
    let table = Table::new();
    let policies = policies(1);
    let changes = changes(&Q, true, false);
    let lists: Vec<Vec<&str>> = std::iter::once(Vec::new())
        .chain(P.iter().map(|p| vec![*p]))
        .collect();
    assert_eq!((policies.len(), lists.len(), changes.len()), (445, 5, 36));
    let mut covers = Covers::new(&INPUT_COVERS);
    let mut cases = 0;
    for builtin in &lists {
        for policy in &policies {
            let highest = policy.classes.len() - 1;
            for touched in &changes {
                assert_protected_wins(&table, policy, builtin, touched, mutation);
                for path in sides(touched).filter(|p| table.protected(policy, builtin, p)) {
                    let by_builtin = builtin
                        .iter()
                        .any(|p| Arm::BOTH.iter().any(|arm| table.matches(*arm, p, path)));
                    covers.hit(INPUT_COVERS[0], by_builtin);
                    covers.hit(INPUT_COVERS[1], !by_builtin);
                    let lower_rule = Arm::BOTH
                        .iter()
                        .any(|arm| table.rule_classes(*arm, policy, path).any(|c| c < highest));
                    covers.hit(INPUT_COVERS[2], lower_rule);
                    covers.hit(INPUT_COVERS[3], policy.default.is_some_and(|d| d < highest));
                }
                cases += 1;
            }
        }
    }
    covers.assert_reached("(ii) with the built-in list as an input");
    cases
}

#[test]
fn protected_paths_get_the_highest_class_with_the_list_as_an_input() {
    assert_eq!(protected_with_the_list_as_an_input(Mutation::None), 80_100);
}

#[test]
#[should_panic(expected = "a protected path did not get the highest class")]
fn twin_skipping_the_protected_lookup_with_the_list_as_an_input() {
    protected_with_the_list_as_an_input(Mutation::SkipProtected);
}

fn protected_with_the_real_list(mutation: Mutation) -> usize {
    let table = Table::new();
    let policies = policies(1);
    let paths: Vec<&str> = Q.iter().chain(WIDENED.iter()).copied().collect();
    let changes = changes(&paths, false, false);
    assert_eq!((policies.len(), changes.len()), (445, 290));
    let mut alone = [0usize; BUILTIN_PROTECTED.len()];
    let mut near_misses = 0;
    let mut cases = 0;
    for policy in &policies {
        for touched in &changes {
            assert_protected_wins(&table, policy, &BUILTIN_PROTECTED, touched, mutation);
            for path in sides(touched) {
                let hits: Vec<usize> = (0..BUILTIN_PROTECTED.len())
                    .filter(|i| {
                        Arm::BOTH
                            .iter()
                            .any(|arm| table.matches(*arm, BUILTIN_PROTECTED[*i], path))
                    })
                    .collect();
                if let [only] = hits[..] {
                    alone[only] += 1;
                }
                near_misses += usize::from(hits.is_empty() && WIDENED.contains(&path));
            }
            cases += 1;
        }
    }
    for (pattern, count) in BUILTIN_PROTECTED.iter().zip(alone) {
        assert!(
            count > 0,
            "(ii) never reached a path only {pattern} matches"
        );
    }
    assert!(near_misses > 0, "(ii) never reached a near miss");
    cases
}

#[test]
fn protected_paths_get_the_highest_class_with_the_real_list() {
    assert_eq!(protected_with_the_real_list(Mutation::None), 129_050);
}

#[test]
#[should_panic(expected = "a protected path did not get the highest class")]
fn twin_skipping_the_protected_lookup_with_the_real_list() {
    protected_with_the_real_list(Mutation::SkipProtected);
}

/// RFC-9 §2a's floor once `.github/workflows/**` is released, written out rather than computed,
/// so a fault in [`RiskPolicy::builtin`] shows as a disagreement.
const KEPT: [&str; 3] = [".garita/**", "**/*.[tT][lL][aA]", "**/*.[qQ][nN][tT]"];

const RELEASED_COVERS: [&str; 3] = [
    "a workflow path below the highest class",
    "a kept built-in path at the highest class",
    "a workflow path a declared pattern protects",
];

/// Every policy of `policies(1)` with the workflows pattern released, against every change of
/// Q and WIDENED: `match_change`, through `builtin()`, agrees with RFC-3 §3 stated over [`KEPT`],
/// and every path the kept list or `protected` names still gets the highest class.
fn released(mutation: Mutation) -> usize {
    let table = Table::new();
    let paths: Vec<&str> = Q.iter().chain(WIDENED.iter()).copied().collect();
    let changes = changes(&paths, false, false);
    let mut covers = Covers::new(&RELEASED_COVERS);
    let mut cases = 0;
    for mut policy in policies(1) {
        policy.release_builtin = vec![RELEASABLE.to_string()];
        assert_eq!(policy.builtin(), KEPT, "builtin() kept the wrong patterns");
        let highest = policy.classes.len() - 1;
        for touched in &changes {
            let matched = if mutation == Mutation::None {
                policy.match_change(touched)
            } else {
                policy.match_change_in(&policy.builtin(), touched, mutation)
            };
            let class = class_of(&matched);
            assert_eq!(
                class,
                table.reference_class(&policy, &KEPT, touched),
                "a released policy disagrees with the reference: {policy:?} {touched:?}"
            );
            assert_protected_wins(&table, &policy, &KEPT, touched, mutation);
            for path in sides(touched) {
                let workflow = path == ".github/workflows/ci.yml";
                covers.hit(RELEASED_COVERS[0], workflow && class < highest);
                covers.hit(
                    RELEASED_COVERS[1],
                    table.protected(&policy, &KEPT, path) && policy.protected.is_empty(),
                );
                covers.hit(
                    RELEASED_COVERS[2],
                    workflow && table.protected(&policy, &[], path),
                );
            }
            cases += 1;
        }
    }
    covers.assert_reached("released");
    cases
}

#[test]
fn a_released_policy_keeps_the_other_built_ins_and_agrees_with_the_reference() {
    assert_eq!(released(Mutation::None), 129_050);
}

#[test]
#[should_panic(expected = "a released policy disagrees with the reference")]
fn twin_skipping_the_protected_lookup_on_a_released_policy() {
    released(Mutation::SkipProtected);
}

const CONCRETE: [&str; 4] = [".garita/x", ".github/workflows/x.yml", "a/b.tla", "a/b.qnt"];

fn concrete_paths(mutation: Mutation) -> usize {
    let policies = policies(2);
    let mut cases = 0;
    for policy in &policies {
        let highest = policy.classes.len() - 1;
        for path in CONCRETE {
            for touched in [
                vec![Touched::path(path)],
                vec![Touched::renamed(path, "README")],
                vec![Touched::renamed("README", path)],
            ] {
                let matched = policy.match_change_in(&BUILTIN_PROTECTED, &touched, mutation);
                assert_eq!(
                    class_of(&matched),
                    highest,
                    "a built-in protected path did not get the highest class: {policy:?} \
                     {touched:?}"
                );
                cases += 1;
            }
        }
    }
    cases
}

#[test]
fn concrete_protected_paths_get_the_highest_class() {
    assert_eq!(concrete_paths(Mutation::None), 53_340);
}

#[test]
#[should_panic(expected = "a built-in protected path did not get the highest class")]
fn twin_skipping_the_protected_lookup_on_concrete_paths() {
    concrete_paths(Mutation::SkipProtected);
}

const LAXER_COVERS: [&str; 3] = [
    "a change folding alone would rank lower",
    "a property the lower-ranked arm raises",
    "evidence the two arms share none of",
];

/// RFC-12 §3: per field, the combined result never asks for less than either arm.
fn folded_never_asks_for_less(mutation: Mutation) -> usize {
    let policies = policies(1);
    let changes = changes(&Q, true, true);
    let mut covers = Covers::new(&LAXER_COVERS);
    let mut cases = 0;
    for policy in &policies {
        for touched in &changes {
            let arms = Arm::BOTH
                .map(|arm| policy.match_arm(arm, &BUILTIN_PROTECTED, touched, Mutation::None));
            let combined = policy.match_change_in(&BUILTIN_PROTECTED, touched, mutation);
            let [exact, _] = &arms;
            let ranks_lower = combined
                .folded
                .as_ref()
                .is_some_and(|f| f.class < exact.class)
                || combined.class < exact.class;
            covers.hit(LAXER_COVERS[0], ranks_lower);
            let (session, evidence) = (
                policy.session(&combined),
                policy.evidence(&combined, EvidenceAccept::Any),
            );
            covers.hit(LAXER_COVERS[2], evidence.is_empty());
            let risk = policy.report(combined);
            let rank = |name: &Option<String>| {
                policy
                    .classes
                    .iter()
                    .position(|c| Some(&c.name) == name.as_ref())
            };
            let top = rank(&risk.class).and_then(|c| policy.classes.get(c));
            covers.hit(
                LAXER_COVERS[1],
                top.is_some_and(|c| {
                    risk.requires > Some(c.requires) || risk.approvals > Some(c.approvals)
                }),
            );
            for (arm, matched) in Arm::BOTH.iter().zip(arms) {
                let arm_session = policy.session(&matched);
                let arm_evidence = policy.evidence(&matched, EvidenceAccept::Any);
                let one = policy.report(matched);
                let laxer = [
                    rank(&risk.class) < rank(&one.class),
                    one.needs_person && !risk.needs_person,
                    risk.approvals < one.approvals,
                    risk.requires < one.requires,
                    risk.author_counts > one.author_counts,
                    arm_session == Session::Refuse && session == Session::Ask,
                    evidence.iter().any(|e| !arm_evidence.contains(e)),
                ];
                assert!(
                    !laxer.contains(&true),
                    "the combined result asks for less than the {arm:?} arm: {laxer:?} {policy:?} \
                     {touched:?}"
                );
            }
            cases += 1;
        }
    }
    covers.assert_reached("the folded property");
    cases
}

#[test]
fn the_combined_result_never_asks_for_less_than_either_arm() {
    assert_eq!(folded_never_asks_for_less(Mutation::None), 39_160);
}

#[test]
#[should_panic(expected = "the combined result asks for less than the Exact arm")]
fn twin_keeping_the_folded_match_alone_asks_for_less() {
    folded_never_asks_for_less(Mutation::FoldedOnly);
}

#[test]
#[should_panic(expected = "the combined result asks for less than the Folded arm")]
fn twin_keeping_the_exact_match_alone_asks_for_less() {
    folded_never_asks_for_less(Mutation::ExactOnly);
}
