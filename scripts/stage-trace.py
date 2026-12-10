"""usage: stage-trace.py REPORT REPO TRACE

Turns one garita run report, and the receipt it names under REPO, into a trace of
specs/stages/GaritaStages.tla for `everystate conform` (RFC-15 §3). Writes the trace to TRACE as
JSON Lines. Prints two lines on stdout: the model's size, `NChecks NStages`, and a TLA+ predicate
that fixes the run's configuration, which conform's initial state conjoins with `Init`. The
advisory checks and `budgets.stages` come from REPO/.garita/config.yaml, read in the block layout
scripts/stage-conform.sh writes; `run` is the worst finding the report gives no listed check.
"""

import json
import os
import re
import sys

STOPPED = ("stage-blocked", "stage-budget-skipped")
SEVERITY = {"info": "none", "warning": "warning", "error": "error"}
RANK = ["none", "warning", "error"]


def main(report_path, root, trace_path):
    with open(report_path) as f:
        report = json.load(f)

    names = [c["name"] for c in report["checks"]]
    risk = report.get("risk") or {}
    required_entries = risk.get("required") or []
    names += [r["check"] for r in required_entries if r["check"] not in names]
    index = {name: i + 1 for i, name in enumerate(names)}
    n_checks = max(len(names), 1)

    stages = report.get("stages")
    stage_names = [s["name"] for s in stages] if stages else [None]
    n_stages = len(stage_names)
    stage_index = {name: i + 1 for i, name in enumerate(stage_names)}

    stage_of = [0] * n_checks
    final = ["absent"] * n_checks
    for entry in report["checks"]:
        i = index[entry["name"]] - 1
        stage_of[i] = stage_index[entry.get("stage")] if stages else 1
        final[i] = status_of(entry, report["findings"])

    advisory_names, budget_skip = config_of(root)
    advisory = sorted(index[n] for n in advisory_names if n in index)
    listed = {c["name"] for c in report["checks"]}
    run = max(
        (
            SEVERITY[f["severity"]]
            for f in report["findings"]
            if f.get("check") not in listed
        ),
        key=RANK.index,
        default="none",
    )

    required = sorted(index[r["check"]] for r in required_entries)
    met_by = sorted(index[r["check"]] for r in required_entries if r.get("met_by"))
    met = risk.get("met")
    met = "null" if met is None else ("true" if met else "false")

    check = ["pending" if s else "absent" for s in stage_of]
    stage = ["pending"] * n_stages
    trace = [
        {
            "state": {
                "stageOf": stage_of,
                "required": required,
                "enforced": risk.get("enforced") is True,
                "advisory": advisory,
                "budgetSkip": budget_skip,
                "run": run,
                "check": list(check),
                "stage": list(stage),
                "stop": "none",
                "metBy": [],
                "status": "running",
                "next": {"kind": "none", "checks": []},
                "receipt": "none",
                "met": "null",
            }
        }
    ]

    verdict = {
        "status": report["status"],
        "next": next_of(report.get("next_action_argv"), index),
        "receipt": receipt_of(report.get("receipt"), root),
        "met": met,
        "metBy": met_by,
    }

    if not report["checks"] and report["status"] == "not-run":
        trace.append({"action": "Abort", "state": verdict})
    else:
        budget_stopped = False
        for s in range(1, n_stages + 1):
            members = [i for i in range(n_checks) if stage_of[i] == s]
            entry = stages[s - 1] if stages else None
            word = entry["status"] if entry else ("run" if members else "empty")
            if word == "empty":
                stage[s - 1] = "empty"
                trace.append(step("PassOver", s, check, stage))
                continue
            if word == "skipped":
                if entry.get("skipped_by") == "stage-budget" and not budget_stopped:
                    budget_stopped = True
                    trace.append({"action": "BudgetStop", "params": [s]})
                action = "SkipStage"
            else:
                action = "RunStage"
            for i in members:
                check[i] = final[i]
            if entry:
                stage[s - 1] = word
            trace.append(step(action, s, check, stage if entry else None))
        trace.append({"action": "Decide", "state": verdict})

    with open(trace_path, "w") as f:
        for line in trace:
            f.write(json.dumps(line) + "\n")
    print(n_checks, n_stages)
    print(
        f"stageOf = <<{', '.join(map(str, stage_of))}>>"
        f" /\\ required = {{{', '.join(map(str, required))}}}"
        f" /\\ enforced = {'TRUE' if risk.get('enforced') is True else 'FALSE'}"
        f" /\\ advisory = {{{', '.join(map(str, advisory))}}}"
        f" /\\ budgetSkip = {'TRUE' if budget_skip else 'FALSE'}"
        f' /\\ run = "{run}"'
    )


def config_of(root):
    advisory = []
    budget_skip = False
    in_checks = False
    name = None
    with open(os.path.join(root, ".garita", "config.yaml")) as f:
        for line in f:
            line = line.rstrip("\n")
            if re.match(r"budgets:.*\bstages:\s*skip\b", line):
                budget_skip = True
            if re.match(r"\S", line):
                in_checks = line == "checks:"
                continue
            heading = re.fullmatch(r"  ([^\s:]+):", line)
            if in_checks and heading:
                name = heading.group(1)
            elif in_checks and name and re.fullmatch(r"    advisory:\s*true", line):
                advisory.append(name)
    return advisory, budget_skip


def status_of(entry, findings):
    if entry["status"] != "skipped":
        return entry["status"]
    for f in findings:
        if f.get("check") == entry["name"] and f["rule"] in STOPPED:
            return f["rule"]
    return "skipped"


def step(action, s, check, stage):
    state = {"check": list(check)}
    if stage is not None:
        state["stage"] = list(stage)
    return {"action": action, "params": [s], "state": state}


def next_of(argv, index):
    if argv is None:
        return {"kind": "none", "checks": []}
    if argv[1:] in (["doctor"], ["describe"]):
        return {"kind": argv[1], "checks": []}
    if argv[1] != "run":
        raise SystemExit(f"stage-trace.py: next_action is neither a run nor doctor: {argv}")
    words = argv[2:]
    named = []
    i = 0
    while i < len(words):
        if words[i] == "--trigger":
            i += 2
            continue
        if words[i] == "--files":
            break
        named.append(index[words[i]])
        i += 1
    if not named:
        return {"kind": "trigger", "checks": []}
    return {"kind": "checks", "checks": sorted(named)}


def receipt_of(path, root):
    if path is None:
        return "unwritten"
    with open(os.path.join(root, path)) as f:
        return json.load(f)["result"]


if __name__ == "__main__":
    if len(sys.argv) != 4:
        raise SystemExit(__doc__)
    main(sys.argv[1], sys.argv[2], sys.argv[3])
