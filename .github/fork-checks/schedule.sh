#!/usr/bin/env bash
# Dispatches the fork checks at each live head whose latest ci-passed does not name the live checks commit and the live base.
# Usage: VERDICT_REPO=<owner/repo> CHECKS_BRANCH=<branch> PULLS_REPO=<owner/repo> BASES="<owner/repo@branch> ..." bash schedule.sh
# The live heads are the open pull requests into PULLS_REPO by the owner of VERDICT_REPO from a branch of VERDICT_REPO, each judged against its own base,
# and every other branch of VERDICT_REPO but CHECKS_BRANCH that an open pull request into VERDICT_REPO comes from and that holds commits not on its base.
# A branch's base is the one of BASES its head is fewest commits ahead of, then fewest behind, then first listed.
# GIT_SERVER is the URL the repositories are fetched from, https://github.com when unset.
set -uo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=lib.sh
source "$here/lib.sh"
repo=${VERDICT_REPO:?VERDICT_REPO}; branch=${CHECKS_BRANCH:?CHECKS_BRANCH}
pulls_repo=${PULLS_REPO:?PULLS_REPO}; bases=${BASES:?BASES}
server=${GIT_SERVER:-https://github.com}
author=${repo%%/*}
checks=$(live_head "$repo" "$branch")
[ -n "$checks" ] || { echo "VERDICT schedule: UNRESOLVED checks of $repo@$branch"; exit 1; }
echo "LIVE checks=$checks"
dispatched=0 current=0 unresolved=0
unresolved() { echo "UNRESOLVED $*"; unresolved=$((unresolved + 1)); }

# Dispatches a run at commit $1 judged against base $2 unless its latest ci-passed names the live checks commit and base,
# and is completed or was posted by a run that has not ended. $3 names the head in the log.
judge() {
  local sha=$1 base=$2 name=$3 base_sha latest status ext run run_now why
  [ -n "$sha" ] || { unresolved "head of $name judged on $base"; return; }
  base_sha=$(live_head "${base%@*}" "${base#*@}")
  [ -n "$base_sha" ] || { unresolved "base $base of $sha"; return; }
  latest=$(latest_ci_passed "$repo" "$sha")
  [ -n "$latest" ] || { unresolved "ci-passed of $sha"; return; }
  IFS='|' read -r status ext run <<<"$latest"
  if [ "$latest" = none ]; then
    why="it has no ci-passed"
  elif [ "$ext" != "$(external_id "$checks" "$base_sha" "$base")" ]; then
    why="latest ci-passed: $ext"
  elif [ "$status" = completed ]; then
    echo "CURRENT $name $sha on $base"; current=$((current + 1)); return
  elif [ -z "$run" ]; then
    why="its ci-passed is $status and names no run"
  else
    run_now=$(run_status "$repo" "$run")
    [ -n "$run_now" ] || { unresolved "run $run of the $status ci-passed of $sha"; return; }
    if [ "$run_now" != completed ]; then
      echo "CURRENT $name $sha on $base, run $run is $run_now"; current=$((current + 1)); return
    fi
    why="its ci-passed is $status and run $run is completed"
  fi
  if gh workflow run fork-checks.yml -R "$repo" --ref "$branch" -f sha="$sha" -f base="$base" > /dev/null; then
    echo "DISPATCH $name $sha on $base, $why"; dispatched=$((dispatched + 1))
  else
    unresolved "dispatch of $sha on $base"
  fi
}

pulls=$(gh api --paginate "repos/$pulls_repo/pulls?state=open&per_page=100" \
  -q ".[] | select(.user.login == \"$author\" and .head.repo.full_name == \"$repo\") | [.head.sha, .base.ref, .head.ref, .number] | @tsv" 2>/dev/null) \
  || { echo "VERDICT schedule: UNRESOLVED open pull requests of $author in $pulls_repo"; exit 1; }
own=$(gh api --paginate "repos/$repo/pulls?state=open&per_page=100" -q ".[] | select(.head.repo.full_name == \"$repo\") | .head.ref" 2>/dev/null) \
  || { echo "VERDICT schedule: UNRESOLVED open pull requests into $repo"; exit 1; }
own=" ${own//$'\n'/ } "

# The commits of every branch and every base, without trees or blobs, in a scratch repository.
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
git init -q --bare "$work"
git -C "$work" fetch -q --filter=tree:0 "$server/$repo.git" '+refs/heads/*:refs/heads/*' 2>/dev/null \
  || { echo "VERDICT schedule: UNRESOLVED branches of $repo"; exit 1; }
i=0
for b in $bases; do
  git -C "$work" fetch -q --filter=tree:0 "$server/${b%@*}.git" "+refs/heads/${b#*@}:refs/bases/$i" 2>/dev/null \
    || { echo "VERDICT schedule: UNRESOLVED base $b"; exit 1; }
  i=$((i + 1))
done

pulled=" "
while IFS=$'\t' read -r sha ref head_ref number; do
  [ -n "$sha" ] || continue
  judge "$sha" "$pulls_repo@$ref" "pull $number"
  pulled="$pulled$head_ref "
done <<<"$pulls"

unpulled=0
while read -r name sha; do
  [ "$name" = "$branch" ] && continue
  case $pulled in *" $name "*) continue ;; esac
  case $own in *" $name "*) ;; *) unpulled=$((unpulled + 1)); continue ;; esac
  best="" best_ahead=0 best_behind=0 i=0
  for b in $bases; do
    ahead=$(git -C "$work" rev-list --count "refs/bases/$i..$sha") && behind=$(git -C "$work" rev-list --count "$sha..refs/bases/$i") \
      || { unresolved "commits of branch $name against $b"; continue 2; }
    if [ -z "$best" ] || [ "$ahead" -lt "$best_ahead" ] || { [ "$ahead" -eq "$best_ahead" ] && [ "$behind" -lt "$best_behind" ]; }; then
      best=$b best_ahead=$ahead best_behind=$behind
    fi
    i=$((i + 1))
  done
  if [ "$best_ahead" -eq 0 ]; then echo "CONTAINED branch $name in $best"; continue; fi
  judge "$sha" "$best" "branch $name"
done < <(git -C "$work" for-each-ref --format='%(refname:lstrip=2) %(objectname)' refs/heads)
echo "UNPULLED $unpulled branches of $repo with no open pull request from it"
echo "VERDICT schedule: DISPATCHED $dispatched CURRENT $current UNRESOLVED $unresolved"
[ "$unresolved" -eq 0 ]
