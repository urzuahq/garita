---
Stable-Id: 01M8SQ84T15M7CKDJG58GT00ME
Status: Draft
Date: 2026-12-01
Author: beauwilliams
---
# 11 — Approvals belong to the forge

> **Amended 2026-12-09, in answer to 'garita RFC-11: soften doctor's always-error lockdown rows?':
> 'a' (decision 1975).** Four lockdown rows, `doctor/review-bypassable`, `doctor/status-unpinned`,
> `doctor/rules-editable-by-app` and `doctor/review-count-low`, are no longer always `error`. Admin
> bypass is an accepted risk, and a merge made with a bypass is reported after the fact
> (`doctor/merged-with-bypass`). `doctor/branch-rewritable` is unchanged. See §3 and Decided so far.
> This record stays a Draft.

> **Amended 2026-12-02** by decision 784, which amends decision 643: garita is the one reader of
> GitHub's computed approvals for content-based needs, and still counts none itself; see Decided so
> far. This record stays a Draft.

## Summary

garita never counts approvals. The forge's required reviews do, set by rulesets or branch
protection on the target branch. garita's part is to say which change needs a person
(`needs_person`), to refuse to merge such a change itself, and to have `garita doctor` check that
the target branch really requires the reviews each class asks for. It accepts that a repository or
organization admin can bypass those reviews, and reports a merge made that way so a person can
revert it (§3).

One kind of need has no forge rule to count it: a content-based need, such as "this ADR needs the
deciders group". For it garita reads the approvals GitHub computes for the pull request and decides
whether the group is met, without counting any itself (§1).

Decided by the maintainer on 2026-12-01, in answer to "garita #83: who should count approvals,
garita or GitHub?": "c: GitHub counts" (decision 643). Decision 784 amends it for content-based
needs (Decided so far). This record replaces the closed pull request #83, a draft RFC-5 that was
never merged, in which garita counted approvals from a file a workflow wrote.

## Amends

- **RFC-3 §3, "The policy is read from the merge base".** From Phase 1, with #87's fix (PR #90),
  `needs_person` comes from the stricter of the merge base's and the target tip's policy (§2).
- **RFC-3 §3, "A broken policy on the target branch has a way back".** "a person must approve it"
  becomes: the `garita/needs-person` status fails, and only a ruleset bypass held by an actor
  listed in `risk.people` clears it (§6).
- **RFC-3 §3, "Observe before enforcing".** "its requirements decide nothing" holds for every
  requirement but one: `garita/needs-person` fails in a policy with `enforce: false` too (§6).
- **RFC-3 §3, `author_counts`.** It is reported only. garita does not apply it to a class's
  `approvals`; the forge's own exclusions apply instead: GitHub never counts the opener's approval,
  and last-push approval excludes the last pusher (§5). For a content-based need garita excludes
  the author, bots and the last pusher itself (§1).
- **RFC-3 §3, "Who may merge".** Decision 784 changes "garita cannot see who approves on the
  forge". For a class's `approvals` it stays true and is the design: garita does not look, and the
  forge's required reviews decide. For a content-based need garita does read who approved, from
  what GitHub computes (§1). It still cannot see who presses merge. In the table, `approvals: 1`
  is met by required code-owner review on owned paths; `approvals` of 2 or more needs a review
  count the forge enforces for those paths (§4). RFC-3's own text is amended separately (PR #92
  amended §3); this record does not edit it.
- **RFC-1 §7 and RFC-3 §3, "Who may merge".** `garita merge` refuses `merge.mode: auto` and
  `admin` for every change until #87's stricter-of-two rule is in (§7).
- **RFC-3 §6, `approved`.** It stays `null` in every report and now means "garita does not count a
  class's approvals; the forge does". Decision 784 does not make it a number: whether a
  content-based need is met is read, not counted, and is reported apart from `approved`. Its shape
  aligns with agent-cli-kit's contracts RFC once that is merged. RFC-3's "RFC-5 is to make it the
  number of seats" points to the draft in #83, which was never merged; no record makes it a number.
  RFC-3's own text is amended separately.
- **RFC-3, Non-goals, "Verifying who approved a change on the forge".** Decision 784 changes it
  from a non-goal for good. It stays a non-goal for a class's `approvals`, where the forge's
  required reviews are the check. For a content-based need, garita reads who approved from what
  GitHub computes (§1). RFC-3's "RFC-5 is to decide how garita reads approvals" points to the draft
  in #83, which this record replaces. RFC-3's own text is amended separately.
- **RFC-7, "Its findings do not block".** While open question 1 is open, an escalation to a class
  that needs a person fails `garita/needs-person` whenever it exists (§6).
