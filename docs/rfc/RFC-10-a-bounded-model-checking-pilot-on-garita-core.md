---
Stable-Id: 01M8M18K5ZQAEPDWSR6PHD0B47
Status: Accepted
Date: 2026-11-29
Accepted-on: 2026-11-29
Author: beauwilliams
---
# 10 — A bounded model-checking pilot on garita-core

> **Accepted, 2026-11-29.** The maintainer accepted this record, in answer to "Mark garita's
> RFCs 6-10 Accepted?": "accept all five now" (decision 388).

## Summary

garita decides a change's risk class and reads the configuration that declares it. Both are pure
code in `garita-core`, and both are tested by example. This RFC proposes a pilot: properties of that
code checked with Kani, a bounded model checker for Rust, over every input up to a stated size
instead of the inputs a test author thought of.

1. **Class matching agrees with a reference.** For any bounded policy and change, `match_change`
   and `report` give the class a short, obviously correct reference function gives, and never
   panic.
2. **Protected paths get the highest class.** Any path that matches a built-in or declared protected
   glob gives the change the highest declared class, checked both with the built-in list as a
   symbolic input and with the real built-in patterns.
3. **Config parsing never panics.** Split in two: the model checker covers garita's own validation
   over bounded parsed values, and a property-test target covers the YAML layer as test-level
   evidence. The record says which part is proved and which is only tested.

Each harness has a broken twin that must fail on its own property, and covers that show its
assumptions leave real cases in. CI gains a pinned `kani` job as a required System 0 CI job, in a
separate, guarded change for the maintainer.

## Motivation

**The class is the policy, and the policy is only as good as the matcher.** RFC-3 §3 makes the class
decide who must look at a change, and every rule that reads a class relies on it, including RFC-7's
proposed escalation. A bug in matching is a bug in every repository's policy at once: a protected
path that matches a lower class, or a policy that panics on one shape of path and leaves the run
`not-run`. The tests in `risk.rs` and `glob.rs` check the cases written down. A model checker checks
every case inside a bound, which is where matchers break: an empty segment, a `**` at the end, an
escaped character, a rename whose old path is protected and whose new one is not.

**The invariants are stated in comments, and nothing checks them.** `RiskPolicy` says "parsing
guarantees every index names a class" and that `classes` is "never empty" (`risk.rs:28-31`).
`RiskPolicy::report` indexes `self.classes[matched.class]` on the strength of that promise. A pair of
harnesses can check the promise from parsing through to the report.

**It is System 0 evidence of a stronger kind.** A bounded proof is deterministic, needs no model and
answers the same on every machine. It costs more than a unit test, so it runs in CI.

## Proposal

### 1. Where the harnesses live

Harnesses go in `garita-core`, in modules under `#[cfg(kani)]`, beside the code they check:
`risk.rs` for properties 1 and 2, `glob.rs` for the matcher's own harness, `config/parse.rs` for
property 3. They are compiled only by `cargo kani -p garita-core` and add nothing to the release
build. They need no `unsafe`, so the workspace's `unsafe_code = "forbid"` stands.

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

### 2. Inputs

