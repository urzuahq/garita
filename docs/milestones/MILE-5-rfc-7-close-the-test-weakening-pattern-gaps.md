---
Stable-Id: 01M8RDE7XNKK9JDGNDMBJZ3PZD
Status: Done
Phase: 2
Track: rfc-7
Blocked-on: —
---
# 5 — RFC-7: close the test-weakening pattern gaps

## What

Close the test-weakening pattern gaps that `rust/crates/garita-core/src/weakening.rs` leaves today, against `docs/rfc/RFC-7-a-check-that-refuses-weakened-tests.md` §3. Each gap gets a default pattern and a test that failed before the pattern was added.

## Why

The default skip markers and the diff rules miss four ways of weakening a test that RFC-7's Motivation sets out to catch: (1) Rust `#[should_panic]` is in no skip marker; (2) JavaScript `test.failing` and `it.fails` match none of the `.(skip|only|todo|fixme)(` markers, so turning `test('x'` into `test.failing('x'` reports `deleted-test` rather than `skip-added`, and `it('x'` into `it.fails('x'` likewise; (3) a Python test disabled by re-indenting is invisible, because the diff runs with `--ignore-space-change` and a re-indented `def test_x` never reaches `examine`, and RFC-7 §3 says whitespace changes are not edits; (4) a JavaScript or TypeScript test commented out as `// it('x', ...)` still matches the definition pattern, so its name counts as added back and `deleted-test` stays quiet. Rust and Python tests commented out are already reported as deleted tests, and a removed assertion is reported whether or not it was commented out.

## Done means

- Rust `#[should_panic]`: a test that fails first, then passes, shows an added `#[should_panic]` line reports `test-weakening/skip-added`; it runs under `cargo test -p garita-core weakening`, run from `rust/`. — evidence: test:rust/crates/garita-core/src/weakening.rs
- JavaScript `test.failing` and `it.fails`: a test that fails first, then passes, shows `test('x'` turned into `test.failing('x'`, and `it('x'` into `it.fails('x'`, each report `test-weakening/skip-added`, under the same command. — evidence: test:rust/crates/garita-core/src/weakening.rs
- A Python test disabled by re-indenting: RFC-7 §3's sentence that whitespace changes are not edits is amended for Python, the diff in `rust/crates/garita-io` no longer hides the change, and a test in `rust/crates/garita-io/tests` that fails first, then passes, shows a `def test_x` re-indented out of its class or module reports the rule id the amendment names, under `cargo test -p garita-io weakening`. — evidence: test:rust/crates/garita-io/tests/engine/weakening.rs, test:rust/crates/garita-core/src/weakening.rs
- A JavaScript or TypeScript test commented out: a test that fails first, then passes, shows `// it('x', ...)` in place of `it('x', ...)` reports `test-weakening/deleted-test`, under the same command. — evidence: test:rust/crates/garita-core/src/weakening.rs
- RFC-7 §3's default patterns list names each pattern added for gaps (1), (2) and (4), and `cargo test -p garita-core weakening` passes with no test skipped. — evidence: test:rust/crates/garita-core/src/weakening.rs

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2026-12-01 | Filed | structural |
> | 2026-12-10 | Done: all four gaps closed in one pull request. Rust `#[should_panic]`, JavaScript `test.failing` and `it.fails` are default skip markers; a commented-out JavaScript or TypeScript test is a deleted test; the diff no longer ignores whitespace, and garita pairs whitespace-only edits itself except a re-indented Python test definition, which is `test-weakening/deleted-test` (RFC-7 §3 amended). Each pattern has a test that failed before and one that stays quiet on unrelated code. | evidence |