- **RFC-9 §1 and References.** RFC-9's mentions of "RFC-5" point to the approvals record that was
  never merged (#83), which this record replaces. §1's note that under that draft a missing
  approval would be information no longer applies: garita reports no missing approval of a class,
  and an unmet content-based need fails `garita/needs-person` (§6). §1's
  "Nothing blocks on the class" gains the same exception as RFC-3 §3: `garita/needs-person` fails
  under `enforce: false` (§6).

## Motivation

#83 had garita count approvals from a file a target-branch workflow wrote, with its own rules for
who fills a seat. Six review rounds kept finding holes in that model: the change's author under a
second account, machine users the forge types as people, earlier pushers, approvals given before
the latest push, merge queues whose commit no reviewer saw. Each fix rebuilt a piece of what the
forge already enforces, outside the forge, where it is harder to get right and harder to audit.

The forge already counts. Its required reviews read CODEOWNERS from the base branch, dismiss stale
approvals, and can require approval of the most recent push. What it cannot know is which changes
garita's classes say need a person, and whether the rulesets match the classes. That is the gap
this record fills.

## Proposal

### 1. Counting

garita never counts approvals. The forge does, through settings on the target branch: CODEOWNERS,
required approving reviews, dismissal of stale reviews, and approval of the most recent push. The
forge reads CODEOWNERS from the base branch, so a change cannot edit its own reviewers.

`risk.approved` stays `null` and means "garita does not count a class's approvals" (RFC-3 §6). No
`--approvals` flag is built, and garita reads no approvals file.

**Content-based needs (decision 784).** Some needs are not a path a CODEOWNERS line owns. urzua
emits "needs group X" for them and no longer judges who approved. No forge rule counts such a need,
so garita reads the approvals GitHub computes for the pull request and decides whether group X is
met. It keeps no tally, file or seat rule of its own.

garita reads the reviews GitHub reports for the pull request and applies these rules:

- Only approvals whose `commit_id` equals the head SHA count. This is garita's own filter.
  GitHub's dismissal of stale reviews stays on, as decision 784 says, but garita does not rely on
  it alone.
- A user's latest review decides for that user, ignoring `COMMENTED` and `PENDING` reviews, as
  GitHub does. If it is `APPROVED` at the head, the user may fill group X. A later
  `CHANGES_REQUESTED` review on any commit, or a latest review whose state GitHub reports as
  `DISMISSED`, means that user's approval does not count. That is stricter than GitHub: a request
  for changes that is later dismissed still cancels the same user's earlier approval at the head,
  until they approve the head again.
- A need "group X" is met only by approvals from members of X: the `logins` the need lists,
  compared with a reviewer's GitHub login in any ASCII case. A need that lists nobody is met by
  nobody. garita reads no GitHub team for it. One approval from a member of X meets the need unless
  urzua's finding states a count. Settling counts is an open point (open question 1).
- A list of logins counts only when it was the target branch's: the commit the need names in
  `resolved_at` must be the target tip or on its first-parent line, so a pull request cannot list
  its own approver. A commit that came in on a merged branch does not count, since a list put in
  and taken out there was never the target's. A rebase merge puts each commit of a pull request on
  that line, so a repository that gates this way should merge by squash or by merge commit only
  before it requires the status. For a pull request behind its target, the list is the merge
  base's. The author picks that base, so someone taken off the list can still meet a need on a
  branch made from a commit before that, with no time limit, unless the forge requires branches to
  be up to date. A list with no such commit, or a `logins` that is not a list of names, leaves the
  need unmet.
- A list of logins counts only when a change to the file that holds it, `.urzua/config.yaml`, and
  a change to garita's own policy both need a person, at the target tip and at `resolved_at`. So a
  repository that names approvers lists that file under `risk.protected`, in CODEOWNERS and in
  urzua's own gate. A link there is refused, since the file it leads to may not be protected. A
  pull request whose merge base is older than the protection is refused until its branch is
  updated from the target.
- What that does not show: whoever adds the protection, or puts it back, vouches for the list as
  it stands then, since garita does not look at how it came to be. And it reads garita's policy
  only; whether CODEOWNERS asks the forge for that person is `doctor`'s to report
  (`doctor/codeowners-gap`, §3).
- A login is a name, not an account. When someone on the list gives up their GitHub name and
  another account takes it, that account counts until the list is changed.
- Every unreadable state fails closed. A failed, partial or forbidden read leaves the need unmet,
  so `garita/needs-person` fails. That covers the reviews API failing or paging out, group X
  being empty, and any input to an exclusion (the author, the pusher of the head, a reviewer's user
  type) that cannot be read.

The shape of a need, and of the report of whether it is met, aligns with agent-cli-kit's contracts
RFC once that is merged; this record names no field.

Each exclusion has one source:

| Exclusion | From |
|---|---|
| a stale approval, from before a later push | garita, by the `commit_id` filter above; also GitHub's ruleset setting that dismisses stale reviews on push (`doctor/review-stale-kept`, §3) |
| the pusher of the head commit | garita, from the sender of the pull request's `opened` or `synchronize` event that set the head SHA. When that cannot be read, the pusher is unknown and the need is unmet. GitHub's "approval of the most recent push" setting gates only the forge's required review and does not filter the reviews garita reads. `doctor` still checks that setting (`doctor/review-last-push-not-required`, §3) as a second layer |
| the change's author | garita, from the pull request's author as GitHub reports it |
| a bot: a review whose user type is `Bot` | garita, from the review's user type. Such an account never fills group X. GitHub reports a machine user as `User`, so keeping machine users out of group X is the group's own membership |
| an account that is not a member of X | garita, from GitHub's latest review per user, which counts only when it approves the head, and the logins the need lists |

### 2. `needs_person`

garita reports `needs_person` from the policy it judges. Today that is the merge base's (RFC-3
§3), and a change with no merge base has no class and needs a person (#85, fixed by #86). In
Phase 1, with #87's fix (PR #90), it is the stricter of the merge base's and the target tip's
policy. That is garita's role in a class's approvals: it says which change needs a person, never
whether one approved. For a content-based need it also reads whether the group is met (§1).

### 3. `garita doctor` checks the forge enforces it

**What it judges.** `doctor` reads the `risk` section at the target branch's tip, not the working
tree. The target branch is `--base`, else the base RFC-1 §2 picks. `doctor` always checks the
forge's default branch as well, and reports a base that names another branch as
`doctor/base-not-default`, a `warning`. Pull requests into any other branch are not judged. A class
"needs a person" when its `approvals` is 1 or more.

**What it reads.** The rules that apply to the branch, from
`GET /repos/{o}/{r}/rules/branches/{branch}`; then each `ruleset_id` they name, from
`GET /repos/{o}/{r}/rulesets/{id}`, or `GET /orgs/{org}/rulesets/{id}` for an organization
ruleset. Only rulesets whose `enforcement` is `active` count. Since the branch endpoint may list
active rules only, inactive ones come from `GET /repos/{o}/{r}/rulesets?includes_parents=true`: a
rule found only in an `evaluate` or `disabled` ruleset is `doctor/ruleset-not-active`. Branch
protection is read after `GET /repos/{o}/{r}/branches/{branch}`; a protection 404 that its
`protected` field does not explain is unreadable. Each of these is `doctor/rulesets-unreadable`: a
readable ruleset without `bypass_actors` or `enforcement`, which the API omits for a token without
admin access; a `ruleset_source_type` other than `Repository` or `Organization`; and an
unexplained 404.

**`risk.people`.** A key in the `risk` section (RFC-3 §3), read from the target tip. It lists the
bypass actors the repository names as people, typed as the rulesets API types them,
`{actor_type, actor_id}`, and limited to `Team` and `OrganizationAdmin`. `OrganizationAdmin` is
matched by its type alone. It applies only to the ruleset that requires `garita/needs-person`
(§6). An empty or missing list accepts no bypass. A team's bypass may reach members of its child
teams, so the listed teams' child teams must hold people too; `doctor` does not check this. It was
new beyond decision 643, and the maintainer confirmed it on 2026-12-10 (decision 2991), asked
"garita: confirm the risk.people key (who may clear garita/needs-person)" and answering "Confirm as
specified, OrganizationAdmin only for now (recommended)". An `actor_id` given for
`OrganizationAdmin` is ignored. A garita older than Phase 1 rejects the key as unknown, so a policy
that sets it is unreadable there, which fails closed.

**What it requires,** for the classes that need a person:

| Requirement | Finding when missing |
|---|---|
| a pull request before merging | `doctor/review-pr-not-required` |
| review from code owners, set by a ruleset; classic protection alone, with a review count of 0, is not accepted, since whether it still asks code owners is not settled | `doctor/review-codeowners-not-required` |
| dismissal of stale reviews on push | `doctor/review-stale-kept` |
| approval of the most recent push | `doctor/review-last-push-not-required` |
| for every class with `approvals` of 2 or more, per-path `required_reviewers` naming a team with that minimum, whose `file_patterns` cover every pattern of the class (§4) | `doctor/review-count-low`, a `warning` |
| on the rules above, on the rules below, and on any ruleset that requires a garita status, no bypass actor other than an admin's (below) and §6's, and `bypass_pull_request_allowances` empty | `doctor/review-bypassable`: `info` when the only bypass is an admin's, otherwise `warning` |
| branch deletion and force pushes blocked: the `deletion` and `non_fast_forward` rules, or `allow_deletions` and `allow_force_pushes` false | `doctor/branch-rewritable` |
| an active ruleset or branch protection requiring `garita/needs-person`; the ruleset that requires it holds no other rule, and its bypass actors are all in `risk.people` | `doctor/needs-person-not-required` |
| `garita/needs-person` judged against the current target tip: `strict_required_status_checks_policy: true` on its ruleset, or a merge queue on the target branch, or a poster that re-judges open pull requests on each push to the target | `doctor/needs-person-stale` |
| CODEOWNERS covering every path of every such class (below) | `doctor/codeowners-gap` |
| no CODEOWNERS line the forge ignores, and the file under 3 MB, the size above which the forge ignores it; a file over that counts as absent | `doctor/codeowners-ignored` |
| all three CODEOWNERS locations (`.github/CODEOWNERS`, `CODEOWNERS`, `docs/CODEOWNERS`) owned in the active file and in a class that needs a person, whether or not each file exists | `doctor/codeowners-unprotected` |
| every required garita status pinned to an App whose credentials agents don't hold (a ruleset's `integration_id`, or `app_id` in branch protection), never GitHub Actions (integration 15368), with its key as §6 says | `doctor/status-unpinned`, a `warning` |
| Actions not allowed to approve pull requests (`can_approve_pull_request_reviews` false, from `GET /repos/{o}/{r}/actions/permissions/workflow`) | `doctor/actions-can-approve` |
| no App installation but the pinned status App holds write on `administration`, `organization_administration` or `members`, or on `repository_custom_properties` or `organization_custom_properties` when an applicable ruleset targets repositories by property (from `GET /orgs/{org}/installations`) | `doctor/rules-editable-by-app`, a `warning` |

