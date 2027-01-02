//! Risk classes and how a change is matched to one (RFC-3 §3).

use std::time::Duration;

use crate::config::EvidenceAccept;
use crate::glob::{self, Arm};
#[cfg(test)]
use crate::mutation::Mutation;
use crate::report::{MatchedBy, Risk, RiskSource};
use crate::weakening::{Rule, Settings, Weakening};

/// Paths that match the highest class whatever the policy says, since a change to them can
/// change the gate itself or the spec its checks are held to.
pub const BUILTIN_PROTECTED: [&str; 4] = [
    ".garita/**",
    ".github/workflows/**",
    "**/*.[tT][lL][aA]",
    "**/*.[qQ][nN][tT]",
];

/// The finding, and the `matched_by` rule, of a symbolic link or submodule that needs a person.
pub const LINK_RULE: &str = "risk-link";

/// The one built-in pattern a repository may release with `risk.release_builtin` (RFC-9 §2a).
pub const RELEASABLE: &str = ".github/workflows/**";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RiskClass {
    pub name: String,
    /// The highest system a change of the class must pass.
    pub requires: u8,
    pub approvals: u64,
    pub author_counts: bool,
    pub evidence: Option<EvidenceAccept>,
    /// What a write in session needs when the class needs a person (RFC-12 §1).
    pub session: Session,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Session {
    Refuse,
    Ask,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchRule {
    pub paths: Vec<String>,
    /// An index into [`RiskPolicy::classes`].
    pub class: usize,
}

/// A `risk.escalate` entry: a pure builtin whose findings raise the class (RFC-7 §1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Escalation {
    /// As written, such as `test-weakening/skip-added`.
    pub rule: String,
    /// The one rule that escalates; `None` escalates on every finding.
    pub only: Option<Rule>,
    /// An index into [`RiskPolicy::classes`].
    pub class: usize,
    pub settings: Settings,
    pub timeout: Duration,
}

impl Escalation {
    /// Whether a finding of `rule` escalates; a pass that could not run always does.
    pub fn escalates(&self, rule: Rule) -> bool {
        rule == Rule::Unavailable || self.only.is_none_or(|only| only == rule)
    }
}

/// A finding of the pass an escalation ran.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Escalated {
    /// An index into [`RiskPolicy::escalate`].
    pub entry: usize,
    pub weakening: Weakening,
}

/// The `risk` section of a config; parsing guarantees every index names a class.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RiskPolicy {
    /// Lowest first; never empty.
    pub classes: Vec<RiskClass>,
    /// The class of an unmatched path; `None` gives it the highest class.
    pub default: Option<usize>,
    /// Added to [`BUILTIN_PROTECTED`].
    pub protected: Vec<String>,
    /// The built-in patterns this repository released (RFC-9 §2a); parsing admits only
    /// [`RELEASABLE`].
    pub release_builtin: Vec<String>,
    pub enforce: bool,
    pub rules: Vec<MatchRule>,
    pub escalate: Vec<Escalation>,
    /// The bypass actors the repository names as people (RFC-11 §3); empty accepts no bypass.
    pub people: Vec<Person>,
}

/// A `risk.people` entry, typed as the rulesets API types a bypass actor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Person {
    Team(u64),
    /// Every organization admin, matched by the actor type alone.
    OrganizationAdmin,
}

/// A path a change touches; a rename or copy also names the path it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Touched {
    pub path: String,
    pub from: Option<String>,
}

impl Touched {
    pub fn path(path: &str) -> Self {
        Self {
            path: path.to_string(),
            from: None,
        }
    }

    pub fn renamed(from: &str, to: &str) -> Self {
        Self {
            path: to.to_string(),
            from: Some(from.to_string()),
        }
    }
}

/// The exact match, and the folded match it combines with per field (RFC-12 §3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Matched {
    /// An index into [`RiskPolicy::classes`].
    pub class: usize,
    pub source: RiskSource,
    pub matched_by: Vec<MatchedBy>,
    pub folded: Option<Box<Matched>>,
}

