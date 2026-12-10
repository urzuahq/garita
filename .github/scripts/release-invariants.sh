#!/usr/bin/env bash
# Three facts about a release that nothing else checks.
#
# usage: release-invariants.sh [changeset-dir] [manifest] [newest-tag] [workflows-dir]
#   newest-tag is empty when the repository has no tags yet.
set -uo pipefail

changeset_dir="${1:-.changeset}"
manifest="${2:-rust/Cargo.toml}"
latest_tag="${3:-}"
workflows_dir="${4:-.github/workflows}"

fail=0

# 1. A release-prep version bump must not reach main ahead of its tag.
#
# With fragments pending, nothing has been released since the last tag, so the
# manifest must still carry that tag's version. Only checked while fragments
# are pending: the release workflow merges before it tags, so a legitimate
# window exists where the manifest leads the tag, and that window always has
# an empty changeset directory.
#
# With no tag at all nothing has been released, so there is nothing to compare;
# a shallow checkout also has no tags, and that is refused rather than read as
# "no releases yet".
pending=$(find "$changeset_dir" -maxdepth 1 -name '*.md' 2>/dev/null | wc -l | tr -d ' ')
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' "$manifest" | head -1)

if [ "$pending" -gt 0 ]; then
  if [ -z "$latest_tag" ]; then
    if [ "$(git -C "$(dirname "$changeset_dir")" rev-parse --is-shallow-repository 2>/dev/null)" = "true" ]; then
      echo "::error::shallow checkout: the tags cannot be read, so $manifest's version cannot be compared against the newest tag"
      fail=1
    fi
  elif [ "v$version" != "$latest_tag" ]; then
    echo "::error::$manifest says $version but the newest tag is $latest_tag, with $pending changeset fragment(s) still pending -- a release-prep bump has reached this branch ahead of its release"
    fail=1
  fi
fi

# 2. A fragment describing a breaking change must declare `major`.
#
# Pre-1.0, knope maps major to a minor bump and minor to a patch bump, so
# `minor` on a breaking change ships it as a patch with no Breaking Changes
# section in the changelog.
for fragment in "$changeset_dir"/*.md; do
  [ -e "$fragment" ] || continue
  level=$(awk '
    NR == 1 { if ($0 != "---") exit; next }
    $0 == "---" { exit }
    /^default:[ \t]*/ { sub(/^default:[ \t]*/, ""); sub(/[ \t]+$/, ""); print; exit }
  ' "$fragment")
  [ -n "$level" ] || continue
  [ "$level" = "major" ] && continue
  # A declaration (`Breaking:` at the start of a line), not a mention in prose.
  if grep -qE '^\*{0,2}Breaking[:*]' "$fragment"; then
    echo "::error::$fragment declares '$level' but its text describes a breaking change -- pre-1.0 that ships as a $( [ "$level" = "minor" ] && echo patch || echo "$level" ) release with no Breaking Changes section"
    fail=1
  fi
done

# 3. A git identity set in a workflow must belong to a GitHub account.
#
# `require_extra_approval_for_unattributed_changes` treats a commit whose author
# email no account owns as unattributed. A bot's noreply address links to its
# account only with the numeric id prefix (`<id>+<name>[bot]@users.noreply...`),
# so a literal must have that form. The run-time form builds the same address
# from variables the workflow assigns from the token action's `app-slug` output
# and a `gh api /users/<slug>[bot]` id lookup; no other variables are accepted.
#
# Every channel that sets an identity is read: `user.name`/`user.email`,
# `--author`, GIT_AUTHOR_*/GIT_COMMITTER_*, and action inputs named like
# `git-user-email`, `git-user-name` or `author`.
literal_email='^[0-9]+\+[A-Za-z0-9._-]+\[bot\]@users\.noreply\.github\.com$'
runtime_email='^\$\{?([A-Za-z_][A-Za-z0-9_]*)\}?\+\$\{?([A-Za-z_][A-Za-z0-9_]*)\}?\[bot\]@users\.noreply\.github\.com$'
literal_name='^[A-Za-z0-9._-]+\[bot\]$'
runtime_name='^\$\{?([A-Za-z_][A-Za-z0-9_]*)\}?\[bot\]$'
author_form='^(.*[^[:space:]])[[:space:]]*<(.*)>$'
occurrence='(user\.(name|email)[[:space:]=]+|GIT_(AUTHOR|COMMITTER)_(NAME|EMAIL)[[:space:]]*[:=][[:space:]]*|--author[[:space:]=][[:space:]]*)'
input_key='^[[:space:]]*(-[[:space:]]+)?([A-Za-z0-9_-]*(user[-_]email|user[-_]name|author|committer)[A-Za-z0-9_-]*):[[:space:]]*(.*)$'
slug_assign='^[[:space:]]*([A-Za-z_][A-Za-z0-9_]*):[[:space:]]*\$\{\{[[:space:]]*steps\.[A-Za-z0-9_-]+\.outputs\.app-slug[[:space:]]*\}\}[[:space:]]*$'

