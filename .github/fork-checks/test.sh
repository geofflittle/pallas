#!/usr/bin/env bash
# Tests the fork checks scripts against scratch git repositories and a stand in for gh, one case per verdict each script can give.
# Usage: bash test.sh
# Each case names the script's exit (pass or fail), a line its output must hold, and for gh a call that must or must not be made.
set -uo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
t="$(mktemp -d)"
trap 'rm -rf "$t"' EXIT
ok=0 n=0

# Records case $1 as passed when the exit $2 is the wanted $3 and the output file $4 holds the line $5.
check() {
  local name=$1 got=$2 want=$3 out=$4 line=$5
  n=$((n + 1))
  if [ "$got" = "$want" ] && grep -qF -- "$line" "$out"; then
    ok=$((ok + 1)); echo "TEST $name ok"
  else
    echo "TEST $name WRONG, exit $got wanted $want with \"$line\""; sed 's/^/  /' "$out"
  fi
}
# Runs a command with its output in $t/out and prints pass or fail.
run() { if "$@" > "$t/out" 2>&1; then echo pass; else echo fail; fi; }

# The stand in for gh: heads, check runs, workflow runs and pull requests come from files under $FAKE as the JSON the API returns,
# filtered by the call's -q through jq, and every call is logged. A failed read prints the API's error body and exits 1, as gh does.
# A check run's external_id is in ext/<sha>, its status in status/<sha> (completed when absent) and its run id in run/<sha> (9 when absent).
# An open pull request into <owner/repo> is a line of pulls/<owner/repo>: head sha, base branch, head repository, head branch, number and author,
# tab separated, and the read of a repository named in pulls-fails fails.
export FAKE="$t/fake"
mkdir -p "$FAKE/bin" "$FAKE/heads" "$FAKE/ext" "$FAKE/status" "$FAKE/run" "$FAKE/runs" "$FAKE/pulls/up" "$FAKE/pulls/fork"
cat > "$FAKE/bin/gh" <<'GH'
#!/usr/bin/env bash
printf '%s\n' "$*" >> "$FAKE/calls"
if [ "$1" = workflow ]; then [ -f "$FAKE/dispatch-fails" ] && exit 1; exit 0; fi
shift
[ "$1" = --paginate ] && shift
method=GET
[ "$1" = -X ] && { method=$2; shift 2; }
path=$1 filter=.
while [ $# -gt 0 ]; do [ "$1" = -q ] && filter=$2; shift; done
body() {
  case $method in
    POST) echo '{"id":101}'; return ;;
    PATCH) jq -n --arg id "${path##*/}" '{id: ($id | tonumber)}'; return ;;
  esac
  case $path in
    repos/*/git/ref/heads/*)
      r=${path#repos/}; f="$FAKE/heads/${r%%/git/ref/heads/*}/${r#*/git/ref/heads/}"
      [ -f "$f" ] || return 1
      jq -n --arg sha "$(cat "$f")" '{object: {sha: $sha}}' ;;
    repos/*/commits/*/check-runs*)
      s=${path#repos/*/commits/}; s=${s%%/*}; f="$FAKE/ext/$s"
      if [ ! -f "$f" ]; then echo '{"check_runs":[]}'; return; fi
      [ "$(cat "$f")" = FAIL ] && return 1
      jq -n --arg ext "$(cat "$f")" --arg status "$(cat "$FAKE/status/$s" 2>/dev/null || echo completed)" \
        --arg run "$(cat "$FAKE/run/$s" 2>/dev/null || echo 9)" \
        '{check_runs: [{id: 1, status: $status, external_id: $ext}, {id: 2, status: $status, external_id: $ext,
          output: {summary: ("Checks on a base. " + (if $run == "" then "" else "Run https://github.com/fork/pallas/actions/runs/" + $run end))}}]}' ;;
    repos/*/actions/runs/*)
      f="$FAKE/runs/${path##*/}"
      [ -f "$f" ] || return 1
      jq -n --arg status "$(cat "$f")" '{status: $status}' ;;
    repos/*/pulls*)
      r=${path#repos/}; r=${r%%/pulls*}
      grep -qxF -- "$r" "$FAKE/pulls-fails" 2>/dev/null && return 1
      [ -f "$FAKE/pulls/$r" ] || { echo '[]'; return; }
      jq -R 'split("\t") | {head: {sha: .[0], repo: {full_name: .[2]}, ref: .[3]}, base: {ref: .[1]},
        number: (.[4] | tonumber), user: {login: .[5]}}' "$FAKE/pulls/$r" | jq -s . ;;
    *) return 1 ;;
  esac
}
out=$(body) || { echo '{"message":"Not Found","status":"404"}'; exit 1; }
jq -r "$filter" <<<"$out"
GH
chmod +x "$FAKE/bin/gh"
export PATH="$FAKE/bin:$PATH"
# Sets the head of branch $2 of repository $1 to $3, or removes it when $3 is empty.
head_of() { mkdir -p "$FAKE/heads/$1/$(dirname "$2")"; if [ -n "$3" ]; then echo "$3" > "$FAKE/heads/$1/$2"; else rm -f "$FAKE/heads/$1/$2"; fi; }
reset_calls() { : > "$FAKE/calls"; }
called() { grep -qF -- "$1" "$FAKE/calls"; }

# A scratch repository: a base commit, a head with one commit on it, and a side branch that conflicts with the head.
repo="$t/repo"
git init -q "$repo"
g() { git -C "$repo" -c user.name=t -c user.email=t@t "$@"; }
mkdir -p "$repo/pallas-primitives/src"
echo 'pub fn a() {}' > "$repo/pallas-primitives/src/a.rs"
g add -A && g commit -q -m base
base=$(g rev-parse HEAD)
echo 'pub fn b() {}' > "$repo/pallas-primitives/src/b.rs"
echo 'pub fn a() { let _ = 1; }' > "$repo/pallas-primitives/src/a.rs"
g add -A && g commit -q -m 'feat: add b'
head=$(g rev-parse HEAD)
g checkout -q -b side "$base"
echo 'pub fn a() { let _ = 2; }' > "$repo/pallas-primitives/src/a.rs"
g commit -q -am 'feat: change a'
side=$(g rev-parse HEAD)
g checkout -q -b planted "$head"
printf 'pub struct Qplant {\n    pub id: u64,\n}\n' > "$repo/pallas-primitives/src/qplant.rs"
g add -A && g commit -q -m 'plant rule-10'
planted=$(g rev-parse HEAD)
g checkout -q --detach "$head"

# range.sh
check range-commits "$(run bash "$here/range.sh" "$repo" "$head" "$base")" pass "$t/out" "VERDICT range: COMMITS 1"
check range-empty "$(run bash "$here/range.sh" "$repo" "$base" "$head")" fail "$t/out" "VERDICT range: EMPTY"
check range-short-hash "$(run bash "$here/range.sh" "$repo" "${head:0:9}" "$base")" fail "$t/out" "VERDICT range: NOT-A-FULL-HASH"

# merge.sh
check merge-clean "$(run bash "$here/merge.sh" "$repo" "$head" "$base")" pass "$t/out" "VERDICT merge: CLEAN"
check merge-conflict "$(run bash "$here/merge.sh" "$repo" "$head" "$side")" fail "$t/out" "CONFLICT pallas-primitives/src/a.rs"

# rules.sh
check rules-clean "$(run bash "$here/rules.sh" "$repo" "$head" "$base")" pass "$t/out" "VERDICT rules: CLEAN files=2"
check rules-plant "$(run bash "$here/rules.sh" "$repo" "$planted" "$base")" fail "$t/out" "FINDING rule-10 pallas-primitives/src/qplant.rs"
check rules-empty "$(run bash "$here/rules.sh" "$repo" "$base" "$base")" fail "$t/out" "VERDICT rules: EMPTY-DIFF"
check rules-base-not-contained "$(run bash "$here/rules.sh" "$repo" "$head" "$side")" fail "$t/out" "FINDING rule-41"

# pinned-tests.sh
check pinned-tests-not-applicable "$(run bash "$here/pinned-tests.sh" "$repo" "$head" "$base")" pass "$t/out" \
  "VERDICT pinned-tests: NOT-APPLICABLE at $head, which defines none of ArrayFields skip_array_rest"
codec="$t/codec"
git init -q "$codec"
mkdir -p "$codec/pallas-codec/src"
printf 'pub struct ArrayFields<'"'"'a, '"'"'b> {}\npub fn skip_array_rest() {}\n' > "$codec/pallas-codec/src/utils.rs"
git -C "$codec" add -A && git -C "$codec" -c user.name=t -c user.email=t@t commit -q -m base
codec_base=$(git -C "$codec" rev-parse HEAD)
echo '// a change' >> "$codec/pallas-codec/src/utils.rs"
git -C "$codec" -c user.name=t -c user.email=t@t commit -q -am change
codec_head=$(git -C "$codec" rev-parse HEAD)
check pinned-tests-plant-does-not-apply "$(run bash "$here/pinned-tests.sh" "$codec" "$codec_head" "$codec_base")" fail "$t/out" "VERDICT rule-28: NO-PLANT-APPLIES"
printf 'echo "VERDICT rule-28: INSTANCES $N"\n' > "$t/rule-28-stub.sh"
check pinned-tests-none "$(N=0 RULE_28="$t/rule-28-stub.sh" run bash "$here/pinned-tests.sh" "$codec" "$codec_head" "$codec_base")" pass "$t/out" "VERDICT pinned-tests: NONE at $codec_head"
check pinned-tests-instances "$(N=1 RULE_28="$t/rule-28-stub.sh" run bash "$here/pinned-tests.sh" "$codec" "$codec_head" "$codec_base")" fail "$t/out" "VERDICT pinned-tests: FAILED (VERDICT rule-28: INSTANCES 1"
printf 'diff --git a/x.rs b/x.rs\n--- a/x.rs\n+++ b/x.rs\n@@ -1 +1 @@\n-a\n+b\n' > "$t/no-items.patch"
check pinned-tests-no-items "$(REFUSAL="$t/no-items.patch" run bash "$here/pinned-tests.sh" "$repo" "$head" "$base")" fail "$t/out" "VERDICT pinned-tests: NO-ITEMS"

# conclude.sh
printf 'jobs:\n  a: {}\n  b: {}\n  verdict: {}\n' > "$t/workflow.yml"
export WORKFLOW="$t/workflow.yml" JOB=verdict
check conclude-unneeded "$(NEEDS='{"a":{"result":"success"}}' run bash "$here/conclude.sh")" pass "$t/out" "UNNEEDED b"
grep -q 'conclusion=failure' "$t/out" && check conclude-unneeded-failure pass pass "$t/out" "UNNEEDED b" || check conclude-unneeded-failure fail pass "$t/out" "conclusion=failure"
check conclude-success "$(NEEDS='{"a":{"result":"success"},"b":{"result":"success"}}' run bash "$here/conclude.sh")" pass "$t/out" "conclusion=success"
check conclude-failure "$(NEEDS='{"a":{"result":"success"},"b":{"result":"failure"}}' run bash "$here/conclude.sh")" pass "$t/out" "conclusion=failure"
check conclude-skipped "$(NEEDS='{"a":{"result":"success"},"b":{"result":"skipped"}}' run bash "$here/conclude.sh")" pass "$t/out" "conclusion=failure"
check conclude-empty "$(NEEDS='{}' run bash "$here/conclude.sh")" pass "$t/out" "conclusion=failure"
check conclude-malformed "$(NEEDS='not json' run bash "$here/conclude.sh")" pass "$t/out" "conclusion=failure"
check conclude-no-workflow "$(WORKFLOW="$t/absent.yml" NEEDS='{"a":{"result":"success"},"b":{"result":"success"}}' run bash "$here/conclude.sh")" pass "$t/out" "conclusion=failure"
printf 'jobs:\n  a: {}\n  b: {}\n  c: {}\n  verdict: {}\n' > "$t/workflow-c.yml"
check conclude-non-blocking "$(WORKFLOW="$t/workflow-c.yml" NON_BLOCKING=c NEEDS='{"a":{"result":"success"},"b":{"result":"success"}}' run bash "$here/conclude.sh")" pass "$t/out" "conclusion=success"
grep -q 'NON-BLOCKING c' "$t/out" && check conclude-non-blocking-named pass pass "$t/out" "NON-BLOCKING c" || check conclude-non-blocking-named fail pass "$t/out" "NON-BLOCKING c"
check conclude-non-blocking-needed "$(WORKFLOW="$t/workflow-c.yml" NON_BLOCKING=c NEEDS='{"a":{"result":"success"},"b":{"result":"success"},"c":{"result":"failure"}}' run bash "$here/conclude.sh")" pass "$t/out" "conclusion=failure"
check conclude-non-blocking-other "$(WORKFLOW="$t/workflow-c.yml" NON_BLOCKING=b NEEDS='{"a":{"result":"success"},"b":{"result":"success"}}' run bash "$here/conclude.sh")" pass "$t/out" "UNNEEDED c"
unset WORKFLOW JOB

# post.sh
C=cccccccccccccccccccccccccccccccccccccccc B=bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb S=5555555555555555555555555555555555555555
export VERDICT_REPO=fork/pallas CHECKS_BRANCH=checks SHA=$S BASE=up/pallas@dev CHECKS=$C DETAILS_URL=https://example.invalid/run
head_of fork/pallas main 3333333333333333333333333333333333333333
head_of fork/pallas checks $C
head_of up/pallas dev $B
reset_calls
check post-start "$(run bash "$here/post.sh" start)" pass "$t/out" "check-run=101"
called "status=in_progress" && called "external_id=checks=$C base=$B base_ref=up/pallas@dev" && called "head_sha=$S" \
  && called "Run https://example.invalid/run" \
  && check post-start-call pass pass "$t/out" "posting=true" || check post-start-call fail pass "$t/out" "the in_progress call"
reset_calls
head_of fork/pallas checks 1111111111111111111111111111111111111111
check post-start-not-checks-head "$(run bash "$here/post.sh" start)" pass "$t/out" "posting=false"
called "-X POST" && check post-start-not-checks-head-call fail pass "$t/out" "no POST call" || check post-start-not-checks-head-call pass pass "$t/out" "posting=false"
head_of fork/pallas checks $C
head_of up/pallas dev ""
reset_calls
check post-start-base-unresolved "$(run bash "$here/post.sh" start)" fail "$t/out" "VERDICT post: FAILURE the base up/pallas@dev did not resolve"
called "external_id=checks=$C base=unresolved" && called "conclusion=failure" \
  && check post-start-base-unresolved-call pass pass "$t/out" "did not resolve" || check post-start-base-unresolved-call fail pass "$t/out" "the failure call"
head_of up/pallas dev $B
export BASE_SHA=$B POSTING=true CHECK_RUN=101 CONCLUSION=success
reset_calls
check post-finish-success "$(run bash "$here/post.sh" finish)" pass "$t/out" "VERDICT post: COMPLETED success"
called "-X PATCH repos/fork/pallas/check-runs/101" && called "conclusion=success" && called "external_id=checks=$C base=$B base_ref=up/pallas@dev" \
  && called "Run https://example.invalid/run" \
  && check post-finish-success-call pass pass "$t/out" "COMPLETED" || check post-finish-success-call fail pass "$t/out" "the PATCH call"
reset_calls
check post-finish-failure "$(CONCLUSION=failure run bash "$here/post.sh" finish)" fail "$t/out" "VERDICT post: COMPLETED failure"
called "conclusion=failure" && check post-finish-failure-call pass pass "$t/out" "COMPLETED" || check post-finish-failure-call fail pass "$t/out" "the failure PATCH"
reset_calls
check post-finish-unknown-conclusion "$(CONCLUSION=cancelled run bash "$here/post.sh" finish)" fail "$t/out" "VERDICT post: COMPLETED failure"
reset_calls
check post-finish-no-id "$(CHECK_RUN='' run bash "$here/post.sh" finish)" pass "$t/out" "VERDICT post: COMPLETED success"
called "-X POST repos/fork/pallas/check-runs" && called "status=completed" \
  && check post-finish-no-id-call pass pass "$t/out" "COMPLETED" || check post-finish-no-id-call fail pass "$t/out" "the completed POST"
head_of fork/pallas checks 1111111111111111111111111111111111111111
reset_calls
check post-finish-checks-moved "$(run bash "$here/post.sh" finish)" fail "$t/out" "VERDICT post: WITHHELD the checks branch checks moved"
called "-X" && check post-finish-checks-moved-call fail pass "$t/out" "no post" || check post-finish-checks-moved-call pass pass "$t/out" "WITHHELD"
head_of fork/pallas checks $C
head_of up/pallas dev 2222222222222222222222222222222222222222
reset_calls
check post-finish-base-moved "$(run bash "$here/post.sh" finish)" fail "$t/out" "VERDICT post: WITHHELD the base up/pallas@dev moved"
called "-X" && check post-finish-base-moved-call fail pass "$t/out" "no post" || check post-finish-base-moved-call pass pass "$t/out" "WITHHELD"
head_of up/pallas dev $B
reset_calls
check post-finish-not-posting "$(POSTING=false run bash "$here/post.sh" finish)" pass "$t/out" "VERDICT post: NONE conclusion success"
called "-X" && check post-finish-not-posting-call fail pass "$t/out" "no post" || check post-finish-not-posting-call pass pass "$t/out" "NONE"
check post-refuses-short-sha "$(SHA=${S:0:9} run bash "$here/post.sh" start)" fail "$t/out" "VERDICT post: REFUSED"
unset SHA BASE CHECKS DETAILS_URL BASE_SHA POSTING CHECK_RUN CONCLUSION

# schedule.sh
# A scratch server: up/pallas holds the bases dev and next, one commit past dev, and fork/pallas holds the heads
# and the checks branch, which shares no history with them.
server="$t/server"
up="$t/up"
git init -q -b dev "$up"
u() { git -C "$up" -c user.name=t -c user.email=t@t "$@"; }
echo a > "$up/f"
u add -A && u commit -q -m dev
u checkout -q -b next
echo b >> "$up/f"
u commit -q -am next
mkdir -p "$server/up" "$server/fork"
git clone -q --bare "$up" "$server/up/pallas.git"
git init -q --bare "$server/fork/pallas.git"
fork="$t/fork"
git clone -q "$up" "$fork"
f() { git -C "$fork" -c user.name=t -c user.email=t@t "$@"; }
# Commits a change on a new branch $1 from $2, committed $3 seconds ago.
unit() {
  f checkout -q -b "$1" "$2"
  echo "$1" >> "$fork/f"
  GIT_COMMITTER_DATE="@$(($(date +%s) - $3)) +0000" f commit -q -am "$1"
}
unit unit/one origin/dev 60
unit unit/next origin/next 60
unit unit/pulled origin/dev 60
unit unit/old origin/dev $((30 * 86400))
unit unit/unpulled origin/dev 60
f branch -q unit/merged origin/dev
f checkout -q --orphan checks
f commit -q -m checks
for b in checks unit/one unit/next unit/pulled unit/old unit/unpulled unit/merged; do f push -q "$server/fork/pallas.git" "$b:refs/heads/$b"; done
C=$(f rev-parse checks) U=$(f rev-parse unit/one) N=$(f rev-parse unit/next) PU=$(f rev-parse unit/pulled) O=$(f rev-parse unit/old)
UP=$(f rev-parse unit/unpulled)
DEV=$(u rev-parse dev) NEXT=$(u rev-parse next)
P1=6666666666666666666666666666666666666666 P2=7777777777777777777777777777777777777777
head_of fork/pallas checks "$C"
head_of up/pallas dev "$DEV"
head_of up/pallas next "$NEXT"
export PULLS_REPO=up/pallas BASES="up/pallas@dev up/pallas@next" GIT_SERVER="$server"
reset_calls
check schedule-no-pulls "$(run bash "$here/schedule.sh")" pass "$t/out" "VERDICT schedule: DISPATCHED 0 CURRENT 0 UNRESOLVED 0"
called "workflow run" && check schedule-no-pulls-call fail pass "$t/out" "no dispatch" || check schedule-no-pulls-call pass pass "$t/out" "DISPATCHED 0"
# Pull 13 comes from another repository and pull 14 from another author. The pull into fork/pallas from other/pallas
# names a head branch that fork/pallas also holds, and unit/unpulled has no pull of its own.
printf '%s\tnext\tfork/pallas\tunit/pulled\t12\tfork\n%s\tdev\tother/pallas\twork\t13\tfork\n%s\tdev\tfork/pallas\twork\t14\tother\n' \
  "$PU" "$P1" "$P2" > "$FAKE/pulls/up/pallas"
printf '%s\tchecks\tfork/pallas\t%s\t%s\tfork\n' "$U" unit/one 3 "$N" unit/next 4 "$O" unit/old 5 "$DEV" unit/merged 6 "$PU" unit/pulled 7 \
  > "$FAKE/pulls/fork/pallas"
printf '%s\tchecks\tother/pallas\tunit/unpulled\t8\tother\n' "$P1" >> "$FAKE/pulls/fork/pallas"
reset_calls
check schedule-none "$(run bash "$here/schedule.sh")" pass "$t/out" "VERDICT schedule: DISPATCHED 4 CURRENT 0 UNRESOLVED 0"
called "workflow run fork-checks.yml -R fork/pallas --ref checks -f sha=$U -f base=up/pallas@dev" \
  && check schedule-branch-call pass pass "$t/out" "DISPATCH branch unit/one $U" || check schedule-branch-call fail pass "$t/out" "the dev dispatch of unit/one"
called "-f sha=$N -f base=up/pallas@next" \
  && check schedule-nearest-base-call pass pass "$t/out" "DISPATCH branch unit/next $N" || check schedule-nearest-base-call fail pass "$t/out" "the next dispatch of unit/next"
called "-f sha=$PU -f base=up/pallas@next" && ! called "-f sha=$PU -f base=up/pallas@dev" \
  && check schedule-pull-base-call pass pass "$t/out" "DISPATCH pull 12 $PU" || check schedule-pull-base-call fail pass "$t/out" "one dispatch of unit/pulled, on next"
called "-f sha=$P1" && check schedule-other-repo-call fail pass "$t/out" "no dispatch of pull 13" || check schedule-other-repo-call pass pass "$t/out" "DISPATCHED 4"
called "-f sha=$P2" && check schedule-other-author-call fail pass "$t/out" "no dispatch of pull 14" || check schedule-other-author-call pass pass "$t/out" "DISPATCHED 4"
called "-f sha=$O -f base=up/pallas@dev" \
  && check schedule-old-call pass pass "$t/out" "DISPATCH branch unit/old $O" || check schedule-old-call fail pass "$t/out" "the dev dispatch of unit/old"
called "-f sha=$UP" && check schedule-unpulled-call fail pass "$t/out" "no dispatch of unit/unpulled" \
  || check schedule-unpulled-call pass pass "$t/out" "UNPULLED 1 branches of fork/pallas with no open pull request from it"
called "-f sha=$DEV" && check schedule-contained-call fail pass "$t/out" "no dispatch of unit/merged" \
  || check schedule-contained-call pass pass "$t/out" "CONTAINED branch unit/merged in up/pallas@dev"
called "-f sha=$C" && check schedule-checks-branch-call fail pass "$t/out" "no dispatch of the checks branch" \
  || check schedule-checks-branch-call pass pass "$t/out" "LIVE checks=$C"
echo "checks=$C base=$DEV base_ref=up/pallas@dev" > "$FAKE/ext/$U"
echo "checks=$C base=$NEXT base_ref=up/pallas@next" > "$FAKE/ext/$N"
echo "checks=$C base=$NEXT base_ref=up/pallas@next" > "$FAKE/ext/$PU"
echo "checks=$C base=$DEV base_ref=up/pallas@dev" > "$FAKE/ext/$O"
reset_calls
check schedule-current "$(run bash "$here/schedule.sh")" pass "$t/out" "VERDICT schedule: DISPATCHED 0 CURRENT 4 UNRESOLVED 0"
called "workflow run" && check schedule-current-call fail pass "$t/out" "no dispatch" || check schedule-current-call pass pass "$t/out" "CURRENT"
echo "checks=1111111111111111111111111111111111111111 base=$DEV base_ref=up/pallas@dev" > "$FAKE/ext/$U"
check schedule-stale-checks "$(run bash "$here/schedule.sh")" pass "$t/out" "DISPATCH branch unit/one $U on up/pallas@dev"
echo "checks=$C base=2222222222222222222222222222222222222222 base_ref=up/pallas@dev" > "$FAKE/ext/$U"
check schedule-stale-base "$(run bash "$here/schedule.sh")" pass "$t/out" "DISPATCH branch unit/one $U on up/pallas@dev"
echo "7505bf49-f841-57bc-ae67-821bf5ae5d52" > "$FAKE/ext/$U"
check schedule-in-tree-verdict "$(run bash "$here/schedule.sh")" pass "$t/out" "DISPATCH branch unit/one $U on up/pallas@dev"
echo "checks=$C base=$DEV base_ref=up/pallas@dev" > "$FAKE/ext/$U"
echo in_progress > "$FAKE/status/$U"
echo 77 > "$FAKE/run/$U"
echo in_progress > "$FAKE/runs/77"
reset_calls
check schedule-running "$(run bash "$here/schedule.sh")" pass "$t/out" "CURRENT branch unit/one $U on up/pallas@dev, run 77 is in_progress"
called "workflow run" && check schedule-running-call fail pass "$t/out" "no dispatch" || check schedule-running-call pass pass "$t/out" "CURRENT"
echo completed > "$FAKE/runs/77"
check schedule-run-ended "$(run bash "$here/schedule.sh")" pass "$t/out" "DISPATCH branch unit/one $U on up/pallas@dev, its ci-passed is in_progress and run 77 is completed"
rm "$FAKE/runs/77"
check schedule-run-unread "$(run bash "$here/schedule.sh")" fail "$t/out" "UNRESOLVED run 77 of the in_progress ci-passed of $U"
echo '' > "$FAKE/run/$U"
check schedule-no-run "$(run bash "$here/schedule.sh")" pass "$t/out" "DISPATCH branch unit/one $U on up/pallas@dev, its ci-passed is in_progress and names no run"
rm "$FAKE/status/$U" "$FAKE/run/$U"
echo FAIL > "$FAKE/ext/$U"
check schedule-read-fails "$(run bash "$here/schedule.sh")" fail "$t/out" "UNRESOLVED ci-passed of $U"
echo "checks=$C base=$DEV base_ref=up/pallas@dev" > "$FAKE/ext/$U"
head_of up/pallas next ""
check schedule-base-unresolved "$(run bash "$here/schedule.sh")" fail "$t/out" "UNRESOLVED base up/pallas@next of $N"
head_of up/pallas next "$NEXT"
touch "$FAKE/dispatch-fails"
echo "checks=1111111111111111111111111111111111111111 base=$DEV base_ref=up/pallas@dev" > "$FAKE/ext/$U"
check schedule-dispatch-fails "$(run bash "$here/schedule.sh")" fail "$t/out" "UNRESOLVED dispatch of $U"
rm "$FAKE/dispatch-fails"
reset_calls
echo up/pallas > "$FAKE/pulls-fails"
check schedule-pulls-unread "$(run bash "$here/schedule.sh")" fail "$t/out" "VERDICT schedule: UNRESOLVED open pull requests of fork in up/pallas"
called "workflow run" && check schedule-pulls-unread-call fail pass "$t/out" "no dispatch" || check schedule-pulls-unread-call pass pass "$t/out" "UNRESOLVED"
echo fork/pallas > "$FAKE/pulls-fails"
reset_calls
check schedule-fork-pulls-unread "$(run bash "$here/schedule.sh")" fail "$t/out" "VERDICT schedule: UNRESOLVED open pull requests into fork/pallas"
called "workflow run" && check schedule-fork-pulls-unread-call fail pass "$t/out" "no dispatch" || check schedule-fork-pulls-unread-call pass pass "$t/out" "UNRESOLVED"
rm "$FAKE/pulls-fails"
check schedule-branches-unread "$(GIT_SERVER="$t/absent" run bash "$here/schedule.sh")" fail "$t/out" "VERDICT schedule: UNRESOLVED branches of fork/pallas"
check schedule-base-unread "$(BASES="up/pallas@dev up/pallas@gone" run bash "$here/schedule.sh")" fail "$t/out" "VERDICT schedule: UNRESOLVED base up/pallas@gone"
head_of fork/pallas checks ""
check schedule-checks-unresolved "$(run bash "$here/schedule.sh")" fail "$t/out" "VERDICT schedule: UNRESOLVED checks of fork/pallas@checks"
head_of fork/pallas checks "$C"

# mutants.sh
# The stand in for cargo: "metadata" prints $MFAKE/metadata.json, "mutants --list" prints $MFAKE/list.json, a mutants run
# naming a feature its package lacks in the metadata exits 4 as cargo-mutants does, and any other mutants run
# writes the outcomes file named by $MFAKE/<package>@<features>, lines of a mutant name (or baseline) and its summary (with optional :Test or :Build phase), tab separated,
# prints a MISSED line per missed mutant as cargo-mutants does, and exits with the number in that file's .exit, 0 when absent. Every call is logged.
export MFAKE="$t/mfake"
mkdir -p "$MFAKE/bin"
cat > "$MFAKE/bin/cargo" <<'CARGO'
#!/usr/bin/env bash
printf '%s\n' "$*" >> "$MFAKE/calls"
case $1 in
  metadata) cat "$MFAKE/metadata.json"; exit ;;
  mutants) shift ;;
  *) exit 1 ;;
esac
list=false pkg="" features="" out=""
while [ $# -gt 0 ]; do
  case $1 in
    --list) list=true ;;
    --package) pkg=$2; shift ;;
    --features) features=$2; shift ;;
    --output) out=$2; shift ;;
  esac
  shift
done
if $list; then cat "$MFAKE/list.json"; exit; fi
for feature in ${features//,/ }; do
  jq -e --arg p "$pkg" --arg f "$feature" '.packages[] | select(.name == $p) | .features | has($f)' "$MFAKE/metadata.json" > /dev/null \
    || { echo "error: the package '$pkg' does not contain this feature: $feature" >&2; exit 4; }
done
spec="$MFAKE/$pkg@$features"
if [ -f "$spec" ]; then
  mkdir -p "$out/mutants.out"
  jq -R 'split("\t") | (.[1] | split(":")) as $s
    | {scenario: (if .[0] == "baseline" then "Baseline" else {Mutant: {name: .[0]}} end), summary: $s[0],
       phase_results: (if $s[1] == "Test" then [{phase: "Build", process_status: "Success"}, {phase: "Test", process_status: $s[0]}]
         elif $s[1] == "Build" then [{phase: "Build", process_status: $s[0]}] else [] end)}' "$spec" \
    | jq -s '{outcomes: .}' > "$out/mutants.out/outcomes.json"
  awk -F'\t' '$2 == "MissedMutant" { print "MISSED " $1 }' "$spec" >&2
fi
exit "$(cat "$spec.exit" 2>/dev/null || echo 0)"
CARGO
chmod +x "$MFAKE/bin/cargo"
printf 'jobs:\n  ci-test:\n    steps:\n      - run: cargo build --workspace --all-targets\n      - run: cargo test --workspace\n      - run: cargo test -p pallas-primitives -p other -p pallas-txbuilder --features unstable\n      - run: cargo test -p pallas-traverse -p pallas-txbuilder --features unstable,blueprint\n' > "$t/ci.yml"
# pallas-traverse depends on pallas-primitives, pallas-txbuilder on pallas-traverse, build-user through its build script and dev-user
# through its tests. dev-chain depends on dev-user alone, and registry-user on a pallas-primitives that is not the workspace's.
jq -n '{packages: [
  {name: "pallas-primitives", features: {default: ["json"], json: ["serde_json"], serde_json: ["dep:serde_json"], unstable: [], blueprint: []}, dependencies: []},
  {name: "pallas-traverse", features: {unstable: []}, dependencies: [{name: "pallas-primitives", kind: null, path: "/w/pallas-primitives"}]},
  {name: "pallas-txbuilder", features: {blueprint: []}, dependencies: [{name: "pallas-traverse", kind: null, path: "/w/pallas-traverse"}]},
  {name: "build-user", features: {unstable: []}, dependencies: [{name: "pallas-primitives", kind: "build", path: "/w/pallas-primitives"}]},
  {name: "dev-user", features: {}, dependencies: [{name: "pallas-primitives", kind: "dev", path: "/w/pallas-primitives"}]},
  {name: "dev-chain", features: {unstable: []}, dependencies: [{name: "dev-user", kind: null, path: "/w/dev-user"}]},
  {name: "registry-user", features: {unstable: []}, dependencies: [{name: "pallas-primitives", kind: null, source: "registry+https://github.com/rust-lang/crates.io-index"}]}
]}' > "$MFAKE/metadata.json"
M1='pallas-primitives/src/a.rs:1:14: replace a with ()' M2='pallas-primitives/src/b.rs:1:14: replace b with ()'
jq -n --arg m1 "$M1" --arg m2 "$M2" '[$m1, $m2] | map({name: ., package: "pallas-primitives", file: (split(":")[0]),
  span: {start: {line: (split(":")[1] | tonumber)}}})' > "$MFAKE/list.json"
# Writes the outcomes of the run of pallas-primitives with features $1: the baseline's summary $2, then M1's $3 and M2's $4, each left out when empty.
outcomes() {
  { echo "baseline	$2"; [ -z "$3" ] || echo "$M1	$3"; [ -z "$4" ] || echo "$M2	$4"; } > "$MFAKE/pallas-primitives@$1"
  rm -f "$MFAKE/pallas-primitives@$1.exit"
}
mutants() { : > "$MFAKE/calls"; PATH="$MFAKE/bin:$PATH" WORKFLOW="$t/ci.yml" EXCLUDE="$t/exclude" OUT="$t/mutants-out" run bash "$here/mutants.sh" "$repo" "$@"; }
: > "$t/exclude"
g checkout -q -b docs "$head"
echo notes > "$repo/NOTES.md"
g add -A && g commit -q -m notes
docs=$(g rev-parse HEAD)
g checkout -q --detach "$head"
check mutants-no-rust-change "$(mutants "$docs" "$head")" pass "$t/out" "VERDICT mutants: NO-RUST-CHANGE between $head and $docs"
echo '[]' > "$MFAKE/list.json.none"
cp "$MFAKE/list.json" "$MFAKE/list.json.two"
cp "$MFAKE/list.json.none" "$MFAKE/list.json"
check mutants-none "$(mutants "$head" "$base")" pass "$t/out" "VERDICT mutants: NONE in the changed lines"
cp "$MFAKE/list.json.two" "$MFAKE/list.json"
outcomes "" Success CaughtMutant Unviable
outcomes unstable Success CaughtMutant CaughtMutant
check mutants-caught "$(mutants "$head" "$base")" pass "$t/out" "VERDICT mutants: CLEAN mutants=2 caught=2 unviable=0 runs=2"
grep -qx -- "mutants --in-place --in-diff $t/mutants-out/diff --package pallas-primitives --features unstable --test-package pallas-primitives,build-user,pallas-traverse --timeout 120 --output $t/mutants-out/run-2 --no-shuffle --colors=never --annotations=none" "$MFAKE/calls" \
  && check mutants-feature-call pass pass "$t/out" "CLEAN" || check mutants-feature-call fail pass "$MFAKE/calls" "the run with --features unstable"
grep -qx -- "mutants --in-place --in-diff $t/mutants-out/diff --package pallas-primitives --test-package pallas-primitives,build-user,dev-user,pallas-traverse,pallas-txbuilder --timeout 120 --output $t/mutants-out/run-1 --no-shuffle --colors=never --annotations=none" "$MFAKE/calls" \
  && check mutants-tests-call pass pass "$t/out" "CLEAN" || check mutants-tests-call fail pass "$MFAKE/calls" "the run with --test-package of the dependents"
check mutants-left-out "$(mutants "$head" "$base")" pass "$t/out" "LEFT-OUT pallas-primitives features blueprint, which"
line="TESTS pallas-primitives: pallas-primitives,build-user,dev-user,pallas-traverse,pallas-txbuilder"
grep -qxF -- "$line" "$t/out" && check mutants-tests-dependents pass pass "$t/out" "$line" || check mutants-tests-dependents fail pass "$t/out" "$line"
line="TESTS pallas-primitives: pallas-primitives,build-user,pallas-traverse"
grep -qxF -- "$line" "$t/out" && check mutants-tests-feature pass pass "$t/out" "$line" || check mutants-tests-feature fail pass "$t/out" "$line"
check mutants-tests-left-out pass pass "$t/out" "LEFT-OUT tests of dev-user,pallas-txbuilder in run 2, which lack a feature of unstable"
grep '^TESTS' "$t/out" | grep -q dev-chain && check mutants-tests-dev-chain fail pass "$t/out" "no TESTS line naming dev-chain" \
  || check mutants-tests-dev-chain pass pass "$t/out" "TESTS pallas-primitives:"
grep '^TESTS' "$t/out" | grep -q registry-user && check mutants-tests-registry fail pass "$t/out" "no TESTS line naming registry-user" \
  || check mutants-tests-registry pass pass "$t/out" "TESTS pallas-primitives:"
outcomes "" Success MissedMutant MissedMutant
outcomes unstable Success CaughtMutant MissedMutant
GITHUB_STEP_SUMMARY="$t/summary"
export GITHUB_STEP_SUMMARY
check mutants-missed "$(mutants "$head" "$base")" fail "$t/out" "MISSED pallas-primitives/src/b.rs:1: replace b with ()"
grep -q "MISSED pallas-primitives/src/a.rs" "$t/out" && check mutants-missed-caught-under-one fail pass "$t/out" "no MISSED line for a.rs" \
  || check mutants-missed-caught-under-one pass pass "$t/out" "VERDICT mutants: MISSED 1 of 2"
check mutants-missed-summary "$([ -f "$t/summary" ] && echo pass || echo fail)" pass "$t/summary" "MISSED pallas-primitives/src/b.rs:1: replace b with ()"
check mutants-timing "$(mutants "$head" "$base")" fail "$t/out" "TIMING mutants:"
unset GITHUB_STEP_SUMMARY
outcomes "" Success MissedMutant CaughtMutant
outcomes unstable Success Unviable CaughtMutant
check mutants-missed-unviable-under-one "$(mutants "$head" "$base")" pass "$t/out" "VERDICT mutants: CLEAN mutants=2 caught=1 unviable=1 runs=2"
grep -q "MISSED pallas-primitives/src/a.rs" "$t/out" && check mutants-unviable-not-listed fail pass "$t/out" "no MISSED line for a.rs" \
  || check mutants-unviable-not-listed pass pass "$t/out" "unviable=1"
echo 'replace b with' > "$t/exclude"
mutants "$head" "$base" > /dev/null
grep -q -- "--exclude-re replace b with" "$MFAKE/calls" \
  && check mutants-exclude-call pass pass "$MFAKE/calls" "--exclude-re" || check mutants-exclude-call fail pass "$MFAKE/calls" "--exclude-re replace b with"
: > "$t/exclude"
outcomes "" Success CaughtMutant MissedMutant
outcomes unstable Success CaughtMutant Timeout:Test
echo 3 > "$MFAKE/pallas-primitives@unstable.exit"
check mutants-test-timeout-caught "$(mutants "$head" "$base")" pass "$t/out" "VERDICT mutants: CLEAN mutants=2 caught=2 unviable=0 runs=2"
grep -qxF -- "TIMEOUT $M2 in run 2, pallas-primitives with unstable, counted caught" "$t/out" \
  && check mutants-test-timeout-named pass pass "$t/out" "counted caught" || check mutants-test-timeout-named fail pass "$t/out" "TIMEOUT $M2"
grep -q "MISSED pallas-primitives/src/b.rs" "$t/out" && check mutants-test-timeout-not-missed fail pass "$t/out" "no MISSED line for b.rs" \
  || check mutants-test-timeout-not-missed pass pass "$t/out" "caught=2"
outcomes "" Success CaughtMutant Unviable
outcomes unstable Success CaughtMutant Timeout:Test
echo 3 > "$MFAKE/pallas-primitives@unstable.exit"
check mutants-test-timeout-over-unviable "$(mutants "$head" "$base")" pass "$t/out" "VERDICT mutants: CLEAN mutants=2 caught=2 unviable=0 runs=2"
outcomes "" Success MissedMutant MissedMutant
outcomes unstable Success MissedMutant Timeout:Test
echo 3 > "$MFAKE/pallas-primitives@unstable.exit"
check mutants-test-timeout-with-missed "$(mutants "$head" "$base")" fail "$t/out" "VERDICT mutants: MISSED 1 of 2, caught=1 unviable=0 runs=2"
grep -q "MISSED pallas-primitives/src/b.rs" "$t/out" && check mutants-test-timeout-with-missed-only-other fail pass "$t/out" "no MISSED line for b.rs" \
  || check mutants-test-timeout-with-missed-only-other pass pass "$t/out" "MISSED pallas-primitives/src/a.rs:1: replace a with ()"
outcomes "" Success CaughtMutant Timeout:Build
echo 3 > "$MFAKE/pallas-primitives@.exit"
outcomes unstable Success CaughtMutant CaughtMutant
check mutants-build-timeout "$(mutants "$head" "$base")" fail "$t/out" "VERDICT mutants: FAILED"
grep -q "timed out" "$t/out" && check mutants-build-timeout-named pass pass "$t/out" "timed out" || check mutants-build-timeout-named fail pass "$t/out" "timed out"
outcomes "" Success CaughtMutant Timeout
echo 3 > "$MFAKE/pallas-primitives@.exit"
check mutants-timeout-no-phases "$(mutants "$head" "$base")" fail "$t/out" "VERDICT mutants: FAILED"
outcomes "" Success CaughtMutant CaughtMutant
echo 3 > "$MFAKE/pallas-primitives@.exit"
check mutants-exit-3-no-timeout "$(mutants "$head" "$base")" fail "$t/out" "VERDICT mutants: FAILED"
outcomes "" Timeout:Test "" ""
echo 4 > "$MFAKE/pallas-primitives@.exit"
check mutants-baseline-timeout "$(mutants "$head" "$base")" fail "$t/out" "VERDICT mutants: FAILED"
grep -q "baseline Timeout" "$t/out" && check mutants-baseline-timeout-named pass pass "$t/out" "baseline Timeout" || check mutants-baseline-timeout-named fail pass "$t/out" "baseline Timeout"
outcomes "" Failure "" ""
echo 4 > "$MFAKE/pallas-primitives@.exit"
check mutants-baseline-fails "$(mutants "$head" "$base")" fail "$t/out" "baseline"
outcomes "" Success CaughtMutant ""
check mutants-partial "$(mutants "$head" "$base")" fail "$t/out" "VERDICT mutants: FAILED"
rm "$MFAKE/pallas-primitives@"
check mutants-no-outcomes "$(mutants "$head" "$base")" fail "$t/out" "no outcomes file"
outcomes "" Success CaughtMutant CaughtMutant
echo 1 > "$MFAKE/pallas-primitives@.exit"
check mutants-usage-exit "$(mutants "$head" "$base")" fail "$t/out" "VERDICT mutants: FAILED"
M3='pallas-txbuilder/src/c.rs:1:14: replace c with ()'
jq -n --arg m3 "$M3" '[{name: $m3, package: "pallas-txbuilder", file: "pallas-txbuilder/src/c.rs", span: {start: {line: 1}}}]' > "$MFAKE/list.json"
printf 'baseline\tSuccess\n%s\tCaughtMutant\n' "$M3" > "$MFAKE/pallas-txbuilder@"
cp "$MFAKE/pallas-txbuilder@" "$MFAKE/pallas-txbuilder@blueprint"
check mutants-undeclared-feature "$(mutants "$head" "$base")" pass "$t/out" "VERDICT mutants: CLEAN mutants=1 caught=1 unviable=0 runs=2"
calls=$(awk '{ for (i = 1; i < NF; i++) if ($i == "--package") printf "%s@%s ", $(i + 1), ($(i + 2) == "--features" ? $(i + 3) : "default") }' "$MFAKE/calls")
[ "$calls" = "pallas-txbuilder@default pallas-txbuilder@blueprint " ] && check mutants-undeclared-feature-calls pass pass "$MFAKE/calls" "--features blueprint" \
  || check mutants-undeclared-feature-calls fail pass "$MFAKE/calls" "runs of pallas-txbuilder with default features and blueprint alone, got $calls"
echo 'not json' > "$MFAKE/list.json"
check mutants-list-unread "$(mutants "$head" "$base")" fail "$t/out" "VERDICT mutants: FAILED"
unset MFAKE

if [ "$n" -gt 0 ] && [ "$ok" -eq "$n" ]; then
  echo "VERDICT test: PASSED $ok of $n"
else
  echo "VERDICT test: FAILED $((n - ok)) of $n"
  exit 1
fi
