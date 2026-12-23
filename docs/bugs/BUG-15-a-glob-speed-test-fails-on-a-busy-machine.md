---
Stable-Id: 01MAJ61AXM0AP92N5RCPSP2BY0
Status: Open
Found-in: local test runs for MILE-16 and BUG-12
---
# 15 — A glob speed test fails on a busy machine

## What was wrong

`a_long_path_of_dense_marks_stays_fast` (`rust/crates/garita-core/src/glob.rs`) asserts that 50 folded matches of one long path take under 2 seconds of wall-clock time in a debug build. It failed in two full local test runs, on 2026-12-22 and 2026-12-23, while the machine was busy, and passed when run again. Nothing in `glob.rs` had changed.

## Why nothing caught it

The test measures the machine as well as the code. The matcher already counts its work against `MAX_WORK`, which does not vary with load, but the test does not use that count.

## References

- Fix to weigh: assert on the work counted, or compare against a short path timed in the same test.

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2026-12-23 | Filed, `Status: Open`. **Why:** the second false failure in two days. | structural |
