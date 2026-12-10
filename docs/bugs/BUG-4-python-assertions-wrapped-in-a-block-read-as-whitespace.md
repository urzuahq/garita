---
Stable-Id: 01M9GQ4DQV38ZTMV85BQG6YHTJ
Status: Fixed
Found-in: review of #163 (MILE-5)
Realized-by: code:rust/crates/garita-core/src/weakening.rs, test:rust/crates/garita-core/src/weakening.rs, test:rust/crates/garita-io/tests/engine/weakening.rs
---
# 4 — Python assertions wrapped in a block read as whitespace

## What was wrong

A Python test can be weakened without a finding by wrapping its assertions in a block that never
runs. Add `if False:` above the assertions and indent them one level: the added `if False:` line
matches no skip marker, and each re-indented assertion pairs with its removed original after
whitespace is collapsed, so `garita-core`'s weakening pass reads neither side. The test still runs
and passes, and no assertion executes.

The same holds for any block that a reviewer would not expect to skip a test body, such as
`if 0:`, `while False:` or a function defined and never called.

## Why nothing caught it

RFC-7 §3 treats whitespace changes as not edits, and #163 kept that for every line except a Python
test definition, whose indent now counts. The test
`a_python_assertion_wrapped_in_a_block_is_not_an_edit` in
`rust/crates/garita-io/tests/engine/weakening.rs` pins the quiet behaviour as intended, so the case
is visible but not refused.

## References

- RFC-7 §3 (whitespace and default patterns) and MILE-5, delivered in #163.
- Candidate fixes: in Python files, treat an assertion whose indent grows inside a test as an edit
  when the hunk also adds a block header (`if`, `while`, `def`, `with`, `try`) above it; or add
  `if False:` / `if 0:` style headers as skip markers. The second is cheaper and narrower.

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2026-12-10 | Filed | structural |
> | 2026-12-10 | Fixed: `if False:`, `if 0:`, `while False:` and `while 0:` are Python skip markers, so the wrap is `skip-added`; a function defined and never called is still not read; RFC-7 §3 lists the pattern | structural |
