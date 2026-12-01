---
Stable-Id: 01M8J4QYRWYJ4P9DAG72J4PF6V
Status: Draft
Date: 2026-11-28
Author: beauwilliams
---
# 5 — Approvals as evidence

## Summary

A risk class says how many people must approve a change of that class (RFC-3 §3), and garita
reports the number. It never checks it: `approved` is null in every report. This RFC lets garita
count the approvals a change has, from a file a CI workflow on the target branch writes, and
block a change whose class needs a person until enough qualifying people have approved its latest
commit. Only `garita risk`, run by that workflow, takes the file.

garita reads the file and nothing else. It never calls the forge, holds a token or reads reviews
itself. The file's shape is agent-cli-kit's (its approvals-file record), so garita and urzua read
the same file the same way. This record states which approvals garita counts, what it reports,
and where it blocks.

## Amends

- **RFC-3 §6, `approved`.** It is the number of seats filled, and `null` only when no approvals
  file was given (§4). RFC-3 says it is `null` in every report, and `null` also when `class` is
  `null`; this record drops both.
- **RFC-3 §6, the `risk` key.** It gains `approvals_met`, `seats` and `approvals_file` (§4),
  garita's extended contract (RFC-1 §5), not the shared contract.
- **RFC-3 §6, `garita risk`.** It takes `--approvals`, and with it answers `fail` when approvals
  are not met (§5). RFC-3 says it answers `pass` or `not-run`. It still runs no checks and writes
  nothing; the file's digest goes in the report (§4).
- **RFC-3 §3, "Who may merge".** "garita cannot see who approves on the forge" no longer holds for
  `garita risk --approvals` in the target branch's workflow (§6), and only there. `garita run` and
  `garita merge` take no approvals file, and their statuses never judge approvals (§5).
  `garita merge` still never merges a change that needs a person itself, in any `merge.mode`;
  branch protection requires §6's `garita risk` status for those classes.
- **RFC-3 §3, `author_counts`.** "The author" is read as the account that opened the pull request
  and the account that pushed its head commit, compared by account id. A git commit's author is
  not compared (§2). This is an interpretation, not a change of rule.
- **RFC-3 §3, a broken policy.** "A person must approve it" gets a rule: a change with no class
  needs one seat, filled under §2's rules, before `garita risk --approvals` passes it (§5).
- **No merge base.** At `ci` and `merge`, and in `garita risk --approvals`, a change with no merge
  base has no class (`needs_person: true`, one seat), whatever the head declares (§2). Today garita
  reports no policy at all when there is no merge base and the head declares no `risk` section, so
  a shallow clone of a pull request that deletes `risk:` gets no class; this record changes that
  (issue #85).
- **RFC-3, Phases.** The `risk` finding at `error` for a missed approval is brought forward from
  RFC-3's Phase 2 (§5).

## Motivation

**A declared approval nobody checks is advice.** A repository whose agents act through a bot
account declares `approvals: 1` for the classes that need a person. Today the forge's branch
protection is the only thing that enforces it, and a repository without code owners has no rule
that says which people count. garita already knows the change's class from the merge base's
policy; it is the one place that can say "this class needs one person, and none has approved".

**The forge's own count is the wrong count.** A forge counts an approval from the account that
opened the pull request when settings allow it, an approval given before the latest push when
stale approvals are kept, and an approval from a bot or an app. An agent that pushes as a bot and
keeps a person as the commit author makes each of these easy to get wrong (§2 says which of them
garita covers). The rules for who fills
a seat belong in the policy beside the seat count, read from the merge base, where a change
cannot alter them.

**Structured in, structured out.** Reading reviews needs the forge's API, a token and a network,
none of which a gate run on a developer's machine has, and all of which make a run depend on
state garita cannot pin. A file written by the workflow at a known commit is an input like any
other: declared, versioned, and the same on every machine that reads it.

## Proposal

### 1. The input

`garita risk` takes `--approvals <path>`, a file in agent-cli-kit's approvals-file shape (its
RFC-5 and `schemas/approvals.schema.json`). No other command takes it. The kit's record defines
the fields; garita uses these:

- the head commit the file describes;
- the account that opened the pull request, and the account that pushed the head commit;
- each approval: the reviewer's account, the account's type as the forge reports it, and the
  commit the approval was given on.

