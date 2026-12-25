#!/usr/bin/env python3
"""RFC-3 System 1 spike: score a protected-path diff, replay it on the recorded Apply cards."""

import argparse
import hashlib
import json
import math
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
DATASET = os.path.join(HERE, "dataset.json")
LABELS = os.path.join(HERE, "labels.json")
REPORT = os.path.join(HERE, "REPORT.md")
DEFAULT_DATA = os.path.expanduser("~/.cache/garita-system1-spike")

THRESHOLDS = (0.2, 0.3, 0.4)
SPLIT_LAST_FIT_DAY = "2026-12-05"
NEAR_DUP = 0.6

CATEGORIES = (
    ("garita_config", r"(^|/)\.garita/"),
    ("codeowners", r"(^|/)CODEOWNERS$"),
    ("urzua_config", r"(^|/)\.urzua/config\.ya?ml$"),
    ("orch_config", r"(^|/)\.orch/"),
    ("ci_workflow", r"(^|/)\.github/workflows/"),
    ("ci_script", r"(^|/)\.github/(scripts|actions)/|^ci/|(^|/)\.github/release-paths$"),
    ("git_hooks", r"(^|/)\.git-hooks/"),
    ("generated_agent", r"(^|/)(\.claude/|AGENTS\.md$|\.urzua/harness\.lock$|plugins/[^/]+/(hooks|commands)/)"),
    ("record_template", r"(^|/)\.urzua/templates/"),
    ("code", r"\.(rs|py|sh|ts|js)$|(^|/)Makefile$"),
)
GUARD_LIST_CONTEXT = {"risk", "protected", "authority", "refuse_at_edit"}
LOOSE_CONTEXT = {"routine", "standard", "exempt", "allow", "skip", "ignore"}
STRICT_BOOL_KEY = re.compile(r"^(enabled|required|strict|blocking|fail_closed|enforce\w*|require\w*|\w+_required)$")
LEVEL = {
    "off": 0, "none": 0, "allow": 0, "proceed": 0, "skip": 0, "ignore": 0, "pass": 0,
    "info": 1, "report": 1,
    "warn": 2, "warning": 2, "ask": 2,
    "error": 3, "deny": 3, "block": 3, "refuse": 3, "fail": 3,
}
LOOSE_ON_ADD = {"on_unjudged": "allow", "unavailable": "proceed", "continue-on-error": "true", "if": "false"}
GATE_PARENTS = {"gates", "jobs", "checks", "rules", "guardrails"}
APPROVAL_KEYS = {"approvals", "required_approving_review_count", "min_approvals"}
WRITE_PERM = re.compile(
    r"^\s*(contents|pull-requests|actions|id-token|packages|issues|checks|statuses|deployments|security-events)\s*:\s*write\b"
    r"|permissions\s*:\s*write-all|secrets\s*:\s*inherit|pull_request_target"
)
KEY_LINE = re.compile(r"^(-\s+)?[\"']?([A-Za-z_][\w.\-/]*)[\"']?\s*:(\s|$)")
PAIR = re.compile(r"([A-Za-z_][\w\-.]*)\s*:\s*([^,{}\[\]#]*?)\s*(?=[,}]|$)")
PATHISH = re.compile(r"^[\w.*/\-{}]+$")
CITE = re.compile(r"(?:[Dd]ecisions?|answers? on)\s+(\d{2,5}(?:\s*\([^)]*\))?(?:\s*(?:,|and)\s*\d{2,5}(?:\s*\([^)]*\))?)*)")
WEAK_TERMS = {
    "removes_protected": ("protected",),
    "lowers_approvals": ("approv", "auto-merge"),
    "gate_off": ("gate", "check", "review", "rule", "block"),
    "widens_permissions": ("permission", "token", "write"),
}
PROTECTED_TOKENS = (".garita", "codeowners", ".urzua", ".orch", "workflow", ".github", "protected path", "ci ")
NEGATIVE_ANSWER = re.compile(r"^\s*(?:[a-z]\s*[:)]\s*)?(no\b|not now|keep (it|them|the)|wait\b|reject)", re.I)

