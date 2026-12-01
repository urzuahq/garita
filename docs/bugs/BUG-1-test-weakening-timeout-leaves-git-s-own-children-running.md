---
Stable-Id: 01M8RDE8AJV8M5AYB4ZCE9D8KF
Status: Open
Found-in: post-merge review of #67
Realized-by:
---
# 1 — Test-weakening timeout leaves git's own children running

## What was wrong

As found, `run_until` in `rust/crates/garita-io/src/git.rs` killed git on timeout but not the processes git started: in a blob-less partial clone, a lazy `git fetch` kept running after the test-weakening pass gave up. #76 (d02de85) moved git into its own process group and kills the group at the deadline, pinned by `a_command_past_its_deadline_is_killed_with_every_process_it_started`.

Two parts remain. The test `a_command_past_its_deadline_is_killed` still proves nothing (below). And a descendant that calls `setsid` leaves the group and outlives the deadline. A timed-out pass still escalates as `unavailable`, so no weakened test gets through.

## Why nothing caught it

No test ran git against a command that starts children, so only the direct process was ever known to be killed. The test `a_command_past_its_deadline_is_killed` passes `Instant::now()` as the deadline, and `run_until` checks the deadline before it checks whether git exited, so the test returns `TimedOut` without killing anything. It cannot fail when the kill is missing. Nothing exercises a descendant that calls `setsid`.

## References

- https://github.com/urzuahq/garita/issues/70
- The process-group kill: #76 (d02de85).
- For the `setsid` escape, the issue's other option: set `GIT_NO_LAZY_FETCH=1` and accept `unavailable` for every changed test file in a partial clone.
- The weak test should block on a command such as `git cat-file --batch` with stdin held open, use a deadline about 200 ms out, and assert it returns well before a few seconds.

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2026-12-01 | Filed | structural |
