---
default: patch
---

A turbo task whose summary names no log file and that exited 0 is now a unit that examined nothing it can count, so a required check where one task ran without a log and another has no execution record gets `empty-unit` on the second and its class is met, instead of failing with `no-op`; a check where every task exited 0 with no log still passes. A unit that crashed or timed out counts as a unit but is never a `no-op`: its `crash` still fails a required check.
