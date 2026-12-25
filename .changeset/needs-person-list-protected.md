---
default: minor
---

`garita needs-person` counts a need's logins only when a change to `.urzua/config.yaml`, which holds them, and to `.garita/config.yaml` need a person under garita's own policy, on the target branch and at the commit the list was read from. Otherwise the need stays unmet and the finding says what to do: protect the file, or update a branch that is older than the protection. Add the file to `risk.protected`, to CODEOWNERS and to urzua's own gate.
