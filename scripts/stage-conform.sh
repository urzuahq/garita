#!/usr/bin/env bash
# usage: scripts/stage-conform.sh [GARITA]
# Checks specs/stages/GaritaStages.tla and garita's real run reports against it (RFC-15). First
# model-checks the spec with its own configuration. Then runs GARITA (default: the debug build) in
# one fixture repository per scenario, turns each run report into a trace with
# scripts/stage-trace.py and requires `everystate conform` to accept it, and requires conform to
# reject hand-edited reports that each break one property. Needs everystate and python3.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
spec="$root/specs/stages/GaritaStages.tla"
garita="${1:-$root/rust/target/debug/garita}"

if [ ! -f "$garita" ] || [ ! -x "$garita" ]; then
  echo "stage-conform.sh: no garita binary at $garita; build it with cargo build first" >&2
  exit 2
fi
garita="$(realpath "$garita")"
if ! command -v everystate > /dev/null; then
  echo "stage-conform.sh: everystate is not on PATH" >&2
  exit 2
fi

work="$(mktemp -d)"
trap 'chmod -R u+w "$work" 2> /dev/null; rm -rf "$work"' EXIT
failures=0

if everystate -workers auto "$spec" > "$work/model.out" 2>&1; then
  echo "ok      model check: $(grep -m1 -o '[0-9,]* distinct states found' "$work/model.out")"
else
  echo "FAIL    model check of $spec" >&2
  cat "$work/model.out" >&2
  exit 1
fi

# Commits everything in the repository at DIR with MESSAGE.
commit() {
  git -C "$1" add -A
  git -C "$1" -c user.name=fixture -c user.email=fixture@example.invalid -c commit.gpgsign=false \
    commit -q --no-verify -m "$2"
}

# Makes a fixture repository with CONFIG as its .garita/config.yaml, committed.
repo() {
  local dir="$work/$1"
  mkdir -p "$dir/.garita"
  git -C "$dir" init -q -b main
  printf '.garita/receipts/\n' > "$dir/.gitignore"
  printf '%s' "$2" > "$dir/.garita/config.yaml"
  commit "$dir" fixture
}

# In the fixture repository it runs in, commits src/a.rs and docs/a.md on main, then makes a
# feature branch whose one commit is what the shell command CHANGE does.
feature() {
  mkdir -p src docs
  echo a > src/a.rs
  echo a > docs/a.md
  commit . base
  git switch -q -c feature
  eval "$1"
  commit . change
}

# Conforms REPORT, read with the receipts under REPO, and prints conform's exit status.
conform() {
  local report="$1" dir="$2" base="${1%.json}" size pin code=0
  local model="$base.model"
  mkdir -p "$model"
  { read -r size; read -r pin; } < <(python3 -I "$root/scripts/stage-trace.py" "$report" "$dir" "$base.jsonl")
  read -r n_checks n_stages <<< "$size"
  cp "$spec" "$model/"
  printf -- '---- MODULE Run ----\nEXTENDS GaritaStages\nRunInit == %s /\\ Init\n====\n' "$pin" > "$model/Run.tla"
  # A trace is one finite behaviour, so conform checks the invariants and leaves the temporal
  # properties to the model check.
  sed -e "s/^\( *NChecks\) = .*/\1 = $n_checks/" -e "s/^\( *NStages\) = .*/\1 = $n_stages/" \
    -e 's/^SPECIFICATION Spec$/INIT RunInit\nNEXT Next/' -e '/^PROPERTIES/,$d' \
    "${spec%.tla}.cfg" > "$model/Run.cfg"
  everystate conform -trace "$base.jsonl" -config "$model/Run.cfg" "$model/Run.tla" > "$base.out" 2>&1 || code=$?
  echo "$code"
}

