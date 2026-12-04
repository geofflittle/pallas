#!/usr/bin/env bash
# Prints base=<sha>, the tip of the base branch a branch record names, when it is a proper ancestor of the head.
# Usage: branch-base.sh <records directory> <head branch> <head commit>
set -euo pipefail

fail() {
  echo "FAIL $*" >&2
  exit 1
}

records=${1:?records directory}
branch=${2:?head branch}
head=$(git rev-parse --verify "${3:?head commit}^{commit}")
prefix=${CHECKS_GIT_URL_PREFIX:-https://github.com/}

record="$records/$branch.json"
[ -f "$record" ] || fail "no branch record for $branch at $record"
read -r repository name < <(jq -er '.base | "\(.repository | strings) \(.branch | strings)"' "$record" 2>/dev/null) ||
  fail "the record for $branch names no base repository and branch"

git fetch -q --no-tags "$prefix$repository.git" "refs/heads/$name" 2>/dev/null ||
  fail "cannot fetch branch $name of $repository"
base=$(git rev-parse FETCH_HEAD)

[ "$base" != "$head" ] || fail "the base $base equals the head, so the range is empty"
git merge-base --is-ancestor "$base" "$head" ||
  fail "the base $base of $repository $name is not an ancestor of the head $head"

echo "PASS head $head, base $base ($repository $name), $(git rev-list --count "$base..$head") commits" >&2
echo "base=$base"
