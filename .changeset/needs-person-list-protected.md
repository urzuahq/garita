---
default: minor
---

`garita needs-person` counts a need's logins only when a change to `.urzua/config.yaml`, which holds them, needs a person under `.garita/config.yaml`, on the target branch and at the commit the list was read from. Otherwise the need stays unmet and the finding says so. Add the file to `risk.protected`, to CODEOWNERS and to urzua's own gate.
