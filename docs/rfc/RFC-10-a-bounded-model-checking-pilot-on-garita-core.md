---
Stable-Id: 01M8M18K5ZQAEPDWSR6PHD0B47
Status: Accepted
Date: 2026-11-29
Accepted-on: 2026-11-29
Author: beauwilliams
---
# 10 — A bounded model-checking pilot on garita-core

> **Accepted, 2026-11-29.** The maintainer accepted this record, in answer to "Mark garita's
> RFCs 6-10 Accepted?": "accept all five now" (decision 388). Amended 2026-12-01 (maintainer
> decision 581): the evidence moves from symbolic Kani proofs to exhaustive tests; see Amends.

## Summary

garita decides a change's risk class and reads the configuration that declares it. Both are pure
code in `garita-core`, and both are tested by example. This RFC proposes a pilot: properties of that
code checked over every input up to a stated size instead of the inputs a test author thought of.
The evidence is exhaustive native tests, which enumerate every input up to the bound in
`cargo test`, with a small set of Kani harnesses on concrete inputs (Amends).

1. **Class matching agrees with a reference.** For any bounded policy and change, `match_change`
   and `report` give the class a short, obviously correct reference function gives, and never
   panic.
2. **Protected paths get the highest class.** Any path that matches a built-in or declared protected
   glob gives the change the highest declared class, checked both with the built-in list as an
   input and with the real built-in patterns.
3. **Config parsing never panics.** Split in two: an exhaustive test covers garita's own
   validation over bounded parsed values, and a property test covers the YAML layer as test-level
   evidence. The record says which part is proved within its bound and which is only tested.

Each harness has a broken twin that must fail on its own property, and covers that show its
enumeration reaches real cases. CI gains a pinned `kani` job, running only the small harnesses, as a
required System 0 CI job, in a separate, guarded change for the maintainer.

## Amends

This record, as accepted on 2026-11-29. Maintainer decision 581, 2026-12-01: "a: exhaustive tests +
small Kani".

- **Why.** Maintainer decision 446 ("refactor for the prover") came first: Kani 0.68's heap model
  could not finish proofs over `Vec` and `String`. A fully concrete
  `match_segment("*.tla", "b.tla")` took 42 s and 2.9M SAT variables, and larger cases were killed
  after 10–15 minutes. A go/no-go spike on 2026-12-01 ported the glob matcher to bytes with no
  allocation. It agreed with `glob::matches` on 2,000,000 random pairs and 21 fixed cases, with 0
  mismatches, and concrete proofs fell to 1.2–2.6 s. With Kani 0.68.0, CBMC 6.11.0 and the
  default solver:

  | Symbolic bound | Unwind | Result |
  |---|---|---|
  | pattern ≤ 1 byte × path ≤ 1 byte | 3 | 33 s, passes, 1.05M variables |
  | its broken twin, same bound | 3 | 38 s, fails as required |
  | pattern ≤ 3 × path ≤ 3 | — | did not finish in 590 s |

  The time went on CBMC's symbolic execution, which unrolls the nested loops to the full bound; the
  SAT solve took about 0.05 s, so the heap was not the bottleneck. The spike was no-go, and the byte
  matcher is not shipped.
- **§2–§6.** Each property's evidence moves from a symbolic Kani proof to an exhaustive native test
  at a stated bound (§2, §3). Every input up to the bound is enumerated in `cargo test`, which is a
  proof for that bound. Broken twins stay, and covers become assertions on the enumeration (§4). The
  YAML property test uses a seeded generator and adds no dependency (§5). Kani keeps a small set of
  harnesses on concrete inputs (§7), and the `kani` CI job runs only those (§6).
- **What does not change.** The three properties keep their meaning, and none is weakened. Only
  each property's evidence and bound change.
- **Phases and open questions.** Phases 1 and 2 are restated for the tests; Phase 3 is unchanged.
  Open questions 1 and 2 are resolved with the measured result.

## Motivation

**The class is the policy, and the policy is only as good as the matcher.** RFC-3 §3 makes the class
decide who must look at a change, and every rule that reads a class relies on it, including RFC-7's
proposed escalation. A bug in matching is a bug in every repository's policy at once: a protected
path that matches a lower class, or a policy that panics on one shape of path and leaves the run
`not-run`. The tests in `risk.rs` and `glob.rs` check the cases written down. An exhaustive check
covers every case inside a bound, which is where matchers break: an empty segment, a `**` at the
end, an escaped character, a rename whose old path is protected and whose new one is not.

**The invariants are stated in comments, and nothing checks them.** `RiskPolicy` says "parsing
guarantees every index names a class" and that `classes` is "never empty" (`risk.rs:28-31`).
`RiskPolicy::report` indexes `self.classes[matched.class]` on the strength of that promise. A pair of
harnesses can check the promise from parsing through to the report.