/// `matched` raised to class `top`, a floor, with `entries` joining what set it.
fn raise(matched: Matched, top: usize, entries: Vec<MatchedBy>) -> Matched {
    if top < matched.class {
        return matched;
    }
    let mut out = if top > matched.class {
        Matched {
            class: top,
            source: RiskSource::Escalated,
            matched_by: Vec::new(),
            folded: None,
        }
    } else {
        matched
    };
    for entry in entries {
        if !out.matched_by.contains(&entry) {
            out.matched_by.push(entry);
        }
    }
    out
}

impl RiskPolicy {
    fn highest(&self) -> usize {
        self.classes.len().saturating_sub(1)
    }

    pub fn default_class(&self) -> usize {
        self.default.unwrap_or_else(|| self.highest())
    }

    pub fn class(&self, index: usize) -> Option<&RiskClass> {
        self.classes.get(index)
    }

    /// The built-in patterns that still protect under this policy: [`BUILTIN_PROTECTED`] less
    /// those it released (RFC-9 §2a).
    pub fn builtin(&self) -> Vec<&'static str> {
        BUILTIN_PROTECTED
            .iter()
            .copied()
            .filter(|p| !self.release_builtin.iter().any(|r| r == p))
            .collect()
    }

    /// The class `path` matches and the pattern that set it; `None` when nothing matches.
    fn match_path(
        &self,
        arm: Arm,
        builtin: &[&str],
        path: &str,
        #[cfg(test)] mutation: Mutation,
    ) -> Option<(usize, String)> {
        let path = glob::prepare(arm, path);
        let protected = builtin
            .iter()
            .map(|p| (*p).to_string())
            .chain(self.protected.iter().cloned())
            .find(|p| glob::matches_prepared(p, &path));
        #[cfg(test)]
        let protected = protected.filter(|_| mutation != Mutation::SkipProtected);
        if let Some(pattern) = protected {
            return Some((self.highest(), pattern));
        }
        let mut best: Option<(usize, String)> = None;
        for rule in &self.rules {
            #[cfg(test)]
            if mutation == Mutation::FirstRule && best.is_some() {
                continue;
            }
            if best.as_ref().is_some_and(|(class, _)| *class >= rule.class) {
                continue;
            }
            if let Some(pattern) = rule.paths.iter().find(|p| glob::matches_prepared(p, &path)) {
                best = Some((rule.class, pattern.clone()));
            }
        }
        best
    }

    /// The change's class: the highest any touched path matches, a renamed path counting by
    /// its old name as well as its new one. Matched exactly and folded; `report` combines the two.
    pub fn match_change(&self, touched: &[Touched]) -> Matched {
        self.match_change_in(
            &self.builtin(),
            touched,
            #[cfg(test)]
            Mutation::None,
        )
    }

    fn match_change_in(
        &self,
        builtin: &[&str],
        touched: &[Touched],
        #[cfg(test)] mutation: Mutation,
    ) -> Matched {
        let [exact, folded] = Arm::BOTH.map(|arm| {
            self.match_arm(
                arm,
                builtin,
                touched,
                #[cfg(test)]
                mutation,
            )
        });
        #[cfg(test)]
        if mutation == Mutation::FoldedOnly {
            return folded;
        }
        #[cfg(test)]
        if mutation == Mutation::ExactOnly {
            return exact;
        }
        Matched {
            folded: Some(Box::new(folded)),
            ..exact
        }
    }

    fn match_arm(
        &self,
        arm: Arm,
        builtin: &[&str],
        touched: &[Touched],
        #[cfg(test)] mutation: Mutation,
    ) -> Matched {
        let default = self.default_class();
        let mut hits: Vec<(String, usize, String)> = Vec::new();
        let mut unmatched = false;
        let paths = touched
            .iter()
            .flat_map(|t| t.from.iter().chain(std::iter::once(&t.path)));
        for path in paths {
            if hits.iter().any(|(p, _, _)| p == path) {
                continue;
            }
            match self.match_path(
                arm,
                builtin,
                path,
                #[cfg(test)]
                mutation,
            ) {
                Some((class, pattern)) => hits.push((path.clone(), class, pattern)),
                None => unmatched = true,
            }
        }
        let top = hits.iter().map(|(_, class, _)| *class).max();
        match top {
            Some(top) if !(unmatched && default > top) => {
                let matched_by = hits
                    .into_iter()
                    .filter(|(_, class, _)| *class == top)
                    .map(|(path, class, pattern)| MatchedBy {
                        rule: None,
                        path,
                        line: None,
                        pattern,
                        class: self.classes[class].name.clone(),
                    })
                    .collect();
                Matched {
                    class: top,
                    source: RiskSource::Matched,
                    matched_by,
                    folded: None,
                }
            }
            _ => Matched {
                class: default,
                source: RiskSource::Default,
                matched_by: Vec::new(),
                folded: None,
            },
        }
    }

    /// The class `matched` raised to the highest class an escalating finding names: a floor, so
    /// never lowered. The findings that set it join `matched_by`. Each arm is raised alone.
    pub fn escalate(&self, mut matched: Matched, found: &[Escalated]) -> Matched {
        let folded = matched
            .folded
            .take()
            .map(|f| Box::new(self.escalate(*f, found)));
        Matched {
            folded,
            ..self.escalate_arm(matched, found)
        }
    }

    fn escalate_arm(&self, matched: Matched, found: &[Escalated]) -> Matched {
        let hits: Vec<(&Escalation, &Weakening)> = found
            .iter()
            .filter_map(|f| Some((self.escalate.get(f.entry)?, &f.weakening)))
            .filter(|(e, w)| e.escalates(w.rule))
            .collect();
        let Some(top) = hits.iter().map(|(e, _)| e.class).max() else {
            return matched;
        };
        let name = &self.classes[top].name;
        let entries = hits
            .into_iter()
            .filter(|(e, _)| e.class == top)
            .map(|(e, w)| MatchedBy {
                rule: Some(w.rule.rule_id()),
                path: w.file.clone().unwrap_or_default(),
                line: w.line,
                pattern: e.rule.clone(),
                class: name.clone(),
            })
            .collect();
        raise(matched, top, entries)
    }

    /// `matched` raised to the highest class when the change holds symbolic links or submodules a
    /// person must read: `links` names each. Each arm is raised alone.
    pub fn raise_links(&self, mut matched: Matched, links: &[String]) -> Matched {
        if links.is_empty() {
            return matched;
        }
        let folded = matched
            .folded
            .take()
            .map(|f| Box::new(self.raise_links(*f, links)));
        let top = self.highest();
        let entries = links
            .iter()
            .map(|path| MatchedBy {
                rule: Some(LINK_RULE.to_string()),
                path: path.clone(),
                line: None,
                pattern: LINK_RULE.to_string(),
                class: self.classes[top].name.clone(),
            })
            .collect();
        Matched {
            folded,
            ..raise(matched, top, entries)
        }
    }

    /// The report's `risk` for a match, with no required checks yet: the class the order ranks
    /// higher of the two arms, the exact one on a tie, with each property at its stricter value.
    pub fn report(&self, mut matched: Matched) -> Risk {
        let Some(folded) = matched.folded.take() else {
            return self.report_arm(matched);
        };
        let (exact_class, folded_class) = (matched.class, folded.class);
        let (exact, folded) = (self.report_arm(matched), self.report_arm(*folded));
        if folded_class > exact_class {
            let mut out = folded;
            out.tighten(&exact);
            return out;
        }
        let mut out = exact;
        out.tighten(&folded);
        if folded_class == exact_class {
            if out.source == RiskSource::Default {
                out.source = folded.source;
            }
            for entry in folded.matched_by {
                if !out.matched_by.contains(&entry) {
                    out.matched_by.push(entry);
                }
            }
        }
        out
    }

    /// The indices of the classes `matched`'s arms set.
    fn arm_classes<'a>(&self, matched: &'a Matched) -> impl Iterator<Item = usize> + 'a {
        std::iter::once(matched.class).chain(matched.folded.iter().map(|f| f.class))
    }

    /// `refuse` when either arm's class says so (RFC-12 §3).
    pub fn session(&self, matched: &Matched) -> Session {
        let refuses = self.arm_classes(matched).any(|c| {
            self.classes
                .get(c)
                .is_none_or(|c| c.session == Session::Refuse)
        });
        if refuses {
            Session::Refuse
        } else {
            Session::Ask
        }
    }

    /// The evidence both arms' classes accept, a class without its own taking `default`;
    /// empty when they share none.
    pub fn evidence(&self, matched: &Matched, default: EvidenceAccept) -> Vec<EvidenceAccept> {
        let accepts = |class: usize, kind: EvidenceAccept| {
            self.classes.get(class).is_some_and(|c| {
                let accept = c.evidence.unwrap_or(default);
                accept == EvidenceAccept::Any || accept == kind
            })
        };
        [EvidenceAccept::Ci, EvidenceAccept::Local]
            .into_iter()
            .filter(|kind| self.arm_classes(matched).all(|c| accepts(c, *kind)))
            .collect()
    }

    fn report_arm(&self, matched: Matched) -> Risk {
        let class = &self.classes[matched.class];
        Risk {
            class: Some(class.name.clone()),
            source: matched.source,
            enforced: Some(self.enforce),
            requires: Some(class.requires),
            reached: None,
            met: None,
            approvals: Some(class.approvals),
            author_counts: Some(class.author_counts),
            needs_person: class.approvals >= 1,
            approved: None,
            matched_by: matched.matched_by,
            required: Vec::new(),
            released: self.release_builtin.clone(),
        }
    }
}

