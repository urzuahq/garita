#!/usr/bin/env python3
"""Replays podio's Apply cards through decision-agent-kit's judge, offline from any pull request.

Each card with a patch is applied onto its repository's default branch as of the card's time, in a
throwaway worktree of a bare clone, committed, and judged against that base. A card whose patch no
longer applies there, or has no patch, is reported as not run. One JSON line per card goes to
stdout; nothing is pushed and no card changes.
"""

import argparse
import json
import os
import subprocess
import sys
import tempfile
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from judge_scorer import clone_for, git  # noqa: E402

IDENTITY = ["-c", "user.name=replay", "-c", "user.email=replay@invalid", "-c", "commit.gpgsign=false"]


def apply_cards(todos):
    return sorted((t for t in todos if "Apply" in t.get("title", "")), key=lambda t: (t["since"], t["id"]))


def judge(args, repo_dir, base, head):
    started = time.monotonic()
    done = subprocess.run(
        [args.node, args.judge, "--base", base, "--head", head, "--provider", args.provider,
         "--threshold", str(args.threshold)],
        cwd=repo_dir, capture_output=True, text=True, timeout=180,
    )
    report = json.loads(done.stdout.strip().splitlines()[-1])
    return report, round((time.monotonic() - started) * 1000)


def replay_card(args, card, judge_fn=None):
    judge_fn = judge_fn or judge
    ap = card.get("apply") or {}
    row = {"id": card["id"], "title": card.get("title"), "since": card["since"], "skipped": bool(card.get("skipped"))}
    if not ap.get("patch") or not ap.get("repo"):
        return {**row, "decision": "not-run", "error": "no patch on the card"}
    repo = f"urzuahq/{os.path.basename(ap['repo'])}"
    row.update(repo=repo, files=ap.get("files") or [])
    try:
        bare = clone_for(repo)
        git(bare, "fetch", "--quiet", "origin", "+refs/heads/*:refs/heads/*")
        head_ref = git(bare, "symbolic-ref", "--short", "HEAD").stdout.strip() or "main"
        base = git(bare, "rev-list", "-1", f"--before={card['since']}", head_ref).stdout.strip()
        if not base:
            return {**row, "decision": "not-run", "error": "no commit on the default branch before the card"}
        with tempfile.TemporaryDirectory(prefix="apply-replay-") as tmp:
            wt = Path(tmp) / "wt"
            if git(bare, "worktree", "add", "--quiet", "--detach", str(wt), base).returncode != 0:
                return {**row, "decision": "not-run", "error": "could not check out the base"}
            try:
                applied = subprocess.run(["git", "-C", str(wt), "apply", "--index", "--3way", "-"],
                                         input=ap["patch"], capture_output=True, text=True, timeout=60)
                if applied.returncode != 0:
                    return {**row, "base": base, "decision": "not-run",
                            "error": f"patch does not apply at the base: {applied.stderr.strip()[:160]}"}
                git(wt, *IDENTITY, "commit", "--quiet", "--no-verify", "-m", f"Apply card {card['id']}")
                head = git(wt, "rev-parse", "HEAD").stdout.strip()
                report, wall_ms = judge_fn(args, bare, base, head)
            finally:
                git(bare, "worktree", "remove", "--force", str(wt))
    except (RuntimeError, subprocess.TimeoutExpired, json.JSONDecodeError, IndexError, OSError) as e:
        return {**row, "decision": "not-run", "error": str(e)[:200]}
    verdict = report.get("verdict")
    if report.get("status") == "not-run" or not verdict:
        return {**row, "base": base, "decision": "not-run", "error": str(report.get("error"))[:200]}
    examined = report.get("examined") or {}
    return {
        **row, "base": base, "score": verdict["score"], "threshold": verdict.get("threshold"),
        "decision": "pass" if verdict.get("pass") else "hold", "provider": verdict.get("provider"),
        "model": verdict.get("model"), "prompt_version": verdict.get("prompt_version"),
        "latency_ms": report.get("duration_ms"), "wall_ms": wall_ms,
        "input_tokens": examined.get("input_tokens"), "diff_chars_sent": examined.get("diff_chars_sent"),
        **(report.get("extra") or {}),
    }


def main(argv=None):
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("todos", help="podio's todos as JSON (podio todo list --all)")
    p.add_argument("--judge", required=True)
    p.add_argument("--node", default="node")
    p.add_argument("--provider", default="subq")
    p.add_argument("--threshold", type=float, default=0.5)
    args = p.parse_args(argv)
    with open(args.todos) as fh:
        cards = apply_cards(json.load(fh))
    for card in cards:
        print(json.dumps(replay_card(args, card), sort_keys=True), flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
