---
default: patch
---

A required check that crashed or timed out fails its class.

A check the class requires (the merge base's required check when its policy is readable, or the change's own blocking check when it is not) that crashes or is killed at its timeout gets a `crash` finding at `error`, whatever `on_crash` says, so the check fails, `risk.met` is `false` in the report and the receipt, and the run fails. While the class is observed (`enforce: false`), the `crash` finding keeps its `on_crash` severity and `risk.met` is still `false`: the check is listed as `fail` in `risk.required` even though its entry in `checks` says `warn`. A check the class does not require, and every check in a repository without a `risk` policy, keeps its `on_crash` severity. `risk.met` and `risk.reached` are `null` when the class requires no check at the trigger, and `garita risk` always leaves both `null`, since it runs nothing.
