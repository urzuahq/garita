---
Stable-Id: 01M838QGHEGFDWX5C3D82Z5D6J
Status: Accepted
Date: 2026-11-23
Accepted-on: 2026-11-26
Author: beauwilliams
---
# 3 — Systems and risk classes

> **Accepted, 2026-11-26.** The maintainer accepted this record as amended, in answer to "Accept
> RFC-3 as amended, in full or in part": "Accept". Amended 2026-11-29 (decision 353), and decided
> further that day (decisions 349, 350, 403, 411); see Decided so far. Amended 2026-12-01 to record
> shipped behaviour, for the maintainer to accept: the policy is read at the merge base and at the
> target branch's tip, the stricter of the two judges a change, and a change with no merge base has
> an unreadable class (§3, §6). The evidence is issues #85 and #87 and PRs #86 and #90; the draft in
> PR #89 lists this amendment. Amended 2026-12-07 (decision 1058, answered 2026-12-02): matching is done exactly and again with Unicode case folding and NFC, and
> the two-policy combination intersects `evidence` (§3); see Decided so far. Amended 2026-12-10 to
> record shipped behaviour, for the maintainer to accept: a System 1 check's declared shape, the
> score's direction and observe mode (§4), `met` false while `reached` is below `requires` (§6),
> and the `score` in §6's example to match.

## Summary

RFC-1 gives every change the same gate. This RFC lets a repository ask for more where more is at
stake.

1. **Systems.** Every tool garita runs belongs to one of three systems, named for the kind of compute
   that answers. System 0 is fast deterministic compute: urzua, linters, type checkers, build tools,
   test runners. System 1 is a decision model. System 2 is LLM inference.
2. **Risk classes.** Before any change is made, the repository declares its own classes, in order,
   which parts of it each covers, how far up the systems a change to each must go, and whether a
   person must approve it. garita ships no class names. Risk is the one axis the three systems sit on.

garita is the control plane for both. It answers no question about the change itself. It decides
what runs, where, within which budget, and which evidence counts.

## Motivation

**The same pass, whatever is at stake.** Under RFC-1 a typo fix in a README and a change to the code
that signs releases pass the same gate in the same way. A repository that wants more for the second
has to write that policy somewhere else, usually as prose a reviewer is meant to remember.

**"Tested" is three different questions, and each needs a different kind of compute.**

| System | The question, asked of a test | What answers it | Cost |
|---|---|---|---|
| 0 | Does the test exist, and is it linked properly to the work it claims to cover? | Deterministic compute | Milliseconds to seconds |
| 1 | Is it the right test: does it test what the task says? | A decision model | Seconds |
| 2 | What does the test actually do? | LLM inference | Minutes, and money |

Agent-authored change is routinely accepted on the first question when the risk called for the third.
The opposite failure costs as much: asking an LLM about a typo fix.

**Risk is decided too late, by whoever is looking.** Whether a change needed a deeper look is usually
argued after it lands. Declaring it ahead of time, per area of the repository, turns it into
configuration a gate can enforce and a reviewer can read. A low-risk change needs a System 0 pass and
nothing more. A critical one is not done until System 2 has answered.

## Proposal

### 1. The control plane

garita holds four things and nothing else:

- **what runs:** the checks, and the system each belongs to;
- **where:** the trigger and scope (RFC-1 §2);
- **within what:** the budgets (RFC-1 §4);
- **what counts:** the risk classes, and which receipts are accepted as evidence (RFC-1 §8).

Every answer about the change comes from a tool. garita's own decision is always deterministic: given
the same tool results, it returns the same verdict.

"Control plane" names garita and nothing else. The records, with urzua as their engine, are the
**governance plane**: people decide there, in records. garita enforces what the records and the risk
classes say on every change, and returns one verdict. Systems 0, 1 and 2 are the checks the control
plane runs. Risk is a separate axis: it says how far up the systems a change must go.

### 2. Systems

| System | Compute | Tools | Deterministic |
|---|---|---|---|
| 0 | Fast, deterministic | urzua, oxlint, oxfmt, tsc, cargo, test runners, any command with an exit code | Yes |
| 1 | A decision model | Tools built with decision-agent-kit | No |
| 2 | LLM inference | An LLM reviewer | No |

