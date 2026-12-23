---
Stable-Id: 01MADAJCW3XCDEV46Q5JWJ1ZWE
Status: Done
Phase: 3
Track: rfc-9
Implements: RFC-9
---
# 18 — RFC-9 Phase 3: a repository can release the built-in workflows pattern

## What

Build RFC-9 §2a: the `risk.release_builtin` key, which releases `.github/workflows/**` and no other pattern from the built-in protected set; its configuration error; the `released` list under the run report's `risk`; and `doctor/builtin-released`. garita's own `.garita/config.yaml` then sets the key in a separate change, which needs the maintainer once.

## Why

Decision 4104 (2026-12-16) lets agents merge workflow changes once every required check is green on the head and an independent agent review of that head is clean. garita's gate cannot carry that out while `.github/workflows/**` is built-in protected whatever the config says. RFC-9 §2a, merged by the maintainer in #202 (task 4144), designs the release and leaves the code to this phase. RFC-9 records question 4 as the maintainer's to answer, and no separate answer to it is recorded. This milestone goes ahead on the maintainer's merge of #202 and the orchestrator's go (4415 and 4492, after platform's 4425).

## Done means

- `risk.release_builtin: [".github/workflows/**"]` gives a workflow path the class `match` and `default` give it. `.garita/**` and the spec patterns stay the highest class, a pattern in `risk.protected` still protects a released path, and a rename counts by its old name too. — evidence: code:rust/crates/garita-core/src/risk.rs, test:rust/crates/garita-core/src/risk/exhaustive.rs
- Naming any other string in `risk.release_builtin`, or giving it as other than a list, is a configuration error at its path. — evidence: code:rust/crates/garita-core/src/config/parse.rs, test:rust/crates/garita-core/src/config/tests.rs
- The run report's `risk.released` lists the released patterns and is omitted when there are none. — evidence: code:rust/crates/garita-core/src/report.rs, code:rust/crates/garita-core/src/risk.rs
- `garita doctor` reports `doctor/builtin-released` at info, naming the pattern and the config file, and `describe` lists the id. The doctor's CODEOWNERS coverage no longer counts a released pattern as a class pattern. — evidence: code:rust/crates/garita-io/src/doctor.rs, code:rust/crates/garita-core/src/forge.rs, test:rust/crates/garita-io/tests/engine/doctor.rs, test:rust/crates/garita-core/src/forge/tests.rs
- garita's own `.garita/config.yaml` sets `release_builtin`, and its `risk.protected` keeps the release workflows, as a change the maintainer approves. `checks.yml`, which `publish-release.yml` calls, is not kept: the maintainer left it ungated. — evidence: code:.garita/config.yaml

## Notes

- **Order for the last item.** garita 0.6.3 and earlier refuse the whole configuration over an unknown key, so setting `release_builtin` before CI's pinned garita knows it would stop the gate on every pull request. The order is: a release with #211, CI's pin at that release, #206 (which protects `prepare-release.yml` and `publish-release.yml` again, decision 4167), then the key. Contributors' installed garita needs that release too, since the hooks read the same file.
- **In session, `garita policy` is unchanged.** It refuses a write to a built-in path before it reads any policy (RFC-12's mode table), and `release_builtin` does not lower that. RFC-9 §2a speaks of the class a change is judged at, not of writes in session. Whether a released pattern should also stop being refused in session is the maintainer's call, as an RFC-12 amendment.
- **Caution for a repository that releases the pattern:** a workflow can call another through `uses: ./.github/workflows/...`, so a release workflow's callees need protecting too. A workflow can also post a status under the gate's required check name unless that check is pinned to an App (`doctor/status-unpinned`).
- `.github/actions/**` (local composite actions) is not in the built-in set, so an action a protected workflow runs is not protected by default. That gap is outside RFC-9 §2a and is recorded here, not built.

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2026-12-21 | Filed, `Status: Planned`; the build is in #211, and its evidence is cited once it merges. **Why:** decision 4104, RFC-9 §2a (#202, task 4144), the orchestrator's 4415 and 4492. | structural |
> | 2026-12-22 | `Status: InProgress`; the four built items cite their evidence, and `Blocked-on` and the order of the last item are added. **Why:** #211 merged as 159dee9, and garita 0.6.3 and earlier refuse the new key. | evidence |
> | 2026-12-23 | Done: garita's configuration sets `release_builtin`, in the pull request that carries this row. The last item no longer protects `checks.yml`. **Why:** garita 0.6.4 is released and pinned in CI (#219), #206 is merged, and the maintainer applied the configuration (card 4845) and chose to leave `checks.yml` ungated. | evidence |
> | 2026-12-23 | Records why #220 also dropped `.orch/**` from the `guarded` list. **Why:** #207 removed `.orch/config.yml`, so the pattern matched no file, and `guarded` and `standard` ask for the same approvals, none. | structural |
