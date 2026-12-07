---
Stable-Id: 01M8M18K5ZQAEPDWSR6PHD0B47
Status: Accepted
Date: 2026-11-29
Accepted-on: 2026-11-29
Author: beauwilliams
---
# 10 — A bounded model-checking pilot on garita-core

> **Accepted, 2026-11-29.** The maintainer accepted this record, in answer to "Mark garita's RFCs
> 6-10 Accepted?": "accept all five now" (decision 388). Amended 2026-12-01, in answer to "garita's
> Kani rework test came back NO-GO. Which way next?": "a: exhaustive tests + small Kani" (decision
> 581): the evidence moves from symbolic Kani proofs to exhaustive tests at smaller bounds; see
> Decided so far. Amended 2026-12-02, in answer to "Drop Kani from garita's RFC-10?": "a: drop Kani"
> (decision 928): the small Kani harnesses and the `kani` CI job are dropped, and the evidence is
> the exhaustive tests alone. Amended 2026-12-07, in answer to "Case folding: amend RFC-3 §3 and
> RFC-10 for RFC-12 §3?": "a: yes, amend RFC-3 and RFC-10 for case folding; garita drafts both after
> the reset" (decision 1058, answered 2026-12-02): the glob alphabet gains an upper-case letter, the
> reference function matches exactly and folded, and a property says folding never asks for less;
> see Decided so far.

## Summary

garita decides a change's risk class and reads the configuration that declares it. Both are pure
code in `garita-core`, and both are tested by example. This RFC proposes a pilot: properties of that
code checked over every input up to a stated size instead of the inputs a test author thought of.
The evidence is exhaustive native tests, which enumerate every input up to the bound in
`cargo test` (Decided so far).

1. **Class matching agrees with a reference.** For any bounded policy and change, `match_change`
   and `report` give the class a short, obviously correct reference function gives, and never
   panic.
2. **Protected paths get the highest class.** Any path that matches a built-in or declared protected
   glob gives the change the highest declared class, checked both with the built-in list as an
   input and with the real built-in patterns.
3. **Config parsing never panics.** Split in two: an exhaustive test covers garita's own
   validation over bounded parsed values, and a property test covers the YAML layer as test-level
   evidence. The record says which part is proved within its bound and which is only tested.

Each suite has a broken twin that must fail on its own property, and covers that show its
enumeration reaches real cases. The suites run in CI's existing `cargo test` job; CI gains no job.

## Motivation

**The class is the policy, and the policy is only as good as the matcher.** RFC-3 §3 makes the class
decide who must look at a change, and every rule that reads a class relies on it, including RFC-7's
proposed escalation. A bug in matching is a bug in every repository's policy at once: a protected
path that matches a lower class, or a policy that panics on one shape of path and leaves the run
`not-run`. The tests in `risk.rs` and `glob.rs` check the cases written down. An exhaustive check
covers every case inside a bound, which is where matchers break: an empty segment, a `**` at the
end, an escaped character, a rename whose old path is protected and whose new one is not.

**The invariants are stated in comments, and nothing checks them.** `RiskPolicy` says "parsing
guarantees every index names a class" and that `classes` is "never empty" (`RiskPolicy` in
`risk.rs`).
`RiskPolicy::report` indexes `self.classes[matched.class]` on the strength of that promise. A pair of
harnesses can check the promise from parsing through to the report.

**It is System 0 evidence of a stronger kind.** A bounded proof is deterministic, needs no model and
answers the same on every machine. It runs in the ordinary `cargo test`.

## Proposal

### 1. Where the harnesses live

The exhaustive tests go in `garita-core`, in `#[cfg(test)]` modules beside the code they check:
`risk.rs` for properties 1 and 2, `glob.rs` for the matcher's own suite, `config/parse.rs` for
property 3. They add nothing to the release build and need no `unsafe`, so the workspace's
`unsafe_code = "forbid"` stands. They build with the repository's own toolchain and add no
`cfg`, so the workspace lints are unchanged.

### 2. Inputs and bounds

Amended 2026-12-01 (decision 581): every bound below is a set an exhaustive test enumerates, and
each is smaller than the symbolic bound it replaces (Decided so far).