It also reports an owned path that no class needing a person matches, as `doctor/codeowners-drift`,
an `error` by default (decision 3011) and a level a config may set (`doctor.levels`, below).
These finding ids are garita's extended contract (RFC-1 §5), not the shared contract.

**`doctor.levels`.** A top-level section of `.garita/config.yaml`, read from the target tip like
`risk`, that maps a finding id, without its `doctor/` prefix, to `info`, `warning` or `error`:

```yaml
doctor:
  levels:
    codeowners-drift: warning
```

Only a finding whose level this section leaves open may be set, which today is
`codeowners-drift`. A config that names any other finding is a configuration error at
`doctor.levels.<id>`: one whose level this section fixes (every other finding of this section, such
as `rulesets-unreadable`, which fails closed, or `branch-rewritable`), and one that is no finding at
all. A key may lower no finding RFC-11 fixes, so the policy's lockdown rows and the reads that fail
closed cannot be softened by a config. A level set here wins over the `enforce`-derived default
below, in both directions: `codeowners-drift: error` holds under `enforce: false`, and `info`
holds under `enforce: true`. With no key, `codeowners-drift` is an `error` under `enforce: true`
and a `warning` under `enforce: false`, as every finding without a level of its own is. Since
`doctor` reads the whole config at the target tip, a garita older than this key rejects `doctor` as
unknown, which makes the config unreadable there and fails closed. The set of findings that may be
set grows only by amending this section.

**`doctor.needs_person_app`.** A key of the same section, a positive integer: the id of the App that
posts `garita/needs-person` (§6). With it set, `doctor/status-unpinned` reports a required
`garita/needs-person` status pinned to any other `integration_id` (`app_id` in branch protection),
GitHub Actions or none included, and names the configured id and the one it found. With it unset,
`doctor` cannot know the App, so any App but GitHub Actions passes. The level stays a `warning`; the
key does not set it. Anything but a positive integer is a configuration error at
`doctor.needs_person_app`.

**Accepted risk: admin bypass (decision 1975).** An organization admin or a repository admin can
bypass the review rules, and the organization accepts that. It is the default stance and no key
declares it. An admin bypass is the `OrganizationAdmin` actor, the repository `admin` role, or
`enforce_admins` off in branch protection. The stance assumes no agent identity holds an admin
role, so the forge's required review on protected paths stays the one boundary for agents. `doctor`
does not check that assumption, and a repository using RFC-1 §7's `merge.mode: admin` breaks it by
giving garita's identity one (open question 7). A bypass held by any other actor, such as an App, a deploy key or a
non-admin team, is not accepted and is a `warning`.

