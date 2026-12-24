---
Stable-Id: 01MAD9WD8GRKM92TZBAMNDPWZ1
Status: Fixed
Found-in: review of #138
Realized-by: code:rust/crates/garita-io/src/git.rs, test:rust/crates/garita-io/tests/engine/globbed_no_files.rs, test:rust/crates/garita-io/tests/engine/required_no_input.rs, test:rust/crates/garita-io/tests/engine/needs_person.rs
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

- Fix: in the trigger scope, a type change counts as removed, as a deletion does. `needs-person` still judges it as an edit of the path. It is not added to `files`: RFC-3 §3 (decision 411) says a change of file type gives a check no input, so that a required check stays unmet.
- Moved from GitHub issue #139 (decision 4455: work is tracked as records, not issues).

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2026-12-21 | Filed, `Status: Open`, from issue #139. **Why:** decision 4455. | structural |
> | 2026-12-23 | `Status: Fixed`. A check with `globs` and no `{files}` now runs on a type change. A check with `{files}` still is not given the path, which is RFC-3's rule and not a defect; a test with a passing tool now holds it, since the existing ones used a tool that always fails. | evidence |