A check declares its system, and its adapter's `identity` or its native tool's `describe` states it (RFC-2).
System 0 is the default, so every RFC-1 check is a System 0 check without change.

A slow deterministic check is still System 0. Running a test on the merge base to see it fail there is
deterministic, so it is a System 0 check with a larger budget, placed at a later trigger.

### 3. Risk classes

```yaml
risk:
  classes:                       # lowest first
    - { name: routine,  approvals: 0 }
    - { name: core,     approvals: 1, requires: 1 }
    - { name: guarded,  approvals: 1, requires: 2, evidence: { accept: ci } }
  default: core                  # omitted: the highest class
  protected: ["deploy/**"]       # added to the built-in set below
  enforce: true                  # false: report the class, block nothing
  match:
    - { paths: ["docs/**", "**/*.md"], class: routine }
    - { paths: ["crates/core/**"], class: core }
    - { paths: ["crates/signing/**", "crates/auth/**"], class: guarded }

checks:
  right-test:
    system: 1
    native: right-test         # a tool built with decision-agent-kit
    threshold: 0.8
    on: [push, ci]
  test-review:
    system: 2
    run: reviewer --diff {base}
    parser: verdict
    budget: { duration: 5m, cost: 0.50usd }
    on: [ci, merge]
```

| Class in the example | System 0 | System 1 | System 2 | People to merge |
|---|---|---|---|---|
| routine | required | not run | not run | none |
| core | required | required | not run | 1 |
| guarded | required | required | required | 1, not the author |

- **The classes are the repository's.** garita has no built-in class names, as urzua has no built-in
  record types. `classes` is a list, lowest first; the order, not the name, says which class is
  higher. Names are unique and non-blank. A consumer cannot know the names ahead of time, so the
  report carries the matched class's properties as well as its name (§6).
- **A class's fields.** `requires` is the highest system a change of the class must pass, 0 when
  omitted. `approvals` is how many people must approve before it merges, 1 when omitted.
  `author_counts` says whether the change's author counts as one of them, `false` when omitted.
  `evidence` overrides RFC-1 §8's `evidence.accept` for the class, so critical work can refuse local
  receipts while low-risk work accepts them.
- **`requires` is cumulative.** A class that requires System 2 requires 0 and 1 as well. A higher
  system is not asked until the ones below it pass, so money is not spent on a change that fails lint.
- **Matching is deterministic.** A class is matched from the paths a change touches, and the highest
  class any touched path matches is the change's class. A renamed or deleted file matches on its old
  path as well as its new one, so moving a file out of a critical directory is a critical change.
  Amended 2026-12-07 (decision 1058): matching is done twice, exactly and with path and pattern both
  NFC-normalised and Unicode full-case-folded, for `match`, `protected` and the built-ins alike. The
  two results combine per field: the class the policy's order ranks higher, `needs_person` if either
  says so, the larger `approvals` and `requires`, `author_counts` only if both allow it, the
  intersection of `evidence`, and, once a class has RFC-12's `session`, `refuse` over `ask`. The
  result never asks for less than the exact match does, and `.Agent/x` is judged as `.agent/x`. The
  folded tokens are RFC-12 §3's.
- **An unmatched path gets `default`.** `default` names a declared class; when it is omitted, an
  unmatched path gets the highest class. A path no rule names is never the cheapest case by accident.
