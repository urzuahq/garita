---
Stable-Id: 01MBAXA4RPHBYP4RCPAE2TE80F
Status: Open
Found-in: garita 0.7.1
Realized-by:
---
# 19 — Tie needs-person approval identity to an account, not a login

## What was wrong

`groups_met` matches an approval to a group by comparing the reviewer's login
against the logins the need lists (`lists()` in
`garita-core/src/forge/needs_person.rs`). A login is not a stable identity: it can
be given up and re-registered, or a person can leave the group while still listed
by name. An approval should instead be tied to something that does not move with a
login — the reviewer's account id, and/or a check that the reviewer still holds
write access at the head.

## Why nothing caught it

The login match is the only identity check, and RFC-11's group semantics are
written in terms of listed logins (open question 1), so name reuse is accepted by
design. Resolving this touches the RFC-11 name-reuse semantics, so it is deferred
rather than patched: the fix needs a decision on which identity the need pins to.

## References

Deferred from the garita 0.7.1 hardening pass. The approval-matching code is in
`rust/crates/garita-core/src/forge/needs_person.rs` (`groups_met`, `lists`).

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2027-01-02 | Filed | substantive |
</content>
</invoke>