Each softened row, and why:

- `doctor/review-bypassable`: `info` for an admin bypass, which the organization has accepted;
  `warning` for any other bypass, which nobody has.
- `doctor/status-unpinned`: `warning`. An unpinned status can be forged, but the forge's required
  review holds on protected paths whatever the status says, and `doctor` cannot verify the pin to
  the needs-person App until it knows that App's id (open question 5).
- `doctor/rules-editable-by-app`: `warning`. The agents' App can reach the rules, which is worth
  fixing, but nothing has accepted it, so it is not `info`.
- `doctor/review-count-low`: `warning`. Per-path `required_reviewers` may not be available on every
  plan (open question 2), so the gap is reported, not made a blocker.

`doctor/branch-rewritable` keeps its level, `error` under `enforce: true` as before: a force push or
a deletion removes history that a revert cannot restore.

**Merged with a bypass.** `doctor/merged-with-bypass` is a `warning`, reported for each push to the
target branch, by a merge or a direct push, that went through a bypass of a review rule of this
section on a change that needs a person, or of the ruleset requiring `garita/needs-person`. `garita
doctor` pages through every rule suite for `ref=refs/heads/<target>` with `rule_suite_result=bypass`
and `time_period=month` (`GET /repos/{o}/{r}/rulesets/rule-suites`), so a cancelled or skipped run
misses nothing in that window, and reads each one with `GET
/repos/{o}/{r}/rulesets/rule-suites/{id}`. A suite counts when one of its `rule_evaluations` with
`result: fail` and `enforcement: active` is a review rule of this section or the needs-person
ruleset. A suite whose only such evaluation is the needs-person ruleset, pushed by an actor in
`risk.people` (a member of a listed team, or an organization admin when `OrganizationAdmin` is
listed), is §6's clearance and does not count; any other actor's bypass of it does. A suite whose
failed rules are all something else, such as another status check, does not count. A suite with a
failed `non_fast_forward` or `deletion` evaluation is not this finding either (below). Whether the
push needs a person is judged on `before_sha..after_sha` under §2, with `before_sha` as the merge
base and `after_sha` as the tip; a bypass of the needs-person ruleset by an actor outside
`risk.people` is reported whatever §2 says, since its failed evaluation shows a need, content-based
ones included (§1), was unmet. The evidence is the rule suite id, the actor, `before_sha` and
`after_sha`, the pull request when `GET /repos/{o}/{r}/commits/{after_sha}/pulls` finds one, and the
failed active evaluations. Its `next_action` is to revert the change; the revert is a pull request
like any other and needs the same review. The finding is reported on each run until the suite leaves
the window. A bypassed force push or deletion cannot be undone by a revert, and
`doctor/branch-rewritable` checks only that the rules exist, so such an event is not reported (open
question 9). Branch protection records no rule suite, so a bypass of classic protection is not
reported (open question 6). A refused rule-suites read is a `doctor/rulesets-unreadable` finding at
`warning`, not `error`, until open question 8 is settled.

**Rules that can be edited.** `doctor` sees the rules at one moment. An App that can write
administration settings can add a bypass, disable a ruleset or widen an environment, merge, and
put them back. One that can write custom properties can move a repository out of a ruleset that
targets by property, and one that can write members can add itself to an owning team or a team in
`risk.people`. `doctor/rules-editable-by-app` reports such an installation. When the installations
cannot be read, that is `doctor/rulesets-unreadable`. Organization rulesets, which a repository's
administration permission cannot change, are preferred over repository rulesets.

**Coverage.** Coverage is decided by patterns, not by the files that exist today, so a path added
later is covered too. A class's patterns are its `match` paths; the highest class's also include
the built-in protected set (`.garita/**`, `.github/workflows/**`, `**/*.[tT][lL][aA]`,
`**/*.[qQ][nN][tT]`) and the configured `protected` entries; and a class an RFC-7 `escalate` entry
names includes that entry's `tests` and `expected` globs.

CODEOWNERS is read the way GitHub reads it: the last matching line wins, a matching line with no
owners removes ownership, matching is case-sensitive, and there are no `[ ]` ranges, no `!`
negation and no escaped `#`. A line using that syntax matches nothing, so it covers nothing: no
such line covers `**/*.[tT][lL][aA]`. For each pattern of a class that needs a person, an owned
line must cover it, and no later line may take any path it may match: a later line with no owners,
or with other owners, is a gap unless it is provably disjoint from the class pattern, for example
by a literal prefix. A pattern `doctor` cannot decide is a gap.

The `default` class, or the highest class when `default` is omitted, is judged only against paths
no `match` rule names: when it needs a person, CODEOWNERS must have an owned `*` line, and a later
line counts against it only where it may match such a path. Lines that
`GET /repos/{o}/{r}/codeowners/errors?ref=<target>` returns are treated as absent.

**Severity and report shape.** Except where this section gives a level,
a finding is an `error` in a policy with `enforce: true` and a `warning` in a policy with
`enforce: false`. A level it gives holds whatever `enforce` says, and a level a config sets with
`doctor.levels` wins over the `enforce`-derived default. A forge read
that fails (no token, a token the API refuses, or one source readable and another not, such as
branch protection without organization rulesets) is a `doctor/rulesets-unreadable` finding at
`error` naming what could not be read, except a refused rule-suites read, which is a `warning`
(above). The checks that need the missing source are not reported as
passing. The run's other checks still report, so the whole run is not `not-run`.

### 4. `approvals` and the review count

A branch-wide review count applies to every path, including those of classes with `approvals: 0`.
The preferred setup is a ruleset count of 0 with code-owner review required: owned paths then need
an owner's approval and other paths need none. Required code-owner review meets `approvals: 1`.

