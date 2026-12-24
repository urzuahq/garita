---
Stable-Id: 01MAD9WDS2RKEY7Y56Z5NDX682
Status: Fixed
Found-in: review of #129 (predates it)
Realized-by: code:rust/crates/garita-io/src/engine/scope.rs, test:rust/crates/garita-io/tests/engine/scopes.rs
---
# 7 — A stale origin/HEAD can be ci's fallback base

## What was wrong

`refs/remotes/origin/HEAD` is the first fallback base when no `--base` is given (RFC-1's base list; `Candidate::new("origin/HEAD", …)` in `rust/crates/garita-io/src/engine/scope.rs`). If it still points at a renamed default branch, for example `origin/master` after a move to `main`, a `ci` run with no `--base` measures the change against that stale branch and its older policy. CI that passes `--base origin/<target>` is unaffected.

## Why nothing caught it

RFC-1's base order assumes `origin/HEAD` follows the remote's default branch; git does not update it on fetch, and no test renames the default branch.

## References

- Fix: a `ci` run with no `--base` stops and asks for one when `origin/main` and `origin/master` name different commits, unless `origin/HEAD` names a third branch (decision 5077; RFC-1 §3). The base order itself is unchanged, and so are the other triggers.
- Moved from GitHub issue #132 (decision 4455: work is tracked as records, not issues).

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2026-12-21 | Filed, `Status: Open`, from issue #132. **Why:** decision 4455. | structural |
> | 2026-12-24 | `Status: Fixed`, as decision 5077 chose. When the two branches name the same commit the run goes on, since either gives the same base. | evidence |
