#!/usr/bin/env bash
# Runs cargo-mutants over the lines a head changes since its merge base with its base, once per package and feature set the ci-test job tests it with, against the tests of the package and of the workspace packages depending on it, and lists each mutant every run misses.
# Usage: WORKFLOW=<the workflow holding the ci-test job> bash mutants.sh <repo checked out at the head> <head sha> <base sha>
# EXCLUDE names the file of mutant name patterns to leave out, one per line, and OUT the directory for the diff, each run's output and its log.
set -uo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo=${1:?repo}; head=${2:?head}; base=${3:?base}
workflow=${WORKFLOW:?WORKFLOW}; exclude_file=${EXCLUDE:-$here/mutants-exclude}; out=${OUT:-$(mktemp -d)}
start=$SECONDS runs=0 total=0
mkdir -p "$out" && out=$(cd "$out" && pwd)

# Appends lines to the job summary when there is one.
summary() { [ -z "${GITHUB_STEP_SUMMARY:-}" ] || printf '%s\n' "$@" >> "$GITHUB_STEP_SUMMARY"; }
# Prints lines to the log and to the job summary.
say() { printf '%s\n' "$@"; summary "$@"; }
# Prints the number of lines of file $1, or of the input when no file is given.
count() { wc -l < "${1:-/dev/stdin}" | tr -d ' '; }
# Prints the timing line and verdict $1, and exits with $2.
verdict() {
  say "TIMING mutants: $((SECONDS - start))s for $runs runs over $total mutants" "VERDICT mutants: $1"
  exit "$2"
}

[ -f "$exclude_file" ] || verdict "FAILED no exclusion file $exclude_file" 1
exclude=()
while IFS= read -r pattern; do
  case $pattern in '' | '#'*) continue ;; esac
  exclude+=(--exclude-re "$pattern")
done < "$exclude_file"

mb=$(git -C "$repo" merge-base "$base" "$head") || verdict "FAILED no merge base of $base and $head" 1
git -C "$repo" diff --no-color --no-ext-diff "$mb" "$head" > "$out/diff" || verdict "FAILED the diff from $mb to $head did not write" 1
[ -n "$(git -C "$repo" diff --name-only "$mb" "$head" -- '*.rs')" ] || verdict "NO-RUST-CHANGE between $mb and $head" 0

(cd "$repo" && cargo mutants --list --json --in-diff "$out/diff" ${exclude[@]+"${exclude[@]}"}) > "$out/list.json" 2> "$out/list.log"
jq -e 'type == "array"' "$out/list.json" > /dev/null 2>&1 || { cat "$out/list.log"; verdict "FAILED the mutants of the diff did not list" 1; }
total=$(jq length "$out/list.json")
[ "$total" -gt 0 ] || verdict "NONE in the changed lines" 0
meta=$(cd "$repo" && cargo metadata --no-deps --format-version 1 2> /dev/null) || verdict "FAILED cargo metadata" 1
steps=$(yq -r '.jobs."ci-test".steps[].run // ""' "$workflow" 2> /dev/null) || verdict "FAILED the steps of ci-test in $workflow did not read" 1

# Prints each feature set a cargo test step of ci-test runs package $1 with, one per line, an empty line for the default features.
feature_sets() {
  local line word prev selected features feature kept parts declared
  declared=" $(jq -r --arg p "$1" '[.packages[] | select(.name == $p) | .features | keys[]] | join(" ")' <<<"$meta") "
  while IFS= read -r line; do
    case $line in "cargo test "*) ;; *) continue ;; esac
    selected=false features="" prev=""
    for word in $line; do
      case $prev in
        -p | --package) [ "$word" = "$1" ] && selected=true ;;
        --features) features=$word ;;
      esac
      [ "$word" = --workspace ] && selected=true
      prev=$word
    done
    $selected || continue
    kept=""
    IFS=, read -ra parts <<<"$features"
    for feature in ${parts[@]+"${parts[@]}"}; do
      case $declared in *" $feature "*) kept+=${kept:+,}$feature ;; esac
    done
    printf '%s\n' "$kept"
  done <<<"$steps" | sort -u
}

