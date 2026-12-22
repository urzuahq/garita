---
default: minor
---

`garita describe` declares agent CLI contract 1.3, and garita's vendored schemas are the released v1.3.0 instead of a 1.2 release candidate. Contract 1.3 adds the optional `cannot_run` key to a hook command's description; garita leaves it out, which means a hook that cannot run garita blocks, as before.
