---
Stable-Id: 01MAD9WDS2RKEY7Y56Z5NDX682
Status: Open
Found-in: review of #129 (predates it)
---
# 7 — A stale origin/HEAD can be ci's fallback base

## What was wrong

`refs/remotes/origin/HEAD` is the first fallback base when no `--base` is given (RFC-1's base list; `Candidate::new("origin/HEAD", …)` in `rust/crates/garita-io/src/engine/scope.rs`). If it still points at a renamed default branch, for example `origin/master` after a move to `main`, a `ci` run with no `--base` measures the change against that stale branch and its older policy. CI that passes `--base origin/<target>` is unaffected.

## Why nothing caught it

RFC-1's base order assumes `origin/HEAD` follows the remote's default branch; git does not update it on fetch, and no test renames the default branch.

## References

- Options: try `origin/main` before `origin/HEAD`, or skip `origin/HEAD` when its target isn't the newest candidate. Either changes RFC-1's Accepted base order, so the maintainer decides.
- Moved from GitHub issue #132 (decision 4455: work is tracked as records, not issues).

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2026-12-21 | Filed, `Status: Open`, from issue #132. **Why:** decision 4455. | structural |
