#!/usr/bin/env bash
# Waits for the head's own pull request run of upstream's CI workflow and passes only when it succeeded.
# Reads REPO, HEAD_SHA and HEAD_REF, and optionally WORKFLOW_PATH, POLL_SECONDS and DEADLINE_SECONDS.
set -euo pipefail

fail() {
  echo "FAIL $*"
  exit 1
}

gh=${CHECKS_GH:-gh}
path=${WORKFLOW_PATH:-.github/workflows/ci.yml}
poll=${POLL_SECONDS:-30}
deadline=$((SECONDS + ${DEADLINE_SECONDS:-3000}))
last=none

while :; do
  runs=$("$gh" api "repos/$REPO/actions/runs?head_sha=$HEAD_SHA&event=pull_request&per_page=100") ||
    fail "cannot list the runs at $HEAD_SHA"
  run=$(jq -c --arg path "$path" --arg branch "$HEAD_REF" \
    '[.workflow_runs[] | select(.path == $path and .head_branch == $branch)] | sort_by(.created_at) | last' <<<"$runs") ||
    fail "cannot read the runs at $HEAD_SHA"
  if [ "$run" != null ]; then
    read -r id status conclusion url < <(jq -r '"\(.id) \(.status) \(.conclusion) \(.html_url)"' <<<"$run")
    last="run $id $status"
    if [ "$status" = completed ]; then
      [ "$conclusion" = success ] || fail "upstream run $id concluded $conclusion: $url"
      echo "PASS upstream run $id concluded success: $url"
      exit 0
    fi
  fi
  [ "$SECONDS" -lt "$deadline" ] ||
    fail "no completed run of $path for $HEAD_REF at $HEAD_SHA before the deadline (last seen: $last)"
  sleep "$poll"
done
