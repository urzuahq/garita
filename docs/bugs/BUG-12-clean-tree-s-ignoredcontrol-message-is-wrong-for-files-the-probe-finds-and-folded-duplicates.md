---
Stable-Id: 01MAD9WG3KEWNP4P04DN79YZBM
Status: Fixed
Found-in: review of #76 (head 7fe9377)
Realized-by: code:rust/crates/garita-core/src/clean_tree.rs, code:rust/crates/garita-io/src/engine/builtin/clean_tree.rs, test:rust/crates/garita-core/tests/clean_tree.rs, test:rust/crates/garita-io/tests/engine/builtins.rs
---
# 12 — clean-tree's IgnoredControl message is wrong for files the probe finds, and folded duplicates

## What was wrong

Low-severity; the check still fails as it should.

1. **The message is wrong for files the probe finds.** `IgnoredControl` (`rust/crates/garita-core/src/clean_tree.rs`) says the file is one "which git reads to decide what to ignore; git ignores this file itself". That is false for a `target/.gitignore` inside an ignored directory, which git neither reads nor ignores itself, and for any `.gitattributes`, which git never reads, since attributes come from `GIT_ATTR_SOURCE`. An agent acting on the message gets the wrong reason. Word it per source: listed by status, or found on disk and not held by the tree.
2. **One file can produce two findings.** De-duplication in `rust/crates/garita-io/src/engine/builtin/clean_tree.rs` compares bytes exactly, so on a case-folding filesystem `src/.GITIGNORE` and `src/.gitignore` are reported twice.
3. **Note on `not-run` (behaviour before #76).** A check that runs `chmod 000` on a tracked directory makes clean-tree `not-run` with `blocking=false`, before and after #76. Decide whether `not-run` should block here.

## Why nothing caught it

The message was written for files `git status` lists; the `lstat` probe added in #76 finds others, and no test runs on a folding filesystem.

## References

- #76.
- Moved from GitHub issue #79 (decision 4455: work is tracked as records, not issues).

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2026-12-21 | Filed, `Status: Open`, from issue #79. **Why:** decision 4455. | structural |
> | 2026-12-23 | `Status: Fixed`. The message says how the file was found, by `git status` or on disk, and two names of one file give one finding, matched by device and inode. **The `not-run` question:** no change. `blocking` is false, but the run exits 2, and a class that requires the check is not met. | evidence |