# Prints, comma separated, $1 and each workspace package depending on it that has every feature of $2, then on a second line the dependents lacking one.
test_scope() {
  jq -r --arg p "$1" --arg f "$2" '
    [.packages[] | {name, features: (.features | keys), deps: [.dependencies[] | select(.path != null) | {name, kind}]}] as $ps
    | def reached: . as $r | ($r + [$ps[] | select(any(.deps[]; .kind != "dev" and (.name | IN($r[])))) | .name] | unique)
        | if . == $r then . else reached end;
    ([$p] | reached) as $r
    | [$ps[] | select(.name != $p and any(.deps[]; .name | IN($r[]))) | {name, features}] as $dependents
    | ($f | split(",") | map(select(. != ""))) as $want
    | ([$dependents[] | select(.features as $have | all($want[]; IN($have[]))) | .name] | sort) as $tested
    | ([$p] + $tested | join(",")), (([$dependents[].name] | sort) - $tested | join(","))' <<<"$meta"
}

problems=0
problem() { say "PROBLEM $*"; problems=$((problems + 1)); }
: > "$out/outcomes.tsv"
test_timeout='def test_timeout: (.scenario | type == "object" and (.Mutant | type == "object" and (.name | type == "string"))) and .summary == "Timeout" and (.phase_results | type == "array" and length > 0 and all(.[0:-1][]; type == "object" and .process_status == "Success") and (.[-1] | type == "object" and .phase == "Test" and .process_status == "Timeout"));'
for pkg in $(jq -r '[.[].package] | unique | .[]' "$out/list.json"); do
  mapfile -t sets < <(feature_sets "$pkg")
  [ "${#sets[@]}" -gt 0 ] || { problem "$pkg has mutants and no cargo test step of ci-test tests it"; continue; }
  left=$(jq -r --arg p "$pkg" --arg used "$(printf '%s,' "${sets[@]}")" \
    '.packages[] | select(.name == $p) | .features as $f
    | def turned_on: . as $s | ([$s[] | ($f[.] // [])[] | sub("^dep:"; "") | select(contains("/") | not)] + $s | unique)
        | if . == $s then . else turned_on end;
    ($f | keys) - (["default"] + ($used | split(",")) | unique | turned_on) | join(" ")' <<<"$meta")
  [ -z "$left" ] || echo "LEFT-OUT $pkg features $left, which no cargo test step of ci-test turns on for it"
  jq -r --arg p "$pkg" '.[] | select(.package == $p) | .name' "$out/list.json" | sort > "$out/want"
  for features in "${sets[@]}"; do
    runs=$((runs + 1))
    dir="$out/run-$runs" label="run $runs, $pkg with ${features:-default features}"
    mapfile -t scope < <(test_scope "$pkg" "$features")
    args=(mutants --in-place --in-diff "$out/diff" --package "$pkg")
    [ -z "$features" ] || args+=(--features "$features")
    args+=(--test-package "${scope[0]:-}" --timeout 120 --output "$dir" --no-shuffle --colors=never --annotations=none ${exclude[@]+"${exclude[@]}"})
    echo "RUN $label, $(count "$out/want") mutants"
    echo "TESTS $pkg: ${scope[0]:-}"
    [ -z "${scope[1]:-}" ] || echo "LEFT-OUT tests of ${scope[1]} in run $runs, which lack a feature of $features"
    rm -rf "$dir"
    began=$SECONDS
    (cd "$repo" && cargo "${args[@]}") > "$dir.log" 2>&1
    status=$?
    echo "RAN $label in $((SECONDS - began))s, exit $status"
    file="$dir/mutants.out/outcomes.json"
    if ! jq -e '.outcomes | type == "array"' "$file" > /dev/null 2>&1; then
      tail -n 40 "$dir.log"; problem "$label wrote no outcomes file, exit $status"; continue
    fi
    baseline=$(jq -r '[.outcomes[] | select(.scenario == "Baseline") | .summary] | first // "absent"' "$file")
    mapfile -t test_timed < <(jq -r "$test_timeout .outcomes[] | select(test_timeout) | .scenario.Mutant.name" "$file")
    other_timed=$(jq "$test_timeout [.outcomes[] | select(.summary == \"Timeout\" and (test_timeout | not))] | length" "$file")
    odd=$(jq "$test_timeout [.outcomes[] | select(.scenario != \"Baseline\") | select(((.summary | IN(\"CaughtMutant\", \"MissedMutant\", \"Unviable\")) or test_timeout) | not)] | length" "$file")
    case $status in
      0 | 2) ;;
      3) [ "$other_timed" -eq 0 ] && [ "${#test_timed[@]}" -gt 0 ] || { tail -n 40 "$dir.log"; problem "$label: a build or test timed out, exit 3"; } ;;
      4) tail -n 40 "$dir.log"; problem "$label: the baseline build or tests failed, exit 4" ;;
      *) tail -n 40 "$dir.log"; problem "$label: cargo-mutants exited $status" ;;
    esac
    [ "$baseline" = Success ] || problem "$label: baseline $baseline"
    [ "$other_timed" -eq 0 ] || problem "$label: $other_timed scenarios timed out"
    [ "$odd" -eq 0 ] || problem "$label: $odd mutants neither caught, missed, unviable nor a test timeout"
    if [ "${#test_timed[@]}" -gt 0 ]; then
      for name in "${test_timed[@]}"; do
        echo "TIMEOUT $name in $label, counted caught"
      done
    fi
    jq -r '.outcomes[] | select(.scenario != "Baseline") | .scenario.Mutant.name' "$file" | sort > "$out/got"
    cmp -s "$out/want" "$out/got" || problem "$label tested $(count "$out/got") of the $(count "$out/want") listed mutants"
    jq -r '.outcomes[] | select(.scenario != "Baseline") | [.scenario.Mutant.name, .summary] | @tsv' "$file" >> "$out/outcomes.tsv"
  done
