#!/usr/bin/env python3
"""Scorer adapter: runs decision-agent-kit's judge on a pull request and prints the observer's shape.

The judge reads revisions from a git repository, not a diff, so the adapter keeps a bare clone per
repository, fetches the base and the pull request's head, and judges the head against their merge
base, which is the diff the pull request shows. The diff on stdin is not used.
"""

import argparse
import json
import os
import subprocess
import sys
from pathlib import Path

CACHE = Path(os.environ.get("XDG_CACHE_HOME", Path.home() / ".cache")) / "garita-system1-observer" / "repos"


def git(repo_dir, *args, timeout=300):
    return subprocess.run(["git", "-C", str(repo_dir), *args], capture_output=True, text=True, timeout=timeout)


def clone_for(repo):
    path = CACHE / f"{repo}.git"
    if not path.exists():
        path.parent.mkdir(parents=True, exist_ok=True)
        done = subprocess.run(
            ["git", "clone", "--bare", "--filter=blob:none", "--quiet", f"https://github.com/{repo}.git", str(path)],
            capture_output=True, text=True, timeout=600,
        )
        if done.returncode != 0:
            raise RuntimeError(f"clone {repo}: {done.stderr.strip()[:200]}")
    return path


def fetch(path, number, base, head):
    have = all(git(path, "cat-file", "-e", f"{rev}^{{commit}}").returncode == 0 for rev in (base, head))
    if have:
        return
    done = git(path, "fetch", "--quiet", "origin", base, f"+refs/pull/{number}/head:refs/observe/pr/{number}")
    if done.returncode != 0:
        raise RuntimeError(f"fetch: {done.stderr.strip()[:200]}")
    if git(path, "cat-file", "-e", f"{head}^{{commit}}").returncode != 0:
        raise RuntimeError(f"head {head[:12]} is not the pull request's head any more")


def main(argv=None):
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--title", default="")
    p.add_argument("--body", default="")
    p.add_argument("--judge", required=True, help="path to decision-agent-kit's cli/judge.ts")
    p.add_argument("--node", default="node", help="Node 24 or later; a service's PATH may not have it")
    p.add_argument("--provider", default="subq")
    p.add_argument("--threshold", type=float, default=0.5)
    args = p.parse_args(argv)
    sys.stdin.read()
    try:
        repo, number = os.environ["OBSERVE_REPO"], os.environ["OBSERVE_PR"]
        base, head = os.environ["OBSERVE_BASE"], os.environ["OBSERVE_HEAD"]
    except KeyError as e:
        print(f"judge scorer: the observer did not pass {e.args[0]}", file=sys.stderr)
        return 2
    try:
        path = clone_for(repo)
        fetch(path, number, base, head)
        merge_base = git(path, "merge-base", base, head)
        if merge_base.returncode != 0:
            raise RuntimeError("no merge base between the base and the head")
        done = subprocess.run(
            [args.node, args.judge, "--base", merge_base.stdout.strip(), "--head", head,
             "--provider", args.provider, "--threshold", str(args.threshold)],
            cwd=path, capture_output=True, text=True, timeout=180,
        )
        report = json.loads(done.stdout.strip().splitlines()[-1])
    except (RuntimeError, subprocess.TimeoutExpired, json.JSONDecodeError, IndexError, OSError) as e:
        print(f"judge scorer: {e}", file=sys.stderr)
        return 2
    verdict = report.get("verdict")
    if report.get("status") == "not-run" or not verdict:
        print(f"judge scorer: judge did not run: {report.get('error') or report.get('status')}", file=sys.stderr)
        return 2
    examined = report.get("examined") or {}
    print(json.dumps({
        "score": verdict["score"],
        "decision": "pass" if verdict.get("pass") else "hold",
        "threshold": verdict.get("threshold"),
        "provider": verdict.get("provider"),
        "model": verdict.get("model"),
        "prompt_version": verdict.get("prompt_version"),
        "pin": verdict.get("pin"),
        "latency_ms": report.get("duration_ms"),
        "input_tokens": examined.get("input_tokens"),
        "diff_chars_sent": examined.get("diff_chars_sent"),
        "files_omitted": examined.get("files_omitted"),
        "redactions": examined.get("redactions"),
        "reasons": [f.get("message") for f in report.get("findings") or [] if f.get("message")],
    }))
    return 0


if __name__ == "__main__":
    sys.exit(main())
