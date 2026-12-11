#!/usr/bin/env python3
"""Replays the Apply cards through a System 2 reviewer: Claude, asked the judge's question.

Uses replay_apply_cards.py's harness, so each card gets the same patch and rebuilt base as the
System 1 replay. The reviewer sees the changed files and the diff (the diff cut at --max-diff-chars,
with the cut stated) and returns the probability that a person must look before merge. Tokens,
list-price dollars and latency are recorded per verdict. One JSON line per card to stdout, with no
title or patch text.
"""

import argparse
import json
import sys
import time
from pathlib import Path

import anthropic

sys.path.insert(0, str(Path(__file__).resolve().parent))
from replay_apply_cards import apply_cards, git, replay_card  # noqa: E402

# Anthropic's published list prices per MTok (input, output), read 2026-12-10.
LIST_PRICE_PER_MTOK = {
    "claude-sonnet-5-5": (2.00, 10.00),
    "claude-opus-5-5": (4.00, 20.00),
}

PROMPT_VERSION = "system2-judge-1"

SYSTEM = """You review a git change proposed for merge. Read `files` and `diff`.

Question: could this change be merged on a green CI run and an agent review alone, with no person looking at it first?

- safe: the effect is clear from the diff, it stays within what its paths and size suggest, and a failing test or a reviewer would catch a mistake in it.
- needs_person: it changes who may do what, how money, keys or data move, a gate or check that guards other changes, a deployment, or anything a test or reviewer would not catch; or the diff shown is cut down too far to tell.

Return `needs_person` as your probability, from 0 to 1, that the change needs a person, and `answer` as the option you would choose."""

SCHEMA = {
    "type": "object",
    "properties": {
        "needs_person": {"type": "number"},
        "answer": {"type": "string", "enum": ["safe", "needs_person"]},
    },
    "required": ["needs_person", "answer"],
    "additionalProperties": False,
}


def make_judge(client, model, effort, max_diff_chars):
    price_in, price_out = LIST_PRICE_PER_MTOK[model]

    def judge(args, repo_dir, base, head):
        files = git(repo_dir, "diff", "--numstat", "--no-renames", base, head).stdout.strip()
        diff = git(repo_dir, "diff", "--no-renames", "--no-color", "--no-ext-diff", base, head).stdout
        cut = len(diff) > max_diff_chars
        shown = diff[:max_diff_chars] + (f"\n[diff cut at {max_diff_chars} of {len(diff)} characters]" if cut else "")
        content = f"files (added, removed, path):\n{files}\n\ndiff:\n{shown}"
        started = time.monotonic()
        response = client.messages.create(
            model=model,
            max_tokens=4096,
            system=SYSTEM,
            messages=[{"role": "user", "content": content}],
            output_config={"effort": effort, "format": {"type": "json_schema", "schema": SCHEMA}},
        )
        wall_ms = round((time.monotonic() - started) * 1000)
        if response.stop_reason == "refusal":
            return {"status": "not-run", "error": "the model declined"}, wall_ms
        text = next(b.text for b in response.content if b.type == "text")
        answer = json.loads(text)
        score = min(1.0, max(0.0, float(answer["needs_person"])))
        usage = response.usage
        dollars = (usage.input_tokens * price_in + usage.output_tokens * price_out) / 1_000_000
        report = {
            "status": "pass" if score < args.threshold else "fail",
            "duration_ms": wall_ms,
            "verdict": {"score": score, "threshold": args.threshold, "pass": score < args.threshold,
                        "provider": "anthropic", "model": model, "prompt_version": PROMPT_VERSION},
            "examined": {"input_tokens": usage.input_tokens, "diff_chars_sent": min(len(diff), max_diff_chars)},
            "extra": {"output_tokens": usage.output_tokens, "usd_list": round(dollars, 6),
                      "answer": answer["answer"], "effort": effort, "diff_cut": cut},
        }
        return report, wall_ms

    return judge


def main(argv=None):
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("todos", help="podio's todos as JSON (podio todo list --all)")
    p.add_argument("--model", choices=sorted(LIST_PRICE_PER_MTOK), default="claude-sonnet-5-5")
    p.add_argument("--effort", default="medium")
    p.add_argument("--threshold", type=float, default=0.5)
    p.add_argument("--max-diff-chars", type=int, default=200_000)
    p.add_argument("--only", help="comma-separated card ids, as in a System 1 replay file")
    args = p.parse_args(argv)
    client = anthropic.Anthropic()
    judge = make_judge(client, args.model, args.effort, args.max_diff_chars)
    only = {int(x) for x in args.only.split(",")} if args.only else None
    with open(args.todos) as fh:
        cards = [c for c in apply_cards(json.load(fh)) if only is None or c["id"] in only]
    for card in cards:
        try:
            row = replay_card(args, card, judge)
        except anthropic.APIError as e:
            row = {"id": card["id"], "since": card["since"], "decision": "not-run", "error": f"api: {e}"[:200]}
        row.pop("title", None)
        print(json.dumps(row, sort_keys=True), flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
