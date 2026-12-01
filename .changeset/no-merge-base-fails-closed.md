---
default: minor
---

With no merge base, the change's class is unreadable whatever its own config declares: `risk` has a null class, `source: base-unreadable` and `needs_person: true`, with a `risk-unreadable` finding at `info` saying why. Before, a head without a `risk` section got a null `risk`, so a change that deleted the section in a shallow clone, an unrelated history or a checkout with no base ref was given no class.

Check outcomes only change when the head declares `risk`. In that case, as with any unreadable class, the change's own blocking checks are required, so a `no-op` fails and a `crash` is an `error`. A config without `risk` keeps its check outcomes with no merge base and only reports `needs_person: true`. A repository with no commit on any ref still has a null `risk`, since no policy was ever committed. At `commit` with no base ref, the index is still judged against HEAD's policy.