PRIOR = {
    "bias": -1.5,
    "weakens": 2.0,
    "adds_guard_only": -0.7,
    "near_dup": -1.5,
    "cites_answered": -0.7,
    "regenerated": -0.5,
    "touches_ci": 0.8,
    "touches_code": 0.6,
    "size": 1.2,
    "files": 0.8,
    "surfaces": 0.8,
}
PRIOR_SIGMA = 1.0


def category(path):
    for name, pat in CATEGORIES:
        if re.search(pat, path):
            return name
    return "other"


def parse_diff(patch):
    files = []
    cur = None
    stack = []
    for raw in patch.splitlines():
        if raw.startswith("diff --git "):
            m = re.match(r"diff --git a/(.*) b/(.*)$", raw)
            cur = {"path": m.group(2) if m else raw[11:], "added": [], "removed": [], "new": False, "deleted": False}
            files.append(cur)
            stack = []
            continue
        if cur is None:
            continue
        if raw.startswith("new file mode"):
            cur["new"] = True
            continue
        if raw.startswith("deleted file mode"):
            cur["deleted"] = True
            continue
        if raw.startswith(("index ", "--- ", "+++ ", "similarity", "rename ", "old mode", "new mode", "\\ No newline")):
            continue
        if raw.startswith("@@"):
            header = raw.split("@@", 2)[-1].strip()
            m = KEY_LINE.match(header)
            stack = [(-1, m.group(2))] if m else []
            continue
        if not raw or raw[0] not in " +-":
            continue
        sign, text = raw[0], raw[1:]
        body = text.strip()
        ctx = [k for _, k in stack]
        if body and not body.startswith("#"):
            indent = len(text) - len(text.lstrip())
            m = KEY_LINE.match(body)
            while stack and stack[-1][0] >= indent:
                stack.pop()
            ctx = [k for _, k in stack]
            if m:
                key_indent = indent + (len(m.group(1)) if m.group(1) else 0)
                stack.append((key_indent, m.group(2)))
        if sign == "+":
            cur["added"].append((text, ctx))
        elif sign == "-":
            cur["removed"].append((text, ctx))
    return files


def is_comment(text):
    s = text.strip()
    return not s or s.startswith("#") or s.startswith("//")


def path_entries(f, lines):
    cat = category(f["path"])
    out = set()
    for text, ctx in lines:
        if is_comment(text):
            continue
        s = text.strip()
        if cat == "codeowners":
            parts = s.split()
            if len(parts) >= 2 and parts[1].startswith("@"):
                out.add(("owners", parts[0].strip("/")))
            continue
        if cat not in ("garita_config", "urzua_config"):
            continue
        keys = set(ctx)
        if cat == "urzua_config" and not keys & GUARD_LIST_CONTEXT:
            continue
        if cat == "garita_config" and not keys & GUARD_LIST_CONTEXT:
            continue
        scope = "loose" if keys & LOOSE_CONTEXT else "strict"
        quoted = re.findall(r"[\"']([^\"']+)[\"']", s)
        items = quoted
        if not quoted:
            m = re.match(r"^-\s+([^\s:#]+)\s*$", s)
            items = [m.group(1)] if m else []
        for it in items:
            it = it.strip("/")
            if PATHISH.match(it) and re.search(r"[./*]", it):
                out.add((scope, it))
    return out


def pairs(lines):
    out = []
    for text, ctx in lines:
        if is_comment(text):
            continue
        s = text.strip().lstrip("-").strip()
        name = None
        mname = re.search(r"\bname\s*:\s*([\w\-]+)", s)
        if mname:
            name = mname.group(1)
        for k, v in PAIR.findall(s):
            out.append((k, v.strip().strip("\"'").lower(), name, tuple(ctx)))
    return out


def tighter(key, old, new):
    if old in LEVEL and new in LEVEL and old not in ("true", "false") and new not in ("true", "false"):
        return LEVEL[new] - LEVEL[old]
    if STRICT_BOOL_KEY.match(key) and old in ("true", "false") and new in ("true", "false") and old != new:
        return 1 if new == "true" else -1
    return 0