Accounts are compared by their stable id only, never by their login, since a login can change
and be reused. A login is reported but never compared. garita reads the per-approval entries,
which carry the account type and the commit; the plain list of approver names carries neither, so
garita counts no seat from it alone.

The file lists the approvals that stand when the workflow writes it. A dismissed or withdrawn
approval is a review event, so the workflow runs again and writes a file without it; garita counts
what the file lists and needs no field for revocation.

**Where the file is trusted.** The file is not signed. It counts as evidence only in §6's
workflow: written and read in one CI run, by a workflow defined on the target branch, for a status
the forge requires, by `garita risk`, which runs no checks. Anywhere else the party being gated
could hand garita a forged file: on a developer's machine, where `garita merge` runs (RFC-1 §7),
or in a `garita run --trigger ci` that runs in a workflow the pull request defines or after the
pull request's own test code. So `garita run` and `garita merge` take no approvals file, and their
statuses never say a person approved (§5).

garita refuses an approvals file inside the repository's working tree, since a pull request could
commit one there. garita resolves the path, following symlinks and `..`; a file whose resolved
path is under the checkout root, or whose path cannot be resolved, makes the run `not-run` with
`error_kinds: ["usage"]`. Only a file the workflow writes outside the checkout counts.
`garita risk` writes nothing (RFC-3 §6), so it records the file's path and sha256 in the report
(§4), and a report names exactly the approvals it judged.

`describe` declares the option on `garita risk` (agent-cli-kit RFC-4 §6). A file that cannot be
read, fails the kit's schema, or breaks one of the kit's rules for a writer (the plain list of
approver names disagrees with the approvals on the head commit, or an account is listed twice)
makes the run `not-run` with `error_kinds: ["usage"]`.

**The commit garita judges.** A CI checkout is not always the pull request's head: `pull_request`
checks out a merge commit the forge makes, and `pull_request_target` checks out the base. garita
judges HEAD when HEAD is the file's head commit, or the second parent of HEAD when HEAD is a merge
commit whose second parent is the file's head commit. Anything else makes the run `not-run` with
`error_kinds: ["environment"]`: an approval count for another commit is not evidence for this one.
The class, the trailers (§3) and the merge base are those of the judged commit.

### 2. Who fills a seat

An approval fills one seat when all of these hold:

- it was given on the head commit garita judges. An approval given before the latest push does
  not count, whatever the forge keeps;
- the reviewer's account type is a person's (`User` on GitHub). A bot or an app never fills a
  seat, and garita never decides that from an account's name;
- with `author_counts: false`, the reviewer is neither the account that opened the pull request
  nor the account that pushed the head commit (see "Who the author is" below);
- with `requester_counts: false` (§3), the reviewer is not the person a `Requested-by` trailer
  names.

An account listed twice makes the file unreadable (§1), so no reviewer can fill two seats.

garita fails closed when the file leaves out what a rule needs. With `author_counts: false`, an
approval fills no seat while `pr_author_id` is missing or null (`author-unknown`), or while
`last_pusher_id` is missing or null (`pusher-unknown`), even when the matching login is present:
garita compares ids only, so it cannot show the reviewer is neither. A file without per-approval
entries fills no seat. Each such approval is reported with the rule it could not be judged by.

`approved` is the number of seats filled. `approvals` stays the number the class needs.

**Who the author is.** RFC-3 §3 names "the author" without saying which identity. garita reads
`author_counts` as covering the account that opened the pull request and the account that pushed
its latest commit, compared by account id. A git commit's author is an email with no account id,
so garita does not compare it with a reviewer. This is the same gap as open question 5: matching
an email to an account needs a mapping the file does not carry. It leaves part of the Motivation's
hazard open: when an agent pushes as a bot and keeps a person as the commit author, that person
did not open or push the change, so they can fill a seat for it.

