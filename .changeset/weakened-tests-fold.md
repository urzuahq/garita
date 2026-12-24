---
default: minor
---

`test-weakening`'s `tests` and `expected` lists match a path whatever its case, as risk rules already do (RFC-12 §3). A weakened test in `Tests/` now raises the class when the policy lists `tests/**`. This can only find more files, so a change may need a person where it did not before. A check's `globs` and `exclude` still match exactly.
