---
default: patch
---

`garita policy` and `garita judge` no longer read a git object of any size into memory on the way to the target ref's policy. A commit or tree over 16 MiB, or a `.garita/config.yaml` over 1 MiB, makes the policy unreadable: every path is `refuse`, with a `policy-unreadable` finding that names the object, its size and the limit. `garita risk`, `garita run`, `garita doctor` and `garita needs-person` refuse a base policy over 1 MiB too, as one they cannot read.
