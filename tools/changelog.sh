#!/usr/bin/env bash
# The changelog of a release (docs/releases.md): the Angular commits since the last release
# (tools/version.sh) up to `--at` (HEAD by default), or of the range given. A stable release's is
# the dev commits between the previous stable tag and the commit of dev it releases.
#
# It starts with what the player can do now, under `### What's new`: the `Note: <sentence>` line of
# the description of each feat, fix and perf pull request, read through the API (`gh`) by the number
# its squash kept, oldest first. Then, under `### All changes`, every commit, grouped by type, oldest
# first, in its own words. A note is text: it is printed as it is, never run nor expanded.
#   tools/changelog.sh [--at <rev> | <range>]
set -euo pipefail

range=${1:-}
if [ -z "$range" ] || [ "$range" = --at ]; then
  at=HEAD
  if [ "$range" = --at ]; then at=${2:?changelog.sh: --at needs a commit}; fi
  read -r _ since <<<"$("$(dirname "$0")/version.sh" base --at "$at")" || true
  range=$at
  if [ -n "${since:-}" ]; then range="$since..$at"; fi
fi

ANGULAR='^([a-z]+)(\(([a-z0-9-]+)\))?(!)?: (.*)$'
FOOTER=$'(^|\n)BREAKING[ -]CHANGE: '
# The `Note:` line of a pull request's description, nothing when it has none. A description can be
# edited after the merge, by its author too: only the note of a pull request by the repository's
# owner, a member or a collaborator is read. A number that names no pull request (404: an issue's)
# has none; one that cannot be read stops the script, as a release's notes are not made again.
note_of() { # <number>
  local answer line error
  error=$(mktemp)
  if ! answer=$(gh api "repos/{owner}/{repo}/pulls/$1" --jq '.author_association + "\n" + (.body // "")' 2>"$error"); then
    if grep -q 'HTTP 404' "$error"; then
      # Said: a token that cannot see the pull requests would look the same.
      echo "changelog.sh: #$1 is no pull request to the API: no note read." >&2
      rm -f "$error"
      return 0
    fi
    echo "changelog.sh: the pull request #$1 could not be read: $(cat "$error")" >&2
    rm -f "$error"
    return 1
  fi
  rm -f "$error"
  case ${answer%%$'\n'*} in
    OWNER | MEMBER | COLLABORATOR) ;;
    *) return 0 ;;
  esac
  while IFS= read -r line; do
    line=${line%$'\r'}
    if [[ $line =~ ^Note:\ +(.*[^[:space:]]) ]]; then
      printf '%s' "${BASH_REMATCH[1]}"
      return 0
    fi
  done <<<"${answer#*$'\n'}"
}

# First parents only: the build's own line, a merge being one commit of it (docs/releases.md).
notes= breaking= features= fixes= performance= other=
while IFS= read -r -d '' message; do
  subject=${message%%$'\n'*}
  [[ $subject =~ $ANGULAR ]] || continue
  type=${BASH_REMATCH[1]} scope=${BASH_REMATCH[3]} bang=${BASH_REMATCH[4]} text=${BASH_REMATCH[5]}
  line="- $text"
  if [ -n "$scope" ]; then line="- **$scope**: $text"; fi
  if [ -n "$bang" ] || [[ $message =~ $FOOTER ]]; then breaking+="$line"$'\n'; fi
  if [[ $type =~ ^(feat|fix|perf)$ && $text =~ \(#([0-9]+)\)$ ]]; then
    number=${BASH_REMATCH[1]}
    note=$(note_of "$number") || exit 1
    if [ -n "$note" ]; then notes+="- $note (#$number)"$'\n'; fi
  fi
  case "$type" in
    feat) features+="$line"$'\n' ;;
    fix) fixes+="$line"$'\n' ;;
    perf) performance+="$line"$'\n' ;;
    *) other+="$line"$'\n' ;;
  esac
done < <(git log -z --first-parent --no-merges --reverse --format=%B "$range")

first=1
section() { # <heading> <lines>
  [ -n "$2" ] || return 0
  if [ "$first" -eq 0 ]; then echo; fi
  first=0
  printf '%s\n\n%s' "$1" "$2"
}
section "### What's new" "$notes"
if [ -n "$breaking$features$fixes$performance$other" ]; then
  if [ "$first" -eq 0 ]; then echo; fi
  printf '### All changes\n\n'
  first=1
fi
section "#### Breaking changes" "$breaking"
section "#### Features" "$features"
section "#### Fixes" "$fixes"
section "#### Performance" "$performance"
section "#### Other changes" "$other"
