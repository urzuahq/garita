---
default: major
---

A run that passed under 0.3 can fail, get a higher class or need a person under 0.4.

Path matching folds case and Unicode normalisation, so more paths match `match`, `protected` and the built-in protected patterns than before, which can raise a change's class. A configuration with a glob longer than 4,096 bytes, one whose brace expansion exceeds 64 KiB, or one with 1,024 or more brace alternatives is refused, and so is a `native` check with `via` or `partition`.
