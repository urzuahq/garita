//! CODEOWNERS read as GitHub reads it (RFC-11 §3): the last matching line wins, a line with no
//! owners removes ownership, matching is case-sensitive, and there are no `[ ]` ranges, no `!`
//! negation and no escaped `#`.

/// Where GitHub looks for the file, in the order it prefers them.
pub const LOCATIONS: [&str; 3] = [".github/CODEOWNERS", "CODEOWNERS", "docs/CODEOWNERS"];

/// The size above which GitHub ignores the file.
pub const MAX_BYTES: usize = 3 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub number: u64,
    pub pattern: String,
    pub owners: Vec<String>,
    /// Why the forge ignores it, so it matches nothing.
    pub ignored: Option<String>,
    globs: Vec<String>,
}

impl Line {
    fn live(&self) -> bool {
        self.ignored.is_none()
    }

    fn owned(&self) -> bool {
        self.live() && !self.owners.is_empty()
    }

    pub fn matches(&self, path: &str) -> bool {
        self.live() && self.globs.iter().any(|g| glob_matches(g, path))
    }

    fn same_owners(&self, other: &Line) -> bool {
        let fold = |l: &Line| {
            let mut o: Vec<String> = l.owners.iter().map(|s| s.to_lowercase()).collect();
            o.sort();
            o
        };
        fold(self) == fold(other)
    }

