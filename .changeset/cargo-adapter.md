---
default: minor
---

A `cargo` parser reads `cargo clippy`, `check`, `build` and `test` run with `--message-format=json`: compiler diagnostics become findings with their lint code, file, line and column, and failed tests become `cargo/test-failed` findings.
