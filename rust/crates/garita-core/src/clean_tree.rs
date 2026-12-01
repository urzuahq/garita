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

/// The paths `git status --porcelain=v1 -z` reports as differing between the index and the
/// working files, when the index holds the tree being judged; the index-against-HEAD column is
/// not read. Output that is not porcelain is an error, never an empty list.
pub fn unclean(status: &[u8]) -> Result<Vec<Unclean>, String> {
    let mut records = status.split(|b| *b == 0);
    let mut found = Vec::new();
    while let Some(record) = records.next() {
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
        if matches!(x, b'R' | b'C') && records.next().is_none() {
            return Err("git status named a rename without its source".into());
        }
        let how = match y {
            b' ' => continue,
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
