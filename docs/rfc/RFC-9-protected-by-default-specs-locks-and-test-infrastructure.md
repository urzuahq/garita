---
Stable-Id: 01M8M14QBYBX2RVSDYTKKSBE9Z
Status: Accepted
Date: 2026-11-29
Accepted-on: 2026-11-29
Author: beauwilliams
---
# 9 — Protected by default: specs, locks and test infrastructure

> **Accepted, 2026-11-29.** The maintainer accepted this record, in answer to "Mark garita's
> RFCs 6-10 Accepted?": "accept all five now" (decision 388). Amended 2026-12-10: §4 states
> garita's own protected list as it now stands. Amendment proposed 2026-12-16, for the maintainer
> to decide (decision 4104): §2a lets a repository release `.github/workflows/**` from the built-in
> set, and §4 states the list after decisions 3030 and 4104.

## Summary

RFC-3 lets a repository declare risk classes and protected paths, and garita ships no class names.
That leaves every repository to write its policy from nothing, and garita gives it nowhere to
start: there is no template, no `garita init` and no example configuration. This RFC proposes:

1. **A template,** `docs/reference/config-template.yaml`, with three classes (`routine`, `standard`,
   `guarded`) and a `protected` list covering the files that define what "correct" means: specs,
   verification and acceptance locks, and the test infrastructure that decides which tests run. A
   test holds it to the schema and to `garita doctor`.
2. **Two patterns added to the built-in protected set,** `**/*.[tT][lL][aA]` and
   `**/*.[qQ][nN][tT]`, whose names no repository uses for anything else. That changes a decision
   RFC-3 records, so it is the maintainer's.

Three questions were the maintainer's to decide: whether test files are protected, whether package
lockfiles are built-in protected, and whether the built-in set grows at all. The maintainer answered
them on 2026-11-29 (decisions 309 and 344): neither tests nor lockfiles are protected, and the
built-in set grows by the two patterns.

## Amends

- **RFC-3, "Decided so far", 2026-11-26:** "the built-in protected set is `.garita/**` and the CI
  workflow files", "fine for now". §2 grows that set, which amends the decision; the maintainer
  approved it on 2026-11-29 (decision 344).

## Motivation

**The files that define a pass are the cheapest to change.** A change that cannot make a test pass
can change what the test is held to: the spec it was written from, the lock that records which
commit a verification last matched, or the runner configuration that decides which tests run. Each
edit makes a gate greener without making the code better. RFC-3 already protects the files that can
change the gate itself (`.garita/**` and the CI workflows, `BUILTIN_PROTECTED` in
`rust/crates/garita-core/src/risk.rs:9`). The files that change what the gate's checks are held to
are the same kind of thing one level down.

**A repository adopting classes starts from a blank page.** garita's commands are `run`, `risk`,
`doctor`, `describe` and `hooks` (`rust/crates/garita-cli/src/main.rs`); none writes a
configuration, and `docs/reference` holds the install and release guides and no configuration.
garita's own `.garita/config.yaml` declares `routine`, `standard` and `guarded`, but it is this
repository's policy, with this repository's paths, not a starting point for another.

**RFC-7 and RFC-8 need somewhere to land.** RFC-7 escalates a weakened test to a class, and RFC-8
leaves the generated files that cannot be regenerated to protected paths. Both assume a repository
has a class worth escalating to and a protected list that names the right files.

## Proposal

### 1. The template

`docs/reference/config-template.yaml`:

```yaml
schema_version: 1
risk:
  classes:
    - { name: routine,  approvals: 0 }
    - { name: standard, approvals: 0 }
    - { name: guarded,  approvals: 1 }
  default: standard
  enforce: false
  protected:
    - "specs/**"
    - "**/*.[tT][lL][aA]"
    - "**/*.[qQ][nN][tT]"
    - "verification/**"
    - "proofs/**"
    - "**/verification.lock"
    - "**/acceptance.lock"
    - "**/.gitattributes"
    - "**/vitest.config.*"
    - "**/vitest.workspace.*"
    - "**/jest.config.*"
    - "**/playwright.config.*"
    - "**/pytest.ini"
    - "**/.config/nextest.toml"
  match:
    - { paths: ["docs/**", "**/*.md", ".changeset/**"], class: routine }
```

