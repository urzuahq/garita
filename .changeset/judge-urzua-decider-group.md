---
default: minor
---

`garita judge` reads urzua's `status.decider-group-needed` finding (MILE-14). Whatever its severity or the check's `min_severity`, the path is `refuse`, with a cause `urzua/status.decider-group-needed` whose message names the decider group and its logins from the finding's `detail`; `whom` stays empty. A finding whose `detail` names no group, or a group with no logins, is still `refuse` and says there is no one to ask. With an urzua at 0.4.28 or later, as its `describe` reports, a path inside the urzua check's `globs` is judged by urzua's report and no longer gets `garita/record-in-session`: a record edit with no gated status move is `allow`. An older urzua, or one whose version is not a plain `major.minor.patch`, keeps `garita/record-in-session` as before.
