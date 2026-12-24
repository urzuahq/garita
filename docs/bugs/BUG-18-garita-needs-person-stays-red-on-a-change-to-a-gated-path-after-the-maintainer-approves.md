---
Stable-Id: 01MAMA0607KD03KX09JM67T863
Status: Open
Found-in: #233 and #234, both merged with the status red after the maintainer's approval
Realized-by:
---
# 18 — garita/needs-person stays red on a change to a gated path after the maintainer approves

## What was wrong

A pull request that changes a path in `.urzua/config.yaml`'s `gate.gates`, such as `.garita/config.yaml`, keeps a failing `garita/needs-person` status whoever approves it: "the change cannot be judged, so it needs a person". #233 and #234 both had the maintainer's approval on their exact head and stayed red. It fails on the safe side, and the status isn't required today; once it is, no such change could merge without a bypass.

`needs-person.yml` runs `urzua check --base origin/main` without `--actors`. urzua 0.5.0 then reports `diff.decider-required` with no `needs`, since it doesn't know who approved, and `garita needs-person` refuses a decider finding that names no group. With an actors file that lists the maintainer as an approver, urzua 0.5.1 reports no finding; without that approval it still names no group.

## Why nothing caught it

RFC-11 describes the gap for a record's Status only. The gated paths came later, the planted chain test covers only what garita's own classes hold back, and a red status on a change that does need a person looked right.

## References

- RFC-11 §6, "Not met yet: content-based needs from urzua", already records the gap for a record's Status, as open and not decided. This bug is the same gap for a gated path, which #233 and #234 met in practice.
- It takes both halves: urzua names the group and its logins in `needs` on every `diff.decider-required` finding, with `--actors` or without; and garita meets a group from a list of logins, which RFC-11's open question 1 leaves undecided.
- Passing `--actors` in the workflow would turn the status green without either, but urzua would then judge who approved, which decision 784 gave to garita.
- MILE-13; MILE-14.

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2026-12-24 | Filed, `Status: Open`. **Why:** found while merging #234. | structural |
