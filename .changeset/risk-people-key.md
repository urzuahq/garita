---
default: minor
---

The `risk` section takes a `people` key: the ruleset bypass actors the repository names as people, each `{ actor_type, actor_id }`, where `actor_type` is `Team` (with its numeric `actor_id`) or `OrganizationAdmin` (matched by its type alone; an `actor_id` is ignored). Any other actor type, a `Team` without an id, or an unknown key in an entry is a configuration error. An empty or missing list accepts no bypass. `garita doctor` reads it from the target branch's tip.