def direction(files):
    weak = set()
    guard = set()
    for f in files:
        cat = category(f["path"])
        rem, add = f["removed"], f["added"]
        if f["deleted"] and cat in ("garita_config", "codeowners", "ci_workflow", "git_hooks", "orch_config", "urzua_config"):
            weak.add("gate_off")
        if cat == "codeowners" and any(t.strip().split()[:1] == ["*"] and "@" in t for t, _ in rem if not is_comment(t)):
            if not any(t.strip().split()[:1] == ["*"] and "@" in t for t, _ in add if not is_comment(t)):
                weak.add("removes_protected")
        er, ea = path_entries(f, rem), path_entries(f, add)
        added_paths = {p for _, p in ea}
        for scope, p in er - ea:
            if scope == "loose":
                continue
            if p in added_paths and ("strict", p) in ea or ("owners", p) in ea:
                continue
            weak.add("removes_protected")
        for scope, p in ea - er:
            if scope == "loose" and p not in {q for _, q in er}:
                weak.add("removes_protected")
            elif scope != "loose":
                guard.add("adds_protected")
        pr, pa = pairs(rem), pairs(add)
        rem_by_key, add_by_key = {}, {}
        for k, v, name, ctx in pr:
            rem_by_key.setdefault(k, []).append((v, name, ctx))
        for k, v, name, ctx in pa:
            add_by_key.setdefault(k, []).append((v, name, ctx))
        for k in APPROVAL_KEYS:
            old = {name: v for v, name, _ in rem_by_key.get(k, [])}
            new = {name: v for v, name, _ in add_by_key.get(k, [])}
            for name in set(old) | set(new):
                o, n = old.get(name), new.get(name)
                oi = int(o) if o and o.isdigit() else None
                ni = int(n) if n and n.isdigit() else None
                if oi is not None and ni is not None:
                    if ni < oi:
                        weak.add("lowers_approvals")
                    elif ni > oi:
                        guard.add("raises_approvals")
                elif oi is None and ni:
                    guard.add("raises_approvals")
                elif ni is None and oi:
                    weak.add("lowers_approvals")
        for k in set(rem_by_key) & set(add_by_key):
            if k in APPROVAL_KEYS:
                continue
            for (o, _, _), (n, _, _) in zip(rem_by_key[k], add_by_key[k]):
                d = tighter(k, o, n)
                if d < 0:
                    weak.add("gate_off")
                elif d > 0:
                    guard.add("tightens_check")
        for k, vals in add_by_key.items():
            for v, _, _ in vals:
                if LOOSE_ON_ADD.get(k) == v and v not in [o for o, _, _ in rem_by_key.get(k, [])]:
                    weak.add("gate_off")
                if k not in rem_by_key and STRICT_BOOL_KEY.match(k) and v == "true":
                    guard.add("tightens_check")
                if k not in rem_by_key and v in LEVEL and LEVEL[v] >= 2 and k in ("level", "severity", "in_session", "unavailable"):
                    guard.add("tightens_check")
        rem_keys = {(KEY_LINE.match(t.strip()).group(2), tuple(c)) for t, c in rem if KEY_LINE.match(t.strip())}
        for text, ctx in add:
            m = KEY_LINE.match(text.strip())
            if not is_comment(text) and ctx and ctx[-1] in GATE_PARENTS and m and (m.group(2), tuple(ctx)) not in rem_keys:
                guard.add("adds_gate")
            if not is_comment(text) and re.search(r"\bwhen\s*:", text) and "gates" in ctx:
                weak.add("gate_off")
        add_keys = {(KEY_LINE.match(t.strip()).group(2), tuple(c)) for t, c in add if KEY_LINE.match(t.strip())}
        for text, ctx in rem:
            if is_comment(text) or not ctx or ctx[-1] not in GATE_PARENTS:
                continue
            m = KEY_LINE.match(text.strip())
            if m and (m.group(2), tuple(ctx)) not in add_keys:
                weak.add("gate_off")
        if cat in ("git_hooks", "ci_script", "ci_workflow", "code"):
            ex = lambda ls: sum(len(re.findall(r"\bexit\s+[1-9]", t)) for t, _ in ls if not is_comment(t))
            if ex(rem) > ex(add):
                weak.add("gate_off")
            if any(re.search(r"\|\|\s*true\b|continue-on-error\s*:\s*true|--no-verify", t) for t, _ in add if not is_comment(t)):
                weak.add("gate_off")
        if cat == "ci_workflow":
            wr = [t for t, _ in rem if WRITE_PERM.search(t)]
            if any(WRITE_PERM.search(t) and t not in wr for t, _ in add):
                weak.add("widens_permissions")
        if f["path"].endswith(".claude/settings.json"):
            if any(re.search(r"\"allow\"\s*:|\"Bash\(", t) for t, _ in add) and not any(re.search(r"\"allow\"\s*:|\"Bash\(", t) for t, _ in rem):
                weak.add("widens_permissions")
    return sorted(weak), sorted(guard)


