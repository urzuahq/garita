---
default: patch
---

A check the class requires runs as the merge base defines it.

When the merge base declares a readable `risk` policy, the checks it requires at the trigger come from the merge base's `.garita/config.yaml`, along with the top-level keys each one inherits. The run also takes the trigger's scope and budget from there, so they apply to the checks only the change declares as well. This applies to `risk.required` and to the checks `garita run` runs. A required check the change removes or edits still runs, or is listed, by its merge-base definition, and an `info` finding `risk/check-from-base` says the change's edit was not used. `risk.required` lists every check the merge base requires, so a run that leaves one out, or stops before it runs, has a `risk.met` of `null`, and a required check that failed makes `risk.met` `false` even while another has no status. A check only the change declares still runs as declared but is not required, so it cannot make `risk.met` true. A partitioned check with no directory left to run in is skipped with a `no-input` finding instead of passing. With no policy on the merge base, or one that cannot be read, the run uses the change's own checks and settings as before.