`approvals` of 2 or more is met only by per-path `required_reviewers` rules that name a team and
give the class its count as the minimum, where the forge offers them. Their `file_patterns` must
cover every pattern of the class under §3's overlap rule, and a pattern `doctor` cannot decide is a
gap. How those rules match paths is open question 2. A branch-wide count does not meet it: any
account with write access fills those seats, Apps included.

### 5. What the forge's review proves, and what it does not

A forge review proves that an account with the access the rules ask for approved the current head.
The same holds for the approvals garita reads for a content-based need (§1): they prove an account
in group X approved the head, and no more. They do not prove:

- that the account is a person, for a class's `approvals`. A code owner, or a member of an owning
  team, that is the agents' App or a machine user fills a seat. Keeping those accounts out of
  CODEOWNERS and owning teams is the organization's job, through the agents' App identity and its
  rulesets. Members of a child team count as code owners for its parent team, so a machine user in
  a child team fills the parent's seats. A content-based need is carved out: garita excludes bots
  and the agents' App and machine users itself (§1), so none of them fills group X.
- that the approver is not the change's author in every sense. The forge excludes the opener and,
  with last-push approval, the last pusher; for a content-based need garita excludes the author,
  bots and the last pusher itself. An earlier pusher, the commit author and an author's second
  account can still approve.

garita does not try to close these.

### 6. Needs with no static path

Some changes need a person for reasons no CODEOWNERS line expresses: an escalation for weakened
tests (RFC-7), a class garita cannot read, a change with no merge base, a change whose class needs a
person only through the old path of a file it renames or deletes, since whether the forge asks that
path's owners is not settled, and a change whose class needs a person under the merge base's policy
but not under the target tip's, since `doctor` checks coverage against the tip only. For these
garita posts a required status, `garita/needs-person`. It also covers the content-based needs of
§1. The status is `success` only when every need it covers is met, whatever `enforce` says:

- A content-based need is met when GitHub's approvals at the head meet group X (§1, decision 784).
  Any read that fails, is partial or is forbidden leaves it unmet (§1).
- While open question 1 is open, a need with no static path is never met by approvals: the status
  fails whenever one exists. An RFC-7 escalation, a class garita cannot read, a change with no
  merge base, and a rename or deletion whose old path needs a person all stay in this group.

Only a ruleset bypass by an actor listed in `risk.people` clears a failing status, whatever needs
it covers: a `Team`, or `OrganizationAdmin`, which names every organization admin and is matched by
its type alone (§3). No other actor type is accepted. A bypass covers a whole ruleset, so the
ruleset requiring the status holds no other rule, and the review rules in §3 have no bypass but an admin's (§3, accepted risk).

**When it is judged.** The poster re-judges the status on push to the head and to the target
branch, and on a review that is submitted, dismissed or edited, since that changes what GitHub
reports. The status may pass only from a poster that meets the no-head-code rule below. A
`pull_request_review` run takes its workflow file from the pull request's merge ref, so it cannot
be that poster. A review event must reach a target-branch poster, for example through
`workflow_run` or an equivalent, as open question 5's answer does. The poster's workflow passes
`--only-failure` to garita for a review event until the repository sets
`vars.GARITA_NEEDS_PERSON_OQ5_CONFIRMED` to `true`; until then a review event cannot turn the
status to passing on its own. It only re-judges toward failure, so after an approval the status
passes on the next run of a target-branch poster, such as the next push.

**Who can post it.** A status is only as strong as the credentials that can post it:

- It is pinned to an App other than GitHub Actions. Pinned to integration 15368, any branch's
  `on: push` workflow with `statuses: write` can post success to another pull request's head.
  `doctor` learns
  which App from `doctor.needs_person_app` (§3).
- The App's key lives only in an environment whose deployment-branch policy allows only the target
  branch, or outside Actions. A key kept as a repository secret is readable by any workflow a branch
  adds. `doctor` reads `GET /repos/{o}/{r}/environments/{env}` and
  `GET /repos/{o}/{r}/environments/{env}/deployment-branch-policies`, and requires a non-null
  `deployment_branch_policy` with `protected_branches: false` and `custom_branch_policies: true`,
  and exactly one policy, of type `branch`, naming the target branch with no glob.
- The job that posts it runs no code from the head: it reads the change's paths from git, not from
  the pull request files API, which stops at 3000 files, and the target tip's policy. It takes the
  base and target branch from its own configuration, never from the triggering run's payload
  (`head_branch`, `pull_requests`).
- A commit status belongs to a commit, not a pull request, so the job judges a commit against the
  target branch only. A commit proposed into two branches is judged for one.

`doctor` cannot verify a key kept outside Actions, or that the job runs no head code (open question
5). A `pull_request_review` run takes its workflow file from the pull request's merge ref, not the
target branch. `doctor/status-unpinned` is a `warning` whenever any of these cannot be verified,
whatever `enforce` says, and until `doctor` knows the needs-person App's id (open question 5) it
carries that warning on every repository, one in observe mode included.

**Merge queues.** The status must also be posted on the queue's `merge_group` commit (RFC-1 §7).
That commit's branch, `gh-readonly-queue/...`, is not one the environment allows, so the status is
posted from a `workflow_run` workflow or from outside Actions. A `workflow_run` workflow runs at
the default branch's ref, so the environment admits it only when the target is the default branch
(open question 5). When nothing posts it, the queue blocks, which fails closed.

### 7. `garita merge`

No `garita merge` command exists yet; RFC-1 §7 plans it. When it is built, it refuses
`merge.mode: auto` and `admin` for any change that needs a person (RFC-3 §3, "Who may merge"), and
refuses both modes for every change until #87's stricter-of-two rule is in. In `status` mode it
posts its status and leaves the merge to the forge's review rules.

### 8. Chat approvals and other evidence

An in-session chat approval (planned in a later record) can clear an agent's session gate only. It
never fills a forge review seat. Signed approvals that another tool's decider rule accepts in CI do
not fill a forge review seat either. On a code-owned path a forge review is still needed.

## Phases

