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

The planted chain test posts a verdict for a change garita's own classes hold back, never one urzua's gate paths hold back. The paths moved into that gate after the workflow was written, and a red status on a change that does need a person looked right.

## References

- Two ways to fix it: the workflow writes the actors file from GitHub's approvals of the exact head, as the records gate does; or urzua names the group in `needs` whenever it can't check it, and garita looks the approvals up as it does for its own classes. The second keeps one reader of approvals.
- RFC-11 §6; MILE-13; MILE-14.

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2026-12-24 | Filed, `Status: Open`. **Why:** found while merging #234. | structural |
