---
Stable-Id: 01M8SV4SF9T9JET7QQ2ZW3AS4T
Status: InProgress
Phase: 1
Track: rfc-11
---
# 13 — Phase 1: `garita/needs-person` poster reading GitHub approvals

## What

Build the poster of the required `garita/needs-person` status, covering RFC-11 §6 with decision 784's reading of GitHub's computed approvals, and answer RFC-11 open question 5: who posts it. The status covers only needs with no static path (RFC-11 §6) and content-based needs. A need with a static path is the forge's required reviews, and garita counts nothing there.

## Why

The maintainer said on 2026-12-01: "in terms of the plan, I think everything looks good ... Yeah, I'm happy with the direction of everything." The approved plan has CI, pre-commit and the harness all calling garita, with GitHub as the approvals ledger. Decision 784 amends decision 643: garita is the one reader of GitHub's computed approvals (current at the head, stale ones dismissed, excluding the author and the last pusher) for content-based needs, and urzua emits "needs group X" and stops judging approvers. The poster is where that reading becomes a status the forge can require. A status is only as strong as the credentials that can post it, so open question 5 (which App posts, where its key lives, and that the job runs no code from the head) has to be answered before Phase 1 is done.

## Done means

- The poster runs on `pull_request_review` as well as on push to the head and to the target, and a test shows a review that is submitted, dismissed or edited re-judges the status.
- The status is `success` only when every need it covers is met: a need with no static path as RFC-11 §6 settles it, and a "needs group X" need by approvals GitHub reports as current at the head, from members of X other than the author and the pusher of the head, both of whom garita excludes itself (below). A test shows a change whose only need has a static path (a code-owned path) is not judged by approvals: the poster does not read them for it. — evidence: code:rust/crates/garita-core/src/forge/needs_person.rs, code:rust/crates/garita-io/src/needs_person.rs, test:rust/crates/garita-core/src/forge/needs_person/tests.rs, test:rust/crates/garita-io/tests/engine/needs_person.rs
- A test that fails first, then passes, shows each of these keeps the status failing: a stale approval GitHub reports as dismissed, an approval from the author, and an approval from an account outside X. — evidence: code:rust/crates/garita-core/src/forge/needs_person.rs, test:rust/crates/garita-core/src/forge/needs_person/tests.rs
- The posting job runs no code from the head, reads the change's paths from git, and takes the base and target branch from its own configuration, never the triggering run's payload; a test shows a payload that names another branch changes nothing. — evidence: code:rust/crates/garita-io/src/needs_person.rs, code:rust/crates/garita-io/src/git.rs, test:rust/crates/garita-io/tests/engine/needs_person.rs, test:rust/crates/garita-cli/tests/needs_person.rs
- A test shows each of these keeps the status failing even with every approval in place: an RFC-7 escalation, a class garita cannot read, a change with no merge base, a change whose class needs a person only through the old path of a file it renames or deletes, a `--needs` report that did not run, cannot be read, names another commit or holds a decider finding with no group, and no `--needs` report when the target tip's policy declares a native check. — evidence: code:rust/crates/garita-io/src/needs_person.rs, test:rust/crates/garita-io/tests/engine/needs_person.rs, test:rust/crates/garita-core/src/forge/needs_person/tests.rs
- Which exclusion comes from where is stated in the record and tested: garita itself excludes the author, bots, the pusher of the head (read from the repository's activity) and the accounts that are not members of X, from GitHub's latest review per user, which counts only when it approves the head; stale dismissal and approval of the most recent push are GitHub's ruleset settings, a second layer `doctor` checks (MILE-12). — evidence: code:rust/crates/garita-core/src/forge/needs_person.rs, code:rust/crates/garita-core/src/forge/github.rs, test:rust/crates/garita-core/src/forge/needs_person/tests.rs, spec:docs/rfc/RFC-11-approvals-belong-to-the-forge.md
- RFC-11 open question 5 is answered in the record, with the App, the environment that holds its key, the branch policy on that environment, and how a merge-queue commit gets the status; `garita doctor`'s `doctor/status-unpinned` check, and the verification of who posts, belong to this milestone and to no other: it verifies what it can and reports the rest as `doctor/status-unpinned` at `warning` while open question 5 is open (RFC-11 §6), and the finding is listed in `garita describe` and checked by `garita contract-check`.

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2026-12-01 | Filed | structural |
> | 2026-12-10 | Unblocked: MILE-6 and MILE-12 are Done. In progress: `garita needs-person --pr N --target <ref> [--post] [--needs <report>]` judges and posts the status, reading GitHub through the `Forge` trait, and `garita doctor` reports `doctor/status-unpinned`, listed in `garita describe` and checked by `garita contract-check`. Where the build reads the records: garita itself excludes the author, bots, non-members of X and the pusher of the head, read from the repository's activity (a head in a fork has no readable pusher, so a group need stays unmet), and counts only reviews whose `commit_id` is the head, as RFC-11 §1's table says; GitHub's stale dismissal and last-push approval are the second layer `doctor` checks. Content-based needs come from a report the poster's own job writes (`--needs`). RFC-11 open question 5 has a proposed answer awaiting the maintainer's confirmation. Not met yet: the workflow that runs the poster on `pull_request_review` and on pushes to the head and target (a protected path, in its own pull request), the maintainer's confirmation of the open question 5 proposal and the App it names, and the merge-queue mode it proposes | evidence |
> | 2026-12-10 | Content-based needs fail closed: when the target tip's policy declares a native check, a missing `--needs` report fails the status, and a report naming a commit other than the head, or holding a decider finding with no group, fails it like one that did not run | evidence |
> | 2026-12-10 | Done-means amended to match RFC-11 and the build: `doctor/status-unpinned` is a `warning` while open question 5 is open, not an `error`; garita itself excludes the pusher of the head, and GitHub's last-push approval setting is a second layer `doctor` checks | structural |
> | 2026-12-14 | RFC-11 open question 5 is answered: the maintainer confirmed the proposed answer on 2026-12-14 (decision 3719, #189). `doctor/status-unpinned` stays a `warning` until garita's configuration names the App's id | structural |