- **Phase 1:** #87's stricter-of-two rule (PR #90); §3's checks in `garita doctor`; §6's
  `garita/needs-person` status, passing a content-based need on GitHub's approvals and failing
  closed for a need with no static path; `doctor/merged-with-bypass` (§3). `doctor` keeps
  `doctor/status-unpinned` as a warning until it knows the needs-person App's id (open question 5).
- **Phase 2:** whatever open question 1 decides.

## Decided so far

Decision 784 amends decision 643 ("c: GitHub counts"). The maintainer was asked: "Amend decision
643: garita may read GitHub's approvals for content-based needs". They answered on 2026-12-01, in
chat: "amend 643 as described". The described text:

> 643 said garita never counts approvals. Under your option (b), garita becomes the one reader of
> what GitHub has already worked out: an APPROVED review on the current commit from a member of the
> needed group, excluding the author, bots and the last pusher. It applies only to needs CODEOWNERS
> can't express, such as a record's Status moving or a test being weakened. GitHub stays the ledger
> and keeps its own stale-review dismissal. urzua then stops checking approvers and only says
> 'needs group X'.

This record was amended on 2026-12-02. The maintainer also said on 2026-12-01 of the plan this
follows: "in terms of the plan, I think everything looks good ... Yeah, I'm happy with the direction
of everything.":

- **The decision.** garita is the one reader of GitHub's computed approvals for content-based needs:
  an approved review on the current commit from a member of group X, excluding the change's author,
  bots and the last pusher. It applies only to needs CODEOWNERS cannot express. urzua emits "needs
  group X" and stops judging approvers. GitHub stays the ledger and keeps its own stale-review
  dismissal. garita reads what GitHub computed and decides whether group X is met. It counts nothing
  itself.
- **Why.** A need such as "this ADR needs the deciders group" has no CODEOWNERS line, so no forge
  rule counts it. The draft said garita reads no reviews, which left it no way to judge it.
- **What changes.** The Summary, §1, §2, §5, §6 and Non-goals say garita reads GitHub's computed
  approvals for content-based needs. `garita/needs-person` may pass when they meet group X, fails
  closed on any unreadable state, and is re-judged on `pull_request_review` toward failure only
  until open question 5 is settled (it was, on 2026-12-14; review events now wait on the repository
  variable `GARITA_NEEDS_PERSON_OQ5_CONFIRMED` instead). Open questions 1 and 5 are amended. The Amends entries on
  `approved`, the RFC-3 non-goal, "Who may merge" and `author_counts` say what 784 changes in RFC-3,
  and that RFC-3's text is amended separately.
- **What does not change.** The forge counts a class's approvals through its own rules (§3, §4).
  `approved` stays `null`. `doctor` checks the forge's settings as before.

Decision 1975. The maintainer was asked: "garita RFC-11: soften doctor's always-error lockdown
rows?", because `doctor` was never clean on a real repository and the organization had already
accepted an admin bypass. They answered on 2026-12-09, through the status page: "a) Make those four
warning or info, record admin bypass as an accepted risk, and add a post-merge 'merged with bypass'
finding with a revert next_action. Keep branch-rewritable (force push and deletion) at error."

- **The decision.** `doctor/review-bypassable` is `info` for an admin bypass and `warning` for any
  other; `doctor/status-unpinned`, `doctor/rules-editable-by-app` and `doctor/review-count-low` are
  `warning`. Admin bypass is an accepted risk, by default and with no key. A merge made with a
  bypass is reported as `doctor/merged-with-bypass`, with a revert as its `next_action`.
  `doctor/branch-rewritable` keeps its level, `error` under `enforce: true`.
- **Why.** Four always-error rows made `doctor` never clean, which teaches readers to ignore it. The
  agents are cooperative but fallible, and the forge's required review on protected paths is the one
  boundary; an admin's bypass is a person's act, so it is reported after the fact, not forbidden.
- **What changes.** §3's table, severity text, a new accepted-risk text and
  `doctor/merged-with-bypass`; §6's bypass sentence and its "carries that warning" text; the
  Summary and Phase 1; open questions 2 and 5, and new open questions 6 to 9.

Decision 2991. The maintainer was asked: "garita: confirm the risk.people key (who may clear
garita/needs-person)". They answered on 2026-12-10: "Confirm as specified, OrganizationAdmin only for
now (recommended)".

- **The decision.** `risk.people` stands as §3 specifies it: bypass actors typed
  `{actor_type, actor_id}`, limited to `Team` and `OrganizationAdmin`, read from the target tip, and
  an empty or missing list accepts no bypass. garita's own policy lists `OrganizationAdmin` only for
  now.
- **What changes.** §3's `risk.people` paragraph records the confirmation in place of "the
  maintainer's to confirm".

Decision 3011. The maintainer was asked: "garita doctor: what level is CODEOWNERS drift?". They
answered on 2026-12-10: "We are going to have it as error, but this should be configurable and user
configurable the level."

- **The decision.** `doctor/codeowners-drift` is an `error` by default, and a repository may set
  its level to `info`, `warning` or `error` in its config. The key is `doctor.levels`, a mapping of
  finding id to level, so that further findings can be made settable later without a new key.
  Only a finding whose level RFC-11 leaves open may be set: a config that names a finding whose
  level is fixed, or one that does not exist, is a configuration error.
- **What changes.** §3 gives `codeowners-drift` the level `error` and adds `doctor.levels`, and
  says an explicit level wins over the `enforce`-derived default. Today's `enforce: false` result,
  a `warning`, holds while the key is unset.
- **What does not change.** Every other finding keeps its level; none of them can be set.

Decision 3719. The maintainer was asked to confirm open question 5's proposed answer: a dedicated
garita needs-person App, its key only in the environment `garita-needs-person` with a single branch
policy naming `main`, and the poster on `main`. They answered in chat on 2026-12-14, after the design
was explained: "Okay, cool. Let's do it. It's good to dog food." The answer is recorded as decision
3719, "Confirm", and they then created the App and the environment.

- **The decision.** Open question 5's answer stands as written: the App, where its key lives, the
  environment's branch policy, the poster and its triggers, and how reviews reach it.
