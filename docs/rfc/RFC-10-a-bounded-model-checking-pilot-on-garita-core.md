---
Stable-Id: 01M8M18K5ZQAEPDWSR6PHD0B47
Status: Draft
Date: 2026-11-29
Author: beauwilliams
---
# 10 — A bounded model-checking pilot on garita-core

## Summary

garita decides a change's risk class and reads the configuration that declares it. Both are pure
code in `garita-core`, and both are tested by example. This RFC proposes a pilot: three properties
of that code checked with Kani, a bounded model checker for Rust, over every input up to a stated
size instead of the inputs a test author thought of.

1. **Class matching is total and deterministic.** For any bounded set of paths and any bounded
   policy, matching a change and building its report gives a class the policy declares, and the
   same class twice.
2. **Protected paths get the highest class.** Any path that matches a built-in or declared
   protected glob gives the change the highest declared class.
3. **Config parsing never panics.** Split in two: the model checker covers garita's own validation
   over bounded parsed values, and a fuzz or property-test target covers the YAML layer as
   test-level evidence. The record says which part is proved and which is only tested.

Each harness ships with a deliberately broken variant that must fail, kept as a test. CI gains a
pinned `kani` job as a required System 0 check, in a separate, guarded change for the maintainer.

## Motivation

**The class is the policy, and the policy is only as good as the matcher.** RFC-3 §3 makes the
class decide who must look at a change, and RFC-5 and RFC-7 build on it. A bug in matching is a
bug in every repository's policy at once: a protected path that matches a lower class, or a
policy that panics on one shape of path and leaves the run `not-run`. The tests in `risk.rs` and
`glob.rs` check the cases written down. A model checker checks every case inside a bound, which is
where matchers break: an empty segment, a `**` at the end, a rename whose old path is protected
and whose new one is not.

**The invariants are already there, stated in comments, and nothing checks them.** `RiskPolicy`
says "parsing guarantees every index names a class" and that `classes` is "never empty".
`RiskPolicy::report` indexes `self.classes[matched.class]` on the strength of that promise. A
harness can check the promise from parsing through to the report.

**It is System 0 evidence of a stronger kind.** A bounded proof is deterministic, needs no model and
answers the same on every machine. It fits RFC-3's bottom system and costs more than a unit test,
so it belongs at `ci`.

## Proposal

### 1. Where the harnesses live

Harnesses go in `garita-core`, in modules under `#[cfg(kani)]`, beside the code they check:
`risk.rs` for properties 1 and 2, `config/parse.rs` for property 3. They are compiled only by
`cargo kani` and add nothing to the release build. They need no `unsafe`, so the workspace's
`unsafe_code = "forbid"` stands.

**`unexpected_cfgs`.** The workspace lints (`rust/Cargo.toml`, `[workspace.lints.rust]`) declare no
`check-cfg` for `kani`, and `make lint` runs clippy with `-D warnings`, so the first `#[cfg(kani)]`
would fail the lint. The pilot adds:

```toml
[workspace.lints.rust]
unsafe_code = "forbid"
unexpected_cfgs = { level = "warn", check-cfg = ["cfg(kani)"] }
```

### 2. The bounds

Paths and patterns are built from a small alphabet that still reaches every branch of the glob
matcher (`glob.rs`): `a`, `b`, `.`, `/`, `*`, `?`, `{`, `}` and `,`.

| Input | Bound |
|---|---|
| A path | Up to 3 segments of up to 3 characters |
| A pattern | Up to 3 segments of up to 3 characters, at most one `{a,b}` group |
| A policy | 1 to 3 classes, up to 2 match rules of 1 pattern each, up to 1 declared protected pattern, `default` absent or any declared class |
| A change | Up to 2 touched paths, each possibly a rename |

The bounds are a starting point, set by what runs in the time §5 allows, and the record that
reports the pilot's result states the bounds it used.

### 3. The harnesses

**(i) Class matching is total and deterministic.**

```rust
#[cfg(kani)]
mod proofs {
    #[kani::proof]
    #[kani::unwind(8)]
    fn a_change_gets_a_declared_class_and_the_same_one_twice() {
        let policy = bounded_policy();
        let touched = bounded_change();
        let first = policy.report(policy.match_change(&touched));
        let second = policy.report(policy.match_change(&touched));
        assert!(first.class.as_ref().is_some_and(|c| policy.classes.iter().any(|k| &k.name == c)));
        assert_eq!(first, second);
    }
}
```

