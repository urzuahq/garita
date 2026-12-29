#!/usr/bin/env python3
"""Observe-mode System 1 scorer over open PRs in an org. Reads only; never touches a PR."""

import argparse
import datetime
import html
import json
import os
import re
import shlex
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
DEFAULT_LOG = Path.home() / ".cache" / "garita-system1-observer" / "observations.jsonl"
DEFAULT_SCORER = f"{shlex.quote(sys.executable)} -I {shlex.quote(str(HERE / 'stand_in_scorer.py'))}"
STAND_IN_PROVIDER = "spike-stand-in"
DIFF_ACCEPT = "Accept: application/vnd.github.v3.diff"
RAW_ACCEPT = "Accept: application/vnd.github.raw"


class GhError(Exception):
    pass


class Gh:
    def __init__(self, path):
        self.path = path
        self.calls = 0

    def api(self, endpoint, *, paginate=False, accept=None):
        cmd = [self.path, "api", endpoint]
        if paginate:
            cmd.append("--paginate")
        if accept:
            cmd += ["-H", accept]
        self.calls += 1
        proc = subprocess.run(cmd, capture_output=True, text=True)
        if proc.returncode != 0:
            raise GhError(f"{endpoint}: {proc.stderr.strip()[:300]}")
        return proc.stdout

    def json_pages(self, endpoint):
        text = self.api(endpoint, paginate=True)
        dec = json.JSONDecoder()
        items, i = [], 0
        # --paginate concatenates one JSON array per page
        while True:
            while i < len(text) and text[i].isspace():
                i += 1
            if i >= len(text):
                return items
            page, i = dec.raw_decode(text, i)
            items.extend(page if isinstance(page, list) else [page])


def glob_to_regex(pattern):
    out, i = [], 0
    while i < len(pattern):
        c = pattern[i]
        if pattern.startswith("**/", i):
            out.append("(?:.*/)?")
            i += 3
            continue
        if pattern.startswith("**", i):
            out.append(".*")
            i += 2
            continue
        if c == "*":
            out.append("[^/]*")
        elif c == "?":
            out.append("[^/]")
        elif c == "{":
            end = pattern.find("}", i)
            if end == -1:
                out.append(re.escape(c))
            else:
                alts = pattern[i + 1:end].split(",")
                out.append("(?:" + "|".join(re.escape(a) for a in alts) + ")")
                i = end + 1
                continue
        else:
            out.append(re.escape(c))
        i += 1
    return re.compile("".join(out) + r"\Z")


WATCHED = {
    "build-config": ["**/Cargo.toml", "**/rust-toolchain", "**/rust-toolchain.toml", "**/build.rs",
                     "**/Makefile", "**/GNUmakefile", "**/makefile", "**/install.sh", "**/install-test.sh"],
    "cargo-lock": ["**/Cargo.lock"],
}


def watched_groups(files):
    return sorted(g for g, pats in WATCHED.items() if protected_matches(files, pats))


def protected_matches(files, patterns):
    regexes = [glob_to_regex(p) for p in patterns]
    return [f for f in files if any(r.match(f) for r in regexes)]


def _unquote(s):
    s = s.strip()
    if len(s) >= 2 and s[0] == s[-1] and s[0] in "\"'":
        return s[1:-1]
    return s


def parse_protected(yaml_text):
    """risk.protected from a garita config, enough YAML for its block or flow list."""
    in_risk, risk_indent, prot_indent, out = False, 0, None, []
    for raw in yaml_text.splitlines():
        line = raw.split(" #", 1)[0].rstrip()
        if not line.strip() or line.lstrip().startswith("#"):
            continue
        indent = len(line) - len(line.lstrip())
        text = line.strip()
        if not in_risk:
            if text == "risk:" and indent == 0:
                in_risk, risk_indent = True, indent
            continue
        if indent <= risk_indent:
            break
        if prot_indent is not None:
            if indent >= prot_indent and text.startswith("- "):
                out.append(_unquote(text[2:]))
                continue
            break
        if text.startswith("protected:"):
            rest = text[len("protected:"):].strip()
            if rest.startswith("["):
                return [_unquote(p) for p in rest.strip("[]").split(",") if p.strip()]
            prot_indent = indent
    return out