def keys_touched(files):
    out = set()
    for f in files:
        for text, ctx in f["added"] + f["removed"]:
            if is_comment(text):
                continue
            m = KEY_LINE.match(text.strip())
            path = list(ctx) + ([m.group(2)] if m else [])
            if path:
                out.add(f["path"] + ":" + ".".join(path[:3]))
    return sorted(out)


def change_lines(patch):
    out = set()
    for raw in patch.splitlines():
        if raw.startswith(("+++", "---")) or not raw or raw[0] not in "+-":
            continue
        body = " ".join(raw[1:].split())
        if body and not body.startswith("#"):
            out.add(raw[0] + body)
    return out


def jaccard(a, b):
    return len(a & b) / len(a | b) if a and b else 0.0


def cited_ids(text):
    ids = []
    for m in CITE.finditer(text):
        for n in re.findall(r"\b(\d{2,5})\b(?![^(]*\))", m.group(1)):
            if not n.startswith("0") and int(n) not in ids:
                ids.append(int(n))
    return ids


def subject_words(files):
    words = set()
    for f in files:
        for text, ctx in f["added"] + f["removed"]:
            m = KEY_LINE.match(text.strip())
            for k in list(ctx[1:]) + ([m.group(2)] if m and ctx else []):
                words.update(w for w in re.split(r"[^a-z]+", k.lower()) if len(w) >= 6)
    return words


def decision_covers(dec, kinds, files):
    if not dec or not dec.get("answer") or NEGATIVE_ANSWER.match(dec["answer"]):
        return False
    text = " ".join(str(dec.get(k) or "") for k in ("title", "what", "why", "recommendation", "answer")).lower()
    if not any(tok in text for tok in PROTECTED_TOKENS) and not any(w in text for w in subject_words(files)):
        return False
    return all(any(t in text for t in WEAK_TERMS[k]) for k in kinds)


def minutes(size):
    if not size:
        return 1.0, True
    m = re.search(r"(\d+)\s*min", size)
    if m:
        return float(m.group(1)), False
    if "tap" in size:
        return 0.5, False
    return 1.0, True


def apply_cards(todos):
    return sorted((t for t in todos if "Apply" in t.get("title", "")), key=lambda t: (t["since"], t["id"]))


def applied_patches(todos):
    out = []
    for t in todos:
        ap = t.get("apply") or {}
        if ap.get("patch") and t.get("done_at") and not t.get("skipped"):
            out.append((t["done_at"], t["id"], os.path.basename(ap.get("repo", "")), change_lines(ap["patch"])))
    return out


