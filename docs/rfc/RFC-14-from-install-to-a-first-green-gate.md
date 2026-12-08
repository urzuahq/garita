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
   `.garita/**` pattern. Findings it lists are admitted. Only new findings block. Entries are
   matched by fingerprint and counted. The baseline is read from the target branch as well as the
   head, so a change can shrink it at once but can never grow it for itself.
3. **A quickstart,** `docs/reference/quickstart.md`: install, init, doctor, hooks, the first run,
   a baseline when needed, and CI. §3 sketches it, and it is written once this RFC is accepted.

## Amends

- **RFC-1 §7, surfaces.** garita gains `init`, `baseline write` and `baseline prune` (§1, §2).
  `doctor`'s `next_action` is `garita init` when no config exists.
- **RFC-1 §5, `describe`.** It declares the three commands, each with profile `run`. It declares
  `init --dry-run` safe, and no other form of them.
- **RFC-1, open question 4,** "Only new findings": answered by §2, with a committed baseline and
  not a comparison against a run at the base.
- **RFC-3 §3, protected paths.** "`protected` adds paths to that set; nothing removes one" gains one
  exception: a change to `.garita/baseline.json` that only shrinks it (§2.4). This is open
  question 1.
- **RFC-9, open question 2,** "whether `garita init` should write the template": yes, as §1.3 says.

## Motivation

**The first run decides adoption.** An agent asked to adopt garita installs it and then has to
write a config by hand from RFC-1 §3 and the template. It must know which adapters exist, which
parser each tool needs, and which triggers to use. Once configured, a repository with forty lint
errors and a dozen type errors gets `fail` on every commit. Then the agent's choices are all bad:
fix everything first, turn the checks off, or set `min_severity` so high that new errors pass too.

**Neither problem is new.** RFC-9 left `garita init` open (its question 2), and RFC-1 left "only new
findings" open (its question 4). Both block the same path, and both are small once the other parts
exist. Every finding already carries a fingerprint that leaves out the line and column
(`rust/crates/garita-core/src/adapter/fingerprint.rs`: rule, file and message), so it survives
edits elsewhere in the file. `doctor` already says whether the gate will run, and `hooks install`
already writes hooks safely.

**garita's users are agents.** Every step on the path must give a JSON report with a `next_action`
that leads to the next step. Prose that only a person can follow is no use to them.

## Proposal

### 1. `garita init`

#### 1.1 What it detects

`init` reads files and runs nothing: no tool, no package manager and no hook. Its answer depends
only on the tree, so two runs on the same commit write the same config.

| Evidence | Check it writes |
|---|---|
| `.oxlintrc.json` or `oxlint` in a `package.json` script | `lint`: `oxlint {files}`, parser `oxlint` |
| `.oxfmtrc.json` or `oxfmt` in a script | `format`: `oxfmt --check {files}`, parser `oxfmt` |
| `tsconfig.json` at the root, or `tsc` in a script | `types`: `tsc --noEmit --pretty false`, parser `tsc` |
| An ESLint config file | `lint`: the script that runs it, parser `exit-code` |
| `package.json` scripts named `lint`, `typecheck`/`type-check`, `test`, `format`/`format:check` | The script through the package manager its lockfile names, parser `exit-code`, unless a row above already covers it |
| `turbo.json` with a task of the same name | The same check with `via: turbo` and `{affected}` |
| `Cargo.toml` | `cargo check`, `cargo clippy -- -D warnings` and `cargo test`, parser `exit-code` until the cargo adapter exists |
| `.urzua/config.yaml` | `records`: `native: urzua` |
| Always | `clean-tree`: `builtin: clean-tree` at push and ci |

- **The narrowest trigger that fits each kind.** Lint and format run at commit, push and ci. Types
  run at push and ci. Tests and builds run at ci only, so a first commit never waits on a test
  suite.
  `merge` is left out, since RFC-1's merge gate is opt-in.
- **No budgets.** `init` has no measurements to set budgets from. After a few runs, `garita budgets`
  reports each check's median, and the report's `next_action` names it.
- **`requires`** is the running garita's version, so an older binary refuses the config instead of
  misreading it.
- **What it cannot map, it reports and does not guess.** An existing hook manager's config, a
  `core.hooksPath`, or a hand-written `.git/hooks/pre-commit` is listed under `detected` with the
  commands it calls, as a `init/existing-hooks` finding at `warning`. `init` neither migrates it nor
  deletes it. `hooks install` still refuses to overwrite it without `--replace` (RFC-1 §7).

#### 1.2 What it writes

Two new files, and nothing else: `.garita/config.yaml` and `.garita/.gitignore`, the latter
holding `receipts/`. If `.garita/config.yaml` exists, `init` writes nothing. It reports `fail`
with an `init/config-exists` finding at `error`, exits 1 and gives `garita doctor` as
`next_action`. There is no `--force`. A person removes the file if they mean to start over. The same
holds for `.garita/.gitignore` on its own: an existing one is left as it is and reported at `info`.

#### 1.3 The risk section

