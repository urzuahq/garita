---
default: minor
---

Path matching folds case and Unicode normalisation (RFC-12 §3), in `garita risk` and `garita policy` alike. Each path is matched against `match`, `protected` and the built-in protected patterns twice: exactly, and with path and pattern NFC-normalised and fully case-folded, so `.Agent/x` matches `.agent/**`, `é` matches whether precomposed or decomposed, `K` (KELVIN SIGN) matches `k`, and `ß` matches `ss` and `SS`. The two results combine per field: the class the policy's order ranks higher, `needs_person` if either needs a person, the larger `approvals` and `requires`, and `author_counts` only if both allow it, so the result never asks for less than the exact match did. More paths can match a pattern than before, which can raise a change's class or turn a session write from `allow` to `refuse`. In `garita policy`, a `matched_by` entry only the folded match found has `folded: true`.
