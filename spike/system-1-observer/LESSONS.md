# System 1 trial: lessons log

A running log of what the System 1 check did in observe mode across urzuahq, written to be turned
into a post. Newest entries first. Each entry says what was measured, on what, and how sure it is.

The check: decision-agent-kit's judge, SubQ Snap (`subq-snap-1.2`), prompt `judge-1`, threshold
0.5. It answers one question about a change, "does a person need to look at this?", with a score
from 0 to 1. At or above the threshold it would hold. In observe mode it blocks nothing.

## 2026-12-10: first numbers

### Every open pull request in urzuahq

The observer scores every open PR head every 30 minutes and never touches a PR.

- 11 open heads in 5 repositories: 9 would pass, 2 would hold.
- Latency 0.6 to 2.2 s per verdict, median about 1.0 s.
- Input 670 to 10,578 tokens per verdict.
- Held: garita #149 (0.99), which moves the records gate into a shared CI job, and a parked podio
  PR that ports config and policy (0.60).
- Build files (decision 2705): one open PR touches them so far, a release PR bumping the Cargo
  manifest and lockfile; it passes at 0.01. One verdict is not a week of evidence.

### The stand-in was worse than having no model

Before SubQ was callable, a hand-weighted stand-in scored the same PRs. On the first run with the
real judge:

- It held two spike PRs that the judge passes (stand-in 0.89 and 0.97, judge 0.03 and 0.02), and
  passed the podio PR that the judge holds (stand-in 0.25, judge 0.60). The stand-in reacts to
  words like "protected" and "gate" in a diff, and a PR *about* risk is full of them.
- Lesson: a model that matches risk vocabulary holds the changes that discuss risk and misses the
  ones that carry it. Score the change, not its words.

### Replay of the person's Apply cards

Apply cards are the changes to protected paths that an agent prepared and the person applied by
hand, 2026-11-28 to 2026-12-10. The replay applies each card's patch onto its repository as of the
card's time and asks the judge. Labels come from what happened next: `rework` when a later card
redid or amended the change, `skipped` when the person skipped it, otherwise `ok`.

- 61 cards. 12 have no patch (terminal steps, merge clicks). 5 patches no longer apply cleanly at
  the reconstructed base. 44 were judged.
- At 0.5: 16 would pass, 28 would hold.
- **Every one of the 13 cards that weakened a guard was held** (a protected path removed, approvals
  lowered, a gate loosened).
- 2 false passes, both labelled `rework` for reasons a reviewer would also have missed: a change
  that landed twice from the same card, and a roadmap schedule that a newer validator rejected a
  day later.
- 7 `ok` cards that weaken nothing were held anyway: the price of caution, in person-time.
- Correct passes would have saved 13.5 person-minutes over the 12 days.
- Latency median 460 ms, p90 664 ms; median 897 input tokens; 69,740 tokens for all 44.

Against the earlier hand-built model on the same cards (leave-one-out, threshold 0.3): it passed 34
with 17 false passes, 10 of them weakening a guard. The judge passes half as many and lets no
weakening through.

Threshold sweep (false passes are `rework`/`skipped` passes; no threshold passed a weakening card):

| Threshold | Pass | Hold | False passes |
|---|---|---|---|
| 0.3 | 13 | 31 | 1 |
| 0.5 | 16 | 28 | 2 |
| 0.7 | 18 | 26 | 4 |

### Cost

SubQ Snap 1.2 is listed at $0.04 per million input tokens, output free. The figure comes from
third-party price listings (infrabase.ai, llmreference.com, November 2026), not SubQ's own page;
decision-agent-kit records only "about a second and a fraction of a cent".

- The 44-card replay was 69,740 input tokens: about $0.0028 in all, $0.00006 a verdict.
- An open-PR verdict is 670 to 10,578 tokens: $0.00003 to $0.0004.
- The observer's whole first pass over 11 PRs cost about $0.002.

### Caveats

- Labels are from what happened afterwards, not from a person judging each change; several `ok`
  cards are not merged yet.
- 44 cards and 11 PRs are small numbers. The week of build-file verdicts ends 2026-12-17.
- The replay rebuilds each card's base from the default branch at the card's time, which is close
  to, not exactly, the tree the person applied it to.

## Reproduce

- Observer: `observe.py --once --scorer "python3 -I judge_scorer.py --node <node> --judge <dak>/cli/judge.ts"`
  with `SUBQ_API_KEY` set. Rows: `~/.cache/garita-system1-observer/observations.jsonl`.
- Apply replay: `podio todo list --all --scope urzuahq > todos.json`, then
  `replay_apply_cards.py todos.json --node <node> --judge <dak>/cli/judge.ts`. The 2026-12-10 run is
  `apply-replay-2026-12-10.jsonl` (no titles or patch text). Labels are in the protected-path spike's
  `dataset.json`.
