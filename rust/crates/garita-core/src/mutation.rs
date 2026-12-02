//! The deliberate bugs a broken twin runs the real code with (RFC-10 §4).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mutation {
    None,
    /// `match_path` keeps the first matching rule instead of the highest.
    FirstRule,
    /// `match_path` skips the protected lookup.
    SkipProtected,
    /// A class left unclosed at the end of the pattern indexes past it.
    UnclosedClass,
}
