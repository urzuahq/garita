---
default: minor
---

A check can declare `system: 1` with a `threshold` from 0 to 1 and `observe` (`true` when omitted). Its `run` command prints one JSON object with a `score` from 0 to 1, exits 0 whatever the score and 2 when it cannot score. A score at or above the threshold holds the change. In observe mode garita reports a `system1/observed` finding at `info` with the score, threshold, would-be decision, provider and model, and never blocks. With `observe: false` a hold is a `system1/hold` error where the change's class `requires: 1`, and a warning elsewhere; a scorer that cannot score is a `crash`, an error only where it is required. A risk class may now declare `requires: 1` when an enforced, non-advisory System 1 check runs at `ci` or `merge`; `requires: 2` is still refused. `risk.reached` counts up through the systems each required check belongs to.
