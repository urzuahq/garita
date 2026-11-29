---
Stable-Id: 01M8M14QBYBX2RVSDYTKKSBE9Z
Status: Draft
Date: 2026-11-29
Author: beauwilliams
---
# 9 — Protected by default: specs, locks and test infrastructure

## Summary

RFC-3 lets a repository declare risk classes and protected paths, and garita ships no class names.
That leaves every repository to write its policy from nothing, and garita gives it nowhere to
start: there is no template, no `garita init` and no example configuration. This RFC proposes:

1. **A template,** `docs/reference/config-template.yaml`, with three classes (`routine`, `standard`,
   `guarded`) and a `protected` list covering the files that define what "correct" means: specs,
   verification and acceptance locks, and test infrastructure. A test holds it to the schema and to
   `garita doctor`.
2. **A small addition to the built-in protected set:** the spec and lock patterns whose names no
   repository uses for anything else. Test infrastructure stays in the template, where a repository
   can choose.

Two questions are the maintainer's to decide: whether test files themselves are protected, and
whether package lockfiles are built-in protected. garita's recommendation on each is given and is
open.

## Motivation

**The files that define a pass are the cheapest to change.** A change that cannot make a test pass
can change what the test is held to: the spec it was written from, the lock that records which
commit a verification last matched, the runner configuration that decides which tests run, or the
golden file it compares against. Each of these edits makes a gate greener without making the code
better. RFC-3 already protects the files that can change the gate itself (`.garita/**` and the CI
workflows, `BUILTIN_PROTECTED` in `rust/crates/garita-core/src/risk.rs`). The files that change what
the gate's checks are held to are the same kind of thing one level down.

**A repository adopting classes starts from a blank page.** garita's commands are `run`, `risk`,
`doctor`, `describe` and `hooks`; none writes a configuration, and `docs/reference` holds the
install and release guides and no configuration. garita's own `.garita/config.yaml` declares
`routine`, `standard` and `guarded` classes, but it is this repository's policy, with this
repository's paths, not a starting point for another. A repository that writes its first `risk`
section by hand will protect what it thinks of that day.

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
    - "spec/**"
    - "specs/**"
    - "**/*.tla"
    - "**/*.qnt"
    - "verification/**"
    - "**/proofs/**"
    - "**/verification.lock"
    - "**/acceptance.lock"
    - "**/vitest.config.*"
    - "**/jest.config.*"
    - "**/playwright.config.*"
    - "**/pytest.ini"
    - "**/conftest.py"
    - "**/.config/nextest.toml"
    - "**/tests/list.*"
    - "**/__snapshots__/**"
    - "**/snapshots/**"
    - "**/golden/**"
    - "**/testdata/**"
  match:
    - { paths: ["docs/**", "**/*.md", ".changeset/**"], class: routine }
