---
Stable-Id: 01MAD9WEPR4H9WR9M5995TJ2ZM
Status: Open
Found-in: reviews of #114 (MILE-9 folding)
---
# 9 — Weakening, regenerate and plan globs do not fold, and multi-character folds miss

## What was wrong

Two gaps in case folding, each outside RFC-12 §3's current scope.

1. **Weakening, regenerate and plan globs still match exactly.** The test and expected globs for weakening, `regenerate` paths and plan `globs`/`exclude` match exactly. On a case-folding checkout, `Tests/x.rs` dodges a `tests/**` weakening escalation. §3 names only `match`, `protected` and the built-ins.
2. **Multi-character folds in classes and `?` miss.** `stra[ß]e/**` against `STRASSE/x` misses in both arms, as does `[ß]/**` against `ẞ/x`, and `stra?e/**` against `STRAẞE/x`. §3 makes `?` and classes accept only characters whose fold is a single character. That's on purpose, but it's still a gap against a case-insensitive filesystem.

## Why nothing caught it

RFC-12 §3 scoped folding to risk matching; the other glob users and multi-character folds were left out by design and not revisited.

## References

- To decide: whether to extend RFC-12 §3 (an amendment) and whether to apply folding to these globs too.
- RFC-12 §3; MILE-9.
- Moved from GitHub issue #115 (decision 4455: work is tracked as records, not issues).

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2026-12-21 | Filed, `Status: Open`, from issue #115. **Why:** decision 4455. | structural |