- **What changes.** Open question 5 is marked answered, and §3 (the `doctor/status-unpinned`
  row), §6 ("Who can post it" and the review-event sentence), Phase 1 and the Decision 784 entry
  now say what waits on what. Once the App exists, its id is written in the repository's garita
  configuration, which `doctor` reads from the target tip like the rest of the policy (the key is
  added with that change); `doctor/status-unpinned` then reports a `garita/needs-person`
  requirement pinned to any other App. Until then `doctor` checks only that the pin names an App
  other than GitHub Actions.
- **What does not change.** `doctor/status-unpinned` stays a `warning`. Review events keep posting
  only `failure` until the repository sets `vars.GARITA_NEEDS_PERSON_OQ5_CONFIRMED` to `true`, a
  setting the maintainer makes.

**A group is met from the logins a need lists (decision 5533, 2026-12-25).** Asked whether garita
may accept an approval from the people urzua lists by name, the maintainer said yes, on these terms:
one approval from the list is enough; the list is read from the target branch; a list that is
missing or cannot be read keeps the status failing; and bots, the change's author and the last
pusher never count. It answers how a need's `logins` map to the forge's accounts, which open
question 1 left open.

## Open questions

1. **Needs with no static path.** Decision 784 settles that a content-based need passes on GitHub's
   approvals at the head (§6). What is open is the needs §6 lists with no static path, which have
   no group X for approvals to meet. The options for them:
   - (a) the status fails only when such a need exists and none of the change's paths has a code
     owner, cleared by a bypass an actor in `risk.people` holds;
   - (b) generated CODEOWNERS entries for paths that can escalate, such as test globs;
   - (c) accept the gap and report it.

   Until it is answered, §6's fail-closed form holds for them.
   Also open:
   - How many members of group X must approve a content-based need. Until settled, one approval from
     a member of X meets it, and a need whose finding carries a field garita does not understand,
     such as a count, stays unmet.
2. **Per-path required reviewers.** Whether the forge's per-path `required_reviewers` rules are
   available on the plans of all five of the organization's repositories, and how their
   `file_patterns` match paths. Until both are settled, any class with `approvals` of 2 or more is
   `doctor/review-count-low` as a `warning`.
3. **CODEOWNERS in the protected set.** Whether `CODEOWNERS`, `.github/CODEOWNERS` and
   `docs/CODEOWNERS` join the built-in protected set (RFC-3 §3, RFC-9 §2), which this record
   prefers. It changes a decision RFC-9 records, so it is the maintainer's. Either way,
   `doctor/codeowners-unprotected` requires all three to be owned, whether or not each exists, since
   a file added at a higher-precedence location replaces the one in use.
4. **The kit's approvals file.** #83 cited agent-cli-kit RFC-5, the approvals file (at commit
   ab3fc805). garita will not read it. Whether anyone else still needs it is open.