# Runs garita with ARGS in the scenario's repository, after the shell command in `prep` if set,
# and requires its report to conform.
scenario() {
  local name="$1" config="$2"
  shift 2
  repo "$name" "$config"
  if [ -n "${prep:-}" ]; then
    (cd "$work/$name" && eval "$prep")
  fi
  local report="$work/$name.json"
  (cd "$work/$name" && "$garita" "$@" > "$report") || true
  local status code
  status="$(python3 -I -c 'import json,sys; print(json.load(open(sys.argv[1]))["status"])' "$report")"
  code="$(conform "$report" "$work/$name")"
  if [ "$code" = 0 ]; then
    echo "ok      $name ($status)"
  else
    echo "FAIL    $name ($status): conform exited $code" >&2
    cat "$work/$name.out" >&2
    failures=$((failures + 1))
  fi
}

# Applies the Python statement EDIT to a copy of REPORT (as `r`, its receipt as `receipt`) and
# requires conform to reject it.
planted() {
  local name="$1" from="$2" edit="$3"
  local dir="$work/planted-$name"
  cp -R "$work/$from" "$dir"
  python3 -I - "$work/$from.json" "$dir" "$work/planted-$name.json" "$edit" <<'EOF'
import json, os, sys
source, root, target, edit = sys.argv[1:]
r = json.load(open(source))
receipt_path = os.path.join(root, r["receipt"])
receipt = json.load(open(receipt_path))
exec(edit)
json.dump(receipt, open(receipt_path, "w"))
json.dump(r, open(target, "w"))
EOF
  local code
  code="$(conform "$work/planted-$name.json" "$dir")"
  case "$code" in
    12 | 20) echo "caught  planted: $name (conform exited $code)" ;;
    *)
      echo "MISSED  planted: $name: conform exited $code, not 12 or 20" >&2
      cat "$work/planted-$name.out" >&2
      failures=$((failures + 1))
      ;;
  esac
}

head='schema_version: 1
risk:
  classes: [{ name: routine }]
'
observed='schema_version: 1
risk:
  enforce: false
  classes: [{ name: routine }]
'
check() { # NAME RUN STAGE [EXTRA]
  printf '  %s:\n    run: %s\n    parser: exit-code\n    on: [push]\n' "$1" "$2"
  [ -n "${3:-}" ] && printf '    stage: %s\n' "$3"
  [ -n "${4:-}" ] && printf '    %s\n' "$4"
  return 0
}
push=(run --trigger push --base HEAD)

scenario staged-blocked "${head}stages: [static, test]
checks:
$(check fmt '"true"' static)
$(check lint '"false"' static)
$(check test '"true"' test)
" "${push[@]}"

scenario staged-pass "${head}stages: [static, test]
checks:
$(check fmt '"true"' static)
$(check test '"true"' test)
" "${push[@]}"

scenario staged-warn "${head}stages: [static, test]
checks:
$(check fmt '"true"' static)
$(check style '"false"' static 'advisory: true')
$(check test '"true"' test)
" "${push[@]}"

scenario staged-empty "${head}stages: [static, review, test]
checks:
$(check fmt '"true"' static)
$(check test '"true"' test)
" "${push[@]}"

scenario staged-not-run "${head}stages: [static, test]
checks:
$(check fmt garita-no-such-tool static)
$(check test '"true"' test)
" "${push[@]}"

scenario three-stages-blocked "${head}stages: [static, unit, e2e]
checks:
$(check fmt '"true"' static)
$(check unit '"false"' unit)
$(check e2e '"true"' e2e)
$(check smoke '"true"' e2e)
" "${push[@]}"

budget='budgets: { stages: skip }
triggers:
  push: { budget: { duration: 100ms } }
'
scenario budget-skip "${head}${budget}stages: [slow, test]
checks:
$(check wait '"sleep 0.3"' slow)
$(check test '"true"' test)
" "${push[@]}"

scenario budget-skip-advisory "${head}${budget}stages: [slow, test]
checks:
$(check wait '"sleep 0.3"' slow)
$(check test '"true"' test 'advisory: true')
" "${push[@]}"