**It is System 0 evidence of a stronger kind.** A bounded proof is deterministic, needs no model and
answers the same on every machine. It costs more than a unit test, so it runs in CI.

## Proposal

### 1. Where the harnesses live

The exhaustive tests go in `garita-core`, in `#[cfg(test)]` modules beside the code they check:
`risk.rs` for properties 1 and 2, `glob.rs` for the matcher's own suite, `config/parse.rs` for
property 3. The small Kani harnesses (§7) go in modules under `#[cfg(kani)]` in the same files,
compiled only by `cargo kani -p garita-core`. Neither adds anything to the release build, and
neither needs `unsafe`, so the workspace's `unsafe_code = "forbid"` stands.

**`unexpected_cfgs`.** The workspace lints (`rust/Cargo.toml`, `[workspace.lints.rust]`) declare no
`check-cfg` for `kani`, and `make lint` runs clippy with `-D warnings`, so the first `#[cfg(kani)]`
would fail the lint. The pilot adds:

```toml
[workspace.lints.rust]
unsafe_code = "forbid"
unexpected_cfgs = { level = "warn", check-cfg = ["cfg(kani)"] }
```

**The toolchain.** Kani builds with its own pinned nightly, not the repository's toolchain. The
workspace is `edition = "2024"` with `rust-version = "1.87"`, so the pinned Kani release must use a
nightly of 1.87 or later. Phase 1 starts by confirming that for the release it pins.

### 2. Inputs and bounds

