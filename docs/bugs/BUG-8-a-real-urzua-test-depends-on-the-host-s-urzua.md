---
Stable-Id: 01MAD9WE838Q5T7F1N4AVX8131
Status: Fixed
Found-in: a local test run
Realized-by: test:rust/crates/garita-io/tests/engine/native.rs
---
# 8 — A real-urzua test depends on the host's urzua

## What was wrong

`a_real_urzua_runs_as_a_native_check` (`rust/crates/garita-io/tests/engine/native.rs`) runs whatever `urzua` is on `PATH`, together with the host's git config. It failed once in a local run, then passed 30 times on its own and 48 times in parallel. It has no timing dependence, so the failure probably came from the environment: urzua being reinstalled, or its output changing between versions.

## Why nothing caught it

The test skips only when `urzua` is missing; it does not check that the installed version is the one garita pins.

## References

- Fix: skip the test when the `urzua` version doesn't match the pinned one, or put it behind an opt-in environment variable.
- Moved from GitHub issue #119 (decision 4455: work is tracked as records, not issues).

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2026-12-21 | Filed, `Status: Open`, from issue #119. **Why:** decision 4455. | structural |
> | 2026-12-23 | `Status: Fixed`. The test runs a copy of the installed urzua, so reinstalling it mid-test changes nothing, reads no git config of the host's, and is skipped when that urzua does not speak contract 1. It passed 40 times in a row, and with a hostile global git config. The one failure recorded was never reproduced, so its cause is inferred from what the test depended on. | evidence |
