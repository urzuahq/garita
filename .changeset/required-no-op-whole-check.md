---
default: patch
---

One empty unit no longer fails a required check that examined something, and is reported as `empty-unit`.

A check's `no-op` finding is the whole check's verdict. RFC-1 §5: "The counts are the whole check's, summed across its units, so one empty unit among others that examined something does not make a no-op", and "an empty `examined` from an adapter that reports no count is not one". So a check examined nothing when its summed `examined` reports a count and every count is zero, or when every partition, batch or turbo task was itself a no-op (it found no files, or has no turbo execution record). Only then are its units' findings `no-op`: an `error` on a required check under an enforced class or on a non-zero exit, a `warning` otherwise, and a `fail` in `risk.required` either way (decision 403). Otherwise each unit that examined nothing gets an `empty-unit` finding at the same severity, which on a zero exit never fails a class requirement, so `risk.required`, `met` and `reached` follow the check's own status. A run that is clean but reports no count, such as a silent oxlint run (RFC-2 §3) or a turbo task whose log the adapter cannot read (RFC-2 §5), raises neither finding and leaves the summed counts as they are.
