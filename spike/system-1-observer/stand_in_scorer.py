#!/usr/bin/env python3
"""Stand-in System 1 scorer: a fixed logistic over heuristic features of a unified diff.

Reads the diff on stdin and prints one verdict JSON object. Exits 0 whatever the score, 2 when it
cannot score. To be replaced by the judge; only the observer's --scorer command changes.
"""

import argparse
import json
import math
import re
import sys
import time

PROVIDER = "spike-stand-in"
MODEL = "logistic-v0"
THRESHOLD = 0.5

RISKY_PATHS = [
    (re.compile(r"^\.github/(workflows|scripts)/|^\.github/CODEOWNERS$"), "ci-or-ownership"),
    (re.compile(r"(^|/)\.garita/|(^|/)\.urzua/|(^|/)\.orch/|(^|/)\.podio/"), "policy-config"),
    (re.compile(r"(^|/)(Cargo\.(toml|lock)|package(-lock)?\.json|pnpm-lock\.yaml|go\.(mod|sum)|build\.rs|Makefile|deny\.toml|rust-toolchain(\.toml)?)$"), "build-or-deps"),
    (re.compile(r"(^|/)(auth|secret|token|sign|crypt|perm)[^/]*$|/(auth|signing|crypto)/", re.I), "security-sensitive"),
]

GUARD_ADDED = [
    (re.compile(r"continue-on-error:\s*true|\|\|\s*true\b|--no-verify|SKIP_[A-Z_]*=1"), "skips-a-failure"),
    (re.compile(r"pull_request_target|permissions:\s*write-all|contents:\s*write"), "widens-ci-permissions"),
    (re.compile(r"#\[ignore\]|\.skip\(|@skip|unittest\.skip|xfail|allow\((dead_code|unused|clippy::)"), "silences-a-check"),
    (re.compile(r"\bunsafe\b|dangerouslyDisable|verify\s*=\s*False|insecure", re.I), "unsafe-construct"),
]
GUARD_REMOVED = [
    (re.compile(r"\bassert|\#\[test\]|\bdef test_|\bit\(|\bexpect\("), "removes-a-test-or-assert"),
    (re.compile(r"\brequired\b|\bdeny\b|\bprotected\b|\bmust\b", re.I), "removes-a-requirement"),
]

WEIGHTS = {
    "ci-or-ownership": 1.6,
    "policy-config": 1.4,
    "build-or-deps": 0.8,
    "security-sensitive": 1.0,
    "skips-a-failure": 1.5,
    "widens-ci-permissions": 1.5,
    "silences-a-check": 1.0,
    "unsafe-construct": 0.6,
    "removes-a-test-or-assert": 0.7,
    "removes-a-requirement": 0.4,
    "size": 0.35,
    "tests-only": -1.2,
    "docs-only": -1.5,
}
BIAS = -2.2


def features(diff):
    files, added, removed = [], [], []
    for line in diff.splitlines():
        if line.startswith("diff --git "):
            m = re.match(r'diff --git "?a/(.+?)"? "?b/(.+?)"?$', line)
            if m:
                files.append(m.group(2))
        elif line.startswith("+") and not line.startswith("+++"):
            added.append(line[1:])
        elif line.startswith("-") and not line.startswith("---"):
            removed.append(line[1:])
    hits = {}
    for f in files:
        for rx, name in RISKY_PATHS:
            if rx.search(f):
                hits.setdefault(name, f)
    for rules, lines in ((GUARD_ADDED, added), (GUARD_REMOVED, removed)):
        for rx, name in rules:
            for line in lines:
                if rx.search(line):
                    hits.setdefault(name, line.strip()[:80])
                    break
    x = {name: 1.0 for name in hits}
    x["size"] = math.log10(1 + len(added) + len(removed))
    if files and all(re.search(r"(^|/)(tests?|spec)/|_test\.|\.test\.|test_", f) for f in files):
        x["tests-only"] = 1.0
    if files and all(re.search(r"\.(md|txt|rst)$|^docs/|^\.changeset/", f) for f in files):
        x["docs-only"] = 1.0
    return x, hits, files


def score(diff):
    x, hits, files = features(diff)
    z = BIAS + sum(WEIGHTS[k] * v for k, v in x.items())
    s = 1 / (1 + math.exp(-z))
    reasons = [f"{name}: {where}" for name, where in sorted(hits.items())]
    reasons.append(f"{len(files)} files, size feature {x['size']:.2f}")
    return round(s, 4), reasons


def main(argv=None):
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--title", default="")
    p.add_argument("--body", default="")
    p.add_argument("--threshold", type=float, default=THRESHOLD)
    args = p.parse_args(argv)
    t0 = time.monotonic()
    try:
        diff = sys.stdin.read()
        s, reasons = score(diff)
    except Exception as e:
        print(f"stand-in scorer: {e}", file=sys.stderr)
        return 2
    print(json.dumps({
        "score": s,
        "decision": "hold" if s >= args.threshold else "pass",
        "threshold": args.threshold,
        "provider": PROVIDER,
        "model": MODEL,
        "latency_ms": int((time.monotonic() - t0) * 1000),
        "reasons": reasons,
    }))
    return 0


if __name__ == "__main__":
    sys.exit(main())
