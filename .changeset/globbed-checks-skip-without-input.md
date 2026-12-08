---
default: minor
---

A check that declares `globs` is now skipped with a `no-input` finding when no file in the trigger's scope matches them, whether or not its command takes `{files}`, and a required check skipped this way counts as met under the same conditions as one with `{files}`. A check with no `globs` still always runs. `ci` and `merge` use scope `all` by default, so they run it whenever a matching file exists; `triggers.ci.scope: changed` is allowed.
