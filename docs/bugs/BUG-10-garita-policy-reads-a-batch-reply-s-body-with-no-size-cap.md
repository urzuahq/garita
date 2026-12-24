---
Stable-Id: 01MAD9WF5R9NP04S2F2RW2R7W6
Status: Fixed
Found-in: independent review of #110
Realized-by: code:rust/crates/garita-io/src/git/objects.rs, code:rust/crates/garita-io/src/git/tree.rs, code:rust/crates/garita-io/src/git.rs, code:rust/crates/garita-io/src/engine/policy.rs, test:rust/crates/garita-io/tests/engine/policy.rs, test:rust/crates/garita-io/tests/git.rs
---
# 10 — garita policy reads a batch reply's body with no size cap

## What was wrong

A forged object in the session-writable store that decompresses to gigabytes is read into memory with no limit. This happens in the merge-base walk (#110) and in `run_until_fed` (`rust/crates/garita-io/src/git.rs`, `read_to_end`). The deadline stops the read and kills git, so the query still fails closed, but memory can spike first.

## Why nothing caught it

The batch reader trusts the size in git's reply header; nothing tests an oversized object.

## References

- Fix: git's size line is checked before the body is held, and git is killed when it is over: 16 MiB for a commit or tree, 1 MiB for the policy. Past either, the policy counts as broken, so every path needs a person (RFC-12 §1).
- `git::show_file`, which `garita risk`, `doctor` and `needs-person` use to read the policy, has the same 1 MiB limit. Each already treated a policy it could not read as needing a person or as an error.
- Moved from GitHub issue #111 (decision 4455: work is tracked as records, not issues).

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2026-12-21 | Filed, `Status: Open`, from issue #111. **Why:** decision 4455. | structural |
> | 2026-12-23 | `Status: Fixed`. `garita policy` on a real 1.5 GB policy blob peaked at 3003 MB before and 4 MB after. The query did not always fail closed, as this record said: when an object claimed more bytes than it held, git failed, and the policy counted as not read, which allows. It is now refused. | evidence |