5. **Verifying who posts `garita/needs-person`.** How `doctor` learns which environment holds the
   posting App's key, and how it can verify a key kept outside Actions, a posting job that runs no
   head code and takes nothing from the triggering payload, and whether a `workflow_run` job passes
   the environment's branch policy. Also whether the `pull_request_review` trigger (§6) can reach
   that poster, since that event runs the workflow file from the pull request's merge ref. One App
   and one poster per target branch is assumed. Until it is answered, §6's default holds:
   `doctor/status-unpinned` as a `warning`.

   **Answered (MILE-13).** The maintainer confirmed the answer below on 2026-12-14 (Decided so
   far). `doctor/status-unpinned` stays a `warning` until `doctor` knows the App's id; then a pin
   to any other App is reported.

   - **The App.** A GitHub App used for nothing else, which the maintainer creates. It is
     installed on the repository with `statuses: write`, `pull_requests: read`, `contents: read`
     and organization `members: read`, and nothing on `administration`, write on `members` or the
     custom properties (the membership read has had no use since decision 5533, and the poster no
     longer asks for it), so `doctor/rules-editable-by-app` passes it. The ruleset requiring
     `garita/needs-person` pins it to this App's id (`integration_id`). One App and one poster per
     target branch. Until `doctor` knows this App's id, it checks only that the pin names an App
     other than GitHub Actions, so a status pinned to any other App passes that check.
   - **Where its key lives.** Only as a secret of an environment named `garita-needs-person`, the
     name `doctor` reads. No repository or organization secret holds it.
   - **The branch policy on that environment.** Custom branch policies with
     `protected_branches: false`, and exactly one policy, of type `branch`, naming the target
     branch with no glob. `doctor` reads the environment and reports a missing one, or any other
     policy, as `doctor/status-unpinned`; a policy with no `type` is reported too, never read as a
     branch.
   - **The poster.** A workflow on the target branch. A job with no key finds the pull requests to
     judge and another builds garita from the target branch; then one job per pull request, in
     that environment, judges it. Those jobs share a concurrency group per pull request, so one
     judgment of a pull request runs at a time and a queued one replaces an older queued one. Each
     checks out the target branch without persisting credentials, installs urzua, and only then
     fetches the target's tip and the pull request's head (`refs/pull/<N>/head`), so the tip it
     judges against is the newest one fetched and a run judged under an older tip cannot post
     after a newer one. It writes the `--needs` report in a worktree of the head that is checked
     out, since urzua reads records as files: that step runs with no token in its environment, no
     system or global git config, so git-lfs never runs on the head's files, no git filter in any
     config scope or include, and no hooks, and runs nothing from the head. Only then does it mint
     an installation token from the key, which only the step that runs
     `garita needs-person --pr <N> --target origin/<target> --post`, again with no system or global
     git config, holds, and a last step that runs only when the job failed or was cancelled after
     the token was minted. That step posts `failure` to the pull request's current head with
     `gh api`, saying the judgment did not complete, so a judgment that stops after the token is
     minted does not leave an earlier `success` in place, provided that post succeeds. One that
     stops before the token is minted leaves the status as last posted until a later run
     succeeds. garita reads the head's
     paths and policies from git objects in a worktree of its own with nothing checked out, reads
     the head commit and the author from the API, and takes the target from its flag; nothing in
     the triggering payload names a branch it uses. Its triggers are `pull_request_target` (opened, synchronize,
     reopened, edited), whose run takes its workflow file from the target branch and whose ref the
     environment admits only for a pull request into that branch; `push` to the target, which
     re-judges every open pull request into it; `workflow_run` of the review relay below; and a
     `schedule` every 30 minutes, which runs at the default branch's ref and re-judges every open
     pull request into the target as the push does. The schedule covers what no other run does: a
     relay-started run that never arrives (the relay edited or deleted, a fork's run held for
     approval) and a job that fails before the token is minted, which can post nothing. More than
     256 open pull requests into the target is the exception: a matrix holds at most 256 jobs, so
     the sweep fails without judging any and the statuses stay as last posted.
   - **Reviews.** A relay workflow on `pull_request_review` (submitted, dismissed, edited), with no
     permissions and no secrets, does nothing itself. Its completion starts the poster through
     `workflow_run`, which runs at the default branch's ref, so the environment admits it when the
     target is the default branch. The poster finds the pull request from the run's head commit
     through `GET /repos/{o}/{r}/commits/{sha}/pulls`, since the payload's `pull_requests` is empty
     for a fork. The relay runs from the pull request's merge ref, so a head can delete or edit it;
     that only stops the re-judgment by review, and the status stays as last posted until the
     next push to the head or the target, or the next scheduled re-judge that succeeds. The
     schedule runs every 30 minutes, but a run can fail, and a sweep over more than 256 open pull
     requests judges none, so either can leave the status longer.
     As §6 requires until this answer is confirmed, a run started by the relay passes
     `--only-failure`: it posts a failure and withholds a success, so a review only re-judges
     toward failure. The repository variable `GARITA_NEEDS_PERSON_OQ5_CONFIRMED`, unset by
     default, lifts that once the maintainer confirms it.
   - **A merge-queue commit.** The queue's `merge_group` run executes the queued commit's own
     workflow files, so it never holds the key. A `workflow_run` poster, started when the
     `merge_group` run of CI completes, judges the queue commit: the pull request its branch
     names (`gh-readonly-queue/<target>/pr-<N>-<sha>`), judged as above, and the status posted on
     the queue commit only when its first parent is the target tip it was judged against. That mode
     of `garita needs-person` is not built yet; until it is, nothing posts on a queue commit and the
     queue blocks, which fails closed.
   - **Content-based needs.** The poster reads "needs group X" from a report its own job writes
     at the head with tools the target branch installs (`--needs`). A report that did not run,
     cannot be read, names a commit other than the head, or holds urzua's decider finding with no
     group fails the status. When the target tip's policy declares a native check, the only kind
     whose findings carry a group (urzua emits "needs group X", §1), leaving the report out fails
     the status too, since its needs went unjudged. A need with a field garita does not understand,
     such as a count, stays unmet while open question 1 is open.
     Otherwise the status covers only the needs with no static path.
   - **Not met yet: content-based needs from urzua (decided, waits on urzua).** urzua's deciders
     are a list of logins in its config, and garita meets a group from such a list (§1, decision
     5533). Up to 0.5.2 urzua emits `diff.decider-required` with no `needs`, and garita refuses a
     decider finding with no group, so a gated path, or a record moving to its success status, fails
     the status whoever approves (BUG-18). A later urzua names the group and its logins on that
     finding. The poster then needs that version, and must run it with the config at the head's own
     path: urzua names no group for a config outside the repository it checks, and takes the
     decider table from the merge base whatever the head's config says.
   - **What `doctor` still cannot verify:** a key kept outside Actions, that the posting job runs no
     code from the head, and that no other place holds the key. It keeps reporting those as
     `doctor/status-unpinned` at `warning`.
6. **Bypass of classic branch protection.** Branch protection records no rule suite, so
   `doctor/merged-with-bypass` (§3) cannot see an admin's bypass of it. Whether to read the merge
   another way (for example a merged pull request whose review decision was not approved while
   its class needed a person), or to require a ruleset for the target branch, is open.
7. **Agent identities with admin rights.** The accepted risk (§3) assumes no agent identity holds
   an admin role, and `merge.mode: admin` (RFC-1 §7) breaks that. Whether `doctor` should report a
   bypass held by a known agent identity apart from a person's, and at what level, is the
   maintainer's.
8. **Rule-suites permission.** Which token permission the rule-suites endpoints need is not
   confirmed. Until it is, a refused read of them is a `warning` (§3).
9. **A bypassed force push or deletion.** An admin can bypass `non_fast_forward` or `deletion`,
   and nothing reports it after the fact: a revert cannot undo it, and `doctor/branch-rewritable`
   only checks that the rules exist. Whether to report such a suite, and with what `next_action`
   (restore the ref to `before_sha`), is open.

## Non-goals

- Counting approvals itself, or keeping a rule of its own for who fills a seat beyond §1's
  exclusions (the author, bots, the last pusher and non-members of X). garita reads reviews only to
  judge a content-based need (§1), never to count a class's approvals.
- Deciding from an account's name or type that it is a person.
- Replacing the forge's branch protection or rulesets.

## References

- RFC-3 §3 ("Who may merge"), §5 and §6: classes, `approvals`, `needs_person`, `approved`, and
  `doctor`'s check of required statuses.
- RFC-1 §2, §5 and §7: the base, the extended contract, `garita doctor`, merge queues and the
  planned `garita merge`.
- RFC-7: escalation for weakened tests.
- RFC-9 §1 and §2: `enforce: false` and the built-in protected set.
- Pull request #83 (https://github.com/urzuahq/garita/pull/83): the draft RFC-5 this record
  replaces, closed by decision 643.
- Issue #85 (https://github.com/urzuahq/garita/issues/85), fixed by #86: no merge base.
- Issue #87 (https://github.com/urzuahq/garita/issues/87) and pull request #90
  (https://github.com/urzuahq/garita/pull/90): the stricter of the merge base's and the tip's
  policy.