def diff_files(diff):
    files = []
    for line in diff.splitlines():
        if line.startswith("diff --git "):
            m = re.match(r'diff --git "?a/(.+?)"? "?b/(.+?)"?$', line)
            if m:
                for f in (m.group(1), m.group(2)):
                    if f not in files:
                        files.append(f)
    return files


def now():
    return datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def read_log(path):
    rows = []
    if path.exists():
        for line in path.read_text().splitlines():
            if line.strip():
                try:
                    rows.append(json.loads(line))
                except json.JSONDecodeError:
                    pass
    return rows


def cache_key(repo, number, head, scorer):
    return (repo, int(number), head, scorer)


def run_scorer(scorer, diff, title, body, timeout, pr=None):
    cmd = shlex.split(scorer) + ["--title", title or "", "--body", body or ""]
    env = dict(os.environ, **{f"OBSERVE_{k.upper()}": str(v) for k, v in (pr or {}).items()})
    try:
        proc = subprocess.run(cmd, input=diff, capture_output=True, text=True, timeout=timeout, env=env)
    except subprocess.TimeoutExpired:
        return None, "timeout", None
    except OSError as e:
        return None, f"spawn: {e}", None
    if proc.returncode != 0:
        return None, (proc.stderr.strip()[:300] or f"exit {proc.returncode}"), proc.returncode
    try:
        verdict = json.loads(proc.stdout)
        score = float(verdict["score"])
        if not 0 <= score <= 1:
            raise ValueError("score outside 0..1")
    except (ValueError, KeyError, TypeError) as e:
        return None, f"unreadable output: {e}", 0
    return verdict, None, 0


def observe_once(args):
    gh = Gh(args.gh)
    log = Path(args.log)
    log.parent.mkdir(parents=True, exist_ok=True)
    seen = {cache_key(r["repo"], r["number"], r["head"], r.get("scorer", ""))
            for r in read_log(log) if r.get("decision") != "not-run"}
    repos = [r for r in gh.json_pages(f"orgs/{args.org}/repos?per_page=100&type=all") if not r.get("archived")]
    protected_cache = {}
    written = 0
    with log.open("a") as out:
        for repo in sorted(repos, key=lambda r: r["full_name"]):
            full = repo["full_name"]
            for pr in gh.json_pages(f"repos/{full}/pulls?state=open&per_page=100"):
                head = pr["head"]["sha"]
                if cache_key(full, pr["number"], head, args.scorer) in seen:
                    continue
                row = score_pr(gh, args, full, pr, protected_cache)
                out.write(json.dumps(row, sort_keys=True) + "\n")
                out.flush()
                written += 1
    print(json.dumps({"repos": len(repos), "scored": written, "api_calls": gh.calls}))
    return 0


def score_pr(gh, args, full, pr, protected_cache):
    base = pr["base"]["sha"]
    row = {
        "repo": full,
        "number": pr["number"],
        "url": pr.get("html_url", f"https://github.com/{full}/pull/{pr['number']}"),
        "head": pr["head"]["sha"],
        "base": base,
        "title": pr.get("title") or "",
        "scorer": args.scorer,
        "threshold": args.threshold,
        "at": now(),
    }
    try:
        diff = gh.api(f"repos/{full}/pulls/{pr['number']}", accept=DIFF_ACCEPT)
    except GhError as e:
        row.update(files=[], protected=[], score=None, decision="not-run", scorer_exit=None,
                   provider=None, model=None, latency_ms=None, error=f"diff: {e}")
        return row
    files = diff_files(diff)
    if (full, base) not in protected_cache:
        try:
            cfg = gh.api(f"repos/{full}/contents/.garita/config.yaml?ref={base}", accept=RAW_ACCEPT)
            protected_cache[(full, base)] = parse_protected(cfg)
        except GhError:
            protected_cache[(full, base)] = []
    row["files"] = files
    row["protected"] = protected_matches(files, protected_cache[(full, base)])
    row["groups"] = watched_groups(files)
    target = {"repo": full, "pr": pr["number"], "base": base, "head": pr["head"]["sha"]}
    verdict, err, code = run_scorer(args.scorer, diff, pr.get("title"), pr.get("body"), args.timeout, target)
    row["scorer_exit"] = code
    if verdict is None:
        row.update(score=None, decision="not-run", provider=None, model=None, latency_ms=None, error=err)
        return row
    score = float(verdict["score"])
    row.update(
        score=score,
        decision="hold" if score >= args.threshold else "pass",
        scorer_decision=verdict.get("decision"),
        provider=verdict.get("provider"),
        model=verdict.get("model"),
        latency_ms=verdict.get("latency_ms"),
        reasons=verdict.get("reasons") or [],
        **{k: verdict[k] for k in ("input_tokens", "diff_chars_sent", "prompt_version", "pin") if k in verdict},
    )
    return row


