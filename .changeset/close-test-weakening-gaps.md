---
default: patch
---

The `test-weakening` check now reports four more ways of weakening a test. Adding Rust `#[should_panic]`, or turning a JavaScript or TypeScript `test(` or `it(` into `test.failing(` or `it.fails(`, is `test-weakening/skip-added`. Commenting out a JavaScript or TypeScript test (`// it('x', ...)`) is `test-weakening/deleted-test`. Re-indenting a Python `def test_x` out of its class or into another scope is `test-weakening/deleted-test` too; the diff no longer ignores whitespace, so garita pairs lines that differ only in whitespace itself and still reads a re-indented assertion as unchanged.