- **Three classes, the names garita's own configuration already uses.** `routine` for what cannot
  change behaviour, `standard` for code, `guarded` for what needs a person. They are a starting
  point: nothing in garita reads these names (RFC-3 §3).
- **`default: standard`.** An unmatched path is code until the repository says otherwise.
- **`enforce: false`.** RFC-3 §3's "observe before enforcing". Every change is matched to a class,
  and the report and receipt show the class, why it matched and what it would need. Nothing blocks
  on the class: a missed requirement is a `risk` finding at `info`, and under the RFC-5 draft
  (approvals as evidence, not yet on main) a missing approval would be information too. A repository copying the template sees how its changes fall before
  it sets `enforce: true`.
- **`protected` in three groups:**

| Group | Patterns | Why |
|---|---|---|
| Specs | `specs/` at the root, `.tla` and `.qnt` files in any case at any depth, verification-harness directories at the root (`verification/`, `proofs/`) | What the code is meant to do, and the harnesses that prove it does |
| Locks | `verification.lock`, `acceptance.lock` | A verification's or an acceptance run's record of the commit it last matched; editing one claims a check passed that did not run |
| Test infrastructure | `.gitattributes`, dedicated test-runner configuration files | Which tests run, and the filters, line endings and diff drivers git applies to every file, tests included. RFC-7 does not depend on it: an attribute that hides a test file's diff makes it show as binary, which only escalates |

**What the template leaves out, and why.**

- **`spec/**`** is opt-in. In some ecosystems `spec/` is where the tests live, and protecting it
  would make every test change need a person. A repository whose `spec/` holds specifications adds
  it.
- **Snapshot, golden and test-data directories, and per-directory fixture files** (`conftest.py`)
  are left out. Adding a new test usually adds a snapshot or a fixture beside it, so protecting
  them would make adding a test need a person, which §3 says must stay cheap. Removing or editing
  expected output is RFC-7's: its `expected` list escalates a removed line in those files.
- **Nested `specs/`, `verification/` and `proofs/` directories** are left out; the template
  protects them at the root only. Test runners and application code use those names deeper in a
  tree (`test/specs/login.e2e.js`, `e2e/specs/checkout.spec.ts`,
  `app/services/verification/email.rb`, `src/proofs/merkle.ts`), and protecting them would make
  those tests need a person, against decision 309, and that code too, though it is no spec. A `.tla` or `.qnt` spec is
  protected at any depth by the built-in set; a repository that keeps other specs deeper adds its
  own path.
- **Shared configuration files** such as `pyproject.toml`, `setup.cfg` or `package.json` can
  configure a test runner too, but they also change on every dependency bump, so protecting them
  would make each bump need a person. The template covers dedicated runner configuration files
  only; a repository that keeps its runner configuration in a shared file decides for itself.
- **The lock names are the template's only.** `verification.lock` and `acceptance.lock` are names
  this record proposes. They stay out of the built-in set until agent-cli-kit names the file a
  verification writes (Open questions).

**A test holds the template to garita.** A test in `garita-io` parses the template with
`Config::parse`, then, in a temporary repository whose `.garita/config.yaml` is the template:

- writes a `.gitignore` with garita's receipts line, since `doctor` warns when git does not ignore
  `.garita/receipts/` (`doctor/receipts-not-ignored`, `doctor.rs:283-290`);
- puts a stub `garita` on the `PATH` doctor is given, since `doctor` reports
  `doctor/garita-not-on-path` at `error` otherwise (`doctor.rs:55-61`);
- installs the hooks with `hooks::install`, since a missing hook is a `warning`;
- runs `doctor::doctor` and fails on any finding above `info`. With no checks, doctor's only
  remaining findings are `doctor/trigger-without-checks`, at `info`.