A glob in garita supports `*`, `**`, `?`, `[a-z]`, `[!a]`, `{a,b}` and `\` escapes (`glob.rs`). Each
suite enumerates every input in its bound; none samples.

**The glob alphabet.** 15 characters, which reach every branch of the matcher: the letters `a` and
`b`; the separator `/`; `.`, for the `./` prefix `segments` strips; `*` and `?`; `[`, `]`, `!`, `^`
and `-`, for classes; `{`, `}` and `,`, for brace groups; and `\`, for escapes.

| Input | Bound | Count |
|---|---|---|
| A glob pattern and path | Every string of 0–3 characters over the alphabet, each | 3,616 each, 13,075,456 pairs |
| A rule pattern | One of `src/**`, `docs/[a-c]*.md`, `*.{yml,yaml}`, `.github/**` (set P) | 4 |
| A path | One of `src/a.rs`, `docs/b.md`, `ci.yml`, `.github/workflows/ci.yml`, `README` (set Q) | 5 |
| A policy | 1 to 3 classes; 0 to 2 match rules in order, each one pattern from P and any declared class; no declared protected pattern or one from P; `default` absent or any declared class | 4,445 |
| A change | No path, one path, two distinct paths, or one rename, all from Q | 36 |

Set P has a globstar, a class, a brace group and a pattern that overlaps a built-in one. Set Q has a
path for each pattern in P, a path that only a built-in pattern matches, and a path nothing matches.
A range, a negated class and a brace group with two non-empty options need four characters or more,
beyond the glob bound; P, the tests in `glob.rs` and the small Kani harnesses (§7) reach them.

**Runtime.** The whole exhaustive suite runs in CI's normal `cargo test`, in the test profile, in
under 60 s on a CI runner. Measured on a development machine in the test profile while choosing these
bounds: 1.3M glob pairs took 0.79 s, so the glob suite's two passes take about 16 s, and
`match_change` and `report` took about 24 µs per policy and change, so harness (i) takes about 4 s.
Phase 1 records the CI runner's figure for each suite. If the suite does not fit the budget, the
bound shrinks and the record says so.

**Covers.** Each suite counts the cases its enumeration reaches and asserts that it reached each
stated case: a path that matches a protected pattern, one that matches only a rule, one that matches
nothing, a rename whose two sides get different classes, two rules where the later one is higher,
an unmatched path that gets `default`, and, in the glob suite, an escape, a closed class, an unclosed
`[`, a brace group, an unbalanced `{`, a trailing `\`, a `**` and a `./` prefix. In the suite over
the real list, there is one per built-in pattern, each reached by a path that pattern alone matches.
A filter that quietly removes the interesting inputs fails the suite.

### 3. The harnesses

**(i) Matching agrees with a reference.** A reference function in the test module states the rule of
RFC-3 §3 directly: a path's class is the highest class when it matches a built-in or declared
protected pattern, else the highest class of any rule it matches, else `default`, else the highest
class; a change's class is the highest over every touched path, old and new.

```rust
#[test]
fn matching_agrees_with_the_reference() {
    for policy in bounded_policies() {
        for touched in bounded_changes() {
            let expected = reference_class(&policy, BUILTIN_PROTECTED.as_slice(), &touched);
            let matched = policy.match_change(&touched);
            assert_eq!(matched.class, expected, "{policy:?} {touched:?}");
            let risk = policy.report(matched);
            assert_eq!(risk.class.as_deref(), Some(policy.classes[expected].name.as_str()));
        }
    }
}
```

The reference uses `glob::matches` too, so (i) proves the combination (protected before rules,
highest wins, renames on both sides, `default`) and not the matcher. What (i) proves is agreement and
the absence of panics, including the index in `report`, for every policy and change in the bound
(§2).

`bounded_policies` builds only policies that satisfy what parsing guarantees: `classes` not empty,
every rule's class and `default` an index into `classes`. Harness (iii) checks that guarantee on the
parsing side, so the two cover the path from validated configuration to report.

**(ii) Protected paths get the highest class,** in three suites:

- *With the built-in list as an input.* The real matching function takes its built-in list as a
  parameter (`match_path` calls an inner function with `BUILTIN_PROTECTED`, the test calls the
  inner one with no pattern or one pattern from P). For every touched path matching any built-in or
  declared protected pattern, the class is the highest and `matched_by` names a protected pattern.
- *With the real list.* The same property over `BUILTIN_PROTECTED` itself, with Q widened by one
  path per built-in pattern and near misses (`.garita/config.yaml`, `.garita.bak/x`,
  `.github/workflow/x.yml`, `spec/a.tla`, `a/b.tla.bak`, `m.QNT`, `tla`), so the patterns that ship
  are checked and not only patterns of P.
- *The bound for (ii).* Both use the policies of §2 with 0 or 1 match rule, 445 of them: whether a
  protected path wins does not depend on how two rules compare, which is (i)'s case. The first runs
  over 5 built-in lists and the 36 changes of §2, about 80,000 cases; the second over the 211
  changes of the widened path set, about 94,000.
- *Concrete paths.* The reference reuses `glob::matches` and `BUILTIN_PROTECTED`, so a mistyped
  built-in pattern would satisfy both suites above. A third suite asserts, with no reference,
  that `.garita/x` and `.github/workflows/x.yml` get the highest class under any bounded policy,
  and that `a/b.tla` and `a/b.qnt` do too, since the maintainer answered yes to RFC-9's third
  question on 2026-11-29 and `BUILTIN_PROTECTED` holds the spec patterns.

**(iii) Config parsing never panics, in two parts.**

| Part | What it covers | Evidence |
|---|---|---|
| garita's validation | The `Walker` in `config/parse.rs` over every bounded `yaml_serde::Value` (below) | **Proved** within the bound by enumeration: no panic, and every `Ok` config satisfies the invariants harness (i) assumes |
| The YAML layer | `yaml_serde::from_str` turning text into a `Value` | **Tested only**: a property test (§5) feeds generated text to `Config::parse` and asserts it returns `Ok` or `Err` and does not panic |

The bound is one level deep per suite: the top level, `risk`, a class entry, a match rule,
`triggers` and a single check entry, each a mapping of up to 3 distinct keys drawn from that level's
known keys and one unknown key, each value one of null, `true`, `0`, `"a"`, an empty sequence and
an empty mapping. The top level alone has 12 known keys, so 64,663 values. Nesting two deep is the
next bound if it fits the budget of §2. The record of the result states which bound held.

The YAML parser is a dependency, too large to enumerate or model-check in a pilot, and its
behaviour on text is not garita's code. "Parsing never panics" is proved for garita's validation
within the bound, and tested, not proved, for YAML text.

**The glob matcher's own suite.** `glob::matches` never panics on any pattern and path in the bound
of §2, including unbalanced `[`, `{` and a trailing `\`, and gives the same answer when called again
on the same pair. The second call catches hidden state in one process; across runs, determinism holds
by construction, since the code has no hashing or unordered iteration.

### 4. Broken twins

Each exhaustive suite and each small Kani harness has a twin that runs the same property against a
deliberately broken form of the real function, and must fail on that property:

| Harness | Broken form | Must fail on |
|---|---|---|
| (i) | `match_change` keeps the first matching rule instead of the highest | The agreement assertion |
| (ii) | The protected lookup is skipped | The highest-class assertion |
| (iii) | The walker accepts a rule whose class names no declared class | The invariant assertion on the `Ok` config |
| Glob | A class left unclosed at the end of the pattern indexes past it instead of returning `None` | The no-panic assertion |

The broken form is a `cfg(any(test, kani))` parameter on the real function, a `Mutation` value that
only test and Kani builds have, so a twin exercises the code that ships with one change in it and
no copy can drift from it. Each call in the glob suite runs under `catch_unwind`, so a panic
becomes the suite's own assertion. A test twin is `#[should_panic(expected = ...)]` on the
property's assertion message, and a Kani twin is `#[kani::should_panic]`, whose failure the CI job
checks is that assertion; either way a twin that fails for an unrelated reason does not count. A
suite whose twin passes proves nothing, because its property or its bound cannot see the bug it was
written for.

### 5. The property test

The YAML-layer target is a property test in `garita-core`'s ordinary test suite, with a small
seeded generator written in the test and no new dependency. It generates text from YAML's
punctuation, the known keys and short scalars, and mutates valid configurations by deleting,
repeating and swapping characters; the seed is fixed, so a failure reproduces. This part is only
tested, not proved. A fuzz target that needs a nightly toolchain and a crate of its own is left for
later.

### 6. In CI

The exhaustive suites run in the existing `cargo test` job and need no CI change. A `kani` job runs
`cargo kani -p garita-core` with a pinned Kani release over the small harnesses of §7 only,
checks each twin's failure, and is a required System 0 CI job. It is a CI job and not a garita
check: garita's own `.garita/config.yaml` declares no checks today. It is added in its own pull
request, separate from the harnesses, because it changes `.github/workflows/**`, a protected path
(RFC-3 §3), and changes what every pull request must pass. That change is `guarded` under garita's
own configuration and is the maintainer's.

### 7. Small Kani harnesses

Kani keeps the harnesses that finish in seconds: concrete or nearly concrete inputs that reach what
the exhaustive bound does not, such as `glob::matches` on patterns with a brace group, a range, a
negated class and `**` against a handful of paths, and `match_change` on a concrete policy built
from those patterns. Each has a twin (§4). Decision 446 measured 42 s for one concrete segment match
on the shipped matcher, so Phase 1 records each harness's runtime and drops, and lists, any that
does not finish in under a minute on a CI runner. Symbolic harnesses beyond a 1-byte pattern and a
1-byte path are not pursued: at that bound the spike's byte matcher took 33 s, and at 3 × 3 bytes it
did not finish in 590 s (Amends).

## Phases

- **Phase 1:** the exhaustive glob suite and harnesses (i) and (ii), with their twins and covers;
  the toolchain check, the `unexpected_cfgs` entry and the small Kani harnesses with their twins;
  and a record of each suite's and harness's runtime and bound on a CI runner. Done when
  `cargo test -p garita-core` passes within the budget of §2 and `cargo kani -p garita-core`
  passes locally, with every twin failing on its property and every cover reached.
- **Phase 2:** harness (iii)'s validation part and its twin, and the property test for the YAML
  layer.
- **Phase 3:** the pinned `kani` CI job as a required job, in a separate guarded pull request.

## Open questions

1. **Harness runtime.** Resolved 2026-12-01: symbolic harnesses at the accepted bounds do not
   finish. The shipped matcher took 42 s for one concrete case (decision 446), and the spike's
   allocation-free matcher took 33 s at 1 × 1 bytes and did not finish at 3 × 3 in 590 s. The
   evidence moved to exhaustive tests under a 60 s budget (§2), with small Kani harnesses (§7).
2. **The glob matcher's loops.** Resolved 2026-12-01: unrolling the nested loops to the full bound
   is the cost, in CBMC's symbolic execution; the SAT solve took about 0.05 s. No unwind bound kept
   3 × 3 bytes under 590 s, so neither an unwind bound nor a contract for `glob::matches` is
   pursued. The risk suites call the real matcher.
3. **Alignment with agent-cli-kit.** The broken-twin rule (§4) and the idea that a verification
   records the commit it last matched, so a stale proof is visible, are to align with agent-cli-kit's
   verification-records record, which is drafting. This record cites it by name until it is on main.

## Non-goals

- Proving garita correct. The pilot checks stated properties within stated bounds.
- Proving the glob matcher matches what a glob means. Its suite proves only that it does not
  panic and answers the same twice; its meaning stays under the tests in `glob.rs`.
- Symbolic Kani harnesses beyond a 1-byte pattern and a 1-byte path (§7).
- Model-checking `garita-io`: processes, git and the filesystem stay under ordinary tests.
- Proving the YAML parser.

## References

- RFC-3 §2 (System 0) and §3 (classes, protected paths, matching, renames).
- RFC-7: the escalation that reads a class. RFC-9: the patterns the widened path set reaches.
- `rust/crates/garita-core/src/risk.rs`: `RiskPolicy`, `match_change`, `report`, `BUILTIN_PROTECTED`.
- `rust/crates/garita-core/src/glob.rs` and `rust/crates/garita-core/src/config/parse.rs`.
- `rust/Cargo.toml`: the workspace lints, edition and `rust-version`.
- agent-cli-kit's verification-records record (drafting).