`bounded_policy` builds only policies that satisfy what parsing guarantees: `classes` not empty,
every rule's class and `default` an index into `classes`. That assumption is exactly what harness
(iii) checks on the parsing side, so the two together cover the path from configuration to report.
"Total" means no input in the bound panics, including the index in `RiskPolicy::report`.

**(ii) Protected paths get the highest class.** For a bounded policy and change in which some
touched path, old or new, matches a pattern in `BUILTIN_PROTECTED` or the policy's `protected`,
the matched class is the highest declared one and `matched_by` names a protected pattern.

**(iii) Config parsing never panics, in two parts.**

| Part | What it covers | Evidence |
|---|---|---|
| garita's validation | The `Walker` in `config/parse.rs` over any bounded `yaml_serde::Value`: mappings of up to 3 keys drawn from the known keys and one unknown key, nested two deep, with scalars from a small set | **Proved** within the bound: no panic, and every `Ok` config satisfies the invariants harness (i) assumes |
| The YAML layer | `yaml_serde::from_str` turning text into a `Value` | **Tested only**: a fuzz or property-test target feeds arbitrary text to `Config::parse` and asserts it returns `Ok` or `Err` and does not panic |

The YAML parser is a dependency, too large to model-check in a pilot, and its behaviour on text is
not garita's code. The record of the pilot's result must keep the two apart: "parsing never
panics" is proved for garita's validation within the bound, and tested, not proved, for YAML text.

### 4. Broken variants

Each harness has a twin that runs the same property against a deliberately broken copy of the code,
and must fail:

| Harness | Broken copy | Must fail because |
|---|---|---|
| (i) | `report` on a `Matched` whose class is one past the last | The index panics |
| (ii) | `match_path` with the protected check removed | A protected path matches a lower class |
| (iii) | A walker that indexes the first element of a sequence without checking its length | An empty list panics |

A twin is marked `#[kani::should_panic]`, so `cargo kani` passes only when the twin's property
fails. The broken copies live in the `#[cfg(kani)]` module and never in the code that ships. A
harness whose twin passes proves nothing, because its property or its bound cannot see the bug it
was written for; the twin keeps that visible every time the harness runs.

### 5. In CI

A `kani` job runs `cargo kani --workspace` with a pinned Kani version, and is a required System 0
check. The job is added in its own pull request, separate from the harnesses, because it changes
`.github/workflows/**`, a protected path (RFC-3 §3), and it changes what every pull request must
pass. That change is `guarded` under garita's own `.garita/config.yaml` and is the maintainer's.

## Phases

- **Phase 1:** the `unexpected_cfgs` entry, harnesses (i) and (ii) with their twins, and a record
  of each harness's runtime and bound on a CI runner. Done when `cargo kani` passes locally with
  every twin failing as it should.
- **Phase 2:** harness (iii)'s validation part and its twin, and the fuzz or property-test target
  for the YAML layer, run in the ordinary test suite.
- **Phase 3:** the pinned `kani` CI job as a required check, in a separate guarded pull request.

## Open questions

1. **Harness runtime.** How long each harness takes at the bounds in §2 is unknown. If a harness
   needs more than a few minutes on a CI runner, the bound is reduced or the job moves to a nightly
   run, and the record says which.
2. **The glob matcher's loops.** `match_segments` recurses once per segment and tries every split for
   `**`, and brace expansion allows up to 1024 alternatives. The harnesses need an unwind bound that
   covers the bounded inputs, or a contract for `glob::matches` that the risk harnesses can use in
   place of the matcher. Which one keeps the runtime acceptable is unknown.
3. **Alignment with agent-cli-kit.** The broken-variant rule (§4) and the idea that a verification
   records the commit it last matched, so a stale proof is visible, are to align with agent-cli-kit's
   verification-records record, which is drafting. This record cites it by name until it is on main.

## Non-goals

- Proving garita correct. The pilot checks three properties within stated bounds.
- Model-checking `garita-io`: processes, git and the filesystem stay under ordinary tests.
- Proving the YAML parser.

## References

- RFC-3 §2 (System 0) and §3 (classes, protected paths, matching).
- `rust/crates/garita-core/src/risk.rs`: `RiskPolicy`, `match_change`, `report`,
  `BUILTIN_PROTECTED`.
- `rust/crates/garita-core/src/glob.rs` and `rust/crates/garita-core/src/config/parse.rs`.
- `rust/Cargo.toml`: the workspace lints.
- agent-cli-kit's verification-records record (drafting).