The template therefore cannot drift from the schema, and it declares no check whose tool a machine
may lack. Once RFC-7's escalation runs, the template gains an `escalate` entry to `guarded`; until
then it holds only the `risk` section.

### 2. Additions to the built-in protected set

`BUILTIN_PROTECTED` gains two patterns:

```rust
pub const BUILTIN_PROTECTED: [&str; 4] = [
    ".garita/**",
    ".github/workflows/**",
    "**/*.[tT][lL][aA]",
    "**/*.[qQ][nN][tT]",
];
```

- **Only names that mean one thing.** A `.tla` or `.qnt` file is a specification and nothing else.
  Protecting them costs nothing in a repository that has none and cannot misfire in one that does.
  The patterns match the extension in any case, so `Gate.TLA` cannot get past them.
- **It changes an accepted decision.** RFC-3 records the maintainer's answer of 2026-11-26: "the
  built-in protected set is `.garita/**` and the CI workflow files", "fine for now". Growing it
  amends that, so it was the third question below; the maintainer's answer of 2026-11-29 is yes.
- **It is visible.** A path protected by a built-in pattern names that pattern in `matched_by`
  (RFC-3 §6), so a repository whose class rose after upgrading garita can see why.
- **It is a change in behaviour,** since a repository with such a file gets a higher class on
  upgrade. It goes in a minor release with a changeset that says so.

### 2a. Releasing the workflows pattern

Decision 4104 (2026-12-16) lets agents merge a change to garita's workflows once every required
check is green on its head and an independent agent review of that exact head is clean. garita's
own gates cannot carry that out today: `.github/workflows/**` is built-in protected, so a workflow
change takes the highest class, whose `approvals: 1` makes `needs_person` true (RFC-11 §2), and
`garita/needs-person` fails once the needs-person App posts it. Dropping the pattern from
`.garita/config.yaml` changes nothing, since `risk.protected` only adds to the built-in set.

A repository may release that one pattern:

```yaml
risk:
  release_builtin: [".github/workflows/**"]
```

- **One pattern only.** `.github/workflows/**` is the only built-in pattern that can be released.
  `.garita/**` is the gate's own policy, and a `.tla` or `.qnt` file is a spec, so naming either,
  or any other string, is a configuration error, as an unknown key is.
- **A released path takes the class the policy gives it.** It goes through `match` and `default`
  like any other path; a repository that names it in `risk.protected` keeps it protected.
- **It is visible.** The run report lists the released patterns under `risk`, and `garita doctor`
  reports `doctor/builtin-released` (info), so a reader can see the floor was lowered and by
  which file.
- **Releasing needs a person once.** The key lives in `.garita/config.yaml`, which stays built-in
  protected, and the policy is read from the merge base (RFC-3 §3) and, for `needs_person`, the
  stricter of the merge base and target tip (RFC-11 §2). So the change that adds the key is judged
  without it and needs a person, and no change can release the pattern for itself.
- **What still guards workflows** is the repository's choice. In garita it is the required checks
  on the head and the independent review decision 4104 names, and a ruleset that requires them.
- **`.github/scripts/**` needs no release.** It is not built-in protected, so leaving garita's
  `risk.protected` (§4) unprotects it. The workflows run those scripts, so a script change can
  change what a required check does, the same risk as a workflow change. Decision 4104 therefore
  covers it as a workflow (2026-12-16): a change to it merges under the same green required checks
  and the same independent review of its head.

The alternative is to drop `.github/workflows/**` from `BUILTIN_PROTECTED` for every repository.
garita's recommendation is **not** to: the built-in set is the floor a repository gets without
writing a policy, and the workflows are where a change can turn its own checks off. An explicit,
reported release keeps that floor for everyone else.

### 3. What is left to each repository

- **Test files.** Protecting every test file would make every new test need a person. RFC-7 routes
  the one change to a test that weakens it; adding a test strengthens the gate and should be cheap.
