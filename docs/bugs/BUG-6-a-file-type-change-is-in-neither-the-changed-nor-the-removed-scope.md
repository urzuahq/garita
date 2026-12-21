---
Stable-Id: 01MAD9WD8GRKM92TZBAMNDPWZ1
Status: Open
Found-in: review of #138
---
# 6 — A file-type change is in neither the changed nor the removed scope

## What was wrong

The trigger scope reads `--diff-filter=ACMR` into `files` and `D` into `removed` (`rust/crates/garita-io/src/git.rs`, read by `rust/crates/garita-io/src/engine/scope.rs`). A change that only turns a tracked file into a symlink, or the reverse (git status `T`), lands in neither list.

- A check with `{files}` is not given that path.
- Since #138, a check with `globs` and no `{files}` can be skipped with `no-input` when the only matching change is a type change.

A required check stays unmet because the class's touched set holds the path (RFC-3 §3, decision 411), so this fails closed for required checks. A check that no class requires does not.

## Why nothing caught it

No test makes a change whose only effect is a type change; the diff filters were written for content changes.

## References

- Fix to weigh: add `T` to `removed`, or to `files` for checks that can read symlinks. Each choice changes what other checks are given, so every adapter needs a look.
- Moved from GitHub issue #139 (decision 4455: work is tracked as records, not issues).

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2026-12-21 | Filed, `Status: Open`, from issue #139. **Why:** decision 4455. | structural |
