---
default: minor
---

TLA+ and Quint specifications are protected by default.

The built-in protected set gains `**/*.tla` and `**/*.qnt`, beside `.garita/**` and `.github/workflows/**`, so a change touching such a file matches the highest declared class whatever the policy's `match` says, and `risk.matched_by` names the built-in pattern. A repository containing such files gets a higher class for changes to them when it upgrades. `docs/reference/config-template.yaml` is a starting policy to copy: three classes (`routine`, `standard`, `guarded`), `enforce: false`, and a `protected` list covering specs, verification and acceptance locks, and test-runner configuration.