- **Protected paths are the highest class by construction.** `.garita/**`, the forge's CI
  workflow files (`.github/workflows/**`) and TLA+ and Quint specs (`**/*.[tT][lL][aA]`,
  `**/*.[qQ][nN][tT]`, added by RFC-9 §2 on the maintainer's decision 344 of 2026-11-29) match the
  highest declared class whatever `match` says, since a change to the first two can change the gate
  itself, and a change to a spec changes what its checks are held to. `protected` adds paths to
  that set; nothing removes one.
- **One policy.** The `risk` section of `.garita/config.yaml` is the only policy. No file in a
  subdirectory can add to it or ask for less.
- **The policy is read from the merge base and the target branch's tip.** A change cannot lower its
  own class: the `risk` section that judges a change is the one on the target branch, and so is the
  definition of every check a class requires: its whole entry, and the top-level keys it inherits.
  Otherwise a change could keep its class and replace the reviewer with a command that always passes.
  Amended 2026-12-01 to record shipped behaviour, for the maintainer to accept (issues #85 and #87,
  PRs #86 and #90): a change's author picks its merge base by picking where to branch from, so the
  merge base alone let a branch cut before `risk:` existed, or before a class was raised, escape
  the policy. Five rules follow:
  - **Two policies, the stricter wins.** The policy is read at the merge base and at the base ref's
    tip, the commit the `--base` ref names as given (or the first base candidate RFC-1 §2 finds).
    The stricter of the two judges the change: the class the tip's `classes` order ranks higher,
    the merge base's on a tie; `needs_person` and `enforced` if either side says so; the larger
    `approvals` and `requires`; `author_counts` only if both sides allow it; for `evidence`, the
    intersection of what both sides accept (amended 2026-12-07; the engine does not use a class's
    `evidence` yet); and the union of the two sides' required checks.
  - **The tip defines what it requires.** A check the tip requires runs the tip's definition, even
    when the merge base requires it too; only a check that only the merge base requires keeps the
    merge base's. Trigger settings come from the tip when it has a policy. When only the merge base
    declares `risk:`, its policy applies.
  - **A mismatch is unreadable.** The class is unreadable when the tip declares `risk:` and the
    merge base does not, when either side cannot be read, when the merge base's class is missing
    from the tip's `classes`, or on a git error.
  - **No merge base is unreadable.** With no merge base, at any trigger except `commit` without
    `--base` (a shallow clone, an unrelated history, no base ref, or a `--base` that does not
    resolve), the class is unreadable whatever the head declares, since the head is the change
    being judged. The change's own checks become required only when the head declares `risk:`. A
    repository with no commit on any ref has no policy, as none was ever committed. At `commit` with
    no `--base`, a change with no merge base is judged by HEAD's policy, which a staged change
    cannot alter; `push` and `ci` judge it again.
  - **The caller names the real target branch.** The tip is whatever ref `--base` names, so a run
    given any other ref is judged by that ref's policy, which the change's author may control. A CI
    integration must pass the pull request's target branch as `--base`; without it, the tip is the
    first base candidate (RFC-1 §2), which may not be the target. RFC-1 §7's CI row does not pass
    `--base` yet; that is left to a follow-up amendment of RFC-1.
- **A broken policy on the target branch has a way back.** When the configuration at the merge base
  or the tip cannot be read or is invalid, the change has no class: the report says so (§6), a
  person must approve it, and the run goes on with the change's own checks instead of answering
  `not-run` for that reason alone. The change that repairs the policy can then merge, with a
  person's approval.
- **A class needs a check to satisfy it.** A class that requires a system for which no check is
  declared is a configuration error: `not-run`, exit 2.
- **A required check that gives no answer fails.** A check that a class requires and that crashed
  or was killed at its timeout is a failure for that class, as if its `on_crash` were `fail`
  (RFC-1 §1). An error or a timeout never leaves a requirement met.
- **A required check that examined nothing fails its class requirement.** A check that a class
  requires and that ran but examined nothing is a failure for that class, not a pass. Decided
  2026-11-29, in answer to "garita: should a required check that examined nothing fail its class
  requirement?": "yes, fail it" (decision 349). A check examined nothing when it carries a `no-op`
  finding, because its tool reported examining none of its inputs (RFC-1, "No silent no-ops"). An
  empty `examined` from an adapter that reports no count, such as the exit-code adapter for a plain
  command, is not a no-op. The whole check counts: it fails only when its `examined`, summed across
  its units, is 0, and one empty unit among several does not fail it. Decided 2026-11-29, in answer
  to "garita: should one empty package fail a required check that covers several packages?": "fail
  only when the whole check examined nothing" (decision 403). RFC-1 §3 makes the no-op an `error`
  when the class enforces it (decision 404).
- **A `no-input` skip counts as met only when the target branch's definition selects no files.** A
  required check that was skipped with a `no-input` finding counts as met only when the definition
  the run uses (above: the tip's for a check the tip requires, otherwise the merge base's; amended
  2026-12-01), with the trigger's scope it inherits, selected no files for the change. A
  skip caused by the head's edits to the check never counts. Decided 2026-11-29, in answer to "garita:
  should a required check skipped for having no input count as met?": "yes, with the base-definition
  condition" (decision 350). Three edge cases follow, decided 2026-11-29, in answer to "garita: six
  edge cases of the class rules (RFC-3 questions 7-12)": "accept all six recommendations"
  (decision 411):
  - A change that only deletes, renames away or changes the file type of files a class covers does
    not count as met: `{files}` lists added and modified files only, so such a change gives a check
    no input, and when the class's touched set holds such a path that the base definition would
    select, the skip leaves the requirement unmet.
  - With an unreadable class there is no target branch definition, so no `no-input` skip counts as
    met. This fails closed.
  - A check without `{files}` has no counted `no-input` skip, unless it declares `globs` and no file
    in scope matches them (RFC-1 §3). Amended 2026-12-08, in answer to "garita: skip a check when
    the change touches none of its paths?": "a) Amend RFC-1 §3: a check that declares globs is
    skipped with no-input (info, passes) when no file in the trigger's scope matches them, whether
    or not it takes {files}. ci and merge use scope all, so they still run it whenever matching
    files exist. Decision 404 is unchanged for checks that did run." (decision 1837).
- **Observe before enforcing.** With `enforce: false` the class is matched and reported in full, and
  its requirements decide nothing: a missed requirement is a `risk` finding at `info`, and the report
  says the class was observed. Every receipt records the class matched, so a repository can measure
  how its classes fall on its first changes before it enforces them. `enforce` is `true` when omitted.
- Missing a class's requirement is a `risk` finding at `error`.

#### Who may merge

A class's `approvals` and `author_counts` say who may merge a change of that class; what an agent
may do follows from them and the verdict:

| Verdict | `approvals: 0` | `approvals` 1 or more |
|---|---|---|
| `pass` | an agent may merge | an agent may review; people merge |
| `fail` | blocked | blocked |

There is no separate field for what an agent may do, so it cannot disagree with `approvals`.

garita enforces what it can see. `garita merge` (RFC-1 §7) does not merge, with `merge.mode: auto` or
`admin`, a change whose class needs a person; it posts its status and leaves the merge to a person.
garita cannot see who approves on the forge or who presses merge there: branch protection and code
owners enforce that, and the report states the policy they enforce.

### 4. When a model's verdict blocks

RFC-1's principle is "deterministic by default". With risk classes that means:

- A System 1 or System 2 check **blocks only where the change's risk class requires its system**.
  Anywhere else it is advisory and its findings are capped at `warning`, as in RFC-1.
- garita's part stays deterministic. It checks that the verdict exists, that its pin matches, that it
  came from a model the configuration allows, and that it says pass. It never judges what the model
  said.
- **A verdict is asked once and then cited.** A model can answer differently on a second run, so a
  required verdict is written to a receipt and a later run reads the receipt instead of asking again.
  The gate's result for a given change is then stable, though it is not reproducible from scratch.
- **What a verdict is pinned to.** The tree hash, the model, the prompt version, the task it was
  judged against, the check's own definition and the risk policy in force. A change to any of them makes the verdict stale, and a
  stale verdict does not count. Without the task in the pin, an old "this is the right test" would
  still be cited after the task changed.
- **A decision model returns a score, not prose.** A System 1 check declares the `threshold` its
  score is judged against, and the verdict records both. Amended 2026-12-10: in this version a
  System 1 check is a `run` check with `system: 1`, a `threshold` from 0 to 1 and `observe`, `true`
  when omitted. Its command prints one JSON object on stdout, `{"score", "decision", "threshold",
  "provider", "model", "latency_ms", "reasons"}`, of which only `score`, from 0 to 1, is required
  and other keys are ignored; it exits 0 whatever the score and 2 when it cannot score. A score at
  or above the declared threshold holds the change; garita decides this from its own threshold,
  not the tool's `decision`. In observe mode the check reports one `system1/observed` finding at
  `info` with the score, threshold, would-be decision, provider and model, never blocks, and does
  not count toward a class's requirement. With `observe: false` a hold is `system1/hold` at
  `error` where the class requires System 1 and at `warning` elsewhere. A scorer that exits
  non-zero, prints no readable score or times out gave no answer: a `crash` at `warning`, or at
  `error` where it is required (§3); `on_crash` does not apply to it. Over its budget, an observed
  check's `budget` finding is a `warning` whatever `on_exceed` says. Its `run` takes no `{files}`
  or `{affected}`, since one run gives one score, and it takes no `parser`, `via`, `partition` or
  `min_severity`: its one finding is garita's own, which `min_severity` never suppresses (RFC-1
  §3). A class may require System 1 only when an enforced, non-advisory System 1 check runs at
  `ci` or `merge` (§5).