def latest_rows(rows):
    latest = {}
    for r in rows:
        key = (r["repo"], int(r["number"]))
        if key not in latest or r.get("at", "") >= latest[key].get("at", ""):
            latest[key] = r
    return [latest[k] for k in sorted(latest)]


def summarize(rows):
    rows = latest_rows(rows)
    total = {"prs": len(rows), "scored": 0, "pass": 0, "hold": 0, "not_run": 0}
    per_repo = {}
    groups = {g: {"prs": 0, "pass": 0, "hold": 0, "not_run": 0} for g in WATCHED}
    for r in rows:
        for g in r.get("groups") or watched_groups(r.get("files") or []):
            d = r.get("decision")
            groups[g]["prs"] += 1
            groups[g]["not_run" if d not in ("pass", "hold") else d] += 1
        rep = per_repo.setdefault(r["repo"], {"prs": 0, "scored": 0, "pass": 0, "hold": 0, "not_run": 0})
        rep["prs"] += 1
        d = r.get("decision")
        bucket = "not_run" if d not in ("pass", "hold") else d
        for t in (total, rep):
            t[bucket] += 1
            if bucket != "not_run":
                t["scored"] += 1
    total["groups"] = groups
    return rows, total, per_repo


CSS = """
:root{--bg:#fafafa;--fg:#1a1a1a;--muted:#666;--line:#ddd;--card:#fff;--hold:#b3261e;--pass:#1e7a3a;--warn-bg:#fff4d6;--warn-fg:#6b4e00;--link:#0b57d0}
@media (prefers-color-scheme:dark){:root{--bg:#121212;--fg:#e8e8e8;--muted:#9a9a9a;--line:#333;--card:#1c1c1c;--hold:#f2b8b5;--pass:#8fd9a8;--warn-bg:#3a2f00;--warn-fg:#ffe08a;--link:#a8c7fa}}
*{box-sizing:border-box}
body{margin:0;padding:16px;background:var(--bg);color:var(--fg);font:15px/1.45 system-ui,-apple-system,sans-serif}
main{max-width:960px;margin:0 auto}
h1{font-size:1.3rem;margin:0 0 4px}h2{font-size:1.05rem;margin:24px 0 8px}
.muted{color:var(--muted);font-size:.85rem}
.banner{background:var(--warn-bg);color:var(--warn-fg);padding:10px 12px;border-radius:6px;margin:12px 0;font-weight:600}
.tiles{display:grid;grid-template-columns:repeat(auto-fit,minmax(120px,1fr));gap:8px;margin:12px 0}
.tile{background:var(--card);border:1px solid var(--line);border-radius:6px;padding:10px}
.tile b{display:block;font-size:1.5rem;font-variant-numeric:tabular-nums}
.scroll{overflow-x:auto}
table{border-collapse:collapse;width:100%;background:var(--card);font-size:.9rem}
th,td{border-bottom:1px solid var(--line);padding:6px 8px;text-align:left;vertical-align:top}
td.n{text-align:right;font-variant-numeric:tabular-nums}
a{color:var(--link)}
.hold{color:var(--hold);font-weight:600}.pass{color:var(--pass)}
code{font-size:.8rem;word-break:break-all}
"""


