#!/usr/bin/env bash
# Tests of the check scripts beside this file, each case on a scratch repository.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export GIT_AUTHOR_NAME=test GIT_AUTHOR_EMAIL=test@example.invalid
export GIT_COMMITTER_NAME=test GIT_COMMITTER_EMAIL=test@example.invalid
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1

failures=0
# expect <case> <exit status> <text the output must hold> <command...>
expect() {
  local name=$1 want=$2 text=$3 out got line
  shift 3
  set +e
  out=$("$@" 2>&1)
  got=$?
  set -e
  if [ "$got" = "$want" ] && grep -qF -- "$text" <<<"$out"; then
    echo "ok $name"
  else
    echo "not ok $name: exit $got, want $want with '$text'. Output:"
    while IFS= read -r line; do echo "  $line"; done <<<"$out"
    failures=$((failures + 1))
  fi
}

# commit <repo> <message> <path=content>... commits on HEAD and prints the sha.
commit() {
  local repo=$1 message=$2 pair
  shift 2
  for pair in "$@"; do
    mkdir -p "$repo/$(dirname "${pair%%=*}")"
    printf '%s\n' "${pair#*=}" >"$repo/${pair%%=*}"
    git -C "$repo" add "${pair%%=*}"
  done
  git -C "$repo" commit -q --allow-empty -m "$message"
  git -C "$repo" rev-parse HEAD
}

# merge_of <repo> <base> <head> makes the merge commit a pull request run checks out.
merge_of() {
  local repo=$1
  git -C "$repo" checkout -q --detach "$2"
  git -C "$repo" merge -q --no-ff --no-edit "$3" >/dev/null
  git -C "$repo" rev-parse HEAD
}

# The merge tree guard.
g=$work/guard
git init -q -b upstream "$g"
in_guard() { (cd "$g" && "$@"); }
r=$(commit "$g" upstream 'src/lib.rs=fn a() {}' '.github/workflows/ci.yml=name: CI')
base=$(commit "$g" checks '.github/workflows/checks.yml=name: Checks' '.github/checks/run.sh=true')
git -C "$g" checkout -q -b unit "$r"
head=$(commit "$g" unit 'src/lib.rs=fn b() {}' '.github/workflows/ci.yml=name: CI edited')
merge=$(merge_of "$g" "$base" "$head")
expect "guard passes a unit merged with the check paths" 0 "PASS merge $merge" \
  in_guard bash "$here/merge-tree-guard.sh" "$merge" "$head"

git -C "$g" checkout -q -b copy "$head"
copy=$(commit "$g" copy '.github/workflows/checks.yml=name: Checks')
merge=$(merge_of "$g" "$base" "$copy")
expect "guard fails a unit that carries a check file" 1 "FAIL the head changes check paths: .github/workflows/checks.yml" \
  in_guard bash "$here/merge-tree-guard.sh" "$merge" "$copy"

git -C "$g" checkout -q -b extra "$head"
extra=$(commit "$g" extra '.github/checks/more.sh=true')
merge=$(merge_of "$g" "$base" "$extra")
expect "guard fails a unit that adds a file beside the check files" 1 "FAIL the head changes check paths: .github/checks/more.sh" \
  in_guard bash "$here/merge-tree-guard.sh" "$merge" "$extra"

git -C "$g" checkout -q -b base-edit "$r"
base_edit=$(commit "$g" base-edit '.github/workflows/checks.yml=name: Checks' '.github/workflows/ci.yml=name: CI by the base')
git -C "$g" checkout -q -b unit-plain "$r"
plain=$(commit "$g" plain 'src/lib.rs=fn d() {}')
merge=$(merge_of "$g" "$base_edit" "$plain")
expect "guard fails a checks base that edits an upstream path" 1 "FAIL the checks base changes paths it did not add: .github/workflows/ci.yml" \
  in_guard bash "$here/merge-tree-guard.sh" "$merge" "$plain"

git -C "$g" checkout -q --detach "$base"
git -C "$g" merge -q --no-ff --no-commit "$head" >/dev/null 2>&1
printf 'changed in the merge\n' >"$g/src/extra.rs"
git -C "$g" add src/extra.rs
git -C "$g" commit -q --no-edit
evil=$(git -C "$g" rev-parse HEAD)
expect "guard fails a merge whose tree holds more than the head and the check paths" 1 "FAIL the merge tree differs from the head tree by more than the check paths: src/extra.rs" \
  in_guard bash "$here/merge-tree-guard.sh" "$evil" "$head"

merge=$(merge_of "$g" "$base" "$head")
expect "guard fails when the merge's second parent is not the head" 1 "FAIL the merge's second parent" \
  in_guard bash "$here/merge-tree-guard.sh" "$merge" "$r"

