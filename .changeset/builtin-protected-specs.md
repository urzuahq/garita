---
default: minor
---

TLA+ and Quint specifications are protected by default.

The built-in protected set gains `**/*.[tT][lL][aA]` and `**/*.[qQ][nN][tT]` (`.tla` and `.qnt` in any case), beside `.garita/**` and `.github/workflows/**`, so a change touching such a file matches the highest declared class whatever the policy's `match` says, and `risk.matched_by` names the built-in pattern. A repository with a `risk` policy at its merge base gets a higher class for changes to such files when it upgrades; a repository without one gets no class, so nothing changes for it. `docs/reference/config-template.yaml` is a starting policy to copy: three classes (`routine`, `standard`, `guarded`), `enforce: false`, and a `protected` list covering specs, verification and acceptance locks, and dedicated test-runner configuration files.
