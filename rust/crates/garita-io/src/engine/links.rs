//! The symbolic links and submodules a change makes, which a path alone does not show. A tool reads
//! what is behind one under its own path, so a link to a folder puts files at paths no policy
//! judged, and so does a submodule. Nothing behind them is listed: a person reads where they lead.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::time::{Duration, Instant};

use garita_core::ObjectId;

use crate::git::{self, GitError};

const DEADLINE: Duration = Duration::from_secs(60);

const TARGET_MAX: u64 = 1024 * 1024;

const LINK: &str = "120000";

const SUBMODULE: &str = "160000";

/// A tree's entries by path, each with its mode and object.
type Tree = HashMap<Vec<u8>, (String, String)>;

/// An entry whose path holds more than the path shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Opened {
    pub path: String,
    pub submodule: bool,
}

/// Each link that does not lead in one step to a file of the repository, when the change added or
/// retargeted it, or took away the file it led to, and each submodule it added or moved to another
/// commit. Read as merging the head, or the index when `staged`, into `tip` would leave them, so a
/// branch cut before the target changed is judged by what the merge holds. One that `tip` already
/// has as it is, or `merge_base` when there is no tip, is left alone.
pub(super) fn unread(
    root: &Path,
    merge_base: &ObjectId,
    tip: Option<&ObjectId>,
    staged: bool,
) -> Result<Vec<Opened>, GitError> {
    let deadline = Instant::now() + DEADLINE;
    let tree = if staged {
        git::tree_of_index(root)?
    } else {
        git::tree_of_commit(root, "HEAD")?
    };
    let mut head = entries(root, &tree, deadline)?;
    let at =
        |commit: &ObjectId| entries(root, &git::tree_of_commit(root, commit.as_str())?, deadline);
    let mut base = at(merge_base)?;
    if let Some(tip) = tip.filter(|tip| *tip != merge_base) {
        let tip = at(tip)?;
        head = merged(&base, head, &tip);
        base = tip;
    }
    let links: BTreeMap<&Vec<u8>, &String> = head
        .iter()
        .filter(|(_, (mode, _))| mode == LINK)
        .map(|(path, (_, oid))| (path, oid))
        .collect();
    let same = |path: &Vec<u8>, entry: &(String, String)| base.get(path) == Some(entry);
    let mut opened: Vec<Opened> = head
        .iter()
        .filter(|(path, entry)| entry.0 == SUBMODULE && !same(path, entry))
        .map(|(path, _)| Opened::new(path, true))
        .collect();
    let oids: Vec<&str> = links.values().map(|o| o.as_str()).collect();
    let mut targets: Vec<Vec<u8>> = Vec::with_capacity(oids.len());
    git::cat_blobs(root, &oids, TARGET_MAX, deadline, &mut |_, bytes| {
        targets.push(bytes.to_vec());
        Ok(())
    })?;
    let away = links
        .into_iter()
        .zip(targets)
        .filter(|((path, _), target)| !leads_to_file(&head, path, target))
        .filter(|((path, oid), target)| {
            let unchanged = same(path, &(LINK.to_string(), (*oid).clone()));
            !unchanged || leads_to_file(&base, path, target)
        });
    opened.extend(away.map(|((path, _), _)| Opened::new(path, false)));
    opened.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(opened)
}

impl Opened {
    fn new(path: &[u8], submodule: bool) -> Self {
        Self {
            path: String::from_utf8_lossy(path).into_owned(),
            submodule,
        }
    }
}

/// What merging `head` into `tip` holds, entry by entry: the side that differs from `base`.
fn merged(base: &Tree, mut head: Tree, tip: &Tree) -> Tree {
    head.retain(|path, entry| base.get(path) != Some(entry) || tip.contains_key(path));
    for (path, entry) in tip {
        if head.get(path) == base.get(path) {
            head.insert(path.clone(), entry.clone());
        }
    }
    head
}

fn entries(root: &Path, tree: &ObjectId, deadline: Instant) -> Result<Tree, GitError> {
    Ok(git::ls_modes(root, tree, deadline)?
        .into_iter()
        .map(|(mode, oid, path)| (path, (mode, oid)))
        .collect())
}

fn leads_to_file(tree: &Tree, link: &[u8], target: &[u8]) -> bool {
    one_step(link, target)
        .and_then(|path| tree.get(path.as_bytes()))
        .is_some_and(|(mode, _)| mode.starts_with("100"))
}

/// The path `target` names from `link`'s folder, when it is written plainly: relative, `..` only
/// at its start and never above the root, and no character a system may read another way.
fn one_step(link: &[u8], target: &[u8]) -> Option<String> {
    let (link, target) = (
        std::str::from_utf8(link).ok()?,
        std::str::from_utf8(target).ok()?,
    );
    let odd = |c: char| c == '\\' || c.is_control();
    if link.contains(odd) || target.contains(odd) {
        return None;
    }
    let mut parts: Vec<&str> = link.split('/').collect();
    parts.pop();
    let mut climbing = true;
    for part in target.split('/') {
        match part {
            "" => return None,
            "." => {}
            ".." if climbing => {
                parts.pop()?;
            }
            ".." => return None,
            name => {
                climbing = false;
                parts.push(name);
            }
        }
    }
    Some(parts.join("/"))
}

#[cfg(test)]
mod tests {
    use super::one_step;

    #[test]
    fn only_a_plain_relative_target_is_one_step() {
        let step = |link: &str, target: &str| one_step(link.as_bytes(), target.as_bytes());
        assert_eq!(step("docs/j.md", "i.md").as_deref(), Some("docs/i.md"));
        assert_eq!(step("a/b/c", "./../../x/y").as_deref(), Some("x/y"));
        assert_eq!(step("CLAUDE.md", "AGENTS.md").as_deref(), Some("AGENTS.md"));
        for (link, target) in [
            ("a/b", ""),
            ("a/b", "/etc/passwd"),
            ("a/b", "../../r/x"),
            ("a/b", "x/../y"),
            ("a/b", "x/"),
            ("a/b", "x//y"),
            ("a/b", "x\\y"),
            ("a\\b", "y"),
            ("a/b", "x\n"),
        ] {
            assert_eq!(step(link, target), None, "{link} -> {target}");
        }
        assert_eq!(one_step(b"a/\xff", b"x"), None);
        assert_eq!(one_step(b"a/b", b"\xff"), None);
    }
}