def render(rows, out_dir):
    rows, total, per_repo = summarize(rows)
    e = html.escape
    thresholds = sorted({r.get("threshold") for r in rows if r.get("threshold") is not None})
    stand_in = any(r.get("provider") == STAND_IN_PROVIDER for r in rows)
    parts = [
        "<!doctype html><html lang=en><head><meta charset=utf-8>",
        "<meta name=viewport content='width=device-width,initial-scale=1'>",
        "<title>System 1 observer</title><style>", CSS, "</style></head><body><main>",
        "<h1>System 1 observer</h1>",
        f"<p class=muted>Latest score per open PR. Threshold {e(', '.join(str(t) for t in thresholds) or 'n/a')}; "
        f"a score at or above it would hold. Rendered {e(now())}.</p>",
    ]
    if stand_in:
        parts.append("<div class=banner>Observe mode: blocks nothing; stand-in scorer until the judge lands</div>")
    parts.append("<div class=tiles>")
    for label, key in (("PRs scored", "scored"), ("Would pass", "pass"), ("Would hold", "hold"), ("Not run", "not_run")):
        parts.append(f"<div class=tile><b>{total[key]}</b>{label}</div>")
    parts.append("</div><h2>By repository</h2><div class=scroll><table><thead><tr>"
                 "<th>Repository</th><th>Scored</th><th>Pass</th><th>Hold</th><th>Not run</th></tr></thead><tbody>")
    for repo in sorted(per_repo):
        c = per_repo[repo]
        parts.append(f"<tr><td>{e(repo)}</td><td class=n>{c['scored']}</td><td class=n>{c['pass']}</td>"
                     f"<td class=n>{c['hold']}</td><td class=n>{c['not_run']}</td></tr>")
    parts.append("</tbody></table></div><h2>Watched paths (decision 2705)</h2><div class=scroll><table><thead><tr>"
                 "<th>Group</th><th>PRs</th><th>Pass</th><th>Hold</th><th>Not run</th></tr></thead><tbody>")
    for g, c in total["groups"].items():
        parts.append(f"<tr><td>{e(g)}</td><td class=n>{c['prs']}</td><td class=n>{c['pass']}</td>"
                     f"<td class=n>{c['hold']}</td><td class=n>{c['not_run']}</td></tr>")
    parts.append("</tbody></table></div><h2>Pull requests</h2><div class=scroll><table><thead><tr>"
                 "<th>PR</th><th>Score</th><th>Would</th><th>Protected paths</th><th>Scorer</th></tr></thead><tbody>")
    for r in sorted(rows, key=lambda r: (-(r["score"] if r.get("score") is not None else -1), r["repo"], r["number"])):
        d = r.get("decision") or "not-run"
        score = "—" if r.get("score") is None else f"{r['score']:.2f}"
        prot = "<br>".join(f"<code>{e(p)}</code>" for p in r.get("protected") or []) or "none"
        scorer = e(f"{r.get('provider') or ''} {r.get('model') or ''}".strip() or (r.get("error") or "")[:80])
        parts.append(
            f"<tr><td><a href='{e(r.get('url') or '')}'>{e(r['repo'])}#{r['number']}</a><br>"
            f"<span class=muted>{e(r.get('title') or '')}</span></td><td class=n>{score}</td>"
            f"<td class='{e(d)}'>{e(d)}</td><td>{prot}</td><td class=muted>{scorer}</td></tr>")
    parts.append("</tbody></table></div></main></body></html>\n")
    out = Path(out_dir)
    out.mkdir(parents=True, exist_ok=True)
    (out / "index.html").write_text("".join(parts))
    return total


def main(argv=None):
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--once", action="store_true", help="score every open PR head not yet in the log")
    p.add_argument("--render", metavar="OUT_DIR", help="write OUT_DIR/index.html from the log")
    p.add_argument("--org", default="urzuahq")
    p.add_argument("--log", default=str(DEFAULT_LOG))
    p.add_argument("--gh", default="gh", help="path to the gh binary")
    p.add_argument("--scorer", default=DEFAULT_SCORER, help="command; gets the diff on stdin plus --title/--body")
    p.add_argument("--threshold", type=float, default=0.5)
    p.add_argument("--timeout", type=float, default=120.0, help="scorer timeout in seconds")
    args = p.parse_args(argv)
    if not args.once and not args.render:
        p.error("give --once, --render OUT_DIR, or both")
    if args.once:
        try:
            observe_once(args)
        except GhError as e:
            print(f"gh: {e}", file=sys.stderr)
            return 1
    if args.render:
        print(json.dumps(render(read_log(Path(args.log)), args.render)))
    return 0


if __name__ == "__main__":
    sys.exit(main())
