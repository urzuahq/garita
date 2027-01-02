---
Stable-Id: 01MBAXANZ0N649X54BCYAH4QSV
Status: Open
Found-in: garita 0.7.1
Realized-by:
---
# 20 — test-weakening does not see module-level skip markers

## What was wrong

`test-weakening` only flags an added skip marker when the added line sits inside a
recognised test scope (`added()` returns early unless `self.test` in
`garita-core/src/weakening.rs`). Some ways of disabling tests live at module
scope, not inside a test body:

- Python `pytestmark = pytest.mark.skip(...)` at the top of a file skips every test
  in it.
- A conftest `collect_ignore` / `collect_ignore_glob` drops whole files from
  collection.

Because these are at column zero, outside any `def test_...`, the scope gate never
counts them, so adding one is not reported as a weakening.

A separate, documented limitation (stated in the `weakening.rs` module comment, not
deferred here): an early `return` added to the top of a test body makes the rest
unreachable without touching any marker or assertion line, and is caught only by
review.

## Why nothing caught it

Detection was built around per-test scope, which is the right unit for inline
markers but misses file-wide ones. Extending it needs module-scope handling (and,
for conftest, treating a non-test file as affecting the tests it governs), which is
more than a pattern addition.

## References

Deferred from the garita 0.7.1 hardening pass, which added the inline markers
`#[cfg(any())]` (Rust) and bracket-form `it["skip"]` (script). Scope logic:
`rust/crates/garita-core/src/weakening.rs` (`added`, the language `Row`s).

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2027-01-02 | Filed | substantive |
</content>
