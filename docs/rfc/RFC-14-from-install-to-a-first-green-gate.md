---
Stable-Id: 01M9B0BA4Y46XMF2JY2QRTZB2F
Status: Draft
Date: 2026-12-08
Author: beauwilliams
---
# 14 — From install to a first green gate

## Summary

The maintainer chose to focus the next release on one path: a new repository, from installing
garita to a first green gate (decision 1613). garita has no outside adopter yet, and that path does
not exist. Nothing writes a configuration, a repository with existing findings is red from its
first run, and no document walks through it. This RFC proposes:

1. **`garita init`,** which reads the repository's files, writes a starter `.garita/config.yaml`
   for the user to review, and reports what it detected as JSON. It never overwrites a config, and
   `--dry-run` writes nothing.
2. **A finding baseline,** `.garita/baseline.json`, committed and protected by the built-in
   `.garita/**` pattern. Findings it lists are admitted, and only new findings block. An entry
   matches a finding on its exact check, rule, file and message, up to a count and a severity. The
   baseline is read from the merge base, the target branch's tip and the head. A change that only
   shrinks it needs no person. A change that grows it, one whose head count or severity for some
   entry exceeds the merge base's, needs a person. The poster of `garita/needs-person` judges that
   from git, against its own configured target only, and posts it as a check run of its own,
   `garita/baseline-growth`, which a ruleset with no bypass actors requires. ci reads no approval:
   it admits a grown entry only up to the change's own delta and leaves the approval to the forge,
   as RFC-11 does for every protected path.
3. **A quickstart,** `docs/reference/quickstart.md`: install, init, doctor, hooks, the first run,
   a baseline when needed, and CI. §3 sketches it, and it is written once this RFC is accepted.

## Amends

- **RFC-1 §7, surfaces.** garita gains `init`, `baseline write` and `baseline prune` (§1, §2).
  `doctor`'s `next_action` is `garita init` when no config exists.
- **RFC-1 §5, `describe`.** It declares the three commands with profile `run` and `safe: false`.
  `safe` is per command (agent-cli-kit RFC-1), so `init --dry-run` cannot be declared safe on its
  own. That is agent-cli-kit's to settle, and an issue will be filed there.
- **RFC-1, open question 4,** "Only new findings": answered by §2, with a committed baseline and
  not a comparison against a run at the base.
- **RFC-3 §3, protected paths.** "`protected` adds paths to that set; nothing removes one" gains one
  exception: a change to the exact byte path `.garita/baseline.json` that only shrinks it, deleting
  it included, adds no class and needs no person (§2.5, decision 1704). The exception applies in
  both of RFC-3's matching passes, exact and folded (decision 1058), and only to that byte path.
  Every other spelling that folds to it, such as `.garita/Baseline.json`, stays protected.
- **RFC-9, open question 2,** "whether `garita init` should write the template": yes, as §1.3 says.

This RFC also proposes the amendments below. Decision 1704 did not cover them; they are accepted
with this RFC or not at all.

- **RFC-11 §3, coverage.** The highest class's patterns still include the built-in protected set,
  but CODEOWNERS coverage leaves out `.garita/baseline.json`.
  - **CODEOWNERS.** `doctor` accepts exactly one form: the last line that matches the path is the
    anchored line `/.garita/baseline.json` with no owners, placed after every owned line that
    matches it. Owned lines that match it include `*`, `.garita/`, `/.garita/`, `.garita/**`,
    `/.garita/**` and `/.garita/*`. That line is not a `doctor/codeowners-gap`; any other line that
    takes ownership away from a `.garita/**` path still is.
  - **This form relies on the poster.** The line also takes ownership from every path under
    `.garita/baseline.json/`, should that path become a directory. That is safe only because
    `garita/baseline-growth` is always `failure` for a tree at the path, approved or not (§2.5), so
    a change that makes it a directory cannot merge.
  - **`required_reviewers` is not carved out in this RFC.** Their `file_patterns` have no
    negation, and whether they match `[ ]` ranges is RFC-11's open question 2, so the set of
    patterns that covers `.garita/**` but not the baseline cannot be written yet. When a rule's
    `file_patterns` match the path, as RFC-11 §4 requires when the highest class has `approvals` of
    2 or more, `doctor` reports `doctor/baseline-carve-out-unsupported` at `warning`, and the rule
    keeps covering the baseline. There, decision 1704's first answer holds in garita and in
    session but not on the forge: a prune adds no class, yet waits for the required reviewers.
    That is stricter than decided and never weaker. The carve-out is specified once RFC-11's open
    question 2 settles the pattern syntax. Such a repository is `doctor/review-count-low` at
    `error` until then anyway (RFC-11 §4).
  - A CODEOWNERS line that gives the path owners is `doctor/codeowners-baseline-owned`, an `error`
    under `enforce: true` and a `warning` under `enforce: false`, as §3's severity rule gives. The
    forge sees only that the file changed, so every prune would wait for a reviewer, which decision
    1704 rules out.
- **RFC-11 §3, what it requires.** The table gains these rows:
  - an active ruleset requiring `garita/baseline-growth`, pinned to the poster's App, with no bypass
    actors and no other rule, whose `conditions.ref_name.include` is exactly the one target ref,
    `refs/heads/<target>`: no glob, no `~DEFAULT_BRANCH` or `~ALL`, and no second ref. Missing, or
    any of these unmet, it is `doctor/baseline-growth-not-required`, always `error` whenever the
    target tip holds `.garita/config.yaml` or CODEOWNERS coverage leaves out the baseline, whatever
    `enforce` says, and whether or not a baseline exists yet. Without it ci admits a grown entry's
    delta that no person approved (§2.5). A first `baseline.json` is all growth: with the tip's
    count 0, ci admits its whole delta, so a change could list its own new findings. A ruleset
    covering a second ref would accept this target's poster's `success` on that ref's pull
    requests, which that poster never judged.
  - an active ruleset or branch protection requiring `garita/ci`, the check the quickstart's ci job
    posts (§3). Missing, it is `doctor/ci-not-required`, always `error` wherever
    `doctor/baseline-growth-not-required` applies and the tip holds `.garita/config.yaml`. ci is
    what holds a change to the baseline's counts and fails a stale entry. It is not pinned to an
    App: ci runs head code, so it is not a boundary against a hostile head (§2.4).
  - `baseline.approvers` (open question 1) at the tip holding at least as many eligible members as
    the highest class's `approvals`, and at least one: members of the listed teams who are not bots
    or the agents' App, as RFC-11 §1 counts them. Fewer is `doctor/baseline-approvers-short` at
    `warning`, since growth then cannot pass. Membership that cannot be read is reported in the
    same finding.
  - one poster for that name and App: the App pinned for `garita/baseline-growth` on this target is
    pinned for it on no other target's ruleset, and its key is in exactly one environment, the one
    whose deployment-branch policy names this target. Two targets sharing the App, or the key in a
    second environment, is `doctor/baseline-growth-shared-poster`, always `error`: a check run
    belongs to a commit, so a second poster's `success` on a head would meet this target's ruleset
    too (§2.5). Where `doctor` cannot tell which environments hold the key, RFC-11 §6's default
    applies: `doctor/status-unpinned` at `error`.
  - a target branch with no merge queue. With one, it is `doctor/baseline-growth-queued` at
    `warning`: growth cannot pass the queue in this RFC (§2.5).

  **The gate's inputs are always protected.** Wherever `doctor/baseline-growth-not-required`
  applies, these rows are always `error`, whatever `enforce` says and whatever class the paths fall
  in. Under `enforce: false` they would otherwise be warnings, and an agent could change
  `baseline.approvers` or the poster's workflow with no person.
  - For `.garita/**`, less the baseline's own line, and for `.github/workflows/**`:
    `doctor/review-pr-not-required`, `doctor/review-codeowners-not-required`,
    `doctor/review-stale-kept`, `doctor/review-last-push-not-required` and
    `doctor/codeowners-gap`.
  - For the rules those rows check: `doctor/review-bypassable`, so no actor can skip the review,
    and `doctor/branch-rewritable`, so no force push or deletion can replace the target's history.
  - For the three CODEOWNERS locations: `doctor/codeowners-unprotected`, since a CODEOWNERS file
    no one owns could drop the lines above.

  **What `doctor` cannot verify.** The poster's re-judgment of open pull requests on each push to
  the target is a property of the posting job, like the job running no head code. `doctor` cannot
  verify it, so it is reported as `doctor/status-unpinned` at `error` until RFC-11's open question
  5 is answered.