`init` copies the `risk` section of `docs/reference/config-template.yaml` (RFC-9 §1) with
`enforce: false`. Classes are matched and reported from the first run, and they block nothing
until a person sets `enforce: true`. That is RFC-3's "observe before enforcing" applied to
adoption. The config gives no pattern for a file the repository does not have. The template's
`protected` list is kept whole, since a missing file costs nothing to protect.

#### 1.4 Its report

A run report of agent-cli-kit's base contract (RFC-1 §1), like every garita command, with
`status` `pass` when it wrote the config and `next_action` `garita doctor`. Two keys belong to
garita's extended contract (RFC-1 §5) until a second tool needs them:

- `detected`: one entry per piece of evidence, with the file it read, the tool, and the check it
  produced or `null` with the reason;
- `wrote`: each file's path and sha256, or the config's full text under `config` with `--dry-run`.

`--dry-run` is the same report with nothing written. It is the form an agent should run first, to
show the person the config before it exists.

#### 1.5 Beside `doctor` and `hooks install`

The three commands do separate jobs and chain through `next_action`. `init` writes the config.
`doctor` says whether this machine can run it: tools on `PATH`, hooks, ignored receipts, the base
ref. `hooks install` writes the hooks. `init` installs no hooks, because a config the person has
not reviewed should not start blocking commits. `doctor` gives `garita hooks install` once that is
the whole repair, as it does today.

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

**garita takes the committed file** and fixes both faults. Growth needs a person (§2.4). Entries
for fixed findings are refused at ci (§2.5), so the file only shrinks between deliberate growths.

#### 2.2 Where it lives and what it holds

`.garita/baseline.json`, committed. It is under `.garita/**`, which RFC-3's built-in protected set
already covers, so it needs no new pattern and no repository can leave it unprotected. Each entry
holds `check`, `rule`, `file`, `message`, `fingerprint` and `count`, sorted by check, file and
fingerprint so a diff is readable. `rule`, `file` and `message` let a person reviewing a growth see
what is admitted. They also let garita recompute an entry's fingerprint after a rename.
`garita baseline write` creates it from a run of every check at scope `all`. It refuses to replace
an existing file without `--replace`, as `hooks install` does.

#### 2.3 How findings are matched

- **By fingerprint, counted.** For each check, a head finding whose fingerprint has an entry is
  admitted, up to the entry's `count`. A file with three identical findings and an entry of `2` has
  one new finding. Line and column are not part of the fingerprint, so moving code does not make
  a finding new. Changing its message does, and that is intended.
- **Renames carry entries.** When git reports a rename between the merge base and the head, entries
  for the old path admit the same rule and message at the new path.
- **Only parsed findings.** An entry needs a `file` and a `rule` from a tool's adapter or a native
  tool. A check parsed by `exit-code` has no findings to list. Its failure cannot be baselined, and
  `baseline write` reports it with a `baseline/unlistable` finding at `warning`. garita's own
  findings (`no-op`, `crash`, `budget`, `budget-regression`, `risk`, `<tool>/unrecognized-output`)
  are never admitted. They are about the gate, not the code.
- **Which baseline applies.** As with the policy (RFC-3 §3), garita reads the baseline at the merge
  base, at the tip of `--base` and at the head, and uses the smallest of the three counts for each
  fingerprint. A fingerprint missing from any of them is not admitted. A head that grows the file
  admits nothing more until it merges. A head that shrinks it is held to the smaller file at once.
  At commit, without `--base`, garita reads HEAD's committed file and the working tree's. An
  unreadable baseline on any side admits nothing and gives a `baseline/unreadable` finding at
  `error`. That fails closed.
- **`garita judge`** applies the same baseline to the session checks it runs (RFC-13), so an agent
  editing a file with old findings is not refused for them.

#### 2.4 It shrinks freely and grows only with a person

- `garita baseline prune` removes entries no current finding uses, or lowers their counts. It never
  adds an entry or raises a count. That makes it safe for an agent to run, and it is the
  `next_action` of a stale entry.
- `garita baseline write --replace` can grow the file. That is a change to a protected path, so it
  takes the highest class and a person's approval (RFC-3 §3, RFC-11). Its report counts the
  entries `added` and `removed`, so the growth is visible before commit as well as in review.
- **The exception (open question 1).** If every path in the protected set must always need a
  person, then every prune does too. An agent that fixes a baselined finding would then wait on a
  person to delete one line. garita therefore proposes that a change to `.garita/baseline.json` that
  only shrinks it does not count, for that file, as a touched protected path. Only shrinks means:
  both sides parse, no entry is added, and no count rises. The rest of the change is classed as
  usual. Anything else in the file's diff, including a parse failure, keeps it protected. This is
  safe because the smaller count already applies (§2.3), so a shrink can only make the gate
  stricter.

#### 2.5 How it appears in the report

- **Admitted findings leave `findings`.** Each is counted in its check's `suppressed`, the key
  agent-cli-kit RFC-3 §3 defines and `min_severity` already uses. A reader of the shared contract
  sees that they exist without branching on anything new. A check whose every error is admitted
  is `pass`, or `warn` if warnings remain.