A glob in garita supports `*`, `**`, `?`, `[a-z]`, `[!a]`, `{a,b}` and `\` escapes (`glob.rs`). The
harnesses build paths and patterns two ways:

- **Symbolic characters,** from an alphabet that reaches every branch of the matcher: `a`, `b`,
  `.`, `/`, `*`, `?`, `[`, `]`, `!`, `^`, `-`, `\`, `{`, `}` and `,`.
- **Constructed pattern segments.** A brace group needs at least five characters (`{a,b}`) and a
  range needs five (`[a-b]`), more than a symbolic segment holds. So a pattern segment is either
  symbolic characters or one of three templates with symbolic holes: `{x,y}`, `[x-y]` and `[!x]`,
  where `x` and `y` are symbolic characters from the alphabet. The brace and range covers below are
  reached through these templates.
- **Structured path segments,** each chosen symbolically from:
  - the literal segments of the built-in patterns: `.garita`, `.github`, `workflows`;
  - a file segment made of a symbolic stem of up to 2 characters and a literal extension, one of
    `.tla`, `.qnt`, `.yml`, and the near misses `.tla.bak` and `.qn`;
  - the bare segments `tla` and `qnt`, which must not match `**/*.tla`;
  - a short symbolic segment over the alphabet.

  This reaches the real patterns and their near misses (`.github/workflow`, `.garita.bak/x`,
  `a/b.tla.bak`) without a symbolic string as long as a real path.

| Input | Starting bound |
|---|---|
| A symbolic path or pattern | Up to 3 segments of up to 3 characters, or a constructed segment |
| A structured path | Up to 4 segments |
| A policy | 1 to 3 classes, up to 2 match rules of 1 pattern each, up to 1 declared protected pattern, `default` absent or any declared class |
| A built-in list, when symbolic | Up to 2 patterns |
| A change | Up to 2 touched paths, each possibly a rename |

The record that reports the pilot's result states the bounds it used.

**Covers.** Each harness carries `kani::cover!` statements for the cases its assumptions must leave
in: a path that matches a protected pattern, one that matches only a rule, one that matches
nothing, a rename whose two sides get different classes, a pattern with an escape, a range, a
negated class and a brace group, and, in the harness over the real list, one cover per built-in
pattern, each satisfied by a path that pattern alone matches. The CI job fails when a cover is unsatisfiable, so an assumption that quietly removes
the interesting inputs is caught.

### 3. The harnesses

**(i) Matching agrees with a reference.** A reference function in the `cfg(kani)` module states the
rule of RFC-3 §3 directly: a path's class is the highest class when it matches a built-in or
declared protected pattern, else the highest class of any rule it matches, else `default`, else the
highest class; a change's class is the highest over every touched path, old and new.

```rust
#[cfg(kani)]
mod proofs {
    #[kani::proof]
    #[kani::unwind(8)]
    fn matching_agrees_with_the_reference() {
        let policy = bounded_policy();
        let touched = bounded_change();
        let matched = policy.match_change(&touched);
        assert_eq!(matched.class, reference_class(&policy, BUILTIN_PROTECTED.as_slice(), &touched));
        let risk = policy.report(matched);
        assert_eq!(risk.class.as_deref(), Some(policy.classes[reference_class(&policy, BUILTIN_PROTECTED.as_slice(), &touched)].name.as_str()));
    }
}
```

The reference uses `glob::matches` too, so (i) proves the combination (protected before rules,
highest wins, renames on both sides, `default`) and not the matcher. What (i) proves is agreement and
the absence of panics, including the index in `report`, for every input in the bound. It does not
claim determinism across runs: the code has no hashing or unordered iteration, so determinism holds
by construction and a single bounded execution cannot observe it either way.

`bounded_policy` builds only policies that satisfy what parsing guarantees: `classes` not empty,
every rule's class and `default` an index into `classes`. Harness (iii) checks that guarantee on the
parsing side, so the two cover the path from validated configuration to report.

**(ii) Protected paths get the highest class,** in two harnesses:

- *With a symbolic built-in list.* The real matching function takes its built-in list as a
  parameter (`match_path` calls an inner function with `BUILTIN_PROTECTED`, the harness calls the
  inner one with up to 2 symbolic patterns). For any touched path matching any built-in or declared
  protected pattern, the class is the highest and `matched_by` names a protected pattern.
- *With the real list.* The same property over `BUILTIN_PROTECTED` itself and structured paths, so
  the patterns that ship are checked and not only patterns of the alphabet.
- *Concrete paths.* The reference reuses `glob::matches` and `BUILTIN_PROTECTED`, so a mistyped
  built-in pattern would satisfy both harnesses above. A third harness asserts, with no reference,
  that `.garita/x` and `.github/workflows/x.yml` get the highest class under any bounded policy,
  and, once the maintainer answers yes to RFC-9's third question, that `a/b.tla` and `a/b.qnt` do
  too. Until then `.tla` and `.qnt` are not built-in, and neither the concrete assertions nor the
  structured segments' extensions claim they are protected.

**(iii) Config parsing never panics, in two parts.**

| Part | What it covers | Evidence |
|---|---|---|
| garita's validation | The `Walker` in `config/parse.rs` over any bounded `yaml_serde::Value`: mappings of up to 3 keys drawn from the known keys and one unknown key, nested two deep, with scalars from a small set | **Proved** within the bound: no panic, and every `Ok` config satisfies the invariants harness (i) assumes |
| The YAML layer | `yaml_serde::from_str` turning text into a `Value` | **Tested only**: a property test feeds arbitrary text to `Config::parse` and asserts it returns `Ok` or `Err` and does not panic |

If the validation harness does not finish at that bound, the fallback is one harness per section:
the top level with each section's value a scalar or empty, and separate harnesses for `risk`,
`triggers` and a single check entry, each with its own bounded `Value` one level deep. The record of
the result states which bound held.

The YAML parser is a dependency, too large to model-check in a pilot, and its behaviour on text is
not garita's code. "Parsing never panics" is proved for garita's validation within the bound, and
tested, not proved, for YAML text.

**The glob matcher's own harness.** `glob::matches` never panics on any symbolic pattern and path in
the bound, including unbalanced `[`, `{` and a trailing `\`.

### 4. Broken twins

Each harness has a twin that runs the same property against a deliberately broken form of the real
function, and must fail on that property:

| Harness | Broken form | Must fail on |
|---|---|---|
| (i) | `match_change` keeps the first matching rule instead of the highest | The agreement assertion |
| (ii) | The protected lookup is skipped | The highest-class assertion |
| (iii) | The walker accepts a rule whose class names no declared class | The invariant assertion on the `Ok` config |

The broken form is a `cfg(kani)` parameter on the real function, a `Mutation` value that only Kani
builds have, so a twin exercises the code that ships with one change in it and no copy can drift
from it. A twin is `#[kani::should_panic]`, and its only assertion is the property's, with a message
naming the twin; the CI job checks that the failure Kani reports for the twin is that assertion, so
a twin that fails for an unrelated reason does not count. A harness whose twin passes proves
nothing, because its property or its bound cannot see the bug it was written for.

### 5. The property test

The YAML-layer target is a property test in `garita-core`'s ordinary test suite. It adds a
dev-dependency, so the change carries a `Cargo.lock` update, passes `cargo deny check` on the new
crate's licence and advisories, and is used from a test so `cargo machete` does not report it. A
fuzz target that needs a nightly toolchain and a crate of its own is left for later.

### 6. In CI

A `kani` job runs `cargo kani -p garita-core` with a pinned Kani release, checks each twin's failure
and each cover, and is a required System 0 CI job. It is a CI job and not a garita check: garita's
own `.garita/config.yaml` declares no checks today. It is added in its own pull request, separate
from the harnesses, because it changes `.github/workflows/**`, a protected path (RFC-3 §3), and
changes what every pull request must pass. That change is `guarded` under garita's own
configuration and is the maintainer's.

## Phases

- **Phase 1:** the toolchain check, the `unexpected_cfgs` entry, harnesses (i) and (ii) with their
  twins and covers, the glob harness, and a record of each harness's runtime and bound on a CI
  runner. Done when `cargo kani -p garita-core` passes locally with every twin failing on its
  property and every cover satisfied.
- **Phase 2:** harness (iii)'s validation part and its twin, and the property test for the YAML
  layer.
- **Phase 3:** the pinned `kani` CI job as a required job, in a separate guarded pull request.

## Open questions

1. **Harness runtime.** How long each harness takes at the bounds in §2 is unknown. If one needs
   more than a few minutes on a CI runner, the bound is reduced or the job moves to a nightly run,
   and the record says which.
2. **The glob matcher's loops.** `match_segments` recurses once per segment and tries every split for
   `**`, and brace expansion allows up to 1024 alternatives. The harnesses need an unwind bound that
   covers the bounded inputs, or a contract for `glob::matches` that the risk harnesses use in place
   of the matcher. Which keeps the runtime acceptable is unknown.
3. **Alignment with agent-cli-kit.** The broken-twin rule (§4) and the idea that a verification
   records the commit it last matched, so a stale proof is visible, are to align with agent-cli-kit's
   verification-records record, which is drafting. This record cites it by name until it is on main.

## Non-goals

- Proving garita correct. The pilot checks stated properties within stated bounds.
- Proving the glob matcher matches what a glob means. Its harness proves only that it does not
  panic; its meaning stays under the tests in `glob.rs`.
- Model-checking `garita-io`: processes, git and the filesystem stay under ordinary tests.
- Proving the YAML parser.

## References

- RFC-3 §2 (System 0) and §3 (classes, protected paths, matching, renames).
- RFC-7: the escalation that reads a class. RFC-9: the patterns the structured paths reach.
- `rust/crates/garita-core/src/risk.rs`: `RiskPolicy`, `match_change`, `report`, `BUILTIN_PROTECTED`.
- `rust/crates/garita-core/src/glob.rs` and `rust/crates/garita-core/src/config/parse.rs`.
- `rust/Cargo.toml`: the workspace lints, edition and `rust-version`.
- agent-cli-kit's verification-records record (drafting).