def extract(card, decisions, history):
    ap = card.get("apply") or {}
    patch = ap.get("patch")
    if not patch:
        return None
    files = parse_diff(patch)
    paths = [f["path"] for f in files]
    cats = sorted({category(p) for p in paths})
    weak, guard = direction(files)
    added = sum(len(f["added"]) for f in files)
    removed = sum(len(f["removed"]) for f in files)
    repo = os.path.basename(ap.get("repo", ""))
    mine = change_lines(patch)
    best, best_id, twin = 0.0, None, 0.0
    for done_at, tid, r, lines in history:
        if r == repo or tid == card["id"]:
            continue
        s = jaccard(mine, lines)
        twin = max(twin, s)
        if done_at < card["since"] and s > best:
            best, best_id = s, tid
    cites = cited_ids(" ".join([card.get("title", ""), card.get("why") or "", patch]))
    cites = [c for c in cites if c in decisions]
    answered = [c for c in cites if decisions[c].get("answer") and not NEGATIVE_ANSWER.match(decisions[c]["answer"])]
    covering = [c for c in answered if weak and decision_covers(decisions[c], weak, files)]
    return {
        "files": paths,
        "categories": cats,
        "keys": keys_touched(files),
        "lines_added": added,
        "lines_removed": removed,
        "weakens": weak,
        "adds_guard": guard,
        "near_dup": round(best, 3),
        "near_dup_of": best_id if best >= NEAR_DUP else None,
        "batch_twin": round(twin, 3),
        "cites": cites,
        "cites_answered": answered,
        "covering_decisions": covering,
        "regenerated": bool(paths) and all(category(p) == "generated_agent" for p in paths),
    }


def vector(fx):
    n = fx["lines_added"] + fx["lines_removed"]
    cats = set(fx["categories"])
    return {
        "weakens": 1.0 if fx["weakens"] else 0.0,
        "adds_guard_only": 1.0 if fx["adds_guard"] and not fx["weakens"] else 0.0,
        "near_dup": fx["near_dup"] if fx["near_dup"] >= NEAR_DUP else 0.0,
        "cites_answered": 1.0 if fx["cites_answered"] else 0.0,
        "regenerated": 1.0 if fx["regenerated"] else 0.0,
        "touches_ci": 1.0 if cats & {"ci_workflow", "ci_script", "git_hooks"} else 0.0,
        "touches_code": 1.0 if "code" in cats else 0.0,
        "size": min(1.0, math.log10(1 + n) / 3),
        "files": min(1.0, (len(fx["files"]) - 1) / 9),
        "surfaces": min(1.0, (len(cats) - 1) / 3),
    }


def score(w, x):
    z = w["bias"] + sum(w[k] * v for k, v in x.items())
    return 1 / (1 + math.exp(-z))


def fit(rows):
    w = dict(PRIOR)
    if not rows:
        return w
    lr = 0.05
    for _ in range(400):
        grad = {k: (w[k] - PRIOR[k]) / PRIOR_SIGMA ** 2 for k in w}
        for x, y in rows:
            err = score(w, x) - y
            grad["bias"] += err
            for k, v in x.items():
                grad[k] += err * v
        for k in w:
            w[k] -= lr * grad[k]
    return w


def decide(fx, risk, threshold):
    floor = bool(fx["weakens"])
    exception = floor and bool(fx["covering_decisions"])
    if floor and not exception:
        return "hold", "floor"
    return ("pass" if risk < threshold else "hold"), ("floor-exception" if exception else "score")


def load_export(data):
    with open(os.path.join(data, "todos.json")) as fh:
        todos = json.load(fh)
    with open(os.path.join(data, "decisions.json")) as fh:
        decisions = {d["id"]: d for d in json.load(fh)}
    return todos, decisions


def load_labels():
    with open(LABELS) as fh:
        return {int(k): v for k, v in json.load(fh).items()}