done

[ "$problems" -eq 0 ] || verdict "FAILED $problems problems in $runs runs" 1

# Caught when a run caught it or timed out in its test phase, unviable when no run caught it and a run found it unviable, missed when every run missed it: a build can leave the mutant's code out, so its miss says nothing.
awk -F'\t' '{ n[$1]++; if ($2 == "CaughtMutant" || $2 == "Timeout") c[$1]++; if ($2 == "Unviable") u[$1]++ }
  END { for (k in n) print k "\t" (c[k] > 0 ? "caught" : (u[k] > 0 ? "unviable" : "missed")) }' "$out/outcomes.tsv" > "$out/combined.tsv"
missed=$(awk -F'\t' '$2 == "missed"' "$out/combined.tsv" | count)
caught=$(awk -F'\t' '$2 == "caught"' "$out/combined.tsv" | count)
unviable=$(awk -F'\t' '$2 == "unviable"' "$out/combined.tsv" | count)
if [ "$missed" -eq 0 ]; then
  verdict "CLEAN mutants=$total caught=$caught unviable=$unviable runs=$runs" 0
fi
lines=$(jq -r --rawfile combined "$out/combined.tsv" '
  [$combined | split("\n")[] | split("\t") | select(.[1] == "missed") | .[0]] as $missed
  | .[] | select(.name as $n | $missed | index([$n]))
  | "MISSED \(.file):\(.span.start.line): \(.name | sub("^[^:]*:[0-9]+:[0-9]+: "; ""))"' "$out/list.json")
echo "$lines"
summary '```' "$lines" '```'
verdict "MISSED $missed of $total, caught=$caught unviable=$unviable runs=$runs" 1
