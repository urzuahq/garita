---
Stable-Id: 01M8RDE95WWDAMVQ61XWT85J8P
Status: Open
Found-in: post-merge review of #72
Realized-by:
---
# 3 — regenerated: low findings from RFC-8 phase 1 review

## What was wrong

The review of RFC-8 phase 1 found four low points. None is a bypass; each fails closed or is neutral.

1. Memory: `extract` in `rust/crates/garita-io/src/engine/regenerate/mod.rs` keeps every committed blob under `paths` whole in the `committed` map, and `bytes_at` and `differs` in `compare.rs` read each written file whole to compare. A multi-gigabyte blob can run garita out of memory, so it aborts with no report.
2. Silent `GIT_*` drop: `rust/crates/garita-core/src/regenerate.rs` drops a `GIT_*` name in `env` without saying so, where `=` or NUL is a config error.
3. `setsid` escape: a generator descendant that calls `setsid` leaves the process group and outlives the run (`rust/crates/garita-io/src/process.rs`).
4. Double read: the `outside-paths` pass (`outside` in `compare.rs`) reads every blob through `cat-file` a second time.

## Why nothing caught it

Nothing exercised a blob large enough to matter, and nothing asserted that a dropped `GIT_*` name is reported. RFC-8 §3 already accepts that the head's generator decides its output, so the `setsid` escape was a documentation gap and not a check; the second read is the cost RFC-8 §6 describes.

## References

- https://github.com/urzuahq/garita/issues/73
- Suggested in the issue: a size cap that reports `not-run` with a finding; a config error for a `GIT_*` name in `env`, like the existing one for `=` or NUL; one line in the docs for the `setsid` escape.
- RFC-8 §3 and §6.

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2026-12-01 | Filed | structural |
