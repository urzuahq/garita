---
Stable-Id: 01MBAXAPQ591KMB8DHNKRR8VZ3
Status: Open
Found-in: garita 0.7.1
Realized-by:
---
# 21 — needs-report status is not validated against a known vocabulary

## What was wrong

`content_needs` in `garita-io/src/needs_person.rs` reads the needs report's
`status` and treats anything that is not empty, not `not-run`, and carries no
`error` as a completed run whose findings can be trusted. An unexpected status
value (a typo, or a value the producing tool never emits) is accepted the same as
a real completed status.

Tightening this is not as simple as an allowlist: RFC-13 §5 says the report's
`status` is the producing tool's own word, and garita deliberately takes only
`not-run` from it and decides the rest by exit code, `blocking` and findings. So a
fixed set of accepted statuses would break that contract. The right fix needs a
defined, shared vocabulary (or a producer-declared one) to validate against
without overstepping RFC-13.

## Why nothing caught it

The contract intentionally leaves the status open, so no check constrains it. The
gap is that "open vocabulary" and "reject clearly-bad values" were never
reconciled.

## References

Deferred from the garita 0.7.1 hardening pass (the name-escaping half of the same
finding was done). Status handling: `rust/crates/garita-io/src/needs_person.rs`
(`content_needs`); contract: RFC-13 §5.

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2027-01-02 | Filed | substantive |
</content>