#[cfg(test)]
mod exhaustive;

#[cfg(test)]
mod tests {
    use std::num::NonZeroU64;
    use std::time::Duration;

    use super::*;
    use crate::weakening::{Rule, Settings, Weakening};

    fn class(name: &str) -> RiskClass {
        RiskClass {
            name: name.to_string(),
            requires: 0,
            approvals: 1,
            author_counts: false,
            evidence: None,
            session: Session::Refuse,
        }
    }

    fn rule(paths: &[&str], class: usize) -> MatchRule {
        MatchRule {
            paths: paths.iter().map(|p| (*p).to_string()).collect(),
            class,
        }
    }

    fn policy(default: Option<usize>) -> RiskPolicy {
        RiskPolicy {
            classes: vec![class("routine"), class("core"), class("guarded")],
            default,
            protected: vec!["deploy/**".to_string()],
            release_builtin: Vec::new(),
            enforce: true,
            escalate: Vec::new(),
            people: Vec::new(),
            rules: vec![
                rule(&["docs/**", "**/*.md"], 0),
                rule(&["crates/core/**"], 1),
                rule(&["crates/signing/**"], 2),
            ],
        }
    }

    fn by(path: &str, pattern: &str, class: &str) -> MatchedBy {
        MatchedBy {
            path: path.to_string(),
            pattern: pattern.to_string(),
            class: class.to_string(),
            rule: None,
            line: None,
        }
    }