# The branch record.
up=$work/upstream.git
git init -q -b dijkstra "$up"
u1=$(commit "$up" u1 'src/lib.rs=fn a() {}')
f=$work/fork
git clone -q "$up" "$f"
git -C "$f" checkout -q -b unit/one
h1=$(commit "$f" h1 'src/lib.rs=fn b() {}')
records=$work/records
mkdir -p "$records/unit" "$records/broken"
printf '{"base": {"repository": "upstream", "branch": "dijkstra"}}\n' >"$records/unit/one.json"
printf '{"base": {"repository": "upstream"}}\n' >"$records/broken/field.json"
printf '{"base": {"repository": "upstream", "branch": "gone"}}\n' >"$records/broken/branch.json"
export CHECKS_GIT_URL_PREFIX="$work/"
in_fork() { (cd "$f" && "$@"); }

expect "record passes a base that is an ancestor of the head" 0 "base=$u1" \
  in_fork bash "$here/branch-base.sh" "$records" unit/one "$h1"
expect "record fails a branch with no record" 1 "FAIL no branch record for unit/two" \
  in_fork bash "$here/branch-base.sh" "$records" unit/two "$h1"
expect "record fails a record without a base branch" 1 "FAIL the record for broken/field names no base repository and branch" \
  in_fork bash "$here/branch-base.sh" "$records" broken/field "$h1"
expect "record fails a base branch that does not exist" 1 "FAIL cannot fetch branch gone of upstream" \
  in_fork bash "$here/branch-base.sh" "$records" broken/branch "$h1"
expect "record fails a base equal to the head" 1 "FAIL the base $u1 equals the head" \
  in_fork bash "$here/branch-base.sh" "$records" unit/one "$u1"
u2=$(commit "$up" u2 'src/other.rs=fn z() {}')
expect "record fails a base that moved past the head" 1 "FAIL the base $u2 of upstream dijkstra is not an ancestor of the head $h1" \
  in_fork bash "$here/branch-base.sh" "$records" unit/one "$h1"

# The wait on upstream's CI run, with a fake gh that serves one answer per call.
fake=$work/fake-gh
mkdir -p "$fake"
cat >"$fake/gh" <<'EOF'
#!/usr/bin/env bash
n=$(cat "$FAKE_DIR/calls" 2>/dev/null || echo 0)
n=$((n + 1))
echo "$n" >"$FAKE_DIR/calls"
answer="$FAKE_DIR/answer.$n"
[ -f "$answer" ] || answer="$FAKE_DIR/answer.last"
cat "$answer"
EOF
chmod +x "$fake/gh"
run_json() { # run_json <path> <branch> <status> <conclusion>
  printf '{"id": 7, "path": "%s", "head_branch": "%s", "status": "%s", "conclusion": %s, "created_at": "2026-12-04T00:00:00Z", "html_url": "u"}' "$1" "$2" "$3" "$4"
}
answers() { # answers <run json or empty>... one per call, the last repeats
  rm -f "$fake"/answer.* "$fake/calls"
  local i=0 run
  for run in "$@"; do
    i=$((i + 1))
    printf '{"workflow_runs": [%s]}' "$run" >"$fake/answer.$i"
    cp "$fake/answer.$i" "$fake/answer.last"
  done
}
wait_ci() {
  FAKE_DIR=$fake CHECKS_GH=$fake/gh REPO=o/r HEAD_SHA=abc HEAD_REF=unit/one \
    POLL_SECONDS=0 DEADLINE_SECONDS=2 bash "$here/wait-for-upstream-ci.sh"
}

answers "$(run_json .github/workflows/ci.yml unit/one completed '"success"')"
expect "wait passes a successful upstream run" 0 "PASS upstream run 7" wait_ci
answers "$(run_json .github/workflows/ci.yml unit/one in_progress null)" "$(run_json .github/workflows/ci.yml unit/one completed '"success"')"
expect "wait passes an upstream run that finishes after a poll" 0 "PASS upstream run 7" wait_ci
answers "$(run_json .github/workflows/ci.yml unit/one completed '"failure"')"
expect "wait fails a failed upstream run" 1 "FAIL upstream run 7 concluded failure" wait_ci
answers "$(run_json .github/workflows/ci.yml unit/one completed '"cancelled"')"
expect "wait fails a cancelled upstream run" 1 "FAIL upstream run 7 concluded cancelled" wait_ci
answers ""
expect "wait fails when no upstream run exists" 1 "FAIL no completed run of .github/workflows/ci.yml" wait_ci
answers "$(run_json .github/workflows/ci.yml other/branch completed '"success"')"
expect "wait fails a run of another branch" 1 "FAIL no completed run of .github/workflows/ci.yml" wait_ci
answers "$(run_json .github/workflows/checks.yml unit/one completed '"success"')"
expect "wait fails a run of another workflow" 1 "FAIL no completed run of .github/workflows/ci.yml" wait_ci
answers "$(run_json .github/workflows/ci.yml unit/one in_progress null)"
expect "wait fails a run unfinished at the deadline" 1 "FAIL no completed run of .github/workflows/ci.yml" wait_ci

if [ "$failures" -ne 0 ]; then
  echo "FAIL $failures cases"
  exit 1
fi
echo "PASS every case"
