---
Stable-Id: 01M8STNZSQQS03EF75EEJJTZNY
Status: Planned
Phase: 1
Track: rfc-13
Blocked-on: MILE-8 (RFC-13 merged), MILE-9 (the `garita policy` query), urzua ≥0.4.17 (the `--stdin-path` entry point, which may already be available), and urzua reading its configuration at a commit (RFC-13 open question (a))
---
# 10 — Phase 1: `garita judge` query

## What

Build RFC-13 Phase 1: `garita judge`, which takes RFC-12's pins and the proposed content of each path, runs the policy query and the checks marked for the session, and answers with one verdict, `allow` or `refuse`. urzua is the session adapter.

## Why

The maintainer said on 2026-12-01: "in terms of the plan, I think everything looks good ... Yeah, I'm happy with the direction of everything." The approved plan: agent-harness → garita (one verdict, adapters) → urzua and tools. `garita judge` is that one verdict for a proposed edit, with urzua behind garita's adapter interface. Decision 785 (a): the harness seam is made explicit inside urzua now, and moves to its own component once garita's judge query is wired; this milestone is that wiring. Decision 784: garita is the one reader of GitHub's computed approvals for content-based needs, and urzua emits "needs group X" and stops judging approvers. In Phase 1 a decider finding is a `refuse`, since `ask` waits on RFC-12 Phase 3.

## Done means

- `garita judge --git-dir --work-tree --root-id --base --path --content` and RFC-7's `judge` query document on stdin answer with the verdict, `whom`, `why`, `reasons`, `bound` and a per-path `kind`, in agent-cli-kit RFC-7's shapes (RFC-13 §6), under tests that fail first, then pass.
- The verdict is the strictest of every source, and a test shows a path that RFC-12 rows 1 to 3 refuse is passed to no check while the other paths' checks still run.
- Bad input never allows: a path given twice (agent-cli-kit RFC-7 §3) or a `--path` without its `--content` (garita's own usage error) is `not-run`, and content over 1 MiB for a path or over 10 MiB in all is `refuse` for every path with `bad-input`, each under a test.
- Nothing is quiet in session: a check's `no-op`, or an `examined` count below the number of paths given to it, is `refuse`, under a test.
- The merge base's and the tip's check definitions combine as RFC-13 §2 says: a check defined and marked on one side runs with that side's definition; one defined on both with the same command runs once, with the union of `globs`, the intersection of `exclude`, the lower `min_severity` and the shorter timeout; one whose command, parser or tool differs runs once per side and both results count. Each case has a test.
- A check runs in session only when marked `session`; urzua's is `true` by default, and a test shows `session` on a check with `via` is a configuration error.
- urzua reads the proposed bytes from stdin and its configuration at the merge base and at the tip, never from the work tree, and a test shows a session that edits the work tree's configuration changes no verdict.
- Each failure in RFC-13 §5 (`check-missing`, `check-crashed`, `check-timeout`, `check-unreadable`, `check-not-run`, `check-unknown`) has a test that shows `refuse`.
- A decider finding is `refuse`; `--person` and `ask` are not built.
- A benchmark in the repository shows under 2 s at p95 for up to 10 paths once urzua's corpus cache ships, with a 3 s timeout before it, and the call stops at 10 s with `not-run`.

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2026-12-01 | Filed | structural |
> | 2026-12-07 | Done means follows RFC-13 §1 and §6 as amended for agent-cli-kit RFC-7 | structural |