    fn paths(list: &[&str]) -> Vec<Touched> {
        list.iter().map(|p| Touched::path(p)).collect()
    }

    #[test]
    fn the_highest_matched_class_wins() {
        let m = policy(Some(0)).match_change(&paths(&["docs/a.md", "crates/core/lib.rs"]));
        assert_eq!(m.class, 1);
        assert_eq!(m.source, RiskSource::Matched);
        assert_eq!(
            m.matched_by,
            [by("crates/core/lib.rs", "crates/core/**", "core")]
        );
    }

    #[test]
    fn a_path_matching_several_rules_takes_the_highest() {
        let m = policy(Some(0)).match_change(&paths(&["crates/signing/README.md"]));
        assert_eq!(m.class, 2);
        assert_eq!(
            m.matched_by,
            [by(
                "crates/signing/README.md",
                "crates/signing/**",
                "guarded"
            )]
        );
    }

    #[test]
    fn every_path_that_set_the_class_is_listed_in_order() {
        let m = policy(Some(0)).match_change(&paths(&[
            "crates/core/a.rs",
            "docs/x.md",
            "crates/core/b.rs",
        ]));
        assert_eq!(
            m.matched_by,
            [
                by("crates/core/a.rs", "crates/core/**", "core"),
                by("crates/core/b.rs", "crates/core/**", "core"),
            ]
        );
    }

    #[test]
    fn an_unmatched_path_gets_the_default() {
        let m = policy(Some(1)).match_change(&paths(&["src/a.ts"]));
        assert_eq!(m.class, 1);
        assert_eq!(m.source, RiskSource::Default);
        assert!(m.matched_by.is_empty());
    }