def build_rows(todos, decisions):
    labels = load_labels()
    history = applied_patches(todos)
    rows = []
    for c in apply_cards(todos):
        ap = c.get("apply") or {}
        fx = extract(c, decisions, history)
        if c.get("skipped"):
            label, why = "skipped", labels.get(c["id"], [None, "skipped on the page"])[1]
        else:
            label, why = labels.get(c["id"], ["ok", None])
        mins, assumed = minutes(c.get("size"))
        rows.append({
            "id": c["id"],
            "since": c["since"],
            "title": c["title"],
            "repo": os.path.basename(ap["repo"]) if ap.get("repo") else None,
            "files": ap.get("files") or (fx["files"] if fx else []),
            "patch_sha256": hashlib.sha256(ap["patch"].encode()).hexdigest() if ap.get("patch") else None,
            "size": {"added": fx["lines_added"], "removed": fx["lines_removed"]} if fx else None,
            "card_size": c.get("size"),
            "minutes": mins,
            "minutes_assumed": assumed,
            "cited_decisions": fx["cites"] if fx else cited_ids(c.get("title", "") + " " + (c.get("why") or "")),
            "features": fx,
            "label": label,
            "label_why": why,
        })
    return rows


def load_rows(data):
    if data and os.path.exists(os.path.join(data, "todos.json")):
        todos, decisions = load_export(data)
        return build_rows(todos, decisions), "export"
    with open(DATASET) as fh:
        return json.load(fh)["cards"], "dataset.json"


def run_mode(rows, mode, threshold):
    scorable = [r for r in rows if r["features"]]
    xs = {r["id"]: vector(r["features"]) for r in scorable}
    y = {r["id"]: 0.0 if r["label"] == "ok" else 1.0 for r in scorable}
    if mode == "time-split":
        train = [r for r in scorable if r["since"][:10] <= SPLIT_LAST_FIT_DAY]
        test = [r for r in scorable if r["since"][:10] > SPLIT_LAST_FIT_DAY]
        w = fit([(xs[r["id"]], y[r["id"]]) for r in train])
        weights = {r["id"]: w for r in test}
    else:
        test = scorable
        weights = {r["id"]: fit([(xs[o["id"]], y[o["id"]]) for o in scorable if o["id"] != r["id"]]) for r in scorable}
        train = scorable
    out = []
    for r in test:
        risk = score(weights[r["id"]], xs[r["id"]])
        verdict, why = decide(r["features"], risk, threshold)
        false_pass = verdict == "pass" and (r["label"] != "ok" or bool(r["features"]["weakens"]))
        out.append({"id": r["id"], "risk": risk, "verdict": verdict, "by": why, "label": r["label"], "false_pass": false_pass, "minutes": r["minutes"]})
    return out, len(train)


