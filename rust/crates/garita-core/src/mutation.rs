//! The deliberate bugs a broken twin runs the real code with (RFC-10 §4).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mutation {
    None,
    /// `match_path` keeps the first matching rule instead of the highest.
    FirstRule,
    /// `match_path` skips the protected lookup.
    SkipProtected,
    /// `match_change` keeps the folded match alone, dropping the exact one.
    FoldedOnly,
    /// `match_change` keeps the exact match alone, dropping the folded one.
    ExactOnly,
    /// A class left unclosed at the end of the pattern indexes past it.
    UnclosedClass,
    /// `combine` intersects the two sides' globs instead of joining them.
    IntersectGlobs,
    /// `route` gives a check the paths RFC-12 rows 1 to 3 refused.
    RouteRefusedPaths,
    /// `decide` counts a cause about the whole call against no path.
    SkipCallCauses,
}
