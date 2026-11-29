---
default: patch
---

A required check that examined nothing fails its class.

A check the class requires that exited zero but carries a `no-op` finding, because its tool reported examining none of its files, now counts as `fail` in `risk.required`, so `risk.met` is `false` instead of `true`. Under an enforced class its `no-op` finding is an `error`, as a crash is, and the run fails. While the class is observed (`enforce: false`) the finding keeps its `warning` severity, the run's status and exit code do not change, and the `risk` finding at `info` names the check as `fail`. A check that is not required keeps its `no-op` warning, and an empty `examined` from an adapter that reports no count, such as the exit-code adapter for a plain command, is not a no-op and stays met.

The same holds for a `via: turbo` task with no execution record, and a required turbo no-op no longer hides the `turbo/unrecognized-output` finding when turbo itself exits non-zero.
