#!/usr/bin/env bash
# Tests what makes a release (docs/releases.md), off GitHub: tools/version.sh and
# tools/changelog.sh on a throwaway repository, and the scripts of the workflows' own steps
# (ci.yml's version and publication, beta-cleanup.yml's choice), read from the workflows so that
# what runs there is what is tested. A fake `gh`, first in PATH, answers from files and writes down
# what it is asked to create or delete: nothing reaches GitHub. Needs git and jq, no build.
#   tools/test-release.sh
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

passed=0
failed=0
check() { # <what> <command...>
  local what=$1
  shift
  if "$@"; then
    passed=$((passed + 1))
    echo "ok - $what"
  else
    failed=$((failed + 1))
    echo "FAIL - $what"
    echo "  exit ${status:-}; output:"
    sed 's/^/    | /' "$tmp/out"
  fi
}
same() { # <expected> <got>
  [ "$1" = "$2" ] || {
    printf '  expected:\n%s\n  got:\n%s\n' "$1" "$2"
    return 1
  }
}
has() { grep -qF -- "$1" "$tmp/out"; }

# --- The fake gh -------------------------------------------------------------------------------

mkdir -p "$tmp/bin" "$tmp/gh/pulls" "$tmp/gh/heads"
export FAKE="$tmp/gh"
cat >"$tmp/bin/gh" <<'EOF'
#!/usr/bin/env bash
# Answers from $FAKE; anything it does not know fails, so a new call is seen.
set -euo pipefail
answer() { # <file> <args with --jq>
  local file=$1
  shift
  while [ "$1" != --jq ]; do shift; done
  jq -r "$2" "$file"
}
case "$1 $2" in
  "api repos/{owner}/{repo}/pulls/"*) file="$FAKE/pulls/${2##*/}" ;;
  "api repos/"*"/git/ref/heads/"*) file="$FAKE/heads/$(printf '%s' "${2#*/heads/}" | tr / _)" ;;
  "release list") answer "$FAKE/releases" "$@"; exit ;;
  "release view") [ -e "$FAKE/draft" ] || exit 1; cat "$FAKE/draft"; exit ;;
  "release create" | "release delete") echo "$*" >>"$FAKE/writes"; exit ;;
  *) echo "gh: unexpected: $*" >&2; exit 1 ;;
esac
if [ -e "$file.down" ]; then echo "gh: Server Error (HTTP 500)" >&2; exit 1; fi
if [ ! -e "$file" ]; then echo "gh: Not Found (HTTP 404)" >&2; exit 1; fi
answer "$file" "$@"
EOF
chmod +x "$tmp/bin/gh"
export PATH="$tmp/bin:$PATH"
: >"$FAKE/writes"
pull() { # <number> <author's association> <description>
  jq -n --arg who "$2" --arg body "$3" '{author_association: $who, body: $body}' >"$FAKE/pulls/$1"
}

# The script of the step `id: <id>` of a workflow, as GitHub runs it.
step() { # <workflow> <id>
  awk -v id="$2" '
    $0 == "        id: " id { found = 1 }
    found && $0 == "        run: |" { inside = 1; next }
    inside && $0 != "" && $0 !~ /^          / { exit }
    inside { print substr($0, 11) }' "$root/.github/workflows/$1" >"$tmp/$2.sh"
  [ -s "$tmp/$2.sh" ] || {
    echo "test-release.sh: $1 has no step $2" >&2
    exit 1
  }
}

# --- The throwaway repository --------------------------------------------------------------------

# Nobody's git configuration, and no hook.
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
export GIT_AUTHOR_NAME=Someone GIT_AUTHOR_EMAIL=someone@example.invalid
export GIT_COMMITTER_NAME=Someone GIT_COMMITTER_EMAIL=someone@example.invalid
repo="$tmp/repo"
git init -q -b dev "$repo"
cd "$repo"
mkdir tools
cp "$root/tools/version.sh" "$root/tools/changelog.sh" tools/
git add tools
commit() { git commit -q --allow-empty -m "$1" ${2:+-m "$2"}; }
commit "feat(app): show a window (#1)"
git tag v0.1.0
commit "feat(play): loop a passage (#2)" "Release-As: 0.2.0"
commit "fix(midi): let the pedal up (#3)"
commit "feat(ui): add a dark theme (#4)"
commit "docs(repo): say how to work (#5)"