slugs=" "
ids=" "

check_name() {
  [[ $1 =~ $literal_name ]] && return 0
  [[ $1 =~ $runtime_name ]] && [[ $slugs == *" ${BASH_REMATCH[1]} "* ]]
}

check_email() {
  [[ $1 =~ $literal_email ]] && return 0
  [[ $1 =~ $runtime_email ]] && [[ $ids == *" ${BASH_REMATCH[1]} "* ]] && [[ $slugs == *" ${BASH_REMATCH[2]} "* ]]
}

check_author() {
  [[ $1 =~ $author_form ]] || return 1
  local n=${BASH_REMATCH[1]} e=${BASH_REMATCH[2]}
  check_name "$n" && check_email "$e"
}

# Sets $value to the quoted word at the start of $1, or to the unquoted word up
# to whitespace, a quote or a shell operator.
read_value() {
  local r=$1
  if [[ $r == \"* ]]; then r=${r#\"}; value=${r%%\"*}
  elif [[ $r == \'* ]]; then r=${r#\'}; value=${r%%\'*}
  else value=${r%%[[:space:]\"\'\\\;\&\|]*}
  fi
}

check_identity() {
  local label=$1 kind=$2 ok=1
  case $kind in
    name) check_name "$value" && ok=0 ;;
    email) check_email "$value" && ok=0 ;;
    *) check_author "$value" && ok=0 ;;
  esac
  if [ "$ok" -ne 0 ]; then
    echo "::error file=$wf,line=$lineno::git identity $label '$value' is not a GitHub-linked identity: use <id>+<name>[bot]@users.noreply.github.com, or build it at run time from the token action's app-slug output and a gh api id lookup"
    fail=1
  fi
}

kind_of() {
  case ${1,,} in
    *email*) kind=email ;;
    *name*) kind=name ;;
    *) kind=author ;;
  esac
}

for wf in "$workflows_dir"/*.yml; do
  [ -e "$wf" ] || continue
  slugs=" "
  ids=" "
  if grep -q 'actions/create-github-app-token@' "$wf"; then
    while IFS= read -r text; do
      [[ $text =~ $slug_assign ]] && slugs+="${BASH_REMATCH[1]} "
    done < "$wf"
    for slug in $slugs; do
      id_assign='^[[:space:]]*([A-Za-z_][A-Za-z0-9_]*)=\$\(gh api "/users/\$\{'$slug'\}%5Bbot%5D"[[:space:]].*\.id\)[[:space:]]*$'
      while IFS= read -r text; do
        [[ $text =~ $id_assign ]] && ids+="${BASH_REMATCH[1]} "
      done < "$wf"
    done
  fi

  lineno=0
  while IFS= read -r text; do
    lineno=$((lineno + 1))
    trimmed=${text#"${text%%[![:space:]]*}"}
    [[ $trimmed == '#'* ]] && continue

    rest=$text
    while [[ $rest =~ $occurrence ]]; do
      m=${BASH_REMATCH[0]}
      rest=${rest#*"$m"}
      read_value "$rest"
      case $m in
        user.name*) check_identity user.name name ;;
        user.email*) check_identity user.email email ;;
        GIT_*_NAME*) check_identity "${m%%[[:space:]:=]*}" name ;;
        GIT_*_EMAIL*) check_identity "${m%%[[:space:]:=]*}" email ;;
        *) check_identity --author author ;;
      esac
    done

    if [[ $text =~ $input_key ]]; then
      key=${BASH_REMATCH[2]}
      read_value "${BASH_REMATCH[4]}"
      if [[ $key != GIT_@(AUTHOR|COMMITTER)_* ]]; then
        kind_of "$key"
        check_identity "$key" "$kind"
      fi
    fi
  done < "$wf"
done

[ "$fail" -eq 0 ] && echo "::notice::release invariants hold: manifest $version, newest tag ${latest_tag:-none}, $pending fragment(s) pending"
exit "$fail"
