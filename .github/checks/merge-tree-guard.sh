#!/usr/bin/env bash
# Passes only when a pull request's merge commit is its head with the checks base's added paths.
# Usage: merge-tree-guard.sh <merge commit> <head commit>
set -euo pipefail
export LC_ALL=C

fail() {
  echo "FAIL $*"
  exit 1
}
joined() { tr '\n' ' ' <<<"$1" | sed 's/ $//'; }

merge=$(git rev-parse --verify "${1:?merge commit}^{commit}")
head=$(git rev-parse --verify "${2:?head commit}^{commit}")

parents=$(git rev-list --parents -n 1 "$merge" | wc -w | tr -d ' ')
[ "$parents" -eq 3 ] || fail "the merge $merge has $((parents - 1)) parents, not two"
base=$(git rev-parse "$merge^1")
[ "$(git rev-parse "$merge^2")" = "$head" ] || fail "the merge's second parent $(git rev-parse "$merge^2") is not the head $head"
fork_point=$(git merge-base "$base" "$head") || fail "the checks base $base and the head $head share no commit"

changed=$(git diff --no-renames --name-status "$fork_point" "$base")
not_added=$(awk -F '\t' '$1 != "A" { print $2 }' <<<"$changed")
[ -z "$not_added" ] || fail "the checks base changes paths it did not add: $(joined "$not_added")"
check_paths=$(cut -f 2 <<<"$changed" | sed '/^$/d' | sort)
[ -n "$check_paths" ] || fail "the checks base $base adds no path to $fork_point"

# A directory the checks base creates belongs to it whole.
created_dirs=$(
  while IFS= read -r path; do
    dir=$(dirname "$path")
    top=""
    while [ "$dir" != . ] && ! git cat-file -e "$fork_point:$dir" 2>/dev/null; do
      top=$dir
      dir=$(dirname "$dir")
    done
    [ -z "$top" ] || echo "$top/"
  done <<<"$check_paths" | sort -u
)
touched=$(git diff --no-renames --name-only "$fork_point" "$head" | while IFS= read -r path; do
  if grep -qxF -- "$path" <<<"$check_paths"; then
    echo "$path"
  elif [ -n "$created_dirs" ]; then
    while IFS= read -r dir; do
      case $path in "$dir"*) echo "$path" && break ;; esac
    done <<<"$created_dirs"
  fi
done)
[ -z "$touched" ] || fail "the head changes check paths: $(joined "$touched")"

beside=$(git diff --no-renames --name-only "$head" "$merge" | sort | comm -23 - <(echo "$check_paths"))
[ -z "$beside" ] || fail "the merge tree differs from the head tree by more than the check paths: $(joined "$beside")"
missing=$(git diff --no-renames --name-only "$head" "$merge" | sort | comm -13 - <(echo "$check_paths"))
[ -z "$missing" ] || fail "the merge tree lacks check paths: $(joined "$missing")"

echo "PASS merge $merge is the head $head with the $(wc -l <<<"$check_paths" | tr -d ' ') check paths of base $base over $fork_point"
