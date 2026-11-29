---
default: patch
---

One empty unit no longer fails a required check that examined something, and is reported as `empty-unit`; a silent oxlint or oxfmt run is a `no-op`, not a pass.

A check's `no-op` finding is the whole check's verdict: it is raised only when no partition, batch or turbo task of the check examined anything. A unit examined something when it reported a count above zero, when it reported findings without a count, or when an adapter that never counts on its own (`tsc`, `exit-code`) judged it clean without one, such as an empty tsc log through turbo. A unit that examined nothing is one that reported zero, found no files, has no turbo execution record, or ran an adapter that does count (`oxlint`, `oxfmt`) whose output was silent or gave no count; such output now raises a finding where it used to pass. When some unit examined something, each unit that examined nothing gets an `empty-unit` finding: a `warning` when its tool exited zero, an `error` when it did not. An `empty-unit` warning never fails a class requirement, so `risk.required` reads the check's own status and `met` and `reached` follow it. When the whole check examined nothing, its units' findings are `no-op`: an `error` on a required check under an enforced class or on a non-zero exit, a `warning` otherwise, and a `fail` in `risk.required` either way. A crashed unit counts as examining nothing.