scenario unstaged-fail "${head}checks:
$(check fmt '"true"')
$(check lint '"false"')
" "${push[@]}"

scenario unstaged-pass "${head}checks:
$(check fmt '"true"')
" "${push[@]}"

scenario observed-fail "${observed}stages: [static, test]
checks:
$(check lint '"false"' static)
$(check test '"true"' test)
" "${push[@]}"

scenario no-class "schema_version: 1
stages: [static, test]
checks:
$(check lint '"false"' static)
$(check test '"true"' test)
" "${push[@]}"

scenario could-not-start "${head}checks:
$(check fmt '"true"')
" run --trigger ci

scenario usage-error "${head}checks:
$(check fmt '"true"')
" run --trigger push --no-such-flag

enforced_ci='schema_version: 1
risk:
  classes: [{ name: routine }]
triggers:
  ci: { scope: changed }
'
rust='checks:
  rust:
    run: "false {files}"
    parser: exit-code
    globs: ["src/**"]
    on: [ci]
'
ci=(run --trigger ci --base main)

# A required check over budget at ci is demoted to merge on its next run, and fails the class.
prep='feature "echo b > docs/a.md" && { "$garita" "${ci[@]}" > /dev/null || true; }' \
  scenario enforced-demoted "${enforced_ci}budgets: { on_exceed: demote }
checks:
  slow:
    run: \"sleep 0.4\"
    parser: exit-code
    budget: { duration: 150ms }
    on: [ci, merge]
" "${ci[@]}"

prep='feature "git rm -q src/a.rs"' scenario enforced-no-input-unmet "${enforced_ci}${rust}" "${ci[@]}"

prep='feature "echo b > docs/a.md"' scenario enforced-no-input-met "${enforced_ci}${rust}" "${ci[@]}"

planted blocked-stage-ran staged-blocked '
r["checks"][2]["status"] = "pass"
r["findings"] = [f for f in r["findings"] if f["rule"] != "stage-blocked"]
r["stages"][1].update(status="pass", duration_ms=1)
r["stages"][1].pop("skipped_by")'
planted blocked-check-met staged-blocked '
r["risk"]["required"] = [q for q in r["risk"]["required"] if q["check"] == "test"]
r["risk"]["required"][0]["met_by"] = "no-input"
r["risk"]["met"] = True'
planted passes-unmet staged-pass '
r["checks"][1]["status"] = "skipped"
r["risk"]["required"][1]["status"] = "skipped"
r["risk"].update(met=False, reached=None)
r["stages"][1]["status"] = "pass"'
planted next-names-blocked staged-blocked '
r["next_action_argv"] += ["test"]'
planted no-next-on-fail staged-blocked '
r.update(next_action=None, next_action_argv=None)'
planted receipt-passes-fail staged-blocked '
receipt["result"] = "PASSED"'
planted not-run-passes staged-not-run '
r["next_action_argv"] = None
receipt["result"] = "PASSED"'
planted fails-without-cause staged-pass '
r["status"] = "fail"
r["next_action_argv"] = ["garita", "run", "--trigger", "push"]
receipt["result"] = "FAILED"'
planted budget-skip-warns budget-skip '
r["status"] = "warn"
r.update(next_action=None, next_action_argv=None)
receipt["result"] = "WARNED"
r["risk"] = None
for f in r["findings"]:
    f["severity"] = "warning" if f["severity"] == "error" else f["severity"]'

planted budget-stop-unconfigured budget-skip '
config = os.path.join(root, ".garita", "config.yaml")
text = open(config).read()
open(config, "w").write(text.replace("budgets: { stages: skip }\n", ""))'

if [ "$failures" -ne 0 ]; then
  echo "stage-conform.sh: $failures case(s) failed" >&2
  exit 1
fi
echo "stage-conform.sh: every run report conforms to GaritaStages, and every planted violation is caught"