```

- **Three classes, the names garita's own configuration already uses.** `routine` for what cannot
  change behaviour, `standard` for code, `guarded` for what needs a person. They are a starting
  point: RFC-3 §3 still says the classes are the repository's, and nothing in garita reads these
  names.
- **`default: standard`.** An unmatched path is code until the repository says otherwise.
- **`enforce: false`.** RFC-3 §3's "observe before enforcing": a repository copying the template
  sees how its changes fall into classes before any of them blocks.
- **`protected` in three groups:**

| Group | Patterns | Why |
|---|---|---|
| Specs | `spec/**`, `specs/**`, `*.tla`, `*.qnt`, verification-harness directories (`verification/**`, `**/proofs/**`) | What the code is meant to do, and the harnesses that prove it does |
| Locks | `verification.lock`, `acceptance.lock` | A verification's or an acceptance run's record of the commit it last matched; editing one claims a check passed that did not run |
| Test infrastructure | Test-runner configuration, test lists, snapshot and golden directories | Which tests run, and what they compare against |

The template protects no test file itself, and no package lockfile (§3).

**A test holds the template to garita.** A test in `garita-io` parses the template with
`Config::parse`, then runs `garita hooks install` and `garita doctor` in a temporary repository
whose `.garita/config.yaml` is the template, and fails on any doctor finding above `info`. With no
checks, doctor's only findings are `doctor/trigger-without-checks`, at `info`. The template therefore cannot drift from the
schema, and it declares no check whose tool a machine may lack. Once RFC-7's `test-weakening` runs,
the template gains it and an escalation to `guarded`; until then it holds only the `risk` section.

### 2. Additions to the built-in protected set

`BUILTIN_PROTECTED` gains four patterns:

```rust
pub const BUILTIN_PROTECTED: [&str; 6] = [
    ".garita/**", ".github/workflows/**",
    "**/*.tla", "**/*.qnt", "**/verification.lock", "**/acceptance.lock",
];
```

- **Only names that mean one thing.** A `.tla` or `.qnt` file is a specification and nothing else,
  and a file named `verification.lock` or `acceptance.lock` exists only to record a verification.
  Protecting them costs nothing in a repository that has none, and cannot misfire in one that does.
- **`spec/**` stays in the template.** In some ecosystems `spec/` is where the tests live, and a
  built-in pattern there would put every test change in the highest class with no way out, since
  nothing removes a built-in protected path (RFC-3 §3).
- **Test infrastructure stays in the template.** Runner configuration and snapshot directories have
  names that vary by ecosystem and sometimes collide with ordinary code (`snapshots/` can be a
  feature). A repository chooses them.
- **It is visible.** A path protected by a built-in pattern names that pattern in `matched_by`
  (RFC-3 §6), so a repository whose class rose after upgrading garita can see why.
- **It is a change in behaviour,** since a repository that has such a file gets a higher class on
  upgrade. It goes in a minor release with a changeset that says so.

### 3. What is left to each repository

- **Test files.** Protecting every test file would make every new test need a person. RFC-7 routes
  the one change to a test that weakens it; adding a test strengthens the gate and should be cheap.
- **Package lockfiles.** A lockfile is generated, so a stale or hand-edited one is RFC-8's to catch
  where it can be regenerated. Protecting it would make every dependency bump need a person.
- **Files only a release writes.** A changelog that only a release workflow writes is a candidate
  for a repository's own `protected` list, as RFC-8 §4 says; not every repository has one.

## Phases

- **Phase 1:** the template and its test, and the four built-in patterns. Done when the test passes
  in CI and a run report example shows a `.tla` path matched by its built-in pattern.
- **Phase 2:** the template gains `test-weakening` (RFC-7) and `regenerated` (RFC-8) checks once
  builtins run, and garita's own `.garita/config.yaml` adopts the template's protected list for the
  paths this repository has.

## Open questions, as the maintainer's decision

1. **Should test files themselves be protected?** garita's recommendation, open: **no.** Every new
   test would need a person, which taxes the change a gate most wants. RFC-7 already routes
   weakening to a person, and only weakening.
2. **Should package lockfiles be built-in protected?** garita's recommendation, open: **no.** Leave
   them to each repository's choice in its template, since every dependency bump would otherwise
   need a person, and RFC-8 can hold a lockfile to its manifest without one.

## Open questions

1. **The lock names.** `verification.lock` and `acceptance.lock` are proposed here. agent-cli-kit's
   verification-records record, which is drafting, may name the file a verification writes; the
   built-in patterns should match its names once it is on main.
2. **A way to start.** Whether `garita init` should write the template, or whether a file to copy
   is enough while there is one template.

## Non-goals

- Built-in class names. The template's names are a suggestion garita never reads.
- Protecting tests or lockfiles by default.
- Inferring which paths are specs or tests from their contents.

## References

- RFC-3 §3 (classes, `default`, protected paths, `enforce`, the policy read from the merge base)
  and §6 (`matched_by`).
- RFC-7: routing a weakened test to a person.
- RFC-8: generated files that can be regenerated, and those left to protected paths.
- `rust/crates/garita-core/src/risk.rs`: `BUILTIN_PROTECTED`.
- `.garita/config.yaml`: garita's own classes.