- **garita's extended contract** adds `baselined` (a count per check entry) and a top-level
  `baseline` with the file's path, its git blob id on each side read, and the totals `admitted`
  and `stale`. The receipt records the same, so a pass is evidence of which baseline admitted what.
- **Stale entries.** An entry that admits nothing is a `baseline/stale` finding with
  `fix` `garita baseline prune`. At commit and push it is a `warning`. At ci and merge it is an
  `error`, so a change that fixes a baselined finding removes its entry in the same change (open
  question 2). Staleness is judged only for files the check examined, so a `staged` run never
  calls an entry stale for a file it did not look at. An entry whose file no longer exists is stale
  at any scope.

#### 2.6 Risk classes and budgets

- **The class is unchanged.** Classes come from paths (RFC-3 §3), and admitted findings do not
  touch them. A check a class requires counts as passed when nothing is left after admission.
- **No-op is unchanged.** A check whose findings are all admitted still examined its files, so it is
  not a no-op. Its `examined` counts are the tool's own.
- **Budgets are unchanged.** A baseline skips nothing: every check runs in full, so it relieves no
  budget, and a slow check stays slow. The matching is garita's own time, counted in the trigger's
  budget. `budget` and `budget-regression` findings are never admitted (§2.3).
- **Adoption is two ramps.** `enforce: false` (§1.3) lets the classes be observed before they
  block. The baseline lets the checks block on new findings only. A repository can leave each one
  on its own schedule.

### 3. The quickstart

`docs/reference/quickstart.md`, written when this RFC is accepted and tested like the template. A
test runs its commands, in order, against a fixture repository with lint and type errors, and the
run in step 5 must end in `pass`. Each step names the command, the `next_action` an agent should
expect, and what to do on any other answer:

1. **Install,** pointing to `install.md`'s two forms, with and without `gh`.
2. **`garita init --dry-run`,** shown to a person, then `garita init`. Review the config and
   commit it.
3. **`garita doctor`,** and fix each finding it reports, such as a missing tool or ignored receipts.
4. **`garita hooks install`.**
5. **The first run,** `garita run --trigger push`. If it fails on findings that already exist, run
   `garita baseline write`, commit the file, and run again. The adopting change adds `.garita/**`,
   so a person approves it anyway.
6. **CI.** One job runs `garita run --trigger ci --base origin/<target>` with full history fetched.
   `<target>` is the pull request's target branch, which RFC-3 §3 requires so that the target's
   policy, and now its baseline, is the one read. Pass `--actors` when a native check reads the
   approvers (README). Branch protection requires the job.
7. **Later:** `enforce: true` once the reported classes look right; `garita budgets` once a few runs
   exist; `garita baseline prune` whenever a stale entry is reported.

## Phases

- **Phase 1:** `init` with `--dry-run`, `doctor`'s `garita init` hint, and the quickstart with its
  test. Done when the fixture reaches `pass` by following the quickstart alone.
- **Phase 2:** the baseline: `write`, `prune`, matching, the report keys, and the shrink exception
  if open question 1 is yes. Done when the fixture's existing findings are admitted, and a new
  finding, a grown baseline and a stale entry each block in a test.

## Open questions

1. **May a shrink-only change to the baseline skip the protected rule (§2.4)?** It amends RFC-3's
   "nothing removes one". garita recommends **yes**: the smaller count already applies, so a shrink
   cannot weaken the gate. Without it, every fixed baselined finding needs a person's approval.
2. **Should a stale entry fail ci (§2.5)?** garita recommends **yes**, at ci and merge. An entry
   left behind would admit the same finding again if it came back. The alternative is a `warning`
   everywhere, which lets the file decay silently, the second known fault of baselines.

## Non-goals

- Migrating another hook manager's configuration into garita's.
- Inferring checks by running tools, or from a CI workflow's steps.
- Baselining a whole failing check, which is quarantine and RFC-1's open question 5.
- Admitting findings by line, by path pattern or by rule across a repository. `min_severity` already
  covers a rule's severity.
- Budgets written by `init`.

## References

- RFC-1 §3 (configuration, `min_severity`), §5 (output, `suppressed`, `fingerprint`), §7 (`doctor`,
  `hooks install`), §8 (receipts) and §12 (phases); its open questions 4 and 5.
- RFC-2 §3: an adapter's findings and their fingerprints.
- RFC-3 §3: classes, the built-in protected set, `enforce`, and the policy read from both sides.
- RFC-9 §1 (the template) and its open question 2.
- RFC-11: approvals on the forge. RFC-13: `garita judge`'s session checks.
- agent-cli-kit RFC-1 (base contract, `describe`) and RFC-3 §3 (`suppressed`).
- `docs/reference/install.md`, `docs/reference/config-template.yaml`.
- `rust/crates/garita-core/src/adapter/fingerprint.rs`, `rust/crates/garita-io/src/doctor.rs`.
