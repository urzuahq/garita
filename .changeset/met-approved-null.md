---
default: patch
---

A risk report says approvals were not checked.

`risk.met` covers only the systems a class requires, so it is `true` for a class that requires only system 0 whatever the class's `approvals`. `risk.approved` is `null`, because garita does not read who approved a change.
