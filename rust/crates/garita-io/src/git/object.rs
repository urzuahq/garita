//! Objects read one at a time and checked against the id that named them, since the object
//! store is writable by whoever runs in the work tree and git does not check a blob's or a
//! subtree's hash on read.

use sha1::{Digest, Sha1};
use sha2::Sha256;

use super::GitError;

const TREE_MODE: &[u8] = b"40000";
const GITLINK_MODE: &[u8] = b"160000";
const FILE_MODES: [&[u8]; 2] = [b"100644", b"100755"];

/// Hashes `"<kind> <len>\0<body>"` as the object id of a repository with `format`.
pub fn hash(format: &str, kind: &str, body: &[u8]) -> Result<String, GitError> {
    let header = format!("{kind} {}\0", body.len());
    let digest = match format {
        "sha1" => {
            let mut h = Sha1::new();
            h.update(header.as_bytes());
            h.update(body);
            h.finalize().to_vec()
        }
        "sha256" => {
            let mut h = Sha256::new();
            h.update(header.as_bytes());
            h.update(body);
            h.finalize().to_vec()
        }
        other => return Err(unexpected("object format", format!("`{other}` is unknown"))),
    };
    Ok(hex(&digest))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn unexpected(args: &str, output: String) -> GitError {
    GitError::Unexpected {
        args: args.to_string(),
        output,
    }
}

/// Splits `cat-file --batch` output for one object into its kind and body.
pub fn parse_batch(oid: &str, out: &[u8]) -> Result<(String, Vec<u8>), GitError> {
    let fail = |why: &str| unexpected("cat-file --batch", format!("{oid}: {why}"));
    let newline = out
        .iter()
        .position(|b| *b == b'\n')
        .ok_or_else(|| fail("no header"))?;
    let header = std::str::from_utf8(&out[..newline]).map_err(|_| fail("header is not UTF-8"))?;
    let mut fields = header.split(' ');
    let (Some(named), Some(kind), Some(size), None) =
        (fields.next(), fields.next(), fields.next(), fields.next())
    else {
        return Err(fail("missing"));
    };
    let size: usize = size.parse().map_err(|_| fail("size is not a number"))?;
    let body = out
        .get(newline + 1..newline + 1 + size)
        .ok_or_else(|| fail("body is short"))?;
    if named != oid || out.len() != newline + 2 + size || out.last() != Some(&b'\n') {
        return Err(fail("output is not one object"));
    }
    Ok((kind.to_string(), body.to_vec()))
}

/// The tree a commit's body names.
pub fn commit_tree(oid: &str, body: &[u8]) -> Result<String, GitError> {
    body.strip_prefix(b"tree ")
        .and_then(|rest| rest.split(|b| *b == b'\n').next())
        .and_then(|id| std::str::from_utf8(id).ok())
        .filter(|id| id.len() == oid.len())
        .map(str::to_string)
        .ok_or_else(|| unexpected("cat-file", format!("commit {oid} names no tree")))
}

/// The parents a commit's body names, read from its header.
pub fn commit_parents(oid: &str, body: &[u8]) -> Result<Vec<String>, GitError> {
    let header = body
        .split(|b| *b == b'\n')
        .take_while(|line| !line.is_empty());
    let mut parents = Vec::new();
    for line in header {
        let Some(id) = line.strip_prefix(b"parent ") else {
            continue;
        };
        let id = std::str::from_utf8(id)
            .ok()
            .filter(|id| {
                id.len() == oid.len()
                    && id
                        .bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            })
            .ok_or_else(|| {
                unexpected("cat-file", format!("commit {oid} names a malformed parent"))
            })?;
        parents.push(id.to_string());
    }
    Ok(parents)
}

/// What a tree holds under one name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    Tree(String),
    File(String),
    Gitlink,
    Other,
}

/// The entry named `name` in a tree's body; a malformed body or a name held twice is an error.
pub fn tree_entry(oid: &str, body: &[u8], name: &str) -> Result<Option<Entry>, GitError> {
    let fail = || unexpected("cat-file", format!("tree {oid} is malformed"));
    let width = oid.len() / 2;
    let mut rest = body;
    let mut found = None;
    while !rest.is_empty() {
        let space = rest.iter().position(|b| *b == b' ').ok_or_else(fail)?;
        let mode = &rest[..space];
        let after = &rest[space + 1..];
        let nul = after.iter().position(|b| *b == 0).ok_or_else(fail)?;
        let entry = &after[..nul];
        let id = after.get(nul + 1..nul + 1 + width).ok_or_else(fail)?;
        rest = &after[nul + 1 + width..];
        if entry != name.as_bytes() {
            continue;
        }
        if found.is_some() {
            return Err(unexpected(
                "cat-file",
                format!("tree {oid} holds `{name}` twice"),
            ));
        }
        let id = hex(id);
        found = Some(if mode == TREE_MODE {
            Entry::Tree(id)
        } else if FILE_MODES.contains(&mode) {
            Entry::File(id)
        } else if mode == GITLINK_MODE {
            Entry::Gitlink
        } else {
            Entry::Other
        });
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_the_empty_blob_in_both_formats() {
        assert_eq!(
            hash("sha1", "blob", b"").unwrap(),
            "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391"
        );
        assert_eq!(
            hash("sha256", "blob", b"").unwrap(),
            "473a0f4c3be8a93681a267e3b1e9a7dcda1185436fe141f7749120a303721813"
        );
    }

    #[test]
    fn a_batch_answer_for_a_missing_object_is_an_error() {
        let oid = "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391";
        assert!(parse_batch(oid, format!("{oid} missing\n").as_bytes()).is_err());
        let (kind, body) = parse_batch(oid, format!("{oid} blob 0\n\n").as_bytes()).unwrap();
        assert_eq!((kind.as_str(), body.len()), ("blob", 0));
    }

    #[test]
    fn a_commit_names_its_parents_and_refuses_a_malformed_one() {
        let oid = "a".repeat(40);
        let p1 = "b".repeat(40);
        let p2 = "c".repeat(40);
        let body = format!("tree {oid}\nparent {p1}\nparent {p2}\nauthor x\n\nparent {oid}\n");
        assert_eq!(commit_parents(&oid, body.as_bytes()).unwrap(), vec![p1, p2]);
        let bad = format!("tree {oid}\nparent {}\n\n", "B".repeat(40));
        assert!(commit_parents(&oid, bad.as_bytes()).is_err());
    }

    #[test]
    fn a_tree_holding_a_name_twice_is_an_error() {
        let oid = "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391";
        let mut body = Vec::new();
        for _ in 0..2 {
            body.extend_from_slice(b"100644 a\0");
            body.extend_from_slice(&[0; 20]);
        }
        assert!(tree_entry(oid, &body, "a").is_err());
        assert_eq!(
            tree_entry(oid, &body[..29], "a").unwrap(),
            Some(Entry::File("0".repeat(40)))
        );
        assert_eq!(tree_entry(oid, &body[..29], "b").unwrap(), None);
    }
}
