---
default: patch
---

A check the class requires runs as the merge base defines it.

When the merge base declares a readable `risk` policy, the checks it requires at the trigger, with the top-level keys each one inherits, come from the merge base's `.garita/config.yaml`, for `risk.required` and for the checks `garita run` runs. A required check the change removes or edits still runs, or is listed, by its merge-base definition, and an `info` finding `risk/check-from-base` says the change's edit was not used. A check only the change declares still runs as declared but is not required, so it cannot make `risk.met` true. With no policy on the merge base, or one that cannot be read, the run uses the change's own checks as before.