pull 2 OWNER $'I add the loop.\r\n\r\nNote: Loop a passage from A to B.  \r\n\r\nCloses #20'
pull 3 COLLABORATOR 'No line of its own: Note: this is not one.'
pull 4 CONTRIBUTOR 'Note: Written by someone else.'
pull 5 OWNER 'Note: A docs change has no note.'

# --- The version ---------------------------------------------------------------------------------

check "version: a beta is the next version and the commits since the release" \
  same 0.2.0-beta.4 "$(tools/version.sh beta)"
check "version: the squash after it is the next beta of the same version" \
  same 0.2.0-beta.5 "$(commit "feat(play): count a bar in (#6)" && tools/version.sh beta)"
git reset -q --hard HEAD~1
git tag v0.2.0-beta.4
check "version: a beta's own tag does not count" same 0.2.0-beta.4 "$(tools/version.sh beta)"

# --- The changelog ---------------------------------------------------------------------------------

changelog() {
  status=0
  tools/changelog.sh "$@" >"$tmp/out" 2>&1 || status=$?
}
changelog
check "changelog: the owner's note first, then every commit; no note, someone else's and a docs' not given" \
  same "### What's new

- Loop a passage from A to B. (#2)

### All changes

#### Features

- **play**: loop a passage (#2)
- **ui**: add a dark theme (#4)

#### Fixes

- **midi**: let the pedal up (#3)

#### Other changes

- **repo**: say how to work (#5)" "$(cat "$tmp/out")"
changelog HEAD~2..HEAD
check "changelog: with no note at all, the commits alone" \
  same "### All changes" "$(head -n 1 "$tmp/out")"

# shellcheck disable=SC2016 # Text that a shell would run, which must stay text.
hostile='Note: $(touch '"$tmp"'/run) `touch '"$tmp"'/run` "; touch '"$tmp"'/run; %s \n ${HOME} * ::error::x'
pull 3 MEMBER "$hostile"
changelog
check "changelog: a note is text, printed as it is" has "- ${hostile#Note: } (#3)"
check "changelog: nothing of a note is run" [ ! -e "$tmp/run" ]
rm "$FAKE/pulls/3"
changelog
check "changelog: a number that is no pull request's has no note, said" \
  eval '[ "$status" -eq 0 ] && has "let the pedal up (#3)" && has "#3 is no pull request to the API"'
: >"$FAKE/pulls/3.down"
changelog
check "changelog: a pull request that cannot be read fails it" eval '[ "$status" -ne 0 ] && has "#3 could not be read"'
rm "$FAKE/pulls/3.down"

# --- An alpha --------------------------------------------------------------------------------------

workflow="$root/.github/workflows/ci.yml"
# GitHub alone evaluates these: what is checked is that they are there.
check "ci.yml: a push runs it on main and dev only" \
  same "    branches: [main, dev]" "$(grep -E '^ +branches:' "$workflow")"
# A job's condition, on one line.
condition() {
  awk -v job="  $1:" '$0 == job { found = 1 } found && /^    if: >-$/ { inside = 1; next }
    inside && !/^      / { exit } inside' "$workflow" | tr -s ' \n' ' ' | sed 's/^ //; s/ $//; s/( /(/g'
}
own="(github.event_name == 'pull_request' && github.event.pull_request.head.repo.full_name == github.repository && (startsWith(github.head_ref, 'feat/') || startsWith(github.head_ref, 'fix/')))"
check "ci.yml: build runs on a push, a release of main and this repository's own pull requests" \
  same "github.event_name == 'push' || (github.event_name == 'workflow_dispatch' && github.ref == 'refs/heads/main') || $own" "$(condition build)"
check "ci.yml: publish refuses a fork's pull request as well" \
  same "needs.build.outputs.skip != 'true' && (github.event_name == 'push' || github.event_name == 'workflow_dispatch' || $own)" "$(condition publish)"

step ci.yml version
step ci.yml publish
# A step's script in the throwaway repository, with GitHub's variables and those given.
run_step() { # <id> <VARIABLE=value...>
  local id=$1
  shift
  status=0
  : >"$tmp/output"
  env GITHUB_OUTPUT="$tmp/output" RUNNER_TEMP="$tmp" GITHUB_REPOSITORY=someone/gamme \
    GH_REPO=someone/gamme "$@" bash -e "$tmp/$id.sh" >"$tmp/out" 2>&1 || status=$?
}
git update-ref refs/remotes/origin/dev dev
dev=$(git rev-parse dev)
git checkout -q -b feat/7-search
commit "feat(library): search the pieces"
commit "fix(library): search without accents"
head=$(git rev-parse HEAD)
git checkout -q --detach dev
git merge -q --no-ff -m "Merge $head into $dev" "$head"
merge=$(git rev-parse HEAD)
git checkout -q --detach "$head"

run_step version HEAD_REF=feat/7-search HEAD_SHA="$head" GITHUB_REF_NAME=7/merge GITHUB_SHA="$merge"
check "alpha: a pull request's is named by its branch and counts its head's commits" \
  same "channel=alpha
version=0.2.0-alpha.feat-7-search.6
tag=v0.2.0-alpha.feat-7-search.6" "$(cat "$tmp/output")"
run_step version HEAD_REF= HEAD_SHA= GITHUB_REF_NAME=dev GITHUB_SHA="$dev"
check "beta: a push of dev is dev's own, as before" \
  same "channel=beta
version=0.2.0-beta.4
tag=v0.2.0-beta.4" "$(cat "$tmp/output")"
# shellcheck disable=SC2016
run_step version HEAD_REF='feat/$(id)' HEAD_SHA="$head" GITHUB_REF_NAME=7/merge GITHUB_SHA="$merge"
check "alpha: a branch's name with another character fails the build" eval '[ "$status" -eq 1 ] && [ ! -s "$tmp/output" ]'

published() { run_step publish CHANNEL=alpha VERSION=0.2.0-alpha.feat-7-search.6 \
  TAG=v0.2.0-alpha.feat-7-search.6 HEAD_REF=feat/7-search HEAD_SHA="$head" \
  GITHUB_REF_NAME=7/merge GITHUB_SHA="$merge"; }
jq -n --arg sha "$head" '{object: {sha: $sha}}' >"$FAKE/heads/feat_7-search"
published
check "alpha: published on the branch's head, never on the merge commit" \
  eval '[ "$status" -eq 0 ] && grep -qF -- "--target $head " "$FAKE/writes" && ! grep -qF "$merge" "$FAKE/writes"'
check "alpha: published as a pre-release, not the latest" grep -qF -- "--prerelease --latest=false" "$FAKE/writes"
: >"$FAKE/writes"
jq -n --arg sha "$dev" '{object: {sha: $sha}}' >"$FAKE/heads/feat_7-search"
published
check "alpha: a branch that moved on publishes nothing" eval '[ "$status" -eq 0 ] && [ ! -s "$FAKE/writes" ]'
rm "$FAKE/heads/feat_7-search"
published
check "alpha: a deleted branch publishes nothing" eval '[ "$status" -eq 0 ] && [ ! -s "$FAKE/writes" ]'

# publish_as <branch> <channel> <version> <tag>, at the tip of dev
publish_as() {
  : >"$FAKE/writes"
  run_step publish CHANNEL="$2" VERSION="$3" TAG="$4" HEAD_REF= HEAD_SHA= GITHUB_REF_NAME="$1" GITHUB_SHA="$dev"
}
for branch in dev main feat_x; do
  jq -n --arg sha "$dev" '{object: {sha: $sha}}' >"$FAKE/heads/$branch"
done
publish_as dev beta 0.2.0-beta.4 v0.2.0-beta.4
check "beta: published from dev as a pre-release" \
  eval '[ "$status" -eq 0 ] && grep -q "^release create v0.2.0-beta.4 .*--target $dev .*--prerelease --latest=false\$" "$FAKE/writes"'
publish_as main stable 0.2.0 v0.2.0
check "stable: published from main as the latest" \
  eval '[ "$status" -eq 0 ] && grep -q "^release create v0.2.0 .*--target $dev .*--latest\$" "$FAKE/writes"'
echo false >"$FAKE/draft"
publish_as dev beta 0.2.0-beta.4 v0.2.0-beta.4
check "a version already published is not touched" eval '[ "$status" -eq 0 ] && [ ! -s "$FAKE/writes" ]'
echo true >"$FAKE/draft"
publish_as dev beta 0.2.0-beta.4 v0.2.0-beta.4
check "a draft left by a failed upload is made again" \
  same "release delete v0.2.0-beta.4
release create v0.2.0-beta.4" "$(cut -d ' ' -f 1-3 "$FAKE/writes")"
rm "$FAKE/draft"
while read -r branch channel version tag; do
  publish_as "$branch" "$channel" "$version" "$tag"
  check "$branch does not publish $channel $version as $tag" eval '[ "$status" -eq 1 ] && [ ! -s "$FAKE/writes" ]'
done <<'EOF'
feat/x stable 9.0.0 v9.0.0
feat/x alpha 0.2.0 v0.2.0
feat/x alpha 0.2.0-alpha.feat-x.4 v0.2.0
feat/x alpha 0.2.0-alpha.feat-y.4 v0.2.0-alpha.feat-y.4
feat/x beta 0.2.0-beta.4 v0.2.0-beta.4
dev stable 0.2.0 v0.2.0
main beta 0.2.0-beta.4 v0.2.0-beta.4
EOF

# --- The old betas ----------------------------------------------------------------------------------

cleanup="$root/.github/workflows/beta-cleanup.yml"
setting() { sed -n "s/^          $1: \"\{0,1\}\([^\"]*\)\"\{0,1\}\$/\1/p" "$cleanup"; }
check "beta-cleanup.yml: it deletes nothing for now" same false "$(setting DELETE)"
check "beta-cleanup.yml: its token can only read for now" \
  eval 'grep -qx "  contents: read" "$cleanup" && ! grep -qE "^ +[a-z-]+: write" "$cleanup"'
check "beta-cleanup.yml: started by hand only for now" eval '! grep -qE "^  (schedule|push|workflow_run|release):" "$cleanup"'
check "beta-cleanup.yml: ten of each version stay, thirty go per run at most" \
  same "10 30" "$(setting KEEP) $(setting MAX_DELETIONS)"

step beta-cleanup.yml prune
# The releases, from "tag pre-release draft" lines.
releases() { jq -R -s 'split("\n") | map(select(. != "") | split(" ")
  | {tagName: .[0], isPrerelease: (.[1] == "pre"), isDraft: (.[2] == "draft")})' >"$FAKE/releases"; }
betas() { # <version> <from> <to>
  for n in $(seq "$2" "$3"); do echo "v$1-beta.$n pre"; done
}
prune() { run_step prune DELETE="$1" KEEP="$(setting KEEP)" MAX_DELETIONS="$(setting MAX_DELETIONS)" PAUSE=0; }
named() { sed -n 's/^Would delete //p' "$tmp/out"; }

{
  echo "v0.2.0 release"
  echo "v0.1.0 release"
  betas 0.2.0 1 12
  betas 0.10.0 5 15
  betas 0.1.0 1 10
  echo "v0.3.0-beta.1 release"
  echo "v0.10.0-beta.16 pre draft"
  for n in $(seq 20); do echo "v0.2.0-alpha.feat-7-search.$n pre"; done
  # A branch named to look like one.
  echo "v0.2.0-alpha.feat-x-beta.1 pre"
  echo "v0.2.0-rc.1 pre"
} | shuf --random-source=<(yes) | releases
: >"$FAKE/writes"
prune false
check "old betas: all but the last ten of each version, no release, alpha nor draft" \
  same "v0.2.0-beta.1
v0.2.0-beta.2
v0.10.0-beta.5" "$(named)"
check "old betas: listed, not deleted" [ ! -s "$FAKE/writes" ]
prune ""
check "old betas: anything but true deletes nothing" [ ! -s "$FAKE/writes" ]

{ betas 0.2.0 1 80; echo "v0.2.0 release"; } | releases
prune false
check "old betas: thirty at most in a run, the oldest first" \
  same "$(for n in $(seq 30); do echo "v0.2.0-beta.$n"; done)" "$(named)"
prune true
check "old betas: once turned on, those very ones go with their tags" \
  same "$(for n in $(seq 30); do echo "release delete v0.2.0-beta.$n --yes --cleanup-tag --repo someone/gamme"; done)" \
  "$(cat "$FAKE/writes")"
: >"$FAKE/writes"
betas 0.2.0 1 10 | releases
prune true
check "old betas: ten or fewer, nothing goes" eval '[ "$status" -eq 0 ] && [ ! -s "$FAKE/writes" ]'
echo "not json" >"$FAKE/releases"
prune true
check "old betas: a listing that fails fails the run and deletes nothing" eval '[ "$status" -ne 0 ] && [ ! -s "$FAKE/writes" ]'

echo "# $passed passed, $failed failed"
[ "$failed" -eq 0 ]
