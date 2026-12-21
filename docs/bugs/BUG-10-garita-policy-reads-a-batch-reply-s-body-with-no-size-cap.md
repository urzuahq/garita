---
Stable-Id: 01MAD9WF5R9NP04S2F2RW2R7W6
Status: Open
Found-in: independent review of #110
---
# 10 — garita policy reads a batch reply's body with no size cap

## What was wrong

A forged object in the session-writable store that decompresses to gigabytes is read into memory with no limit. This happens in the merge-base walk (#110) and in `run_until_fed` (`rust/crates/garita-io/src/git.rs`, `read_to_end`). The deadline stops the read and kills git, so the query still fails closed, but memory can spike first.

## Why nothing caught it

The batch reader trusts the size in git's reply header; nothing tests an oversized object.

## References

- Fix: refuse a `commit` or `tree` reply whose header size is above a few MiB, and a `config.yaml` blob above the config size limit, before reading the body.
- Moved from GitHub issue #111 (decision 4455: work is tracked as records, not issues).

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2026-12-21 | Filed, `Status: Open`, from issue #111. **Why:** decision 4455. | structural |
