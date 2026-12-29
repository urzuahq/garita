# Spike: a System 1 score for protected-path Apply cards

Question: could a decision model (RFC-3 §4: a score and a declared threshold, not prose) let some
protected-path changes merge without a person's Apply card, and would that have been safe on the
cards we have? This is evidence for a policy decision, not a change to garita or any policy file.
The forge's required review on protected paths stays the boundary (decision 1974); passing here
would at most justify relaxing that review for a narrow class, by the person's decision.

## Method

- Data: the 60 podio todos titled "Apply" (2026-11-28 to 2026-12-10) and the 235 decisions.
  48 carry a git patch and are scored; 12 (terminal steps and Merge cards) have none and always hold.
  `dataset.json` keeps one row per card: files, patch sha256, size, cited decisions, the features
  and the label. No patch text is stored.
- Labels (`labels.json`, one line each): `rework` when a later card redid, amended or completed
  the same change, or git shows it landed twice; `skipped` when the card was skipped; otherwise
  `ok`. Sources: card titles and notes, and read-only `git log`/`git show` in each checkout.
  Several `ok` cards are not merged yet, so their label is provisional.
- Features, from the diff (and the card text for citations): file categories and YAML keys
  touched; direction, from a guard added (protected entry, approvals raised, gate or check added
  or tightened) to a guard weakened (protected entry removed or narrowed, approvals lowered, a gate,
  rule or level turned off or loosened, `on_unjudged: allow`, `when:` on a gate, write permissions
  widened); near-identical patch (Jaccard >= 0.6 over changed lines) already applied in another
  repo before the card was posted; a cited decision the person answered; regenerated agent files;
  size, file count and number of config surfaces.
- Score: logistic risk in [0,1]. Hand-set prior weights, then a MAP fit (Gaussian prior, sigma 1)
  on the training cards with `rework` and `skipped` as 1. Under the threshold the card passes.
- Hard floor: a change that weakens a guard holds at any score, unless a cited, answered,
  non-refusing decision mentions the subject (a protected file token or a touched key) and a term
  for each kind of weakening. That exception fired on 14 of 16 weakening cards.
- Replay: time split (fit on cards up to 2026-12-05, test 2026-12-06..12-10) and leave-one-out.
  A false pass is a pass labelled `rework` or `skipped`, or a pass that weakens a guard (so every
  exception pass counts as false). Minutes saved sum the card `size` over passes that are not false.
- Reproduce: `python3 -I spike/system-1-protected/model.py --replay` replays from the export when
  present (and fails if `dataset.json` drifted), else from `dataset.json`, and fails unless the
  block below matches. `--build` rewrites both from the export.

## Results

<!-- replay:begin -->
cards: 60 (scorable with a patch: 48; no patch, always held: 12)
person minutes on applied scorable cards: 66.5 (20 cards had no size and count as 1 min)
labels: ok 48, rework 9, skipped 3
weakens a guard: 16; floor exception fires (a covering answered decision): 14 [1077, 1111, 1118, 1689, 1690, 1692, 2417, 2418, 2421, 2426, 2429, 2431, 2438, 2442]

near-identical patch already applied in another repo when the card was posted: 0; with a twin in the same batch, applied later: 5

| mode | threshold | fit on | scored | passed | held | false: rework or skipped | false: weakens (exception) | minutes saved |
|---|---|---|---|---|---|---|---|---|
| time-split | 0.2 | 1 | 47 | 24 | 23 | 7 (1161, 1624, 1628, 1642, 2186, 2364, 2424) | 0 | 20.5 |
| time-split | 0.3 | 1 | 47 | 31 | 16 | 7 (1161, 1624, 1628, 1642, 2186, 2364, 2424) | 3 (1689, 1690, 1692) | 24.5 |
| time-split | 0.4 | 1 | 47 | 36 | 11 | 9 (1161, 1624, 1628, 1642, 2014, 2015, 2186, 2364, 2424) | 5 (1689, 1690, 1692, 2421, 2426) | 25.5 |
| leave-one-out | 0.2 | 48 | 48 | 22 | 26 | 4 (1624, 1628, 2186, 2364) | 3 (1689, 1690, 1692) | 19 |
| leave-one-out | 0.3 | 48 | 48 | 34 | 14 | 7 (1118, 1624, 1628, 2186, 2364, 2424, 2438) | 10 (1077, 1111, 1689, 1690, 1692, 2417, 2421, 2426, 2429, 2431) | 20.5 |
| leave-one-out | 0.4 | 48 | 48 | 38 | 10 | 9 (1118, 1161, 1624, 1628, 1642, 2186, 2364, 2424, 2438) | 11 (1077, 1111, 1689, 1690, 1692, 2417, 2421, 2426, 2429, 2431, 2442) | 21.5 |

Per card, leave-one-out: id risk verdict at 0.2/0.3/0.4 (P pass, H hold, ! false pass) label, f floor, x floor exception:

- 1077 0.27 H/P!/P! ok x · 1111 0.28 H/P!/P! ok x · 1118 0.21 H/P!/P! rework x · 1161 0.37 H/H/P! rework
- 1188 0.37 H/H/P ok · 1345 0.12 P/P/P ok · 1347 0.17 P/P/P ok · 1396 0.56 H/H/H ok
- 1431 0.13 P/P/P ok · 1504 0.28 H/P/P ok · 1541 0.12 P/P/P ok · 1562 0.12 P/P/P ok
- 1565 0.15 P/P/P ok · 1609 0.53 H/H/H ok · 1624 0.18 P!/P!/P! rework · 1628 0.18 P!/P!/P! rework
- 1642 0.30 H/H/P! rework · 1681 0.64 H/H/H ok · 1689 0.15 P!/P!/P! ok x · 1690 0.16 P!/P!/P! ok x
- 1692 0.16 P!/P!/P! ok x · 1925 0.33 H/H/H ok f · 1943 0.12 P/P/P ok · 1960 0.49 H/H/H ok
- 2014 0.59 H/H/H skipped · 2015 0.60 H/H/H rework · 2021 0.16 P/P/P ok · 2107 0.13 P/P/P ok
- 2186 0.19 P!/P!/P! rework · 2297 0.08 P/P/P ok · 2325 0.27 H/P/P ok · 2362 0.14 P/P/P ok
- 2364 0.10 P!/P!/P! rework · 2365 0.14 P/P/P ok · 2369 0.14 P/P/P ok · 2417 0.27 H/P!/P! ok x
- 2418 0.52 H/H/H ok x · 2421 0.21 H/P!/P! ok x · 2424 0.28 H/P!/P! skipped · 2426 0.22 H/P!/P! ok x
- 2427 0.46 H/H/H ok · 2429 0.28 H/P!/P! ok x · 2431 0.27 H/P!/P! ok x · 2438 0.26 H/P!/P! skipped x
- 2442 0.36 H/H/P! ok x · 2484 0.33 H/H/H rework f · 2503 0.13 P/P/P ok · 2507 0.09 P/P/P ok
<!-- replay:end -->

Reading the table:

- The time split is not a real test: only one scorable card (1077) predates 2026-12-06, so its
  weights are the priors. Leave-one-out is the better estimate, on 48 cards.
- The score does not separate `rework` from `ok`: rework cards score 0.10 to 0.60, ok cards 0.08
  to 0.64. Most rework came from things the diff cannot show (a later decision, CI's urzua version,
  files the same PR still needed).
- "Already applied elsewhere" never fired: every rollout was posted as a batch in the same minute,
  so no twin was applied first. 5 cards had a twin in their batch; a sequenced rollout (person
  applies the first, the rest score with the twin) is the only way this feature would help.
- At 0.2 under leave-one-out, 22 of 48 pass, saving about 19 of 66.5 person minutes in 12 days.

## Every false pass, and why

Rework or skipped that passed:

- 1624, 1628, 1642: CodeRabbit gate added; redone the same day after decision 1582. Harmless to
  merge early, a follow-up would have amended it; the diff cannot know a decision is pending.
- 2186: urzua command type; its PR's test failed until 2297 added generated files. CI is required
  before an auto-merge, so this would have stopped at red CI rather than merged.
- 2364: platform roadmap config; CI's urzua v0.4.20 rejected the schedule block (fixed by 2503).
  Same: red CI would have stopped it.
- 1161: site protection for the search scripts; landed twice (#39 and an empty #40). Harmless.
- 2424: duplicate of 2427 (skipped); passing both would have produced the same duplicate.
- 2014, 2015 (time split at 0.4): podio's first urzua config, 354 added lines; 2015 needed 2021.
- 1118: platform's 1064 rollout (exception on 1064); its protected list missed
  ci/actions/homebrew-bump, a step that pushes with a write credential. This is the one false pass
  where a weaker guard would have merged unseen. It was caught by a person the same day (1253).
- 2438: urzua's first RFC-56 list (exception on 2403); central's review replaced it with 2442
  because it dropped .git-hooks. The exception would have merged the weaker list.

Weakening cards that passed only through the exception (labelled ok):

- 1077, 1111 (decision 1064), 2417, 2421, 2429, 2431, 2442 (2403): protected lists trimmed or
  approvals lowered as the cited decision asked. The decision covered the intent, not the list.
- 2426: site's RFC-56 trim cites only 1064 (auto-merge for guarded), not 2403; the coverage check
  accepted it because 1064's text mentions protected paths. A too-loose match.
- 1689, 1690, 1692: CodeRabbit gates narrowed by class, as decision 1582 answered.

Held by the floor with no covering citation: 1925 (podio gates with `when:` and
`unavailable: proceed`, implementing 1582 without citing it) and 2484 (ADR-114's `on_unjudged:
allow`; ADR-114 is a record, not a podio decision).

## Risks

- 60 cards, 12 days, one person, 8 repos: every number above has wide error bars.
- Labels lean on what is visible now; unmerged `ok` cards may still be reworked.
- The direction extractor is regex over YAML, CODEOWNERS and shell. It misses weakening it has no
  pattern for (a shell hook that stops blocking without an `exit` change, a glob that silently
  matches less). Tests cover the named cases only.
- The decision-coverage check is keyword matching (see 2426). A decision can authorise a goal
  while the patch drops more than it said (1118, 2438).
- Passing on a score moves the person from before the merge to after it: detection by revert,
  which RFC-56 accepts only for changes that are easy to notice and undo.

## What a policy decision would need to say

- Scope: which repos and which protected paths may pass on a score. Candidates by the data:
  `.orch/config.yml` page and accept settings, `.urzua/config.yaml` record types and roadmap,
  regenerated agent files. Not CODEOWNERS, `.garita/`, workflows, or anything a weakening touches.
- The threshold (at 0.2, leave-one-out passed four rework cards, two harmless and two that red CI
  would have stopped, plus three exception passes) and that a System 1 verdict is pinned and cited per RFC-3 §4.
- Whether the floor exception exists at all. Options: (a) no exception, every weakening holds;
  (b) exception only when the card names the decision and the decision lists the exact paths;
  (c) the exception as built here.
- That required CI and an independent review stay in front of every pass, and the forge's
  required review stays on the paths left out of scope (decision 1974).
- How misses are measured going forward (RFC-3 §4: a blocking check states its miss rate).
