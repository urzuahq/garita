---
default: major
---

#### A change that weakens tests can get a higher class, or need a person, where it did not under 0.6.

`test-weakening`'s `tests` and `expected` lists match a path whatever its case, as risk rules already do (RFC-12 §3). A weakened test in `Tests/` now raises the class when the policy lists `tests/**`. This can only find more files, never fewer. A check's `globs` and `exclude` still match exactly.