    #[test]
    fn a_default_above_every_match_wins_as_the_default() {
        let m = policy(Some(1)).match_change(&paths(&["docs/a.md", "src/a.ts"]));
        assert_eq!((m.class, m.source), (1, RiskSource::Default));
        assert!(m.matched_by.is_empty());
    }

    #[test]
    fn a_match_equal_to_the_default_is_reported_as_matched() {
        let m = policy(Some(1)).match_change(&paths(&["crates/core/a.rs", "src/a.ts"]));
        assert_eq!((m.class, m.source), (1, RiskSource::Matched));
        assert_eq!(
            m.matched_by,
            [by("crates/core/a.rs", "crates/core/**", "core")]
        );
    }

    #[test]
    fn an_omitted_default_is_the_highest_class() {
        let m = policy(None).match_change(&paths(&["src/a.ts"]));
        assert_eq!((m.class, m.source), (2, RiskSource::Default));
    }

    #[test]
    fn an_empty_change_is_the_default() {
        let m = policy(Some(0)).match_change(&[]);
        assert_eq!((m.class, m.source), (0, RiskSource::Default));
        let m = policy(None).match_change(&[]);
        assert_eq!((m.class, m.source), (2, RiskSource::Default));
    }

    #[test]
    fn built_in_protected_paths_are_the_highest_class() {
        let mut p = policy(Some(0));
        p.rules.push(rule(&[".garita/**", ".github/**"], 0));
        for path in [".garita/config.yaml", ".github/workflows/ci.yml"] {
            let m = p.match_change(&paths(&[path]));
            assert_eq!((m.class, m.source), (2, RiskSource::Matched), "{path}");
        }
        let m = p.match_change(&paths(&[".garita/config.yaml"]));
        assert_eq!(
            m.matched_by,
            [by(".garita/config.yaml", ".garita/**", "guarded")]
        );
        let m = p.match_change(&paths(&[".github/CODEOWNERS"]));
        assert_eq!(m.class, 0);
    }

    #[test]
    fn a_released_workflows_pattern_takes_the_class_the_policy_gives() {
        let mut p = policy(Some(0));
        p.rules.push(rule(&[".garita/**", ".github/**"], 0));
        p.release_builtin = vec![RELEASABLE.to_string()];
        let m = p.match_change(&paths(&[".github/workflows/ci.yml"]));
        assert_eq!((m.class, m.source), (0, RiskSource::Matched));
        assert_eq!(
            m.matched_by,
            [by(".github/workflows/ci.yml", ".github/**", "routine")]
        );
        let m = p.match_change(&paths(&[".garita/config.yaml"]));
        assert_eq!(m.class, 2, "the gate's own policy stays built-in protected");
        for spec in ["Gate.tla", "Gate.qnt"] {
            assert_eq!(p.match_change(&paths(&[spec])).class, 2, "{spec}");
        }
        let renamed = p.match_change(&[Touched::renamed(
            ".garita/x.yaml",
            ".github/workflows/x.yml",
        )]);
        assert_eq!(renamed.class, 2, "a rename counts by its old name too");
    }

    #[test]
    fn a_released_workflow_named_in_protected_stays_protected() {
        let mut p = policy(Some(0));
        p.release_builtin = vec![RELEASABLE.to_string()];
        p.protected
            .push(".github/workflows/*[rR]elease*".to_string());
        p.protected.push(".github/workflows/checks.yml".to_string());
        for path in [
            ".github/workflows/publish-release.yml",
            ".github/workflows/checks.yml",
        ] {
            let m = p.match_change(&paths(&[path]));
            assert_eq!((m.class, m.source), (2, RiskSource::Matched), "{path}");
        }
        assert_eq!(
            p.match_change(&paths(&[".github/workflows/ci.yml"])).class,
            0
        );
    }