- **RFC-11 §6, needs with no static path.** Four changes:
  - **A second check run.** The poster also posts `garita/baseline-growth`. It judges whether the
    change to `.garita/baseline.json` is a shrink (§2.5) from the merge base's, the tip's and the
    head's blobs of that path, read through RFC-12 §1's isolated, hash-checked reads, and runs no
    head code. It is always `failure`, approved or not, for a tree, symbolic link, gitlink or mode
    `100755` at the head's path, for more than one merge base, for a tip whose `risk` section
    cannot be read, for a head baseline that is `baseline/unreadable` (§2.2), for a head baseline
    with an entry whose `file` is absent at the head, paired as a rename or not (§2.4), and for
    `baseline/adoption-mixed` (§2.5, Adoption). Otherwise it
    is `success` when the change does not touch the path, only shrinks it, or adopts garita
    (§2.5, Adoption). Otherwise it is `success` only when approvals at the head meet the approvers
    open question 1 settles, counted by §1's rules: as many distinct approvers as the highest
    class's `approvals` at the tip, 1 when the tip has no `risk` section, and at least one, each
    with §1's exclusions of the author, the pusher of the head and bots (§2.5, Who may approve).
    CODEOWNERS cannot express the need, since it depends on the file's content and not its path,
    so it passes decision 784's own test. It is not one of `garita/needs-person`'s needs, and its
    ruleset has no bypass actors, so a bypass of `garita/needs-person` for another need never lets
    growth through.
  - **One target per poster.** A check run belongs to a commit, not to a target, so this RFC keeps
    §6's rule and makes it exact for `garita/baseline-growth`: there is one poster per target and
    App. The poster judges a head against its own configured target only, whatever the base of
    the pull request that triggered it, and never posts for another target. A head proposed into
    `dev` and `main` therefore gets `main`'s judgment from `main`'s poster, and `dev`'s poster, if
    any, posts under another App that `main`'s ruleset does not accept. A run name per target, such
    as `garita/baseline-growth:main`, was weighed and not taken: whoever holds the App's key can
    post any name, so one App serving two targets puts the stricter target's key in the weaker
    target's environment. Separate Apps are the boundary, and with them one name suffices.
    `doctor/baseline-growth-shared-poster` checks it (RFC-11 §3, as amended above).
  - **Each judgment is a new check run,** and its `output.text` is one JSON object:
    `schema_version` (1), `target` (the poster's configured branch), `merge_base`, `tip` and `head`
    (commit ids), `blobs` (the baseline's blob id at each of the three, `null` where absent),
    `grown` (each grown tuple with its count and severity on each side), `needs` (each need judged,
    with whether it is met and the approvals that met it), `conclusion` and `next_action`. Agents
    read it; ci does not. For an entry whose `file` is absent at the head, `next_action` is
    `garita baseline prune`, also when the entry came from the target.
  - **A base change.** A `pull_request` `edited` event whose `changes` include `base`, and whose
    new base is the poster's target, triggers the poster as an `opened` event would. It is not a
    re-judgment against a new target: the poster's judgment of a head does not depend on any pull
    request's base, so a retarget changes nothing it has posted.
- **RFC-12 §1, Bash writes and row 4.** The exact byte path `.garita/baseline.json` gains a row
  before row 4: when the path is absent, or is a regular, non-executable file with one link, its
  `mode` is `allow`, with `reason` `baseline`. A query before a write tool creates the file
  therefore answers `allow`, and a Bash write that deletes it, or leaves it in that state, does not
  stop the session. Rows 1 to 3 still apply first. Every other spelling, a symbolic link, a
  directory, a path under it, or a file left executable is judged as before. §2.5, "In session",
  gives the reason.
- **RFC-11, open question 5.** It gains a note: `garita/needs-person` has the same exposure as
  `garita/baseline-growth` (§2.5). Like a check run, it belongs to a commit, so one App posting it
  for two targets lets the weaker target's judgment of a shared head meet the stricter target's
  ruleset. "One App and one poster per target branch is assumed" becomes a requirement, which
  `doctor` can check as `doctor/baseline-growth-shared-poster` does. Settling that is RFC-11's.
- **RFC-11 §6, renames.** The poster pairs renames for the baseline with §2.4's exact-content
  rule, not git's similarity detection, between the merge base and the head, so it and ci pair the
  same paths. When it judges growth, it sums the head's entries that map to one tuple, as ci does
  (§2.4).

## Decided

Decided by the maintainer on 2026-12-08 (decision 1704). The question was: "Draft RFC-14 (PR #131)
adds a committed finding baseline (.garita/baseline.json, protected). Q1: may a change that only
shrinks the baseline skip the protected-path rule? This amends RFC-3's 'nothing removes one'. Q2:
is a stale baseline entry an error at ci/merge and a warning at commit/push?" The answer was "a:
yes to both".

1. A change that only shrinks the baseline needs no person. That is the RFC-3 §3 amendment above:
   an exception to the protected-path rule.
2. A stale entry is an `error` at ci and merge, and a `warning` at commit and push (§2.6).

The decision covered no more than these two. How the forge and the session are made to honour the
first, the RFC-11 §3 coverage carve-out, the RFC-11 §6 changes and the RFC-12 §1 row, are this
RFC's proposals and are accepted with it.

## Motivation

**The first run decides adoption.** An agent asked to adopt garita installs it and then has to
write a config by hand from RFC-1 §3 and the template. It must know which adapters exist, which
parser each tool needs, and which triggers to use. Once configured, a repository with forty lint
errors and a dozen type errors gets `fail` on every commit. Then the agent's choices are all bad:
fix everything first, turn the checks off, or set `min_severity` so high that new errors pass too.

**Neither problem is new.** RFC-9 left `garita init` open (its question 2), and RFC-1 left "only new
findings" open (its question 4). Both block the same path, and both are small once the other parts
exist. Every adapter finding already carries a rule, a file and a message, and none of them holds
the line, so a finding keeps them through edits elsewhere in the file. `doctor` already says whether
the gate will run, and `hooks install` already writes hooks safely.

**garita's users are agents.** Every step on the path must give a JSON report with a `next_action`
that leads to the next step. Prose that only a person can follow is no use to them.

## Proposal

### 1. `garita init`

#### 1.1 What it detects

`init` reads files and runs nothing: no tool, no package manager and no hook. Its answer depends
only on the tree, git config and the running version, so two runs of one version on the same
commit and config write the same file.

| Evidence | Check it writes |
|---|---|
| `.oxlintrc.json` or `oxlint` in a `package.json` script | `lint`: `<pm> exec oxlint {files}`, parser `oxlint` |
| `.oxfmtrc.json` or `oxfmt` in a script | `format`: `<pm> exec oxfmt --check {files}`, parser `oxfmt` |
| `tsconfig.json` at the root, or `tsc` in a script | `types`: `<pm> exec tsc --noEmit --pretty false`, parser `tsc` |
| An ESLint config file | `lint`: the script that runs it, parser `exit-code` |
| `package.json` scripts named `lint`, `typecheck`/`type-check`, `test`, `format`/`format:check` | `<pm> run <script>`, parser `exit-code`, unless a row above already covers it |
| `turbo.json` with a task of the same name | The same check with `via: turbo` and `{affected}` |
| `Cargo.toml` | `cargo check`, `cargo clippy -- -D warnings` and `cargo test`, parser `exit-code` until the cargo adapter exists |
| `.urzua/config.yaml` | `records`: `native: urzua` |
| Always | `clean-tree`: `builtin: clean-tree` at push and ci |

- **`<pm>` is the lockfile's package manager:** `pnpm exec oxlint {files}` under
  `pnpm-lock.yaml`, and likewise for npm, yarn and bun. With no lockfile, or more than one, the
  JavaScript rows are reported under `detected` and not written.
- **Both linters present** write two checks, `lint-oxlint` and `lint-eslint`, so neither hides the
  other. With one, it is `lint`.
- **The narrowest trigger that fits each kind.** Lint and format run at commit, push and ci. Types
  run at push and ci. Tests and builds run at ci only, so a first commit never waits on a test
  suite. `merge` is left out, since RFC-1's merge gate is opt-in.
- **No budgets.** `init` has no measurements to set them from, and a person adds them later. A
  command that proposes budgets from past runs is future work, outside this RFC.
- **`requires`** is the running garita's version, so an older binary refuses the config instead of
  misreading it.
- **What it cannot map, it reports and does not guess.** An existing hook manager's config, a
  `core.hooksPath`, or a hand-written `.git/hooks/pre-commit` is listed under `detected` with the
  commands it calls, as an `init/existing-hooks` finding at `warning`. `init` neither migrates it
  nor deletes it. `hooks install` still refuses to overwrite it without `--replace` (RFC-1 §7).

#### 1.2 What it writes

Two new files, and nothing else: `.garita/config.yaml` and `.garita/.gitignore`, the latter
holding `receipts/`. If `.garita/config.yaml` exists, `init` writes nothing. It reports `fail`
with an `init/config-exists` finding at `error`, exits 1 and gives `garita doctor` as
`next_action`. There is no `--force`. A person removes the file if they mean to start over. An
existing `.garita/.gitignore` is left as it is and reported at `info`.

**In a gated session `init` ends the session.** Both files match the built-in protected pattern
`.garita/**`, and RFC-12 §1 stops a session when Bash writes such a path. An agent in a session
the harness gates therefore runs `garita init --dry-run`, which writes nothing, and shows the
person its `would_write`. That report's `next_action` is `garita init`, with a message saying it
stops a gated session. The person runs it, or lets the agent run it knowing the session ends; the
next session starts from `garita doctor`.

#### 1.3 The risk section

`init` copies the `risk` section of `docs/reference/config-template.yaml` (RFC-9 §1) whole, its
`match` and `protected` lists included, with `enforce: false`. A pattern for a file the repository
does not have costs nothing. To `protected` it adds each tool configuration it read as evidence for
a check it wrote: `.oxlintrc.json`, `.oxfmtrc.json`, `tsconfig.json` and the ESLint config file.
Editing one can hide a finding from its tool, and a finding that disappears lets `prune` shrink the
baseline with no person. Under `enforce: false` the class blocks nothing, so the quickstart's
CODEOWNERS owns each of these files (§3), and the forge asks a code owner for any change to them
from the start. Inline suppression comments, such as `// eslint-disable` or `//
@ts-ignore`, and `package.json` scripts that a check calls can hide findings the same way. They are
out of scope here: protecting `package.json` would put every dependency change in the highest class,
and a check against new suppressions is a check of its own, not proposed here. Classes are matched
and reported from the first run, and they block nothing until a person sets `enforce: true`. That is
RFC-3's "observe before enforcing" applied to adoption.

It also writes the setting that names who may approve baseline growth, empty. Until open question
1 is answered, the text calls it `baseline.approvers`, the recommendation. An empty setting
approves no growth, which fails closed. `config-template.yaml` gains the same setting, so the
template and `init` stay one source.

#### 1.4 Its report

A run report of agent-cli-kit's base contract (RFC-1 §1), like every garita command, with
`status` `pass` when it wrote the config and `next_action` `garita doctor`. Three keys belong to
garita's extended contract (RFC-1 §5) until a second tool needs them:

- `detected`: one entry per piece of evidence, with the file it read, the tool, and the check it
  produced or `null` with the reason;
- `wrote`: each file's path and sha256;
- `would_write`: with `--dry-run`, in place of `wrote`, each file's path and full text.

`--dry-run` writes nothing. It is the form an agent should run first, to show the person the config
before it exists.

#### 1.5 Beside `doctor` and `hooks install`

`init` writes the config, `doctor` says whether this machine can run it, and `hooks install` writes
the hooks. They chain through `next_action`. `init` installs no hooks, because a config no person
has reviewed should not start blocking commits.

### 2. Finding baselines

#### 2.1 How other gates do it, and the choice

There are three common designs:

- **Compare with a run at the base.** Run each check on the base too, and block only on findings
  the head adds. This needs no file, but it doubles each check's cost. It cannot run at commit,
  where there is no base run, and it is only as stable as the tool's output on two trees.
- **A committed baseline file.** Write today's findings to a file in the repository, and admit
  exactly those. Many static analysers ship this, often with a count per entry. It is cheap, works
  at every trigger, and is reviewable in a diff. Its known faults are that it is easy to regenerate
  over new findings, and that entries for fixed findings linger.
- **A ratchet on totals.** Commit a count per check, and fail when it rises. It is the cheapest,
  but one finding fixed can then hide one added, in another file.

**garita takes the committed file** and fixes both faults. Growth needs a person (§2.5). Entries
for fixed findings fail ci (§2.6), so honest work only shrinks the file between approved growths.

#### 2.2 Where it lives and what it holds

`.garita/baseline.json`, committed. It is under `.garita/**`, which RFC-3's built-in protected set
already covers, so it needs no new pattern and no repository can leave it unprotected. It is one
JSON object with two keys: `version`, which is `1`, and `entries`. Each entry holds `check`, `rule`,
`file`, `message`, `severity`, `count` and `fingerprint`, and may hold `prune_id` (§2.5), sorted by
check, file and fingerprint so a diff is readable. garita writes one layout: each entry on a line of
its own, its keys in that order. That keeps an entry's `count` and `prune_id` on one line, so two
changes that edit one entry differently conflict in git (§2.5). `garita baseline write` creates it
from a run of every check at scope `all`. It refuses to replace an existing file without
`--replace`, as `hooks install` does.

garita reads the baseline only at that exact byte path, and only as a regular-file blob, mode
`100644`. A missing path is an empty baseline: it admits nothing and raises no finding. Each of
these is a `baseline/unreadable` finding at `error`, and the run then admits nothing, which fails
closed:

- a tree, symbolic link or gitlink at the path, or mode `100755`;
- a file that does not parse, or a `version` garita does not know;
- an unknown key, at the top level or in an entry;
- two entries with the same `check`, `rule`, `file` and `message`;
- a `file` that is not canonical: absolute, holding an empty, `.` or `..` segment, starting `./`,
  or holding a `\` or NUL;
- an entry whose `fingerprint` does not recompute from its `rule`, `file` and `message`
  (`rust/crates/garita-core/src/adapter/fingerprint.rs`);
- bytes that differ from garita's own serialization of what they parse, in the layout above.

#### 2.3 How findings are matched

- **On the exact tuple, counted.** A finding is admitted when an entry has the same `check`,
  `rule`, `file` and `message`, its severity is at or below the entry's `severity`, and the entry's
  `count` is not used up. A file with three identical findings and an entry of `2` has one new
  finding. The fingerprint is a 64-bit FNV hash, so two tuples can share one: it is only an index
  for lookup, never a match. Line and column are not in the tuple, so moving code does not make a
  finding new. Changing its message does, and that is intended.
- **What can be baselined:** only findings from a tool adapter or a native tool, never a builtin's
  or garita's own (`no-op`, `crash`, `budget`, `budget-regression`, `risk`, `baseline/*`,
  `<tool>/unrecognized-output`). Those are about the gate, not the code. A check parsed by
  `exit-code` has no finding with a file. Its failure cannot be baselined, and `baseline write`
  reports it with a `baseline/unlistable` finding at `warning`.
- **The residual case.** Fixing one finding and adding another with the same rule and message in
  the same file leaves the count used exactly, so the new one is admitted. No file-level baseline
  can tell the two apart without the line, and the line is what makes a baseline break on every
  edit. garita accepts this.

#### 2.4 Which baseline applies

- **Three sides.** garita reads the baseline at the merge base, at the tip of `--base` and at the
  head, and maps every side's entries to the head's paths by the renames garita pairs (Renames,
  below). Then,
  for each tuple, with a side that lacks it counted as 0:
  - The tuple is **grown** when its head count or severity exceeds the merge base's.
  - When it is not grown and its `file` is not one the change touched, garita admits the head's
    entry.
  - Otherwise garita admits `min(head, tip + max(0, head − merge base))` findings. The severity is
    the head's when the head raised it over the merge base, and otherwise the lower of the head's
    and the tip's.

  A tuple absent at the head is not admitted. A head that shrinks the file is held to the smaller
  file at once.
- **Files the change touched** are the paths git reports as changed between the merge base and the
  head, both sides of a rename included; at commit with no `--base`, between HEAD and the index.
- **Why the tip counts only in touched files.** The tip's smaller count records a fix on the
  target. In a file the change did not touch, the merged result keeps the target's version of that
  file, fix included. Holding the head to the tip's count there would fail every open pull request
  after each prune until it rebased, and a rebase is a new push, which dismisses its approvals. In
  a file the change touched, the head's version is what merges, so a count the target has pruned
  admits nothing there. A change in one file can raise a finding in another it did not touch, such
  as a type error. That finding is held to the merge base's count, which the stale rule keeps equal
  to the findings the target had (§2.6). The residual is §2.3's fix-one-add-one swap split across
  two changes: the target fixed a finding with the same tuple, and this change adds one. An agent
  can widen it by choosing an older merge base, from before the fix. garita accepts it, the older
  merge base included.
- **What a grown tuple admits.** A reviewer approves the change from the merge base to the head,
  not from the tip. Say a tuple is 3 at the merge base, the target prunes it to 1, and the branch
  takes it to 4 with a "+1". Admitting the head's 4 would admit 3 more findings than the tip
  allows, and the reviewer saw one. The formula admits the tip's 1 plus the reviewed 1. The delta
  is applied on top of whatever the target now holds, so the target's later prunes stay in force.
  The approval stays valid when the target moves on, as long as the tip's approvers and approval
  count still accept it (§2.5); requiring the merge base to be the tip would fail every approved
  growth whenever the target moved.
- **Read before anything runs.** garita resolves the merge base, the tip and the head to commit
  ids and reads the baseline's blob at each before any check runs. A check runs head code, so
  nothing read after the first check is trusted.
- **At ci, local refs are never trusted.** Setup steps such as `pnpm install`'s lifecycle scripts
  run head code before garita starts, and can move `refs/remotes/origin/<target>` to the head, so
  that the merge base, the tip and the head are one commit. At ci `--base` gives the target
  branch's name and nothing more: `origin/<target>` names `<target>`, and no local ref is read.
  A moved ref therefore changes no number. At ci, garita:
  - takes the target tip from `GET /repos/{o}/{r}/branches/{target}`, with the job's token, never
    from a local ref;
  - takes the head from HEAD, which must equal the event's `pull_request.head.sha`. The default
    `pull_request` checkout is the merge ref, whose HEAD is a merge commit, so the job must check
    out `pull_request.head.sha` (§3). On a `merge_group` event the head is `merge_group.head_sha`
    and the tip is `merge_group.base_sha`, the queue base, not the branch's current tip;
  - fetches that exact tip commit id from the remote, whatever a local ref says. The hash check
    below makes the fetch safe: an object that is not the one named fails it. No local ref is
    compared with the tip, so a target that moves between checkout and the API read is not an
    error;
  - computes the merge base of those two commits and reads every commit, tree and blob it needs
    through RFC-12 §1's isolated reads, checking each object's hash. An object still missing after
    the fetch is unreadable;
  - reads the event from the file `GITHUB_EVENT_PATH` names, of the kind `GITHUB_EVENT_NAME`
    names, and calls the API at `GITHUB_API_URL` for `GITHUB_REPOSITORY` with `GITHUB_TOKEN`, as
    GitHub Actions sets them. A run outside Actions sets the same variables, as the quickstart's
    test does (§3). With no event file, a head that holds a baseline is `baseline/unreadable`.

  A failed API read or fetch, a HEAD that is not the head SHA, more than one merge base, or any
  object that fails its hash is `baseline/unreadable`, and the run admits nothing. This keeps an
  honest job's numbers equal to the poster's.
- **The threat model.** The boundary is the forge's growth gate: `garita/baseline-growth`, posted
  by a job that runs no head code and required by a ruleset with no bypass actors (§2.5). ci is not
  a boundary against a hostile head, which controls the runner once it runs. What ci holds, its
  counts, staleness and moved entries, keeps honest work exact. A head that subverts ci can merge
  a baseline the poster accepts, which never grows a count past what a person approved. Findings it
  hid from its own run are not in that baseline, so they surface as unbaselined on the next run,
  and the ledger stays honest.
- **The base without `--base`.** `push` uses RFC-1 §2's base candidates, as scope `changed` does.
  At `push`, `ci` and `merge`, no merge base, more than one, or a shallow clone that cannot reach
  it, is a `baseline/unreadable` finding. With more than one, which side a reviewer saw is not
  defined, and the poster posts `failure` for the same reason. At commit with no `--base`, garita
  reads HEAD's committed file as the merge base and the tip, and the staged one as the head. A
  staged change cannot alter HEAD's, and push and ci judge it again.
- **Renames.** Every side's entries are moved to the head's paths before the counts are compared.
  The merge base's and the head's entries move by the renames garita pairs between the merge base
  and the head, and the tip's by those between the tip and the head; at commit with no `--base`,
  where the merge base and the tip are HEAD, all three move by those between HEAD and the index.
  The same merge base → head pairs decide `baseline/moved` and the poster's pairing. An
  entry for the old path and one for the new path can then map to one tuple:
  - **To judge growth,** ci and the poster sum the head's entries that map to one tuple, and take
    the highest of their severities. A head that keeps `a.ts: 5` after renaming `a.ts` to `b.ts`
    and adds `b.ts: 5` has 10 for that tuple, which is grown over the merge base's 5 and needs a
    person. On the merge base and the tip, the larger of the two counts is taken.
  - **To admit,** ci takes the larger of the head's two counts, so a rename never admits more than
    one entry's count.
- **A moved entry is the renaming change's to rewrite.** An entry in the head's own file whose
  `file` is absent at the head and which garita pairs as renamed is a `baseline/moved` finding,
  with `fix` `garita baseline prune`, which rewrites its path. Like a stale entry, it is an `error`
  at ci and merge and a `warning` at commit and push (§2.6). The change that renames the file must
  therefore rewrite the entry itself, and no later change inherits the old path.
- **An entry for an absent file.** The poster posts `failure`, approved or not, for a head
  baseline with an entry whose `file` is absent at the head, whether or not it is paired as a
  rename (RFC-11 §6, as amended), with `next_action` `garita baseline prune`. ci already makes such
  an entry an `error`, stale or moved, so honest work loses nothing. ci is not a boundary (below),
  and if such an entry merged, a later change adding a file at that path would have its fresh
  findings admitted with no person.
- **How garita pairs renames.** garita does not use git's rename detection, whose similarity
  scoring and limits can differ between the git a ci runner has and the git the poster has. It
  pairs a path deleted on one side with a path added on the other only when both are regular-file
  blobs with the same blob id, and no other deleted or added path in the diff has that blob id. It
  is a function of the two trees alone. `prune` pairs between the work tree and the merge base it
  finds as `push` does, from `--base` or RFC-1 §2's base candidates, so ci, the poster and `prune`
  pair the same paths for a committed head. A
  rename with edits, or one whose content another path shares, is not paired: its entries do not
  move, so the head's entry at the new path is a grown tuple and needs a person. That admits less,
  never more.
- **`garita judge`** applies the baseline to the session checks it runs (RFC-13). It reads the file
  at the merge base and at the tip, never from the work tree, as it reads the policy, so the
  session cannot admit its own findings.

#### 2.5 It shrinks freely and grows only with a person

- **Shrink.** `garita baseline prune` removes entries no current finding uses, lowers counts to
  the matches, and rewrites moved paths. It never adds a tuple, raises a count or raises a
  severity, so an agent may run it. It is the `next_action` of a stale entry. It writes its
  temporary file at the work tree's root, outside every protected pattern, and renames it over the
  baseline. When a rewritten path makes two entries one tuple, `prune` takes the larger of their
  counts and the higher of their severities, then lowers both to the matches, so merging never
  raises either. A change to `.garita/baseline.json` that only shrinks it needs no person (decision
  1704). For that file it is not a touched protected path and adds no class, and the rest of the
  change is classed as usual.
- **`prune_id` keeps the ratchet tight for honest concurrent work.** Whenever `prune` lowers or
  rewrites an entry, it sets that entry's `prune_id` to 128 fresh random bits, as 32 hex digits.
  Without it, two changes that each fix one of an entry's two findings would both lower its count
  from 2 to 1, git would merge the identical lines cleanly, and the target would hold a spare count,
  since nothing runs ci on a push to the target. With it, the two lines differ, git reports a
  conflict, and the second change merges the target and runs `prune` again, a push that ci judges.
  Two prunes that delete one entry still merge cleanly, and rightly: each fixed all its findings.
  `prune_id` is neither a count nor a severity, so changing it is never growth. `baseline write`
  likewise gives a fresh `prune_id` to every entry whose count or severity it raises, so two
  approved growths of one entry conflict in git instead of merging cleanly and losing one delta.
- **It is not a boundary.** A merge result that no ci run checks, or a hand edit that copies
  another open change's `prune_id`, can still leave a spare count on the target. That residual is
  bounded by approved counts: a spare count admits at most a finding with the same tuple that a
  person once approved, which is §2.3's fix-one-add-one swap across changes. garita accepts it.
- **What only shrinks means.** The exception covers the exact byte path `.garita/baseline.json`,
  in both matching passes, exact and folded (RFC-3 §3, decision 1058). A path whose bytes differ,
  even one that folds to it, stays protected in both passes. Rename pairing (§2.4) does not join
  paths for this: a rename into or out of the path is a deletion of one path and an addition at
  the other, each judged on its own. At that path, the change only shrinks when all of these hold:
  - at the head, the path is absent or a regular-file blob of mode `100644`. A tree, a symbolic
    link, a gitlink or mode `100755` is not a shrink, whatever the content: a symbolic link's
    target text could itself be valid JSON, so this is decided from the tree entry's type and
    mode, never from a parse failure. The poster posts `failure` for any of them, approved or not,
    so none can merge;
  - at the merge base, the path is absent or such a blob;
  - both sides read without a `baseline/unreadable` finding (§2.2) and have the same `version`. A
    side where the path is absent has no version and matches any;
  - no tuple is grown (§2.4).

  A path-only rewrite of a paired rename is therefore a shrink, and so is deleting the file, which
  leaves an empty baseline. Anything else keeps the file protected. `prune` keeps the file's
  `version`, so its output always meets the version condition.
- **On the forge.** CODEOWNERS leaves the file out (RFC-11 §3, as amended), since the forge sees
  only a changed path and would ask a reviewer for every prune. A change to the file that is not a
  shrink is judged by the poster and posted as `garita/baseline-growth` (RFC-11 §6, as amended),
  which a ruleset with no bypass actors requires. The forge therefore requires a person for growth
  and, where `required_reviewers` still cover the file (Amends, `required_reviewers`), for every
  change to it.
- **One poster per target.** A check run belongs to a commit, not to a pull request or a target.
  The same head can be proposed into `dev`, which lacks a config or already holds the entries, and
  into `main`. If one App posted for both, `dev`'s `success` could be the last run on the head and
  meet `main`'s ruleset, and `main` would merge an unapproved growth. So each target has its own
  poster and App, the poster judges every head against its own configured target only, and `doctor`
  reports a shared App or key (Amends: RFC-11 §3 and §6).
  - **`garita/ci` keeps this exposure, as a residual.** Its check run also belongs to a commit, so
    a head proposed into `dev` and `main` gets one ci run per pull request, and the last to finish
    can meet either target's ruleset, though it judged the head against the other target. This RFC
    does not close it: ci is not the growth boundary (§2.4, the threat model), and the poster,
    which is, judges against its own target only.
- **In session.** RFC-12 §1 stops a session when Bash writes a built-in protected path, so
  `garita baseline prune`, run by an agent, would end the session that ran it. This RFC amends
  RFC-12 §1 for the exact path, absent or a regular file, rather than routing prune through a
  judged write. The policy query takes paths, not content, so a judged write could not tell a prune
  from a growth either; it would need a content-judging query that RFC-12 does not have. Nor does
  the session gate need to: `garita judge` reads the baseline from the merge base and the tip,
  never the work tree (§2.4), so a session that grows the file admits nothing in session, and
  `garita/baseline-growth` judges growth before it reaches the target. A symbolic link, a directory
  or an executable file at the path, and every other spelling, still stop the session.
- **Growth.** `garita baseline write --replace` can grow the file, and its report counts the
  tuples `added` and `removed`. A grown tuple (§2.4) raises `baseline/grown`. Growth is measured
  against the merge base because that is the diff a reviewer sees.
- **By trigger.** At every trigger a grown tuple is admitted up to its delta (§2.4), and
  `baseline/grown` is a `warning` whose `next_action` asks for approvals that meet
  `garita/baseline-growth` on the pull request. garita never reads them itself, at any trigger,
  and `enforce: false` changes none of this. The receipt records the grown tuples (§2.6).
- **When an approval takes effect.** A review event cannot turn a check run to `success` until
  RFC-11's open question 5 routes it to the poster (RFC-11 §6). An approval is therefore read on
  the poster's next run: its re-judgment of open pull requests on a push to the target, or a run a
  person starts on the target branch. A push to the head is no such run, since it dismisses the
  approval. With `strict_required_status_checks_policy` on a ruleset of the target, growth can
  loop: bringing the branch up to date is a push to the head, which dismisses the approval; the
  new approval waits for the next target push, which leaves the branch out of date again. Of
  `doctor/needs-person-stale`'s three ways (RFC-11 §3), the quickstart therefore chooses the
  poster's re-judgment of open pull requests on each push to the target, not the strict policy
  (§3).
- **Why ci reads no approval.** An earlier draft had ci read the poster's check run before
  admitting growth. Four reviews each found a new way around it: setup steps that move local refs
  before garita reads them, a check run posted for the head SHA under GitHub Actions' App by a
  workflow on another branch, a bypass of `garita/needs-person` for an unrelated need, a latest-run
  filter that hides a later run, and a head commit the job never pinned. They share one cause: a ci
  job runs head code, so nothing it reads is stronger than the job. RFC-11 already moved every
  approval to the forge and posts needs from a job that runs no head code. Growth follows it: the
  poster judges it, the forge requires its check run, and ci only bounds what a growth admits by
  the reviewed delta. A ci-side cross-check of the approval is a later phase (Phases).
- **Why not refuse growth at ci outright.** That was weighed: ci would admit no grown tuple, and
  growth would land only as a protected change under RFC-11's flow. It does not keep adoption
  working. The ci job is required, and an entry landed ahead of its finding is stale at ci, an
  `error` (decision 1704), so after adoption growth could never land. A tool upgrade that rewrites
  its messages (open question 2) would then have no way through but fixing every finding at once.
- **No bypass.** The ruleset requiring `garita/baseline-growth` has no bypass actors, so neither a
  bypass of `garita/needs-person` nor any other bypass lets growth through. A list of growth bypass
  actors of its own is a later choice, not part of this RFC.
- **Who may approve.** Open question 1. The poster reads the setting from the target tip only,
  never the head or the merge base. The head would let a change pick its own approvers. The
  merge base is an older state of the target that the tip has replaced: a team removed since
  should no longer approve, and taking the stricter of the two would let that old state veto a
  team the target has since added. The tip cannot be changed without a change to
  `.garita/config.yaml`, which is protected and needs a person. A tip with no approvers set leaves
  the need unmet.
- **How many.** Without this RFC the baseline would be a path of the highest class, which needs
  that class's `approvals`. Growth asks no less: it needs as many distinct approvers from the
  setting as the highest class's `approvals` at the tip, and at least one, each counted with
  RFC-11 §1's exclusions. A class with `approvals: 2` therefore needs two members for a growth, as
  it would for any other change to `.garita/**`. A tip with no `risk` section needs 1. A tip whose
  `risk` section cannot be read is `failure`. The count is read from the tip only, as the approvers
  are, so both come from the one policy a person last approved.
- **Adoption.** A change adopts garita when neither the target tip nor the merge base has
  `.garita/config.yaml`, the head adds it, and every path the change touches is under
  `.garita/**`. The target branch then has no gate for the change to weaken: the head's baseline
  applies to its own change, `baseline/grown` is not raised, and the poster posts
  `garita/baseline-growth` as `success`. ci runs the head's config, since the tip has none, and
  that config defines the checks for staleness (§2.6). The poster judges this against its own
  configured target
  only, never because some other branch a pull request names lacks a config. The head must add
  the config itself. Otherwise a change that adds only `baseline.json`, listing its own findings,
  could get `success` while the target lacks a config and merge just after the adopting change,
  before the poster re-judges it. Such a change is judged as growth, and fails without approvals.
  A change that adds the config and touches any path outside `.garita/**` is
  `baseline/adoption-mixed`, naming those paths: `failure` from the poster, approved or not, and
  an `error` at ci. It could baseline findings it introduces itself, so it must be split. The
  poster's workflow and the growth ruleset are in place before the adopting change merges (§3),
  and the adopting change needs a code owner, since `.garita/config.yaml` is owned. Branch
  protection can require the ci job once it has reported, so that job becomes required after
  adoption merges.
- **Merge queues.** Growth does not pass a merge queue in this RFC. A queue's `merge_group` commit
  is one no reviewer saw, and binding it to the reviewed change, so that its baseline equals the
  head's reviewed delta applied to the queue base, is a later phase. The poster posts
  `garita/baseline-growth` on a queue commit as `success` only when no tuple is grown between the
  queue base and the queue commit, and as `failure` otherwise, so the queue rejects a growth. It is
  posted under RFC-11 §6's constraints for merge queues: when nothing posts it, the queue blocks
  every change, which fails closed. `doctor` reports a queued target as
  `doctor/baseline-growth-queued`, and the quickstart says so (§3). On such a target, findings that
  would need growth must be fixed instead.

#### 2.6 How it appears in the report

- **Admitted findings leave `findings`.** They are reported only under garita's extended
  `baselined`, a count per check. `suppressed` keeps the meaning agent-cli-kit RFC-3 §3 gives it,
  findings below `min_severity`, and does not count them. A check whose every error is admitted
  is `pass`, or `warn` if warnings remain.
- **A top-level `baseline`** in the extended contract holds the file's path, its git blob id on
  each side read, the totals `admitted`, `moved`, `grown` and `stale`, and each grown tuple with
  the count its delta admitted. The receipt records the same, so a pass is evidence of which
  baseline admitted what.
- **A receipt that admitted growth proves no approval.** garita never reads the approval (§2.5),
  so a receipt whose `grown` total is above 0, at push or at any trigger, shows only that garita
  admitted the delta. urzua's `gate:` evidence must not accept such a receipt on its own; it needs
  the `garita/baseline-growth` check run at the same head beside it.
- **Stale entries.** An entry in the head's file whose count exceeds its matches in a file the
  check examined is a `baseline/stale` finding for the excess, with `fix` `garita baseline prune`.
  The files a check examined are the `{files}` garita passed it. An entry that matches nothing is
  the whole count. An entry whose file no longer exists, and is not moved, is stale at any scope.
  - **At commit and push,** staleness is judged only for entries whose file was in the check's
    `{files}`, so a `staged` run never calls an entry stale for a file it did not look at. A check
    with no `{files}` judges no staleness there.
  - **At ci and merge,** every check with entries in the baseline runs at scope `all`, whatever its
    triggers, and staleness is judged over every entry, since a spare count in a file no change
    examines would otherwise never go stale. An entry whose `check` the tip's config does not
    define is stale there too, since no check the target runs can use it. When the tip has no
    config, ci runs the head's, and the head's config defines the checks; otherwise every entry
    of an adopting change (§2.5) would be stale. A change that adds a
    check and its entries together therefore fails at ci: add the check first, with no trigger
    that fails on its existing findings, then its entries as an approved growth, then its
    triggers.

  Stale is a `warning` at commit and push, and an `error` at ci and merge (decision 1704), so a
  change that fixes a baselined finding removes its entry in the same change. Two honest changes
  that each lower one entry conflict in git (§2.5), so the second is judged again after it merges
  the target. A spare count that still reaches the target is bounded by approved counts (§2.5).
- **Moved entries.** An entry `baseline/moved` reports (§2.4) has the same severities as a stale
  one: a `warning` at commit and push, and an `error` at ci and merge, with `fix`
  `garita baseline prune`. Decision 1704 covers stale entries only; this rule for moved entries is
  this RFC's and is accepted with it.

#### 2.7 Risk classes and budgets

- **The class is unchanged,** except that a shrink of the baseline adds none (§2.5). Classes come
  from paths (RFC-3 §3), and admitted findings do not touch them. A check a class requires counts
  as passed when nothing is left after admission.
- **No-op is unchanged.** A check whose findings are all admitted still examined its files, so it is
  not a no-op. Its `examined` counts are the tool's own.
- **Budgets are unchanged.** A baseline skips nothing: every check runs in full, so it relieves no
  budget, and a slow check stays slow. The matching is garita's own time, counted in the trigger's
  budget. A check that runs at scope `all` at ci or merge for staleness (§2.6) costs what its full
  run costs.
- **Adoption is two ramps.** `enforce: false` (§1.3) lets the classes be observed before they
  block. The baseline lets the checks block on new findings only. A repository can leave each one
  on its own schedule.

### 3. The quickstart

`docs/reference/quickstart.md`, written when this RFC is accepted and tested like the template. A
test runs its commands, in order, against a fixture repository with lint and type errors. The run
in step 5 must end in `pass`. For step 7 the test merges the adoption into the fixture's target
branch and runs `garita run --trigger ci --base <target>` on two branches: a clean change must
`pass`, and a change adding a finding must `fail`. A local run has no event and no API, so the
test supplies what §2.4 reads at ci: a bare repository as `origin`, a stub `pull_request` event
file whose `pull_request.head.sha` is the branch's head and whose base is the target, and a stub
API at `GITHUB_API_URL` that answers the branch read with the target's tip. Each step names the
command, the `next_action` an agent should expect, and what to do on any other answer:

1. **Install,** pointing to `install.md`'s two forms, with and without `gh`.
2. **`garita init --dry-run`,** shown to a person, then `garita init`. In a gated session the
   second command ends the session (§1.2), so the person runs it or agrees to that. Review the
   config, set `baseline.approvers` to the team that may approve baseline growth (open question
   1), and commit it on a branch, not the target.
3. **`garita doctor`,** and fix each local finding it reports, such as a missing tool or ignored
   receipts. Forge findings are expected until step 6.
4. **`garita hooks install`.**
5. **The first run,** `garita run --trigger push`. If it fails on findings that already exist, run
   `garita baseline write`, commit the file, and run again. The adopting change adds
   `.garita/config.yaml` and touches only `.garita/**`; anything else is
   `baseline/adoption-mixed`, which fails (§2.5).
6. **The forge, before the adopting change merges.** In a change of its own, merged first:
   - A ci job named `garita/ci` on `pull_request` (`opened`, `synchronize`, `reopened` and
     `edited`, so a retarget runs it again against the new target). It checks out
     `${{ github.event.pull_request.head.sha }}` with full history, not the default merge ref, and
     runs `garita run --trigger ci --base origin/<target>`, where `<target>` is the pull request's
     target branch, which RFC-3 §3 requires so that the target's policy, and now its baseline, is
     the one read. Its token needs `contents: read` to read the target tip from the API (§2.4). A
     job that checks out the merge ref gets `baseline/unreadable`, with this step as its
     `next_action`. Pass `--actors` when a native check reads the approvers (README).
   - The poster's workflow, posting `garita/needs-person` and `garita/baseline-growth`, under one
     App and one poster per target branch, with the App's key in that target's environment only.
     Have it re-judge open pull requests on each push to the target, and leave
     `strict_required_status_checks_policy` off, since it can loop a growth (§2.5). After a growth
     is approved, its check run turns `success` on the next push to the target or a run of the
     poster started on the target branch.
   - CODEOWNERS owning `.garita/`, `.github/workflows/`, the three CODEOWNERS locations and each
     tool configuration `init` added to `risk.protected` (§1.3), with the line
     `/.garita/baseline.json` with no owners after every owned line that matches it, exactly so, so
     a prune needs no code owner.

   Then add the rulesets: pull requests required, with code-owner review, stale reviews dismissed
   and the last push approved, no bypass actors, and force pushes and deletion blocked;
   `garita/needs-person` and `garita/baseline-growth`, each in its own ruleset pinned to the
   poster's App, the second with no bypass actors and `ref_name` including only
   `refs/heads/<target>`. These protect the gate's inputs even under `enforce: false`
   (Amends, RFC-11 §3). Run `garita doctor --base <target>` again and fix each `error` except
   these, which are expected for now:
   - `doctor/status-unpinned`, until RFC-11's open question 5 lets `doctor` verify the poster;
   - `doctor/review-count-low`, where a class has `approvals` of 2 or more, until RFC-11's open
     question 2.

   An agent moves past these by listing them in its report to the person, with their ids, and
   going on; any other `error` it fixes first. `doctor/baseline-carve-out-unsupported` is a
   `warning`.
7. **Merge the adopting change,** which needs a code owner, since `.garita/config.yaml` is owned.
   Then require `garita/ci` on the target, which `doctor/ci-not-required` reports until done, and
   run `garita doctor` once more, with the same expected errors. Branches cut before
   adoption have a merge base with no baseline, which admits nothing, so they rebase onto the
   target first. On a target with a merge queue, a change that grows the baseline cannot pass the
   queue in this release (§2.5), so fix such findings instead.
8. **Later:** `enforce: true` once the reported classes look right, and `garita baseline prune`
   whenever a stale entry is reported.

## Phases

- **Phase 1:** `init` with `--dry-run`, and `doctor`'s `garita init` hint. Done when a test shows
  `init` writing a config for the fixture, its `--dry-run` writing nothing, and `init` adding the
  `.oxlintrc.json`, `tsconfig.json` and ESLint config it detected to `risk.protected`.
- **Phase 2:** the baseline: `write`, `prune`, matching, the report keys, `baseline/grown` with
  its delta, `baseline/moved`, ci's reading of the three sides from the API and isolated reads, the
  shrink exception, the CODEOWNERS carve-out, the `garita/baseline-growth` check run with its
  `doctor` rows, and RFC-12's session row; then the quickstart with its test, which needs
  `baseline write`. Done when the fixture reaches `pass` by following the quickstart alone, its
  existing findings admitted, and in a test:
  - each of these fails at ci: a new finding, a grown tuple's findings beyond its delta after the
    target pruned it, a symbolic link whose target text is valid baseline JSON, a directory or a
    `100755` file at `.garita/baseline.json`, a duplicate entry, an unknown key, a file not in
    garita's layout, a `file` of `./src/a.ts` or `../a.ts`, a spare count, a forged fingerprint, a
    stale entry, an entry for a check the tip does not define, and `baseline/adoption-mixed`;
  - each of these is `baseline/unreadable` at ci: a job that checks out the merge ref; a target-tip
    read that fails;
  - a setup step that moves `refs/remotes/origin/<target>` to the head changes nothing: ci's
    numbers equal those of the same run without the move;
  - two changes that each fix one of an entry's two findings and run `prune` conflict in git;
  - at push, a check with no `{files}` reports no stale entry, and a check with entries runs at ci
    though its triggers leave out `ci`;
  - after the target prunes a tuple in a file an open pull request did not touch, that pull
    request still passes at ci without a rebase, and one that touched the file is held to the
    tip's count;
  - each of these is `baseline/unreadable` at ci and `failure` from the poster: a head with two
    merge bases with the target;
  - a target that moves between checkout and the API read is not `unreadable`: ci fetches the tip
    the API returned;
  - a rename with an identical blob moves its entries in ci, the poster and `prune` alike; a rename
    with edits, or two added paths sharing the deleted path's blob, moves none;
  - a change that renames a file and leaves its entry's path unrewritten is `baseline/moved`, an
    `error` at ci and a `warning` at push, and passes once `prune` rewrites it;
  - PR1 renames `a.ts` to `b.ts`, keeps `a.ts: 5` and adds `b.ts: 5`: the head's sum of 10 is
    grown, `garita/baseline-growth` fails it approved or not, since `a.ts` is absent, and ci
    reports `baseline/moved`. After
    `prune` leaves only `b.ts: 5`, a shrink, PR1 merges. PR2 then adds a new `a.ts` with 5 fresh
    findings, and they fail at ci as new: the target admits 5 findings, as a person approved;
  - `garita/baseline-growth` fails, approved or not, with `next_action` `garita baseline prune`,
    for a head baseline with an entry whose `file` is absent at the head, paired or not, and for a
    head baseline that is `baseline/unreadable`;
  - `prune` merging two entries into one tuple never raises a count or a severity, and two
    approved growths of one entry by `baseline write` conflict in git;
  - an adopting change whose entries match the head's checks passes at ci with no stale entry;
  - `garita/baseline-growth` fails for an unapproved growth, a growth with fewer distinct approvers
    than the highest class's `approvals`, a tip whose `risk` cannot be read, and, approved or not,
    a symbolic link, a directory or a `100755` file at the path and `baseline/adoption-mixed`; it
    passes for a prune, a rename and a deletion of the file, and for an approved growth; a head
    proposed into both `dev` and `main` is judged by `main`'s poster against `main` only, whatever
    the pull request's base and in whatever order the runs finish, so `dev`'s judgment never meets
    `main`'s ruleset; the adoption `success` is posted only when the poster's own target lacks a
    config and the head adds it, touching only `.garita/**`; a change that adds only
    `baseline.json` to a target without a config fails, so it cannot race the adopting change; a
    bypass of `garita/needs-person` leaves it failed;
  - a change to `.garita/Baseline.json` leaves `garita/baseline-growth` as it is, since that is not
    the poster's path, and needs a code owner, since CODEOWNERS matching is case-sensitive and the
    carve-out line does not match it; garita classes it as protected;
  - on a `merge_group` commit, `garita/baseline-growth` fails when a tuple is grown over the queue
    base and passes otherwise;
  - `doctor` reports `doctor/baseline-growth-not-required` for a growth ruleset with a bypass actor,
    another App's pin, or a `ref_name` include that is a glob, `~DEFAULT_BRANCH`, `~ALL` or more
    than one ref, and for a missing ruleset on a tip with `.garita/config.yaml` but no baseline;
    `doctor/ci-not-required` for a configured tip that does not require `garita/ci`;
    `doctor/baseline-growth-shared-poster` for one App pinned on two targets, or its key in two
    environments; `doctor/baseline-approvers-short` for an empty `baseline.approvers` or one with
    fewer eligible members than `approvals`; `doctor/codeowners-gap` and
    `doctor/review-codeowners-not-required` at `error` for `.garita/config.yaml` and
    `.github/workflows/**` under `enforce: false`; `doctor/baseline-carve-out-unsupported` for a
    `required_reviewers` rule that matches the baseline; and `doctor/baseline-growth-queued` for a
    queued target.
- **Later, outside this RFC:**
  - **A ci-side cross-check of the growth approval,** as defence in depth where the ruleset is
    missing. Before it is proposed it must answer the findings that sank the earlier draft: setup
    steps that move local refs (§2.4 fixes this for the arithmetic already); a check run posted for
    the head SHA by a workflow on another branch under GitHub Actions' App, 15368; a bypass of
    `garita/needs-person` for another need; choosing the run by `filter=latest` rather than the
    highest-id run with that name from the pinned App under `filter=all`; and the output fields it
    must bind (RFC-11 §6, as amended, names them).
  - **Growth through a merge queue,** binding the `merge_group` commit's baseline to the head's
    reviewed delta applied to the queue base.
  - **A bypass list for growth** of its own.

## Open questions

1. **Who may approve baseline growth.** This is the maintainer's to decide. The options:
   - (a) reuse `risk.people`. RFC-11 §3 defines it as the bypass actors of the needs-person
     ruleset, which it calls the maintainer's to confirm, and it can hold `OrganizationAdmin`. Its
     `Team` entries would be the group, and `OrganizationAdmin` would not count, since it is not a
     team and its membership is read differently. Reusing it ties who may approve a growth to who
     may bypass the whole of `garita/needs-person`.
   - (b) a separate `baseline.approvers`, a list of teams only, read from the tip.
     `OrganizationAdmin` is not accepted in it: an organization admin can bypass
     `garita/needs-person` already if `risk.people` allows, and a growth approval is an ordinary
     review.

   A third option, the CODEOWNERS owners of `.garita/**`, is struck: it would make CODEOWNERS a
   second source of who a path needs, which decision 784 rules out, since garita's config is the
   single source.

   This record recommends (b): it keeps a bypass role and a review role apart, names teams as
   decision 784's "group X" does, and is one more key in the template. Until it is answered, the
   text says `baseline.approvers`.
2. **Tool upgrades and other message drift.** A tool that rewrites its messages makes every entry
   stale and every finding new at once. So does renaming a check, since `check` is in the tuple,
   and so does a message that carries a machine-specific path, such as an absolute path or a home
   directory, which differs between a laptop and ci. Accept that and regenerate as an approved
   growth, record the tool's version per entry and match on rule and file alone across a version
   change, let `prune` carry a renamed check's entries over, or normalise such paths in the
   message before matching?
3. **Owner and expiry.** Should an entry carry an owner and an expiry date, after which it is
   stale, so the file cannot hold old findings forever?

## Non-goals

- Migrating another hook manager's configuration into garita's.
- Inferring checks by running tools, or from a CI workflow's steps.
- Baselining a whole failing check, which is quarantine and RFC-1's open question 5.
- Admitting findings by line, by path pattern or by rule across a repository. `min_severity` already
  covers a rule's severity.
- Budgets written by `init`.

## References

- RFC-1 §2 (scopes, base candidates), §3 (configuration, `min_severity`), §5 (output, `suppressed`,
  `fingerprint`), §7 (`doctor`, `hooks install`), §8 (receipts) and §12 (phases); its open
  questions 4 and 5.
- RFC-2 §3: an adapter's findings and their fingerprints.
- RFC-3 §3: classes, the built-in protected set, `enforce`, and the policy read from both sides.
- RFC-9 §1 (the template) and its open question 2.
- RFC-11 §1, §3, §4 and §6: content-based needs, coverage, `required_reviewers`, `risk.people`,
  `garita/needs-person` and its poster.
- RFC-12 §1: the session's row for built-in protected paths, its Bash-write stop, and its isolated,
  hash-checked reads.
- RFC-13: `garita judge`'s session checks.
- agent-cli-kit RFC-1 (base contract, `describe`) and RFC-3 §3 (`suppressed`).
- `docs/reference/install.md`, `docs/reference/config-template.yaml`.
- `rust/crates/garita-core/src/adapter/fingerprint.rs`, `rust/crates/garita-io/src/doctor.rs`.