A glob in garita supports `*`, `**`, `?`, `[a-z]`, `[!a]`, `{a,b}` and `\` escapes (`glob.rs`). Each
suite enumerates every input in its bound; none samples.

**The glob alphabet.** 16 characters, which reach every branch of the matcher given long enough
strings: the letters `a` and `b`, and `A`, so that case folding has a case to fold; the separator
`/`; `.`, for the `./` prefix `segments` strips; `*` and `?`; `[`, `]`, `!`, `^` and `-`, for
classes; `{`, `}` and `,`, for brace groups; and `\`, for escapes.

| Input | Bound | Count |
|---|---|---|
| A glob pattern and path | Every string of 0–3 characters over the alphabet, each | 4,369 each, 19,088,161 pairs |
| A rule pattern | One of `src/**`, `docs/[a-c]*.md`, `*.{yml,yaml}`, `.github/**` (set P) | 4 |
| A path | One of `src/a.rs`, `docs/b.md`, `ci.yml`, `.github/workflows/ci.yml`, `README` (set Q) | 5 |
| A policy | 1 to 3 classes; 0 to 2 match rules in order, each one pattern from P and any declared class; no declared protected pattern or one from P; `default` absent or any declared class | 4,445 |
| A change | No path; one path; two distinct paths; one rename; or a rename and a path that is one of its sides or `README`; all from Q | 88 |

Set P has a globstar, a range, a brace group with two options and a pattern that overlaps a
built-in one. Set Q has a path for each pattern in P, a path that only a built-in pattern matches,
and a path nothing matches. A rename with one of its own sides as a separate path runs the skip in
`match_change` for a path already matched; a rename with `README` runs a path and a rename that
share nothing.

**What the glob bound does not reach.** Strings of at most 3 characters leave out these shapes, and
each is covered elsewhere:

| Shape | Length | Covered by |
|---|---|---|
| `**/a`: the split in `match_segments` where `**` has a non-empty rest, the shape of the built-in `**/*.[tT][lL][aA]` | 4 | (ii) over the real list, with `spec/a.tla`; the `glob.rs` tests of `**/*.ts` |
| `**/**`: the loop in `skip_globstars` | 5 | The `glob.rs` test of `**/**/a` |
| A range, `[a-b]` | 5 | P's `docs/[a-c]*.md` in (i) and (ii); the `glob.rs` tests |
| A brace group with non-empty options, `{a,b}`; `{,}` is reached | 5 | P's `*.{yml,yaml}` in (i) and (ii); the `glob.rs` tests |
| Two brace groups in one pattern, `{,}{,}`: `expand_into` recursing | 6 | The `glob.rs` test of `{src,lib/{a,b}}/x` |
| A nested group, `{a,{b,c}}` | 9 | The `glob.rs` test of `{src,lib/{a,b}}/x` |
| A negated class, `[!a]` | 4 | The `glob.rs` tests; Phase 1 adds a concrete test of `[^a]`, which `glob.rs` accepts as `[!a]` |
| `MAX_ALTERNATIVES`: more than 1,024 brace alternatives | ≥ 26 | Nothing today; Phase 1 adds a concrete test (§3) |

**Runtime.** The whole exhaustive suite runs in CI's normal `cargo test`, in the test profile, in
under 60 s on a CI runner, counted as the sum of the suites' times run one after another, so the
budget holds whatever number of threads `cargo test` uses; its parallel threads make the wall time
shorter. Measured on a development machine in the test profile while choosing these bounds,
1.3M glob pairs took 0.79 s, `match_change` and `report` took about 24 µs per policy and change,
and `Config::parse` took about 27 µs per small document, YAML included. The estimates:

| Suite | Cases | Estimate |
|---|---|---|
| Glob, three calls per pair: exact twice, folded once | 19,088,161 | 35 s |
| (i), with the case variants of §3 | 413,385 | 11 s |
| (ii), built-in list as an input | 80,100 | 2 s |
| (ii), the real list | 87,665 | 2 s |
| (iii), validation | 203,446 | about 6 s |
| The YAML property test (§5) | 20,000 texts | under 1 s |
| Total | | about 57 s |

The reference in (i) reads a table of which pattern matches which path, in each arm, computed once,
so it adds little to (i). Three bounds were shrunk to leave room for a slower runner: the path and
rename shape of a change takes the path from the rename's sides and `README` (52 changes, not all
100), (iii)'s check entry takes four values, not eight, and, amended 2026-12-07, (iii)'s top level
takes up to 2 keys, not 3 (below), to pay for the folded arm of the glob suite, which the 16th
character and the third call per pair raise from 16 s to 35 s. The estimate has little margin. If
the CI runner needs more than 60 s, the next cut is (iii)'s `risk` level to 2 keys. Phase 1 records
the CI runner's figure for each suite. If the suite does not fit the budget, the bound shrinks
further and the record says so.

**Covers.** Each suite counts the cases its enumeration reaches and asserts that it reached each
stated case: a path that matches a protected pattern, one that matches only a rule, one that matches
nothing, a rename whose two sides get different classes, a path that is also a side of a rename in
the same change, two rules where the later one is higher, an unmatched path that gets `default`, a
path that matches a rule only in its folded arm, a path whose folded arm would give a lower class
than the exact one, and, in the glob suite, an escape, a closed class, an unclosed `[`, a brace
group, an unbalanced `{`, a trailing `\`, a `**` with nothing after it and a `./` prefix. In the
suite over the real list, there is one per built-in pattern, each reached by a path that pattern
alone matches. Each (iii) suite must reach at least one `Ok` config; the match-rule suite one whose
policy holds a rule, and the `escalate` suite one whose policy holds an escalation. A filter that
quietly removes the interesting inputs fails the suite.

### 3. The harnesses

**(i) Matching agrees with a reference.** A reference function in the test module states the rule of
RFC-3 §3 directly, amended 2026-12-07 to match as RFC-12 §3 says: a path is matched in two arms,
exactly and folded (path and pattern NFC-normalised and Unicode full-case-folded). In each arm a
path's class is the highest class when it matches a built-in or declared protected pattern, else
the highest class of any rule it matches, else `default`, else the highest class; the path's class
is the higher of the two arms'; a change's class is the highest over every touched path, old and
new.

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
highest wins, the two arms, renames on both sides, `default`) and not the matcher. What (i) proves
is agreement and the absence of panics, including the index in `report`, for every policy and change
in the bound (§2).

**Folding never asks for less.** Amended 2026-12-07. A property over the same policies and
changes, and over the upper-case spelling of each path of Q (4,445 policies, 5 paths, 22,225 more
cases; `README` is its own), compares the combined result with the exact arm alone, selected by a
`cfg(test)` parameter as the twins of §4 are. The combined class is never lower, and its
`approvals`, `requires` and `needs_person` are never lower. A path that matched nothing exactly and
took `default` is the case it is there for: its folded spelling may match a lower rule.

`bounded_policies` builds only policies that satisfy what parsing guarantees: `classes` not empty,
every rule's class and `default` an index into `classes`. Harness (iii) checks that guarantee on the
parsing side, so the two cover the path from validated configuration to report.

**(ii) Protected paths get the highest class,** in three suites:

- *With the built-in list as an input.* The real matching function takes its built-in list as a
  parameter (`match_path` calls an inner function with `BUILTIN_PROTECTED`, the test calls the
  inner one with no pattern or one pattern from P). For every touched path matching any built-in or
  declared protected pattern, the class is the highest and `matched_by` names a protected pattern.
- *With the real list.* The same property over `BUILTIN_PROTECTED` itself, with Q widened by
  paths the built-in patterns match (`.garita/config.yaml`, `spec/a.tla`, `m.QNT`, beside Q's
  `.github/workflows/ci.yml`) and near misses (`.garita.bak/x`, `.github/workflow/x.yml`,
  `a/b.tla.bak`, `tla`, `a/b.qn`, `qnt`), so the patterns that ship are checked and not only
  patterns of P.
- *The bound for (ii).* Both use the policies of §2 with 0 or 1 match rule, 445 of them: whether
  a protected path wins does not depend on how two rules compare, which is (i)'s case. The first
  runs over 5 built-in lists and the 36 changes of §2 that have no path beside a rename, 80,100
  cases. The second runs over the 197 changes of no path, one path or one rename on the widened set
  of 14 paths, 87,665 cases; how two paths combine is (i)'s case too.
- *Concrete paths.* The reference reuses `glob::matches` and `BUILTIN_PROTECTED`, so a mistyped
  built-in pattern would satisfy both suites above. A third suite asserts, with no reference,
  that `.garita/x` and `.github/workflows/x.yml` get the highest class under any bounded policy,
  and that `a/b.tla` and `a/b.qnt` do too, since the maintainer answered yes to RFC-9's third
  question on 2026-11-29 (decision 344) and `BUILTIN_PROTECTED` holds the spec patterns.

**(iii) Config parsing never panics, in two parts.**

| Part | What it covers | Evidence |
|---|---|---|
| garita's validation | The `Walker` in `config/parse.rs` over every bounded `yaml_serde::Value` (below) | **Proved** within the bound by enumeration: no panic, and every `Ok` config satisfies the invariants harness (i) assumes |
| The YAML layer | `yaml_serde::from_str` turning text into a `Value` | **Tested only**: a property test (§5) feeds generated text to `Config::parse` and asserts it returns `Ok` or `Err` and does not panic |

The bound is one level deep per suite, and the top level takes up to 2 keys (amended 2026-12-07).
Each suite parses its entry inside a fixed, minimal, valid document: the current `schema_version`
and a `risk` section whose `classes` declares one class, `a`. The entry's keys are merged over the
fixed document's at its place, replacing any the fixed document has there: the top level and `risk`
over theirs, a class entry after class `a`, a match rule and an `escalate` entry as the only entry
of their lists, a trigger entry under one trigger, and a check entry as the only check. Each suite,
but for the top level, enumerates mappings of up to 3 distinct keys, drawn from that level's known
keys and one unknown key, with each value one of null, `true`, `0`, `"a"`, `"test-weakening"`, an
empty sequence, `["a"]` and an empty mapping. `"a"` names the declared class, `"test-weakening"`
names a pure builtin and an undeclared class, and `["a"]` is a non-empty list, so a rule with
`paths: ["a"]` and `class: a`, and an escalation with `rule: test-weakening` and `class: a`, are in
the bound and parse to `Ok`.

| Suite | Keys | Values |
|---|---|---|
| The top level, and the whole document as each of the seven values other than a mapping | 12 + 1, up to 2 keys | 5,104 |
| `risk` | 6 + 1 | 19,321 |
| A class entry | 5 + 1 | 11,249 |
| A match rule | 2 + 1 | 729 |
| A trigger entry | 3 + 1 | 2,465 |
| A check entry, values from null, `0`, `"test-weakening"` and `["a"]` only | 23 + 1 | 134,049 |
| An `escalate` entry | 7 + 1 | 30,529 |
| Total | | 203,446 |

The `escalate` suite is there because `Escalation.class` indexes `classes` too, and
`RiskPolicy::escalate` reads `self.classes[top]`; its `Ok` configs must name a declared class, as
the match rules' must. The covers of §2 require each suite to reach an `Ok` config, so the invariant
is not met only because nothing parses, and the twin of §4 has a rule naming `test-weakening` to
accept. The check entry would have 1,054,145 values with all eight, so it takes four.
Nesting two deep, as the accepted record proposed, is the next bound if it fits the budget of §2.
The record of the result states which bound held.

The YAML parser is a dependency, too large to enumerate or model-check in a pilot, and its
behaviour on text is not garita's code. "Parsing never panics" is proved for garita's validation
within the bound, and tested, not proved, for YAML text.

**The glob matcher's own suite.** `glob::matches` never panics on any pattern and path in the bound
of §2, including unbalanced `[`, `{` and a trailing `\`, in the exact arm and in the folded arm, and
gives the same answer when the exact arm is called again on the same pair. Within the
bound, only `A` makes the arms differ. The second call catches hidden state in one
process; across runs, determinism holds by construction, since the code has no hashing or unordered
iteration. Concrete tests in `glob.rs`, added by the amendment of 2026-12-07, cover what the bound
cannot: `é` as a precomposed (U+00E9) and a decomposed (`e`, U+0301) pair, each matching the other
in the folded arm and not in the exact one; U+212A KELVIN SIGN against `k`, folded only; and `ß`
against `ss` and `SS`, folded only, while the exact arm still matches `?` against `ß`. The folding
tables are tested, not proved: they are too large to enumerate, so the tests check these cases,
not that the tables are complete. A concrete test
covers `MAX_ALTERNATIVES`, which the bound cannot reach: a pattern of 11 two-option brace groups,
2,048 alternatives, returns without a panic and matches the path built from every group's first
option.

### 4. Broken twins

Each exhaustive suite has a twin that runs the same property against a
deliberately broken form of the real function, and must fail on that property:

| Harness | Broken form | Must fail on |
|---|---|---|
| (i) | `match_change` keeps the first matching rule instead of the highest | The agreement assertion |
| (i), folding | The folded arm replaces the exact result instead of combining with it | The never-asks-for-less assertion |
| (ii) | The protected lookup is skipped | The highest-class assertion |
| (iii) | The walker accepts a rule whose class names no declared class | The invariant assertion on the `Ok` config |
| Glob | A class left unclosed at the end of the pattern indexes past it instead of returning `None` | The no-panic assertion |

The broken form is a `cfg(test)` parameter on the real function, a `Mutation` value that
only test builds have, so a twin exercises the code that ships with one change in it and
no copy can drift from it. Each call in the glob suite runs under `catch_unwind`, so a panic
becomes the suite's own assertion. A twin is `#[should_panic(expected = ...)]` on the property's
assertion message, so a twin that fails for an unrelated reason does not count. A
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

The exhaustive suites run in the existing `cargo test` job and need no CI change. No other job is
added (§7).

### 7. No Kani

Amended 2026-12-02 (decision 928): the small Kani harnesses this section proposed, and the `kani`
CI job of §6, are dropped. Kani reported no defect in `garita-core`: the spike's harnesses that
finished passed, and the pilot's did not finish under Kani 0.68. The harnesses it could finish ran
on nearly concrete inputs that the exhaustive suites of §3 already enumerate, so they added no case
the tests miss, at 33 s for a 1-byte pattern and path and 42 s for one concrete case on the shipped
matcher; on 2026-12-02 a Kani run stalled the development machine it ran on. Undefined behaviour is
ruled out by `unsafe_code = "forbid"`, and arithmetic overflow is checked in test builds on every
enumerated input. Model checking of garita's own design, if it is pursued, is a separate record.

## Phases

- **Phase 1:** the exhaustive glob suite and harnesses (i) and (ii), with their twins and covers;
  the concrete tests of `MAX_ALTERNATIVES`, of a negated class and of case folding (§3); and a
  record of each suite's runtime and bound on a CI runner. Done when `cargo test -p garita-core` passes within the budget
  of §2, with every twin failing on its property and every cover reached.
- **Phase 2:** harness (iii)'s validation part and its twin, and the property test for the YAML
  layer.
- **Phase 3:** dropped 2026-12-02 (decision 928); there is no `kani` job (§7).

## Decided so far

Amended by the maintainer on 2026-12-01, in answer to "garita's Kani rework test came back NO-GO.
Which way next?": "a: exhaustive tests + small Kani" (decision 581):

- **Why.** Maintainer decision 446 ("refactor for the prover") came first: Kani 0.68 could not
  finish proofs over the shipped matcher. A fully concrete `match_segment("*.tla", "b.tla")` took
  42 s and 2.9M SAT variables, and larger cases were killed after 10–15 minutes. Decision 446
  attributed the cost to the heap model; the allocation-free spike showed symbolic execution of the
  loops dominates even without one. The go/no-go spike of 2026-12-01 ported the glob matcher to
  bytes with no allocation. It agreed with `glob::matches` on 2,000,000 random pairs and 21 fixed
  cases, with 0 mismatches, and concrete proofs fell to 1.2–2.6 s. With Kani 0.68.0, CBMC 6.11.0
  and the default solver:

  | Symbolic bound | Unwind | Result |
  |---|---|---|
  | pattern ≤ 1 byte × path ≤ 1 byte | 3 | 33 s, passes, 1.05M variables |
  | its broken twin, same bound | 3 | 38 s, fails as required |
  | pattern ≤ 3 × path ≤ 3 | — | did not finish in 590 s |

  The time went on CBMC's symbolic execution, which unrolls the nested loops to the full bound; the
  SAT solve took about 0.05 s. The spike was no-go, and the byte matcher is not shipped.
- **The evidence.** Each property's evidence moves from a symbolic Kani proof to an exhaustive
  native test at a stated bound (§2, §3). Every input up to the bound is enumerated in `cargo test`,
  which is a proof for that bound. Broken twins stay, and covers become assertions on the
  enumeration (§4). The YAML property test uses a seeded generator and adds no dependency (§5).
  Kani kept a few nearly concrete harnesses (§7); the amendment of 2026-12-02 below drops them.
- **The bounds shrank.** Each accepted bound beside the one that replaces it:

  | Input | Accepted | Amended |
  |---|---|---|
  | Patterns and paths in (i) and (ii) | Symbolic patterns of up to 3 segments × 3 characters, plus the templates `{x,y}`, `[x-y]` and `[!x]`; symbolic structured paths of up to 4 segments | The fixed sets P (4 patterns) and Q (5 paths), and Q widened by 9 paths for the real list |
  | A change | Up to 2 touched paths, each possibly a rename | No path, one path, two distinct paths, one rename, or a rename and a path that is one of its sides or `README` (88); for (ii), the 36 with no path beside a rename, and none, one path or one rename on the widened set |
  | (ii)'s built-in list, as an input | Up to 2 symbolic patterns | No pattern or one from P |
  | (iii)'s parsed values | Mappings nested two deep, scalars from a small set | One level deep per section, the accepted record's fallback, inside a fixed valid document; eight values, four for a check entry |
  | The glob matcher | Symbolic patterns and paths of up to 3 segments × 3 characters | Every string of 0–3 characters over the same 15-character alphabet (16 from 2026-12-07) |

- **What does not change.** The three properties keep their meaning, and none is weakened. Only
  each property's evidence and bound change.
- **Phases and open questions.** Phases 1 and 2 are restated for the tests; Phase 3 is unchanged
  but may not be pursued (§7); it was dropped on 2026-12-02. Open questions 1 and 2 are resolved with the measured result.

Amended by the maintainer on 2026-12-02, in answer to "Drop Kani from garita's RFC-10?": "a: drop
Kani; RFC-10 Phase 1 ships the exhaustive tests and their twins only, with no kani CI job"
(decision 928):

- **Why.** Kani reported no defect in `garita-core`. What it could finish duplicated inputs the
  exhaustive suites enumerate, and a Kani run stalled the development machine it ran on.
- **What changes.** §7 drops the small Kani harnesses, §6 the `kani` job, and Phase 3 is dropped.
  §1 loses the `cfg(kani)` lint entry and the toolchain check. §4's twins are `cfg(test)` only.
  The negated class, which §2 left partly to the Kani harnesses, gets a concrete test of its `[^a]`
  form in Phase 1, since `glob.rs` already tests `[!a]`.
- **What does not change.** The three properties, their bounds, the twins and the covers.

Amended by the maintainer on 2026-12-02 and edited 2026-12-07, in answer to "Case folding: amend
RFC-3 §3 and RFC-10 for RFC-12 §3?": "a: yes, amend RFC-3 and RFC-10 for case folding; garita drafts
both after the reset" (decision 1058):

- **Why.** RFC-12 §3 makes garita match every path exactly and folded, in CI and in session, so the
  matcher these tests check changes.
- **What changes.** §2's alphabet gains `A` (16 characters, 4,369 strings each, 19,088,161 pairs).
  §3's reference matches in both arms, a property says folding never asks for less than the exact
  match, and the glob tests cover `é` in both forms, U+212A against `k`, and `ß` against `ss` and
  `SS`. The folding tables are tested, not proved. §2's runtime estimate is 57 s, with (iii)'s top
  level cut to 2 keys to pay for it. Folded calls may cost more than exact ones; Phase 1 measures
  it.
- **What does not change.** The three properties, the runtime budget of 60 s, the twins and the
  covers, beside the one twin and the covers the folded arm adds.

## Open questions

1. **Harness runtime.** Resolved 2026-12-01: symbolic harnesses at the accepted bounds do not
   finish. The shipped matcher took 42 s for one concrete case (decision 446), and the spike's
   allocation-free matcher took 33 s at 1 × 1 bytes and did not finish at 3 × 3 in 590 s. The
   evidence moved to exhaustive tests under a 60 s budget (§2); Kani is dropped (§7).
2. **The glob matcher's loops.** Resolved 2026-12-01: 3 × 3 bytes did not finish in 590 s; a
   contract is moot because (i) and (ii) are exhaustive tests calling the real matcher.
3. **Alignment with agent-cli-kit.** The broken-twin rule (§4) and the idea that a verification
   records the commit it last matched, so a stale proof is visible, are to align with agent-cli-kit's
   verification-records record, which is drafting. This record cites it by name until it is on main.

## Non-goals

- Proving garita correct. The pilot checks stated properties within stated bounds.
- Proving the glob matcher matches what a glob means. Its suite proves only that it does not
  panic and answers the same twice; its meaning stays under the tests in `glob.rs`.
- Kani or any other model checker over `garita-core` (§7).
- Model-checking `garita-io`: processes, git and the filesystem stay under ordinary tests.
- Proving the YAML parser.
- Proving the case-folding and NFC tables. They are tested at the cases of §3, not proved.

## References

- RFC-3 §2 (System 0) and §3 (classes, protected paths, matching, renames).
- RFC-7: the escalation that reads a class. RFC-9: the patterns the widened path set reaches.
- `rust/crates/garita-core/src/risk.rs`: `RiskPolicy`, `match_change`, `report`, `BUILTIN_PROTECTED`.
- `rust/crates/garita-core/src/glob.rs` and `rust/crates/garita-core/src/config/parse.rs`.
- `rust/Cargo.toml`: the workspace lints, edition and `rust-version`.
- agent-cli-kit's verification-records record (drafting).
