#!/usr/bin/env bash
# A review that is submitted, dismissed or edited must reach the garita/needs-person poster
# (RFC-11 §6): the relay listens to it, the relay's completion starts the poster, and the poster's
# own first step finds the pull request from the relay run's head commit. Runs that step with a
# planted gh. Each planted break of the chain must be caught.
set -uo pipefail

dir="$(cd "$(dirname "$0")/../workflows" && pwd)"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

cat >"$tmp/chain.py" <<'EOF'
import json, os, subprocess, sys, tempfile
import yaml

relay, poster = (yaml.safe_load(open(p)) for p in sys.argv[1:3])
on = lambda w: w.get("on", w.get(True))  # YAML 1.1 reads the key `on` as true


def need(ok, why):
    if not ok:
        sys.exit(why)


need(set(on(relay)["pull_request_review"]["types"]) == {"submitted", "dismissed", "edited"},
     "the relay does not listen to every review event")
need("if" not in next(iter(relay["jobs"].values())), "the relay skips some reviews")
need(relay["permissions"] == {}, "the relay runs the pull request's copy, so it may hold no permission")
started = on(poster)["workflow_run"]
need(started["workflows"] == [relay["name"]], "the relay's completion does not start the poster")
need(started["types"] == ["completed"], "the poster does not wait for the relay to complete")

step = next(s for s in poster["jobs"]["prs"]["steps"] if s.get("id") == "find")
need(step["env"]["RUN_SHA"] == "${{ github.event.workflow_run.head_sha }}",
     "the poster does not take the relay run's head commit")

PULLS = [
    {"number": 7, "state": "open", "base": {"ref": "main"}},
    {"number": 8, "state": "open", "base": {"ref": "other"}},
    {"number": 9, "state": "closed", "base": {"ref": "main"}},
]


def found(event):
    with tempfile.TemporaryDirectory() as d:
        with open(d + "/gh", "w") as f:
            f.write('#!/usr/bin/env bash\n'
                    '[ "$1 $2" = "api repos/o/r/commits/abc123/pulls" ] && [ "$3" = --jq ] || exit 9\n'
                    "jq -c \"$4\" <<<'" + json.dumps(PULLS) + "'\n")
        os.chmod(d + "/gh", 0o755)
        env = {"PATH": d + ":" + os.environ["PATH"], "EVENT": event, "PR": "3", "RUN_SHA": "abc123",
               "REPO": "o/r", "GITHUB_OUTPUT": d + "/out"}
        r = subprocess.run(["bash", "-c", step["run"]], env=env, capture_output=True, text=True)
        need(r.returncode == 0, "the find step failed: " + r.stderr + r.stdout)
        return open(d + "/out").read().strip()


need(found("workflow_run") == "prs=[7]",
     "a review does not judge exactly the open pull requests into main at its head")
need(found("pull_request_target") == "prs=[3]", "a push to a pull request does not judge it")

post = poster["jobs"]["post"]
need(post["needs"] == ["prs", "build"] and "if" not in post, "the poster may skip what it found")
judge = next(s for s in post["steps"] if s.get("name") == "judge and post")
need('needs-person --pr "$PR" --target refs/remotes/origin/main' in judge["run"],
     "the judge step does not take the target from its own flag")
EOF

fail=0
# expect NAME WANT_EXIT RELAY POSTER
expect() {
  local out rc=0
  out="$(python3 "$tmp/chain.py" "$3" "$4" 2>&1)" || rc=$?
  if [ "$rc" -ne "$2" ]; then
    echo "::error::$1: wanted exit $2, got $rc: $out"
    fail=1
  else
    echo "ok: $1${out:+ ($out)}"
  fi
}

# broken NAME FILE SED: the chain with one file edited must fail, and the edit must have applied.
broken() {
  local copy="$tmp/$2"
  sed -E "$3" "$dir/$2" >"$copy"
  if cmp -s "$copy" "$dir/$2"; then
    echo "::error::$1: the planted edit changed nothing"
    fail=1
    return
  fi
  if [ "$2" = "$relay" ]; then expect "$1" 1 "$copy" "$dir/$poster"; else expect "$1" 1 "$dir/$relay" "$copy"; fi
}

relay=needs-person-relay.yml
poster=needs-person.yml
expect "a review reaches the poster" 0 "$dir/$relay" "$dir/$poster"
broken "an edited review is dropped" "$relay" 's/, edited\]/]/'
broken "a dismissed review is dropped" "$relay" 's/ dismissed,//'
broken "the relay is renamed" "$relay" 's/^name: .*/name: other/'
broken "the poster stops listening" "$poster" 's/workflows: \[needs-person review relay\]/workflows: [ci]/'
broken "the poster judges pull requests into other branches" "$poster" 's/ and \.base\.ref == "main"//'
broken "the poster judges closed pull requests" "$poster" 's/\.state == "open" and //'
broken "the poster reads another commit" "$poster" 's/github\.event\.workflow_run\.head_sha \}\}$/github.sha }}/'

exit "$fail"