**A change with no class.** When the merge base's policy cannot be read, the change has no class
and needs a person (RFC-3 §3, §6). At `ci` and `merge`, and in `garita risk --approvals`, a change
with no merge base has no class too, whatever the head declares, with `source: base-unreadable`:
otherwise a shallow clone of a pull request that deletes its `risk` section would be judged by no
policy at all. This changes what garita does today, which is to report no policy when there is
no merge base and the head declares no `risk` section (issue #85). A change with no class needs
one seat, filled under the rules above with `author_counts: false`, since there is no policy to
say otherwise. `approvals` stays `null`, as RFC-3 §6 reports it, and `approvals_met` is
`approved >= 1`.

**When agents act under a person's account.** If agents open and push pull requests with a
person's own account and token, that person is the author and the pusher of every change. The
forge does not let the author of a pull request approve it, so the approvals file never lists
them, whatever `author_counts` says. Setting `author_counts: true` changes nothing in that case,
and a class that needs a person can be met only by a second person.

garita does not special-case an account to work around this. The seat rules mean what they say
only when agents act through an identity of their own, such as a bot account or an app, so that
the person who reviews is not the author. Until a repository's agents have one, it keeps
`enforce: false`: garita reports `approved` and `approvals_met` as information, and the forge's
own rules decide who may merge. A `Requested-by` trailer cannot help, since it only removes seats.

### 3. `Requested-by`

A commit may carry a `Requested-by: Name <email>` trailer naming the person who directed the agent
that wrote it. garita reads trailers from the commits between the merge base and the head with
git, not from the file.

A class may set `requester_counts: false`, so a person who asked for a change cannot also approve
it. The trailer is written by the agent and garita cannot verify it, so it can only take a person
out of the seats, never put one in. A forged or wrong trailer makes the gate stricter, never
weaker.

Matching a trailer's person to a reviewer's account needs a mapping from email to account. The
kit's file does not carry one today. How a trailer garita cannot match to a reviewer is judged is
open question 5, and Phase 2 does not ship until it is answered.

### 4. What garita reports

The `risk` key (RFC-3 §6, garita's extended contract) gains:

| Key | Value |
|---|---|
| `approved` | Seats filled, or `null` only when no approvals file was given, whatever the class; always `null` from `garita run` and `garita merge` |
| `approvals_met` | `approved >= approvals`, or `approved >= 1` when `class` is `null` (§2); `null` when `approved` is `null` |
| `seats` | Each counted approval's account and the commit, and each approval that did not count with the rule it failed (`stale`, `not-a-person`, `author`, `pusher`, `requester`) or could not be judged by (`author-unknown`, `pusher-unknown`) |
| `approvals_file` | The file judged: `path` as resolved, and `sha256` of its bytes; `null` when no file was given |

`met` keeps its meaning: every system the class requires was reached. A change is cleared for its
class when both `met` and `approvals_met` are true.

### 5. Where it blocks

- **`garita risk --approvals`, in §6's workflow:** a change whose class needs a person, with
  `enforce: true`, and with `approvals_met` false, gets a `risk` finding at `error` naming how many
  seats are filled and how many are needed, and garita answers `fail`, exit 1. With
  `enforce: false` the same finding is at `info`. A repository that does not want garita to
  enforce approvals leaves `enforce: false` or sets `approvals: 0`.
- **With no class:** a change whose `class` is `null` gets the same finding at `error` from
  `garita risk --approvals` until its one seat is filled (§2). No policy was read, so no
  `enforce: false` or `approvals: 0` applies, and the change blocks until a person approves.
- **`garita risk` without `--approvals`** answers as RFC-3 §6 says, `pass` or `not-run`.
- **`garita run` at every trigger, and `garita merge`:** they never judge approvals. They report
  `approved: null`, and for a change that needs a person a `risk` finding at `info` saying that
  approvals are judged only by §6's `garita risk` status. A green `ci` or `garita/merge` status
  therefore never says a person approved. Branch protection must require §6's `garita risk`
  status for a repository whose classes need a person, and `garita merge` still never merges such
  a change itself in any `merge.mode` (RFC-3 §3): it posts its status and leaves the merge to a
  person, who can merge once the forge's required statuses are green.
- **At `commit` and `push`, and in an agent's session:** garita reports the class and
  `needs_person` as information and never blocks on approvals. An approval cannot exist before a
  pull request does.

The policy that decides the seats, `approvals`, `author_counts` and `requester_counts`, is read
from the merge base like the rest of the `risk` section (RFC-3 §3), so a change cannot change who
must approve it.

This is the one part of RFC-3's Phase 2 enforcement brought forward: the `risk` finding at `error`
for a missed approval. Enforcement of Systems 1 and 2 stays where RFC-3 puts it.

### 6. The workflow that writes the file

The file is written by a CI workflow that reads the forge, at the head commit, and re-run when a
review is submitted or dismissed. That workflow is shared CI code and is not garita's. garita
needs only that:

- it is defined on the target branch, so a pull request cannot change it, and runs under an event
  that takes its workflow from the target branch and runs with the target branch's permissions;
- it writes the file for the commit the run judges, outside the checkout (§1);
- it checks out the pull request's head commit, or the forge's merge commit whose second parent
  is that head, with enough history to reach the merge base, as `fetch-depth: 0` does. A checkout
  of anything else, such as `pull_request_target`'s default checkout of the base, makes the run
  `not-run` (§1), and a history too shallow to reach the merge base gives no class (§2);
- it runs `garita risk --approvals`, which runs no checks, with a released garita and the merge
  base's policy, and never a command the pull request supplies;
- branch protection requires that status for a repository whose classes need a person, which is
  why `garita risk --approvals` must fail when approvals are not met (§5). The `ci` and
  `garita/merge` statuses do not stand in for it.

Under `author_counts: false`, a writer that leaves `last_pusher_id` null makes every approval
`pusher-unknown`, so with `enforce: true` every class that needs a person blocks until the writer
fills it. The kit's record lets a writer leave it null until its pusher source is tested; a
repository in that state keeps `enforce: false` or accepts the block.

## Phases

- **Phase 1 of this RFC:** `garita risk --approvals`, §2's seat rules without `Requested-by`, the
  null class with no merge base, §4's keys, and §5's findings.
- **Phase 2:** `Requested-by` and `requester_counts`, once the approvals file carries an email
  for each reviewer and open question 5 is answered. It does not ship before then.

## Decided so far

Decided by the maintainer on 2026-11-28:

- **Approvals are counted in a new record,** this one, which RFC-3 cites, rather than an
  amendment to RFC-3.
- **The approvals file's shape belongs to agent-cli-kit,** so garita and urzua read one shape.
  This record cites it and does not define it.

## Open questions

1. **A person with two accounts.** Ids tell accounts apart, not people. Whether a repository can
   declare that two accounts are one person, so an author's second account fills no seat.
2. **Approvals from a team.** Whether a class can require that a seat be filled by a member of a
   named team, which needs the file to carry membership.
3. **Merge queues.** A queue tests a merged result whose commit no reviewer saw. Whether garita
   accepts the approvals of the pull request's head commit for the queue's commit, and how the file
   says which head it came from.
4. **A switch for approvals alone.** `enforce` is class-wide (RFC-3 §3), so a repository that turns
   it off because its agents share a person's account stops enforcing the systems its classes
   require as well. Whether approvals get their own switch, so a repository can report approvals
   and still enforce the rest.
5. **A trailer that matches no reviewer.** A `Requested-by` trailer can name a person garita cannot
   match to any reviewer's account. Whether such a trailer removes nobody, or fails closed, and
   whether approvals given in chat and recorded elsewhere should feed this. Phase 2 waits on the
   answer.

## Non-goals

- Reading reviews from the forge, or holding a token. The workflow writes a file; garita reads it.
- Deciding from an account's name that it is a bot.
- Letting a commit trailer add an approver.
- Replacing the forge's branch protection. garita's check is required by the forge; the forge
  still decides who may press merge.

## References

- RFC-3: risk classes, `approvals`, `author_counts`, the policy read from the merge base, and the
  `risk` key.
- RFC-1 §7: `garita merge`, `merge.mode`, and the local surfaces that take no approvals file.
- RFC-3 §3, "Who may merge": `garita merge` leaves a change whose class needs a person to a person.
- Issue #85 (https://github.com/urzuahq/garita/issues/85): no merge base and a head without `risk:`
  gives no class today; the code fix for §2's null class.
- agent-cli-kit RFC-4 §6: declaring a command's inputs in `describe`.
- agent-cli-kit RFC-5, the approvals file, and its draft `schemas/approvals.schema.json`: the
  file's shape and the rules for a writer
  (https://github.com/urzuahq/agent-cli-kit/blob/ab3fc805/docs/rfc/RFC-5-the-approvals-file.md).
