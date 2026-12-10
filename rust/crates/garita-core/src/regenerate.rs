//! The `regenerated` builtin: a generated file must be what its generator writes from the tree (RFC-8).

use crate::glob;

pub const BUILTIN: &str = "regenerated";

/// The variables passed through to every generator when they are set (RFC-8 §3).
pub const PASSED: [&str; 7] = [
    "PATH",
    "LANG",
    "LC_ALL",
    "TZ",
    "TMPDIR",
    "RUSTUP_HOME",
    "RUSTUP_TOOLCHAIN",
];

/// The largest file a `regenerated` check reads, committed or written: GitHub's own file limit.
pub const MAX_FILE_BYTES: u64 = 100 * 1024 * 1024;

/// The variables garita sets itself, which `env` cannot pass through.
pub const SET: [&str; 2] = ["HOME", "GIT_CEILING_DIRECTORIES"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spec {
    /// The generator's argv, run with no shell from the extracted tree's root.
    pub generate: Vec<String>,
    /// Globs naming the generated files.
    pub paths: Vec<String>,
    /// Variable names passed through to the generator.
    pub env: Vec<String>,
}

impl Spec {
    pub fn generated(&self, path: &str) -> bool {
        glob::any_matches(&self.paths, path)
    }

    /// Whether `name` reaches the generator from garita's environment as it is.
    pub fn passes(&self, name: &str) -> bool {
        if name.starts_with("GIT_") || SET.contains(&name) {
            return false;
        }
        PASSED.contains(&name) || self.env.iter().any(|e| e == name)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    Differs,
    Missing,
    Extra,
    GeneratorFailed,
    SubmoduleSkipped,
    OutsidePaths,
    TooLarge,
}

impl Rule {
    pub fn id(self) -> &'static str {
        match self {
            Rule::Differs => "differs",
            Rule::Missing => "missing",
            Rule::Extra => "extra",
            Rule::GeneratorFailed => "generator-failed",
            Rule::SubmoduleSkipped => "submodule-skipped",
            Rule::OutsidePaths => "outside-paths",
            Rule::TooLarge => "too-large",
        }
    }

    /// The finding's rule, `regenerated/<id>`.
    pub fn rule_id(self) -> String {
        format!("{BUILTIN}/{}", self.id())
    }
}

/// Why `name` cannot be an `env` entry, when it cannot.
pub fn bad_env_name(name: &str) -> Option<&'static str> {
    if name.is_empty() {
        Some("a variable name cannot be empty")
    } else if name.contains(['=', '\0']) {
        Some("a variable name cannot hold `=` or a NUL")
    } else if name.starts_with("GIT_") {
        Some("a `GIT_*` variable never reaches the generator (RFC-8 §3), so `env` cannot name one")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(env: &[&str]) -> Spec {
        Spec {
            generate: vec!["true".into()],
            paths: vec!["gen/**".into()],
            env: env.iter().map(|e| (*e).to_string()).collect(),
        }
    }

    #[test]
    fn git_variables_and_the_ones_garita_sets_never_pass_whatever_env_says() {
        let s = spec(&["GIT_DIR", "HOME", "TOKEN"]);
        assert!(!s.passes("GIT_DIR"));
        assert!(!s.passes("GIT_INDEX_FILE"));
        assert!(!s.passes("HOME"));
        assert!(!s.passes("GIT_CEILING_DIRECTORIES"));
        assert!(s.passes("TOKEN"));
        assert!(s.passes("PATH"));
        assert!(!s.passes("SECRET"));
    }

    #[test]
    fn a_git_variable_cannot_be_an_env_entry() {
        assert!(bad_env_name("GIT_DIR").is_some());
        assert!(bad_env_name("GIT_").is_some());
        assert_eq!(bad_env_name("GITHUB_TOKEN"), None);
        assert_eq!(bad_env_name("git_dir"), None);
    }

    #[test]
    fn generated_paths_match_their_globs() {
        assert!(spec(&[]).generated("gen/a/b.txt"));
        assert!(!spec(&[]).generated("src/gen/a.txt"));
    }
}
