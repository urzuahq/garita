//! RFC-10 §3 harnesses (i) and (ii), as exhaustive tests over the bounds of §2.

use super::{BUILTIN_PROTECTED, MatchRule, Matched, RiskClass, RiskPolicy, Session, Touched};
use crate::glob;
use crate::mutation::Mutation;
use crate::report::RiskSource;

const P: [&str; 4] = ["src/**", "docs/[a-c]*.md", "*.{yml,yaml}", ".github/**"];
const Q: [&str; 5] = [
    "src/a.rs",
    "docs/b.md",
    "ci.yml",
    ".github/workflows/ci.yml",
    "README",
];
const WIDENED: [&str; 9] = [
    ".garita/config.yaml",
    "spec/a.tla",
    "m.QNT",
    ".garita.bak/x",
    ".github/workflow/x.yml",
    "a/b.tla.bak",
    "tla",
    "a/b.qn",
    "qnt",
];
const NAMES: [&str; 3] = ["low", "mid", "high"];

/// Which pattern of P or the built-in list matches which path, computed once with the real matcher.
struct Table {
    patterns: Vec<&'static str>,
    paths: Vec<&'static str>,
    hits: Vec<bool>,
}

impl Table {
    fn new() -> Self {
        let patterns: Vec<&str> = P.iter().chain(BUILTIN_PROTECTED.iter()).copied().collect();
        let paths: Vec<&str> = Q.iter().chain(WIDENED.iter()).copied().collect();
        let hits = patterns
            .iter()
            .flat_map(|p| paths.iter().map(|path| glob::matches(p, path)))
            .collect();
        Self {
            patterns,
            paths,
            hits,
        }
    }

    fn matches(&self, pattern: &str, path: &str) -> bool {
        let i = self.patterns.iter().position(|p| *p == pattern);
        let j = self.paths.iter().position(|p| *p == path);
        let (Some(i), Some(j)) = (i, j) else {
            panic!("{pattern:?} or {path:?} is outside the table");
        };
        self.hits[i * self.paths.len() + j]
    }

    fn protected(&self, policy: &RiskPolicy, builtin: &[&str], path: &str) -> bool {
        builtin
            .iter()
            .copied()
            .chain(policy.protected.iter().map(String::as_str))
            .any(|p| self.matches(p, path))
    }

    fn rule_classes<'a>(
        &'a self,
        policy: &'a RiskPolicy,
        path: &'a str,
    ) -> impl Iterator<Item = usize> + 'a {
        policy
            .rules
            .iter()
            .filter(move |r| r.paths.iter().any(|p| self.matches(p, path)))
            .map(|r| r.class)
    }

    /// RFC-3 §3 stated directly.
    fn reference_path(&self, policy: &RiskPolicy, builtin: &[&str], path: &str) -> usize {
        let highest = policy.classes.len() - 1;
        if self.protected(policy, builtin, path) {
            return highest;
        }
        self.rule_classes(policy, path)
            .max()
            .or(policy.default)
            .unwrap_or(highest)
    }

    fn reference_class(&self, policy: &RiskPolicy, builtin: &[&str], touched: &[Touched]) -> usize {
        sides(touched)
            .map(|path| self.reference_path(policy, builtin, path))
            .max()
            .unwrap_or_else(|| policy.default.unwrap_or(policy.classes.len() - 1))
    }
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

/// 1 to 3 classes, up to `max_rules` rules, no protected pattern or one of P, any `default`.
/// Most classes and the lowest default come first, so a twin that loses the class fails there.
fn policies(max_rules: usize) -> Vec<RiskPolicy> {
    let mut out = Vec::new();
    for classes in (1..=NAMES.len()).rev() {
        for rules in rule_lists(classes, max_rules) {
            for protected in std::iter::once(None).chain(P.iter().map(Some)) {
                for default in (0..classes).map(Some).chain(std::iter::once(None)) {
                    out.push(RiskPolicy {
                        classes: NAMES[..classes]
                            .iter()
                            .map(|name| RiskClass {
                                name: (*name).to_string(),
                                requires: 0,
                                approvals: 0,
                                author_counts: false,
                                evidence: None,
                                session: Session::Refuse,
                            })
                            .collect(),
                        default,
                        protected: protected.iter().map(|p| (**p).to_string()).collect(),
                        enforce: true,
                        rules: rules.clone(),
                        escalate: Vec::new(),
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

    fn assert_reached(&self, suite: &str) {
        for (name, count) in &self.0 {
            assert!(*count > 0, "{suite} never reached {name}");
        }
    }
}

const AGREEMENT_COVERS: [&str; 7] = [
    "a path that matches a protected pattern",
    "a path that matches only a rule",
    "a path that matches nothing",
    "a rename whose two sides get different classes",
    "a path that is also a side of a rename",
    "two rules where the later one is higher",
    "an unmatched path that gets default",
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
        let protected = table.protected(policy, builtin, path);
        let rules: Vec<usize> = table.rule_classes(policy, path).collect();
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
        let sides_differ = table.reference_path(policy, builtin, from)
            != table.reference_path(policy, builtin, path);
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
                    && table.rule_classes(policy, path).next().is_none()
            }),
    );
}

fn agreement(mutation: Mutation) -> usize {
    let table = Table::new();
    let policies = policies(2);
    let changes = changes(&Q, true, true);
    assert_eq!((policies.len(), changes.len()), (4_445, 88));
    let mut covers = Covers::new(&AGREEMENT_COVERS);
    let mut cases = 0;
    for policy in &policies {
        for touched in &changes {
            let expected = table.reference_class(policy, &BUILTIN_PROTECTED, touched);
            let matched = policy.match_change_in(&BUILTIN_PROTECTED, touched, mutation);
            assert_eq!(
                matched.class, expected,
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
    covers.assert_reached("(i)");
    cases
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
    let is_protected_pattern =
        |p: &str| builtin.contains(&p) || policy.protected.iter().any(|d| d == p);
    for path in sides(touched).filter(|p| table.protected(policy, builtin, p)) {
        let named = matched
            .matched_by
            .iter()
            .any(|m| m.path == path && is_protected_pattern(&m.pattern));
        assert_eq!(
            matched.class, highest,
            "a protected path did not get the highest class: {path:?} {builtin:?} {policy:?} \
             {touched:?}"
        );
        assert!(
            matched.source == RiskSource::Matched && named,
            "a protected pattern did not set the class: {path:?} {builtin:?} {policy:?} \
             {touched:?} {matched:?}"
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
                    let by_builtin = builtin.iter().any(|p| table.matches(p, path));
                    covers.hit(INPUT_COVERS[0], by_builtin);
                    covers.hit(INPUT_COVERS[1], !by_builtin);
                    let lower_rule = table.rule_classes(policy, path).any(|c| c < highest);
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
    assert_eq!((policies.len(), changes.len()), (445, 197));
    let mut alone = [0usize; BUILTIN_PROTECTED.len()];
    let mut near_misses = 0;
    let mut cases = 0;
    for policy in &policies {
        for touched in &changes {
            assert_protected_wins(&table, policy, &BUILTIN_PROTECTED, touched, mutation);
            for path in sides(touched) {
                let hits: Vec<usize> = (0..BUILTIN_PROTECTED.len())
                    .filter(|i| table.matches(BUILTIN_PROTECTED[*i], path))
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
    assert_eq!(protected_with_the_real_list(Mutation::None), 87_665);
}

#[test]
#[should_panic(expected = "a protected path did not get the highest class")]
fn twin_skipping_the_protected_lookup_with_the_real_list() {
    protected_with_the_real_list(Mutation::SkipProtected);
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
                    matched.class, highest,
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
