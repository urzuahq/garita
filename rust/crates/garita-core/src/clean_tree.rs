//! The `clean-tree` builtin: the working files must be the tree being judged (RFC-1 §10).

pub const BUILTIN: &str = "clean-tree";

/// The rule of every path whose working copy is not the tree's.
pub const DIRTY: &str = "clean-tree/dirty";

/// How a working path differs from the tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    Modified,
    Deleted,
    TypeChanged,
    Untracked,
    /// An ignore or attributes file the tree does not hold, which `git status` lists as ignored.
    IgnoredControl,
    /// An ignore or attributes file on disk that neither the tree holds nor `git status` lists.
    UnlistedControl,
    /// Any other state git reports, such as an unmerged path.
    Other(u8),
}

impl How {
    pub fn describe(self) -> String {
        match self {
            How::Modified => "is modified in the working tree".into(),
            How::Deleted => "is deleted from the working tree".into(),
            How::TypeChanged => "changed type in the working tree".into(),
            How::Untracked => "is untracked and not ignored".into(),
            How::IgnoredControl => "is a `.gitignore` or `.gitattributes` the tree does not hold, and an ignore rule hides it from a plain `git status`".into(),
            How::UnlistedControl => "is a `.gitignore` or `.gitattributes` found on disk that the tree does not hold and `git status` does not list".into(),
            How::Other(code) => format!(
                "differs from the tree (git status `{}`)",
                char::from(code).escape_default()
            ),
        }
    }
}

/// A working path that is not as the tree holds it, as git's bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unclean {
    pub path: Vec<u8>,
    pub how: How,
}

/// One record of `git status --porcelain=v1 -z`: its two status letters and its path.
type Record<'a> = (u8, u8, &'a [u8]);

/// Each record of `git status --porcelain=v1 -z`, with a rename's source consumed. Output that
/// is not porcelain is an error.
fn records(status: &[u8]) -> Result<Vec<Record<'_>>, String> {
    let mut fields = status.split(|b| *b == 0);
    let mut found = Vec::new();
    while let Some(record) = fields.next() {
        if record.is_empty() {
            continue;
        }
        let (Some(&x), Some(&y), Some(b' '), Some(path)) = (
            record.first(),
            record.get(1),
            record.get(2),
            record.get(3..).filter(|p| !p.is_empty()),
        ) else {
            return Err(format!(
                "git status printed a line garita cannot read: {:?}",
                String::from_utf8_lossy(record)
            ));
        };
        if matches!(x, b'R' | b'C') && fields.next().is_none() {
            return Err("git status named a rename without its source".into());
        }
        found.push((x, y, path));
    }
    Ok(found)
}

/// Every path `git status --porcelain=v1 -z` lists, clean or not, ignored ones included.
pub fn listed(status: &[u8]) -> Result<Vec<Vec<u8>>, String> {
    Ok(records(status)?
        .into_iter()
        .map(|(_, _, path)| path.to_vec())
        .collect())
}

/// The paths `git status --porcelain=v1 -z` reports as differing between the index and the
/// working files, when the index holds the tree being judged; the index-against-HEAD column is
/// not read. Output that is not porcelain is an error, never an empty list.
pub fn unclean(status: &[u8]) -> Result<Vec<Unclean>, String> {
    let mut found = Vec::new();
    for (_, y, path) in records(status)? {
        let how = match y {
            b' ' => continue,
            b'!' if is_control(path) => How::IgnoredControl,
            b'!' => continue,
            b'M' => How::Modified,
            b'D' => How::Deleted,
            b'T' => How::TypeChanged,
            b'?' => How::Untracked,
            other => How::Other(other),
        };
        found.push(Unclean {
            path: path.to_vec(),
            how,
        });
    }
    Ok(found)
}

/// The oldest git whose `GIT_ATTR_SOURCE` lets the tree alone decide the attributes.
const OLDEST: (u32, u32) = (2, 41);

/// Whether a working path is a `.gitignore` or `.gitattributes` in any ASCII case, since a
/// filesystem that folds case hands git one when it opens the other.
pub fn is_control(path: &[u8]) -> bool {
    let name = path.rsplit(|b| *b == b'/').next().unwrap_or(path);
    CONTROL
        .iter()
        .any(|c| name.eq_ignore_ascii_case(c.as_bytes()))
}

/// The files in a directory that decide what git ignores there and how it reads its files.
pub const CONTROL: [&str; 2] = [".gitignore", ".gitattributes"];

/// `Ok` when `git --version` printed a git that can judge a clean tree, else why not.
pub fn git_supported(version: &str) -> Result<(), String> {
    let number = version.trim().strip_prefix("git version ").unwrap_or("");
    let mut parts = number.split(|c: char| !c.is_ascii_digit());
    let major = parts.next().and_then(|p| p.parse::<u32>().ok());
    let minor = parts.next().and_then(|p| p.parse::<u32>().ok());
    match major.zip(minor) {
        Some(found) if found >= OLDEST => Ok(()),
        _ => Err(format!(
            "clean-tree needs git {}.{} or later, which reads attributes from the tree alone, and this is `{}`",
            OLDEST.0,
            OLDEST.1,
            version.trim()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(path: &[u8], how: How) -> Unclean {
        Unclean {
            path: path.to_vec(),
            how,
        }
    }

    #[test]
    fn only_the_working_column_and_untracked_paths_are_unclean() {
        let status = b"M  staged.txt\0 M edited.txt\0 D gone.txt\0?? new\xff.txt\0MT link\0";
        assert_eq!(
            unclean(status).unwrap(),
            [
                one(b"edited.txt", How::Modified),
                one(b"gone.txt", How::Deleted),
                one(b"new\xff.txt", How::Untracked),
                one(b"link", How::TypeChanged),
            ]
        );
    }

    #[test]
    fn a_rename_consumes_its_source_and_an_unmerged_path_is_unclean() {
        let status = b"R  to.txt\0from.txt\0UU both.txt\0";
        assert_eq!(
            unclean(status).unwrap(),
            [one(b"both.txt", How::Other(b'U'))]
        );
    }

    #[test]
    fn output_that_is_not_porcelain_is_an_error() {
        assert!(unclean(b"fatal: something\0").is_err());
        assert!(unclean(b" M\0").is_err());
        assert!(unclean(b"R  to.txt").is_err());
        assert_eq!(unclean(b"").unwrap(), []);
    }
}