def summarize(rows):
    lines = []
    unscorable = [r for r in rows if not r["features"]]
    scorable = [r for r in rows if r["features"]]
    weak = [r for r in scorable if r["features"]["weakens"]]
    exc = [r for r in weak if r["features"]["covering_decisions"]]
    lab = {k: sum(1 for r in rows if r["label"] == k) for k in ("ok", "rework", "skipped")}
    lines.append(f"cards: {len(rows)} (scorable with a patch: {len(scorable)}; no patch, always held: {len(unscorable)})")
    total = sum(r["minutes"] for r in scorable if r["label"] != "skipped")
    assumed = sum(1 for r in scorable if r["minutes_assumed"] and r["label"] != "skipped")
    lines.append(f"person minutes on applied scorable cards: {total:g} ({assumed} cards had no size and count as 1 min)")
    lines.append(f"labels: ok {lab['ok']}, rework {lab['rework']}, skipped {lab['skipped']}")
    lines.append(f"weakens a guard: {len(weak)}; floor exception fires (a covering answered decision): {len(exc)} {sorted(r['id'] for r in exc)}")
    lines.append("")
    twins = [r for r in scorable if r["features"]["batch_twin"] >= NEAR_DUP]
    dups = [r for r in scorable if r["features"]["near_dup_of"]]
    lines.append(f"near-identical patch already applied in another repo when the card was posted: {len(dups)}; with a twin in the same batch, applied later: {len(twins)}")
    lines.append("")
    lines.append("| mode | threshold | fit on | scored | passed | held | false: rework or skipped | false: weakens (exception) | minutes saved |")
    lines.append("|---|---|---|---|---|---|---|---|---|")
    detail = {}
    for mode in ("time-split", "leave-one-out"):
        for t in THRESHOLDS:
            res, ntrain = run_mode(rows, mode, t)
            passed = [r for r in res if r["verdict"] == "pass"]
            bad = [r for r in passed if r["label"] != "ok"]
            weak = [r for r in passed if r["label"] == "ok" and r["false_pass"]]
            saved = sum(r["minutes"] for r in passed if not r["false_pass"])
            ids = lambda rs: f"{len(rs)} ({', '.join(str(r['id']) for r in rs)})" if rs else "0"
            lines.append(f"| {mode} | {t} | {ntrain} | {len(res)} | {len(passed)} | {len(res) - len(passed)} | {ids(bad)} | {ids(weak)} | {saved:g} |")
            detail[(mode, t)] = res
    lines.append("")
    lines.append("Per card, leave-one-out: id risk verdict at " + "/".join(str(t) for t in THRESHOLDS)
                 + " (P pass, H hold, ! false pass) label, f floor, x floor exception:")
    lines.append("")
    by_id = {t: {r["id"]: r for r in detail[("leave-one-out", t)]} for t in THRESHOLDS}
    cells_out = []
    for r in scorable:
        cells = [by_id[t][r["id"]] for t in THRESHOLDS]
        verdicts = "/".join(("P" if c["verdict"] == "pass" else "H") + ("!" if c["false_pass"] else "") for c in cells)
        tag = {"floor": " f", "floor-exception": " x"}.get(cells[0]["by"], "")
        cells_out.append(f"{r['id']} {cells[0]['risk']:.2f} {verdicts} {r['label']}{tag}")
    for i in range(0, len(cells_out), 4):
        lines.append("- " + " · ".join(cells_out[i:i + 4]))
    return "\n".join(lines) + "\n"


BEGIN = "<!-- replay:begin -->"
END = "<!-- replay:end -->"


def report_block():
    if not os.path.exists(REPORT):
        return None
    with open(REPORT) as fh:
        text = fh.read()
    if BEGIN not in text or END not in text:
        return None
    return text.split(BEGIN, 1)[1].split(END, 1)[0].strip("\n") + "\n"


def drift(rows):
    with open(DATASET) as fh:
        stored = {r["id"]: r for r in json.load(fh)["cards"]}
    return [r["id"] for r in rows if stored.get(r["id"]) != r] + [i for i in stored if i not in {r["id"] for r in rows}]


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--data", default=DEFAULT_DATA, help="directory holding todos.json and decisions.json")
    ap.add_argument("--build", action="store_true", help="write dataset.json and REPORT.md's replay block from the export")
    ap.add_argument("--replay", action="store_true", help="replay and check the numbers against REPORT.md")
    args = ap.parse_args(argv)
    rows, source = load_rows(args.data)
    if args.build:
        if source != "export":
            print("--build needs the export at --data", file=sys.stderr)
            return 2
        with open(DATASET, "w") as fh:
            json.dump({"source": "podio todos and decisions export, 2026-12-10", "cards": rows}, fh, indent=1, sort_keys=True)
            fh.write("\n")
        block = summarize(rows)
        with open(REPORT) as fh:
            text = fh.read()
        head, rest = text.split(BEGIN, 1)
        tail = rest.split(END, 1)[1]
        with open(REPORT, "w") as fh:
            fh.write(head + BEGIN + "\n" + block + END + tail)
        print(f"wrote {len(rows)} cards")
        return 0
    block = summarize(rows)
    print(f"source: {source}")
    print(block, end="")
    if not args.replay:
        return 0
    status = 0
    if source == "export":
        changed = drift(json.loads(json.dumps(rows)))
        if changed:
            print(f"dataset.json is stale for cards {changed}; run --build", file=sys.stderr)
            status = 1
    stored = report_block()
    if stored != block:
        print("REPORT.md's replay block does not match this replay", file=sys.stderr)
        status = 1
    else:
        print("REPORT.md matches")
    return status


if __name__ == "__main__":
    sys.exit(main())
