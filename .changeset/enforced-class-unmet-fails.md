---
default: major
---

A run whose risk class is enforced now fails when a required check does not meet the class, whatever the reason. Runs that passed before with `risk.met: false` now fail, with exit 1 and a `FAILED` receipt: a required check demoted for going over its budget at `ci` or `merge`, a `no-input` skip that does not count as met (under an explicit `--files`, or after a change that deletes, renames or retypes the files the check covers), and a crash reported at `warning` under `on_crash: warn`. Each such check gets a `risk` finding at `error` that names it, and `next_action` re-runs it by name at the same trigger, which also clears a demotion when it comes in under budget. A required check demoted at `commit` or `push` is left to its later trigger: it is no longer listed in `risk.required` there and blocks nothing. An observed class (`enforce: false`) still reports one `risk` finding at `info`.