    #[test]
    fn the_report_lists_the_released_patterns() {
        let mut p = policy(Some(0));
        assert!(
            p.report(p.match_change(&paths(&["docs/a.md"])))
                .released
                .is_empty()
        );
        p.release_builtin = vec![RELEASABLE.to_string()];
        let risk = p.report(p.match_change(&paths(&["docs/a.md"])));
        assert_eq!(risk.released, [RELEASABLE]);
        assert_eq!(
            p.builtin(),
            BUILTIN_PROTECTED
                .iter()
                .copied()
                .filter(|b| *b != RELEASABLE)
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn tla_and_quint_specs_are_built_in_protected() {
        const TLA: &str = "**/*.[tT][lL][aA]";
        const QNT: &str = "**/*.[qQ][nN][tT]";
        let mut p = policy(Some(0));
        p.rules.push(rule(&["**/*.tla", "**/*.qnt"], 0));
        for (path, pattern) in [
            ("Gate.tla", TLA),
            ("docs/model/Gate.tla", TLA),
            ("model/Gate.TLA", TLA),
            ("specs/gate.qnt", QNT),
            ("specs/Gate.Qnt", QNT),
        ] {
            let m = p.match_change(&paths(&[path]));
            assert_eq!(m.class, 2, "{path}");
            assert_eq!(m.matched_by, [by(path, pattern, "guarded")]);
        }
        let m = p.match_change(&paths(&[
            "docs/Gate.tla.md",
            "docs/gate.qnt.txt",
            "docs/tla",
        ]));
        assert_eq!(m.class, 0);
    }

    #[test]
    fn protected_entries_add_to_the_built_in_set() {
        let m = policy(Some(0)).match_change(&paths(&["deploy/prod.sh"]));
        assert_eq!(m.class, 2);
        assert_eq!(m.matched_by, [by("deploy/prod.sh", "deploy/**", "guarded")]);
    }

    #[test]
    fn a_rename_matches_on_its_old_path() {
        let m =
            policy(Some(0)).match_change(&[Touched::renamed("crates/signing/k.rs", "docs/k.md")]);
        assert_eq!(m.class, 2);
        assert_eq!(
            m.matched_by,
            [by("crates/signing/k.rs", "crates/signing/**", "guarded")]
        );
    }

    #[test]
    fn a_rename_into_a_higher_class_matches_on_its_new_path() {
        let m = policy(Some(0)).match_change(&[Touched::renamed("docs/k.md", "crates/core/k.rs")]);
        assert_eq!(
            m.matched_by,
            [by("crates/core/k.rs", "crates/core/**", "core")]
        );
    }

    #[test]
    fn a_deleted_path_matches_like_any_other() {
        let m = policy(Some(0)).match_change(&paths(&["crates/signing/gone.rs"]));
        assert_eq!(m.class, 2);
    }

    #[test]
    fn a_path_touched_twice_is_listed_once() {
        let m = policy(Some(0)).match_change(&[
            Touched::path("crates/core/a.rs"),
            Touched::renamed("crates/core/a.rs", "crates/core/b.rs"),
        ]);
        assert_eq!(m.matched_by.len(), 2);
    }

    #[test]
    fn a_single_class_policy_is_always_that_class() {
        let p = RiskPolicy {
            classes: vec![class("only")],
            default: None,
            protected: Vec::new(),
            release_builtin: Vec::new(),
            enforce: true,
            escalate: Vec::new(),
            people: Vec::new(),
            rules: Vec::new(),
        };
        let m = p.match_change(&paths(&["a", ".garita/x"]));
        assert_eq!((m.class, m.source), (0, RiskSource::Matched));
        assert_eq!(m.matched_by, [by(".garita/x", ".garita/**", "only")]);
    }

    #[test]
    fn a_case_variant_of_a_protected_pattern_takes_the_highest_class() {
        let mut p = policy(Some(0));
        p.protected.push(".agent/**".to_string());
        for path in [
            ".Agent/x",
            ".AGENT/x",
            ".GARITA/config.yaml",
            ".GitHub/Workflows/a.yml",
        ] {
            let risk = p.report(p.match_change(&paths(&[path])));
            assert_eq!(risk.class.as_deref(), Some("guarded"), "{path}");
            assert_eq!(risk.source, RiskSource::Matched, "{path}");
        }
        let risk = p.report(p.match_change(&paths(&[".Agent/x"])));
        assert_eq!(risk.matched_by, [by(".Agent/x", ".agent/**", "guarded")]);
    }

    fn two_class(default: Option<usize>, rules: Vec<MatchRule>) -> RiskPolicy {
        RiskPolicy {
            classes: vec![
                RiskClass {
                    requires: 2,
                    evidence: Some(EvidenceAccept::Ci),
                    ..class("core")
                },
                RiskClass {
                    approvals: 0,
                    author_counts: true,
                    evidence: Some(EvidenceAccept::Any),
                    session: Session::Ask,
                    ..class("bulk")
                },
            ],
            default,
            protected: Vec::new(),
            release_builtin: Vec::new(),
            enforce: true,
            escalate: Vec::new(),
            people: Vec::new(),
            rules,
        }
    }

    #[test]
    fn a_higher_folded_class_keeps_each_stricter_property_of_the_exact_one() {
        let p = two_class(Some(1), vec![rule(&["Docs/**"], 0), rule(&["docs/**"], 1)]);
        let m = p.match_change(&paths(&["Docs/a.md"]));
        assert_eq!((m.class, m.folded.as_ref().map(|f| f.class)), (0, Some(1)));
        assert_eq!(p.session(&m), Session::Refuse);
        assert_eq!(p.evidence(&m, EvidenceAccept::Any), [EvidenceAccept::Ci]);
        let risk = p.report(m);
        assert_eq!(risk.class.as_deref(), Some("bulk"));
        assert_eq!((risk.approvals, risk.requires), (Some(1), Some(2)));
        assert_eq!(risk.author_counts, Some(false));
        assert!(risk.needs_person);
        assert_eq!(risk.matched_by, [by("Docs/a.md", "docs/**", "bulk")]);
    }

    #[test]
    fn a_folded_match_below_the_default_never_lowers_it() {
        let p = two_class(Some(1), vec![rule(&["docs/**"], 0)]);
        let risk = p.report(p.match_change(&paths(&["DOCS/a.md"])));
        assert_eq!(
            (risk.class.as_deref(), risk.source),
            (Some("bulk"), RiskSource::Default)
        );
        assert_eq!((risk.approvals, risk.requires), (Some(1), Some(2)));
        assert!(risk.needs_person);
        assert!(risk.matched_by.is_empty());
    }

    #[test]
    fn arms_that_agree_report_as_the_exact_match_alone() {
        let p = policy(Some(0));
        let touched = paths(&["crates/core/a.rs", "docs/a.md"]);
        let m = p.match_change(&touched);
        let alone = Matched {
            folded: None,
            ..m.clone()
        };
        assert_eq!(p.report(m), p.report(alone));
    }

    #[test]
    fn evidence_the_arms_share_none_of_is_empty() {
        let mut p = two_class(Some(1), vec![rule(&["Docs/**"], 0), rule(&["docs/**"], 1)]);
        p.classes[1].evidence = Some(EvidenceAccept::Local);
        let m = p.match_change(&paths(&["Docs/a.md"]));
        assert!(p.evidence(&m, EvidenceAccept::Any).is_empty());
        p.classes[0].session = Session::Ask;
        assert_eq!(p.session(&m), Session::Ask);
    }

    fn escalation(rule: &str, class: usize) -> Escalation {
        Escalation {
            rule: rule.to_string(),
            only: rule
                .strip_prefix("test-weakening/")
                .and_then(|id| Rule::ALL.into_iter().find(|r| r.id() == id)),
            class,
            settings: Settings {
                tests: vec!["tests/**".to_string()],
                expected: Vec::new(),
                skip_markers: Vec::new(),
                assertions: Vec::new(),
            },
            timeout: Duration::from_secs(30),
        }
    }

    fn weakened(entry: usize, rule: Rule, file: Option<&str>, line: u64) -> Escalated {
        Escalated {
            entry,
            weakening: Weakening {
                rule,
                file: file.map(str::to_string),
                line: NonZeroU64::new(line),
                message: "m".to_string(),
            },
        }
    }

    fn escalated_by(rule: &str, path: &str, line: u64, pattern: &str, class: &str) -> MatchedBy {
        MatchedBy {
            rule: Some(rule.to_string()),
            line: NonZeroU64::new(line),
            ..by(path, pattern, class)
        }
    }

    fn escalating(entries: Vec<Escalation>) -> RiskPolicy {
        RiskPolicy {
            escalate: entries,
            ..policy(Some(0))
        }
    }

    #[test]
    fn an_escalation_raises_the_class_and_lists_what_set_it() {
        let p = escalating(vec![escalation("test-weakening", 2)]);
        let m = p.match_change(&paths(&["crates/core/tests/a.rs"]));
        let found = [weakened(
            0,
            Rule::AssertionRemoved,
            Some("crates/core/tests/a.rs"),
            88,
        )];
        let m = p.escalate(m, &found);
        assert_eq!((m.class, m.source), (2, RiskSource::Escalated));
        assert_eq!(
            m.matched_by,
            [escalated_by(
                "test-weakening/assertion-removed",
                "crates/core/tests/a.rs",
                88,
                "test-weakening",
                "guarded"
            )]
        );
    }

    #[test]
    fn an_escalation_is_a_floor_and_never_lowers_a_class() {
        let p = escalating(vec![escalation("test-weakening", 1)]);
        let m = p.match_change(&paths(&["crates/signing/k.rs"]));
        let found = [weakened(0, Rule::SkipAdded, Some("crates/signing/k.rs"), 3)];
        let m = p.escalate(m, &found);
        assert_eq!((m.class, m.source), (2, RiskSource::Matched));
        assert_eq!(
            m.matched_by,
            [by("crates/signing/k.rs", "crates/signing/**", "guarded")]
        );
    }

    #[test]
    fn an_escalation_to_the_matched_class_keeps_the_source_and_joins_the_list() {
        let p = escalating(vec![escalation("test-weakening", 1)]);
        let m = p.match_change(&paths(&["crates/core/a.rs"]));
        let found = [weakened(0, Rule::DeletedTest, Some("crates/core/a.rs"), 4)];
        let m = p.escalate(m, &found);
        assert_eq!((m.class, m.source), (1, RiskSource::Matched));
        assert_eq!(
            m.matched_by,
            [
                by("crates/core/a.rs", "crates/core/**", "core"),
                escalated_by(
                    "test-weakening/deleted-test",
                    "crates/core/a.rs",
                    4,
                    "test-weakening",
                    "core"
                ),
            ]
        );
    }

    #[test]
    fn a_rule_scoped_escalation_matches_only_its_rule_and_unavailable() {
        let p = escalating(vec![escalation("test-weakening/skip-added", 2)]);
        let m = p.match_change(&paths(&["docs/a.md"]));
        let found = [weakened(0, Rule::AssertionRemoved, Some("docs/a.md"), 2)];
        let m = p.escalate(m, &found);
        assert_eq!((m.class, m.source), (0, RiskSource::Matched));
        let m = p.match_change(&paths(&["docs/a.md"]));
        let found = [weakened(0, Rule::Unavailable, None, 0)];
        let m = p.escalate(m, &found);
        assert_eq!((m.class, m.source), (2, RiskSource::Escalated));
        assert_eq!(
            m.matched_by[0].rule.as_deref(),
            Some("test-weakening/unavailable")
        );
        assert_eq!(m.matched_by[0].path, "");
        assert_eq!(m.matched_by[0].pattern, "test-weakening/skip-added");
    }

    #[test]
    fn the_highest_escalation_wins() {
        let p = escalating(vec![
            escalation("test-weakening/assertion-removed", 1),
            escalation("test-weakening/deleted-file", 2),
        ]);
        let m = p.match_change(&paths(&["docs/a.md"]));
        let found = [
            weakened(0, Rule::AssertionRemoved, Some("docs/tests/a.rs"), 2),
            weakened(1, Rule::DeletedFile, Some("docs/tests/b.rs"), 0),
        ];
        let m = p.escalate(m, &found);
        assert_eq!((m.class, m.source), (2, RiskSource::Escalated));
        assert_eq!(m.matched_by.len(), 1);
        assert_eq!(m.matched_by[0].path, "docs/tests/b.rs");
        assert_eq!(m.matched_by[0].line, None);
    }

    #[test]
    fn no_finding_leaves_the_match_alone() {
        let p = escalating(vec![escalation("test-weakening", 2)]);
        let m = p.match_change(&paths(&["docs/a.md"]));
        assert_eq!(p.escalate(m.clone(), &[]), m);
    }
}