- **Package lockfiles.** A lockfile is generated, so a stale or hand-edited one is RFC-8's to catch
  where it can be regenerated. Protecting it would make every dependency bump need a person.
- **TLC model configurations.** A TLC `.cfg` file, such as `MC.cfg`, names the invariants and
  properties a model check holds a `.tla` spec to, so dropping an `INVARIANT` from it weakens the
  check without any `.tla` file changing. The built-in set leaves it out, because `**/*.cfg` would
  misfire on files such as `setup.cfg`, and growing the set is the maintainer's call. A repository
  protects its own model configurations, for example by protecting the directory beside its specs;
  a `.cfg` kept under a root `specs/` is already covered by the template. The command that runs a
  model check, such as Quint's or Apalache's `--invariant` flags in a Makefile or a package script,
  is the repository's to protect too, like its `.cfg`.
- **Files only a release writes,** such as a changelog a release workflow builds. A repository adds
  them to its own `protected` list; not every repository has one.

### 4. garita's own configuration

In Phase 2, garita's own `.garita/config.yaml` adopted the template's protected patterns that match
files this repository has, and added the generated files RFC-8 §5 cannot regenerate from the tree.
Amended 2026-12-10 and 2026-12-16, this section states the configuration as #203 (Apply 4118)
leaves it; the 2026-12-16 amendment merges after #203. Since Phase 2,
`protected` became a class that needs a person and `guarded` stopped needing one (decision 1064,
#107), and #127, #148 and #152 reshaped the list. #152 (decision 2607) moved gate and
supply-chain configuration that does not run in a release build to `guarded`. Decision 3030
(#186) took `rust/Cargo.toml` and `rust/Cargo.lock` out, since a release writes them. Decision
4104 (Apply 4118) takes `.github/workflows/**` and `.github/scripts/**` out. Amended 2026-12-23:
decision 4167 (#206) put the two release workflows and `protected-match.sh` back, and with Phase 3
built, the configuration releases `.github/workflows/**` from the built-in set (§2a, card 4845). So
every other workflow takes `default`, `standard`. That includes `checks.yml`, which
`publish-release.yml` calls: the maintainer left it ungated.

garita's `risk.protected` holds 21 patterns, in four groups:

- **CI and release machinery:** `.github/workflows/prepare-release.yml`,
  `.github/workflows/publish-release.yml`, `.github/scripts/protected-match.sh`,
  `.github/release-paths`, `.github/CODEOWNERS` and `knope.toml`.
- **Build and supply chain:** `rust/crates/*/Cargo.toml`, `rust/rust-toolchain.toml`, `rust/rust-toolchain`, `rust/deny.toml`, `**/build.rs`, `.cargo/**`,
  `rust/.cargo/**`, `Makefile`, `GNUmakefile` and `makefile`.
- **Scripts that install or check the contract:** `scripts/install.sh`, `scripts/install-test.sh`,
  `scripts/contract-check.sh` and `scripts/conform-fixture.sh`.
- **garita's own configuration:** `.garita/**`. The built-in set already protects it, so the entry
  changes no class. Added 2026-12-24 (card 5137) with a CODEOWNERS line, an urzua gate and a place
  on `protected-match.sh`'s floor, so that the forge requires the review; until then only practice did.

`docs/rfc/**` and `.urzua/**` are not in that list. They are `guarded`, by `match` rules, as are
`.garita/**`, `.podio/**`, `.gitattributes` and the vendored contract's `VERSION`,
`SHA256SUMS` and `*.schema.json`. `guarded` is declared with `approvals: 0`, so garita's classes do
not ask for a person on these paths. The decision logic in `garita-core` and `garita-io` is
`guarded` the same way.

`CHANGELOG.md` is on neither list: Phase 2 protected it, and #148 took it out. No pattern makes a release pull
request need a person any more: it writes `CHANGELOG.md`, `rust/Cargo.toml`, `rust/Cargo.lock` and
`.changeset/**`, none of them protected. Releases stay the maintainer's by decision 4104, as a rule
of who merges them, outside garita's classes.

The contract's `examples/` are not protected: they are garita's own expected output, and RFC-7's
`expected` list escalates their removed lines.

## Phases

- **Phase 1:** the template and its test. Done when the test passes in CI.
- **Phase 2:** garita's own protected list (§4). The template gains RFC-7's escalation and RFC-8's
  `regenerated` checks once builtins run.
- **With Phase 1, on the maintainer's answer to question 3 (decision 344):** the two built-in
  patterns, with a run report example showing a `.tla` path matched by its built-in pattern.
- **Phase 3, on the maintainer's answer to question 4:** `risk.release_builtin` (§2a), its
  configuration error, its report field and `doctor/builtin-released`, in a milestone. garita's
  own `.garita/config.yaml` then sets it, as a protected change that needs the maintainer once.

## Open questions, as the maintainer's decision

Decided by the maintainer on 2026-11-29, who approved building this record (decision 345):

1. **Should test files themselves be protected?** garita's recommendation was **no.** Every new
   test would need a person, which taxes the change a gate most wants. RFC-7 already routes
   weakening to a person, and only weakening. The maintainer's answer of 2026-11-29 (decision 309):
   "neither protected". **Test files are not protected by default.**
2. **Should package lockfiles be built-in protected?** garita's recommendation was **no.** Leave
   them to each repository's choice in its template, since every dependency bump would otherwise
   need a person, and RFC-8 can hold a lockfile to its manifest without one. The maintainer's answer
   of 2026-11-29 (decision 309): "neither protected". **Lockfiles are not protected by default.**
3. **Should the built-in protected set grow beyond `.garita/**` and the CI workflow files?** It
   amends RFC-3's recorded decision. garita's recommendation was **yes, by `**/*.tla` and
   `**/*.qnt` only**, the two patterns that cannot misfire; everything else stays in the template.
   The maintainer's answer of 2026-11-29 (decision 344): "yes, protect them". **The built-in set
   grows by `**/*.[tT][lL][aA]` and `**/*.[qQ][nN][tT]`, matching the extensions in any case.**

## Open question for the maintainer (2026-12-16)

4. **Should a repository be able to release `.github/workflows/**` from the built-in set?** It
   amends §2 and RFC-3's recorded decision on the built-in set. garita's recommendation is **yes,
   by an explicit `risk.release_builtin` key for that one pattern (§2a)**, not by dropping the
   pattern for every repository. Without one of the two, decision 4104 cannot hold for workflow
   changes once `garita/needs-person` is required.

   Answered 2026-12-23: **yes, as §2a proposes.** The maintainer merged §2a (#202) and its build
   (#211), and applied the configuration that uses it (card 4845).

## Open questions

1. **The lock names.** agent-cli-kit's verification-records record, which is drafting, may name the
   file a verification writes. The template's lock patterns should match its names once it is on
   main, and only then could they be proposed for the built-in set.
2. **A way to start.** Whether `garita init` should write the template, or whether a file to copy is
   enough while there is one template.

## Non-goals

- Built-in class names. The template's names are a suggestion garita never reads.
- Protecting tests, snapshots or lockfiles by default.
- Inferring which paths are specs or tests from their contents.

## References

- RFC-3 §3 (classes, `default`, protected paths, `enforce`, the policy read from the merge base),
  §6 (`matched_by`) and "Decided so far" (the built-in protected set, 2026-11-26).
- RFC-5 (draft, not on main): approvals, which `enforce: false` would report and not enforce.
- RFC-7: routing a weakened test to a person, and its `expected` list.
- RFC-8 §5: generated files left to protected paths.
- `rust/crates/garita-core/src/risk.rs` (`BUILTIN_PROTECTED`) and `rust/crates/garita-io/src/doctor.rs`.
- `.garita/config.yaml`: garita's own classes.
