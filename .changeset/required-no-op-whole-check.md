---
default: patch
---

One empty unit no longer fails a required check that examined something, and is reported as `empty-unit`.

A check's `no-op` finding is now the whole check's verdict: it is raised only when no partition, batch or turbo task of the check examined anything. A unit examined something when it reported a count above zero, or when its adapter judged it clean or with findings without reporting a count (an empty tsc log through turbo, for example). When some unit examined something, each unit that examined nothing gets an `empty-unit` finding instead: a `warning` when its tool exited zero, an `error` when it did not. An `empty-unit` warning never fails a class requirement, so `risk.required` reads the check's own status and `met` and `reached` follow it. When the whole check examined nothing, its `no-op` findings are as before: an `error` on a required check under an enforced class, a `warning` otherwise, and a `fail` in `risk.required` either way. A crashed unit counts as examining nothing.
