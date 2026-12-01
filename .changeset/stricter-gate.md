---
default: major
---

A run that passed under 0.2 can fail or need a person under 0.3.

A required, enforced check that examined nothing is an error. Under a `risk` policy, a change touching a `.tla` or `.qnt` file gets the highest class, and a change that weakens tests escalates its class when a `risk.escalate` entry matches it. A configuration using `stages`, `risk.escalate` or `builtin: regenerated` is refused by 0.2.