- **A class should require only a measured check.** A System 1 or System 2 check that blocks should
  state how often it misses and how often it speaks wrongly, measured on recorded changes.

### 5. Where each system runs, and where a class is enforced

| Trigger | Budget (RFC-1 §3's example) | Systems it runs |
|---|---|---|
| `commit` | 3s | 0 |
| `push` | 60s | 0, 1 |
| `ci` | 10m | 0, 1, 2 |
| `merge` | its own | 0, 1, 2 |

Earlier triggers run what fits their budgets and report the highest system reached as information, so
a commit is never blocked for lacking a System 2 verdict it could not afford.

**A class that requires System 1 or 2 is enforced only at `ci` or `merge`.** A local hook can be
skipped (`--no-verify`, an environment variable, an agent hook that times out), so a requirement
judged only at commit or push is not enforced at all. Two rules follow:

- A configuration whose class requires System 1 or 2 and that runs no check for it at `ci` or
  `merge` is a configuration error.
- CI only binds when the forge requires its result before merging. `garita doctor` reports a
  repository whose target branch does not require garita's status, and a merge queue whose CI does
  not run on the queue's merged result.

Budgets apply to every system. For System 2 the metric that matters is cost, which RFC-1 §4 already
allows: a budget is a limit on any metric a check reports.

### 6. garita's extended contract

These keys go beyond the base layer and the run profile of agent-cli-kit (RFC-1, RFC-3): `risk` on
the report, and `system` and `verdict` on a check's entry. They are garita's own extended contract,
not the shared contract, and they contradict nothing in it. When a second tool needs them they are
proposed to agent-cli-kit.

```json
{
  "risk": { "class": "guarded", "source": "matched", "enforced": true,
            "requires": 2, "reached": 1, "met": false,
            "approvals": 1, "author_counts": false, "needs_person": true,
            "approved": null,
            "matched_by": [ { "path": "crates/signing/key.rs", "pattern": "crates/signing/**",
                              "class": "guarded" } ],
            "required": [ { "check": "lint", "system": 0, "status": "pass" },
                          { "check": "right-test", "system": 1, "status": "pass" },
                          { "check": "test-review", "system": 2, "status": "skipped" } ] },
  "checks": [
    { "name": "lint", "system": 0, "status": "pass" },
    { "name": "right-test", "system": 1, "status": "pass",
      "verdict": { "score": 0.12, "threshold": 0.8, "model": "…", "tree": "…", "task": "…",
                   "receipt": "…" } },
    { "name": "test-review", "system": 2, "status": "skipped" }
  ]
}
```

- `risk` is `null` when neither the merge base nor the target branch's tip declares a `risk`
  section, or the repository has no commit at all, so a consumer can tell "no policy" from "the
  lowest class". Amended 2026-12-01.
- `source` says how the class was set: `matched` (a rule or a protected path matched),
  `default` (no touched path matched), or `base-unreadable` (the class is unreadable under §3: a
  policy at the merge base or the tip could not be read, the two cannot be compared, there is no
  merge base, or git failed; `class` is then `null` and `needs_person` is `true`; amended
  2026-12-01).
- `matched_by` lists every touched path that set the class, with the pattern and the class it
  matched; a protected path's pattern is the built-in or `protected` entry. It is empty for
  `default`.
- `needs_person` is `true` when `approvals` is 1 or more. A consumer that finds no `needs_person`
  assumes a person is needed.
- `approved` is `null`: garita does not read who approved a change, so approvals are not checked.
  RFC-5 is to make it the number of seats qualifying approvals fill. It is `null` also when `class`
  is `null`. A consumer must not read a `null` here, or a `met` of `true`, as an approval.
- `required` lists the checks the class requires at this trigger and their status. Each entry's
  `met_by` is `"no-input"` when a skipped required check counts as met under §3, and is left out
  otherwise; `status` stays `skipped`. Decided 2026-11-29, in answer to "garita: six edge cases of
  the class rules (RFC-3 questions 7-12)": "accept all six recommendations" (decision 411).
- `reached` is the highest system for which every required check is met, counting up from 0, by the
  same test as `met` below: passed or warned without a `no-op` finding, or skipped with a `no-input`
  finding that §3 counts as met. A required check whose skip §3 counts as met therefore counts as
  reached for its system. `reached` is `null` when the class requires no check at the trigger, as
  the code reports. Decided 2026-11-29, in answer to "garita: six edge cases of the class rules
  (RFC-3 questions 7-12)": "accept all six recommendations" (decision 411).
- `met` is `true` when every check in `required` passed or warned, in either case without a `no-op`
  finding, or was skipped with a `no-input` finding that §3 counts as met; `false` when one did not,
  or when `reached` is below `requires` (amended 2026-12-10), such as at a trigger where other
  checks are required but no enforced System 1 check runs; and `null` while one has no status, as under `garita risk`, which runs none. It is also `null`
  when the class requires no check at the trigger. Amended 2026-11-29, in answer to "Amend Accepted
  RFC-3: met is null when a class requires no checks?": "yes, amend" (decision 353). It is computed
  from those checks alone and says nothing about approvals or about the class: a class that requires
  only system 0 and whose system 0 checks passed has `met` of `true` beside `approvals: 1`, and so
  does a change whose class is `null` because it is unreadable (§3).
- `enforced` is `false` when `enforce: false` (§3).

**Reading the class alone.** `garita risk [--base <ref>]` matches the change against the policies
at the merge base and the target branch's tip (§3) and prints the report with `risk` and no checks
run. It reads git and the configuration and writes nothing, so `describe` declares it safe. Its
base ref is chosen as `garita run`'s is (RFC-1 §2). It answers `pass` with the class, or `not-run`
when there is no repository or no configuration, never a class it could not match.

### 7. Relation to RFC-1 and to urzua

RFC-1 carries the three statements this RFC depends on: the principle "Deterministic by default";
§9 item 4, where a model check is advisory except where a risk class requires it; and the non-goal,
which rules out model-judged blocking only outside a declared risk class.

- urzua does not score risk; urzua RFC-27 §2 places risk scoring outside its engine. garita owns risk.
- urzua is a System 0 native check (RFC-2) and, through RFC-1 §9's `gate:` locator, can cite a garita
  receipt as evidence. A receipt that records the system reached lets a record cite a System 2
  verdict.
- Whether a urzua record can itself declare the system its evidence needs is a urzua question, left
  to a urzua RFC if a real case asks for it.

## Phases

- **Now: match and report.** §3's classes, matching, default, protected paths, the way back from a
  broken policy and the merge properties; §6's `risk` key and `garita risk`. A class may declare
  `requires` above 0 only once a check of that system can be declared, so until then every class
  requires 0, and the class decides nothing but what the report says.
- **Phase 2 of RFC-1, alongside the `gate:` locator:** System 1 and System 2 checks, §4's verdicts
  and their receipts, §5's enforcement by trigger, and the `risk` finding at `error`.

## Decided so far

Decided by the maintainer on 2026-11-22:

- **Risk is garita's.**
- **garita is the control plane**, not a System 0 tool. urzua, linters and build tools are System 0.
- **The records are the governance plane**, with urzua as their engine (the maintainer, 2026-11-23).
  People decide there; garita enforces it. "Control plane" is used for garita only.
- **The systems:** 0 asks whether the test exists and is linked properly; 1 asks whether it tests the
  right thing, answered by tools built on decision models; 2 asks what the test does, answered by LLM
  inference.
- **A model's verdict blocks where a declared risk class requires it**, and garita checks
  deterministically that the verdict exists, is pinned and says pass.

Asked by the maintainer, as direction, not acceptance: risk classes should ship in garita soon, as
the one source of a change's class for whoever routes its review and merge. Their words, given in
another session and dated 2026-11-27 there: "I think classes shouldn't be fixed but set by the user
of garita through config just like urzua."

Decided by the maintainer on 2026-11-26, answering this record's proposed amendment ("1 yes, 2. Yes,
3 yes fine for now, 4 yes"):

- **The amendment is written and brought for acceptance.**
- **An omitted `default` gives an unmatched path the highest class.**
- **The built-in protected set is `.garita/**` and the CI workflow files**, "fine for now".
  On 2026-11-29 the maintainer's decision 344 grew it by `**/*.[tT][lL][aA]` and
  `**/*.[qQ][nN][tT]` (RFC-9 §2).
- **The class is read alone with its own command**, `garita risk`, not a flag on `run`.

Decided by the maintainer on 2026-11-29, answering three questions on the required checks of a class:

- **`met` is `null` when a class requires no check at the trigger** (§6), in answer to "Amend
  Accepted RFC-3: met is null when a class requires no checks?": "yes, amend" (decision 353).
- **A required check that examined nothing fails its class requirement** (§3), in answer to "garita:
  should a required check that examined nothing fail its class requirement?": "yes, fail it"
  (decision 349).
- **A required check skipped with a `no-input` finding counts as met only when the merge base's own
  definition of the check selected no files for the change** (§3), in answer to "garita: should a
  required check skipped for having no input count as met?": "yes, with the base-definition
  condition" (decision 350).

Decided by the maintainer on 2026-11-29, answering a question on a check that covers several units:

- **Only the whole check examining nothing fails a required check** (§3), in answer to "garita:
  should one empty package fail a required check that covers several packages?": "fail only when
  the whole check examined nothing" (decision 403).

Decided by the maintainer on 2026-11-29, in answer to "garita: six edge cases of the class rules
(RFC-3 questions 7-12)": "accept all six recommendations" (decision 411):

- **`reached` is `null` when the class requires no check at the trigger** (§6), as the code reports.
- **A counted `no-input` skip also counts as reached** (§6): `reached` uses the same test as `met`.
- **A change that only deletes, renames away or changes the file type of covered files does not
  count as met** (§3).
- **An unreadable base policy counts no `no-input` skip** (§3). This fails closed.
- **`risk.required[].met_by` is `"no-input"` for a counted skip** (§6), and left out otherwise;
  `status` stays `skipped`.
- **Only a check with `{files}` or `globs` can have a counted `no-input` skip** (§3; `globs`
  added by decision 1837). A check with neither, skipped because the change moved or deleted its
  directories, stays unmet.

Decided by the maintainer on 2026-12-02, in answer to "Case folding: amend RFC-3 §3 and RFC-10 for
RFC-12 §3?": "a: yes, amend RFC-3 and RFC-10 for case folding; garita drafts both after the reset"
(decision 1058). Edited 2026-12-07:

- **Matching is exact and folded** (§3). Both arms run for `match`, `protected` and the built-ins,
  and combine per field, so folding never asks for less than the exact match.
- **Two policies intersect `evidence`** (§3), the follow-up RFC-12 §3 names.

## Open questions

1. **What the task is.** System 1 asks whether a test matches the task. Where does garita get the
   task: the urzua record the change cites, the PR description, or a declared input per check?
2. **Which models count.** How a class names the models allowed to give a required verdict.
3. **A person's override.** Whether a named person can stand in for a failed or unavailable model
   verdict, or dismiss a finding after a failed review, who the policy names for it, and how that is
   recorded so it is visible later.
4. **A check that answers differently.** A model check that flips between pass and fail on the same
   pin is flaky. Whether such a check is quarantined (still run, unable to block) with an owner and
   an expiry.
5. **Matching beyond paths.** Packages, records a change cites, labels. A label is set on the forge,
   so a local run cannot see it; is that acceptable for a class that is judged only in CI?
6. **Systems in urzua.** Should urzua's `embodiment.tiers` record the system that verified a claim,
   or does that stay a garita-only axis?

## Non-goals

- Computing risk from the diff with a model or a score. A class is declared and matched; it is
  never inferred.
- Judging whether a model's verdict is right. garita checks that it exists, what gave it and what
  it pins.
- Verifying who approved a change on the forge. The report states the policy; the forge enforces it.
  RFC-5 is to decide how garita reads approvals as evidence; until then `approved` is null.
- Model-judged blocking outside a declared risk class.

## References

- RFC-1: the checks, triggers, budgets, receipts and the `gate:` locator this builds on.
- RFC-2: adapters and native tools, whose `identity` part and native `describe` state a tool's system.
- urzua RFC-27: the boundary that puts risk scoring outside urzua.
- urzua ADR-101: the principles inherited, including the content-scope ceiling: a check verifies presence and shape, never meaning.