    fn universal(&self) -> bool {
        self.live() && universal(&self.globs)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Codeowners {
    pub lines: Vec<Line>,
}

impl Codeowners {
    /// `errors` are the line numbers the forge's errors endpoint reports, which it ignores.
    pub fn parse(text: &str, errors: &[(u64, String)]) -> Self {
        let mut lines = Vec::new();
        for (i, raw) in text.lines().enumerate() {
            let number = u64::try_from(i + 1).unwrap_or(u64::MAX);
            let trimmed = raw.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let mut tokens = trimmed.split_whitespace();
            let pattern = tokens.next().unwrap_or_default().to_string();
            let owners: Vec<String> = tokens
                .take_while(|t| !t.starts_with('#'))
                .map(str::to_string)
                .collect();
            let ignored = errors
                .iter()
                .find(|(n, _)| *n == number)
                .map(|(_, why)| format!("the forge reports an error on it: {why}"))
                .or_else(|| unsupported(&pattern).map(str::to_string));
            let globs = if ignored.is_some() {
                Vec::new()
            } else {
                globs(&pattern)
            };
            lines.push(Line {
                number,
                pattern,
                owners,
                ignored,
                globs,
            });
        }
        Self { lines }
    }

    /// The line that decides `path`: the last one that matches it.
    pub fn deciding(&self, path: &str) -> Option<&Line> {
        self.lines.iter().rev().find(|l| l.matches(path))
    }

    pub fn owns(&self, path: &str) -> bool {
        self.deciding(path).is_some_and(|l| !l.owners.is_empty())
    }

    /// Why `pattern` is not covered, or `None` when an owned line covers it and no later line
    /// with other owners may take a path it matches.
    pub fn gap(&self, pattern: &str) -> Option<String> {
        self.gap_where(|l| covers(&l.globs, pattern), |g| !disjoint(g, pattern))
            .map(|why| why.unwrap_or_else(|| format!("no owned line covers `{pattern}`")))
    }

    /// The same for the paths no `match` rule names: an owned `*` line must cover them, and a
    /// later line counts only where `named` does not cover it.
    pub fn default_gap(&self, named: &[String]) -> Option<String> {
        self.gap_where(Line::universal, |g| !named.iter().any(|n| covers_one(n, g)))
            .map(|why| why.unwrap_or_else(|| "no owned `*` line covers them".to_string()))
    }

    fn gap_where(
        &self,
        covering: impl Fn(&Line) -> bool,
        may_take: impl Fn(&str) -> bool,
    ) -> Option<Option<String>> {
        let mut blocked = None;
        for (i, line) in self.lines.iter().enumerate().rev() {
            if !line.owned() || !covering(line) {
                continue;
            }
            let later = self.lines[i + 1..].iter().find(|l| {
                l.live()
                    && !(l.owned() && l.same_owners(line))
                    && l.globs.iter().any(|g| may_take(g))
            });
            match later {
                None => return None,
                Some(l) if blocked.is_none() => {
                    let whose = if l.owners.is_empty() {
                        "no owners"
                    } else {
                        "other owners"
                    };
                    blocked = Some(format!(
                        "line {} (`{}`) covers it, and the later line {} (`{}`), with {whose}, may take paths it matches",
                        line.number, line.pattern, l.number, l.pattern
                    ));
                }
                Some(_) => {}
            }
        }
        Some(blocked)
    }

    /// The owned lines that decide some of `paths` for which `needs` is false, each with
    /// how many it decides that way and the first.
    pub fn drifting<'a>(
        &self,
        paths: &'a [String],
        needs: impl Fn(&str) -> bool,
    ) -> Vec<(&Line, usize, &'a str)> {
        let mut out: Vec<(&Line, usize, &'a str)> = Vec::new();
        for path in paths {
            let Some(line) = self.deciding(path).filter(|l| l.owned()) else {
                continue;
            };
            if needs(path) {
                continue;
            }
            match out.iter_mut().find(|(l, _, _)| l.number == line.number) {
                Some(hit) => hit.1 += 1,
                None => out.push((line, 1, path)),
            }
        }
        out.sort_by_key(|(l, _, _)| l.number);
        out
    }
}

fn unsupported(pattern: &str) -> Option<&'static str> {
    if pattern.starts_with('!') {
        Some("`!` negation is not supported")
    } else if pattern.contains('[') || pattern.contains(']') {
        Some("`[ ]` ranges are not supported")
    } else if pattern.contains('\\') {
        Some("escapes, such as `\\#`, are not supported")
    } else if pattern.trim_matches('/').is_empty() {
        Some("the pattern names no path")
    } else {
        None
    }
}

/// A line's pattern as anchored globs: one for the path it names, one for what lies under it.
fn globs(pattern: &str) -> Vec<String> {
    let dir_only = pattern.ends_with('/');
    let body = pattern.trim_end_matches('/');
    let anchored = body.starts_with('/') || body.contains('/');
    let body = body.trim_start_matches('/');
    let base = if anchored {
        body.to_string()
    } else {
        format!("**/{body}")
    };
    if dir_only {
        vec![format!("{base}/**")]
    } else {
        vec![base.clone(), format!("{base}/**")]
    }
}

fn universal(globs: &[String]) -> bool {
    let has = |g: &str| globs.iter().any(|x| x == g);
    has("**") || has("**/*") || has("**/**") || (has("*") && has("*/**"))
}

/// Whether any of `outer` matches every path `inner` may match, decided from the text alone; a
/// pair it cannot decide is not covered.
pub fn covers(outer: &[String], inner: &str) -> bool {
    universal(outer) || outer.iter().any(|o| covers_one(o, inner))
}

fn covers_one(outer: &str, inner: &str) -> bool {
    if outer == inner || universal(&[outer.to_string()]) {
        return true;
    }
    if let Some(dir) = outer.strip_suffix("/**") {
        let dir = dir.strip_prefix("**/").unwrap_or(dir);
        if is_literal(dir) && inner.starts_with(&format!("{dir}/")) {
            return true;
        }
    }
    outer.strip_prefix("**/").is_some_and(|rest| {
        rest == inner || (!rest.contains('/') && inner.rsplit('/').next() == Some(rest))
    })
}

/// Whether no path matches both, decided from their literal prefixes; a pair it cannot decide
/// is not disjoint.
pub fn disjoint(a: &str, b: &str) -> bool {
    let (pa, pb) = (literal_prefix(a), literal_prefix(b));
    !(pa.starts_with(pb) || pb.starts_with(pa))
}

fn literal_prefix(glob: &str) -> &str {
    let end = glob.find(['*', '?', '[', '{', '\\']).unwrap_or(glob.len());
    &glob[..end]
}

fn is_literal(text: &str) -> bool {
    literal_prefix(text).len() == text.len()
}

/// `*` and `?` within a segment, `**` across segments (a trailing one needs one or more), all
/// else literal and case-sensitive.
pub fn glob_matches(glob: &str, path: &str) -> bool {
    let pattern: Vec<&str> = glob.split('/').collect();
    let path: Vec<&str> = path.split('/').collect();
    segments(&pattern, &path)
}

fn segments(pattern: &[&str], path: &[&str]) -> bool {
    match pattern.split_first() {
        None => path.is_empty(),
        Some((&"**", [])) => !path.is_empty(),
        Some((&"**", rest)) => (0..=path.len()).any(|skip| segments(rest, &path[skip..])),
        Some((seg, rest)) => match path.split_first() {
            Some((name, more)) => segment(seg.as_bytes(), name.as_bytes()) && segments(rest, more),
            None => false,
        },
    }
}

fn segment(pattern: &[u8], name: &[u8]) -> bool {
    match pattern.split_first() {
        None => name.is_empty(),
        Some((b'*', rest)) => (0..=name.len()).any(|skip| segment(rest, &name[skip..])),
        Some((b'?', rest)) => !name.is_empty() && segment(rest, &name[1..]),
        Some((c, rest)) => name.first() == Some(c) && segment(rest, &name[1..]),
    }
}
