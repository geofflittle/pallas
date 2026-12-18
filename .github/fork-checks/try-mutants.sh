#!/usr/bin/env bash
# Plans, runs one shard of, and combines sharded cargo-mutants runs over the lines a head changes since its merge base with its base.
# Uses the counting rule, test scope and 120s timeout of mutants.sh.
set -uo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
mode=${1:?mode: plan | shard | combine}
shift

summary() { [ -z "${GITHUB_STEP_SUMMARY:-}" ] || printf '%s\n' "$@" >> "$GITHUB_STEP_SUMMARY"; }
say() { printf '%s\n' "$@"; summary "$@"; }
count() { wc -l < "${1:-/dev/stdin}" | tr -d ' '; }

load_excludes() {
  local exclude_file=$1
  exclude=()
  [ -f "$exclude_file" ] || { say "PROBLEM no exclusion file $exclude_file"; return 1; }
  local pattern
  while IFS= read -r pattern; do
    case $pattern in '' | '#'*) continue ;; esac
    exclude+=(--exclude-re "$pattern")
  done < "$exclude_file"
}

read_workflow_steps() {
  local workflow=$1
  if [ "$(yq -r '.jobs."ci-test" != null' "$workflow" 2> /dev/null)" = true ]; then
    yq -r '.jobs."ci-test".steps[].run // ""' "$workflow" 2> /dev/null
  else
    yq -r '.jobs | to_entries[] | select(.key == "small" or .key == "medium" or .key == "large") | .value.steps[] | select(.uses == "./.github/actions/sized-tests") | "cargo test " + (.with.args // "")' "$workflow" 2> /dev/null
  fi
}

# Prints each feature set a test step runs package $1 with, one per line, an empty line for default features.
feature_sets() {
  local pkg=$1 steps=$2
  local line word prev selected features
  while IFS= read -r line; do
    case $line in "cargo test "*) ;; *) continue ;; esac
    selected=false features="" prev=""
    for word in $line; do
      case $prev in
        -p | --package) [ "$word" = "$pkg" ] && selected=true ;;
        --features) features=$word ;;
      esac
      [ "$word" = --workspace ] && selected=true
      prev=$word
    done
    if $selected; then printf '%s\n' "$features"; fi
  done <<<"$steps" | sort -u
}

# Prints, comma separated, $1 and each workspace package depending on it that has every feature of $2, then on a second line the dependents lacking one.
test_scope() {
  local pkg=$1 features=$2 meta_file=$3
  jq -r --arg p "$pkg" --arg f "$features" '
    [.packages[] | {name, features: (.features | keys), deps: [.dependencies[] | select(.path != null) | {name, kind}]}] as $ps
    | def reached: . as $r | ($r + [$ps[] | select(any(.deps[]; .kind != "dev" and (.name | IN($r[])))) | .name] | unique)
        | if . == $r then . else reached end;
    ([$p] | reached) as $r
    | [$ps[] | select(.name != $p and any(.deps[]; .name | IN($r[]))) | {name, features}] as $dependents
    | ($f | split(",") | map(select(. != ""))) as $want
    | ([$dependents[] | select(.features as $have | all($want[]; IN($have[]))) | .name] | sort) as $tested
    | ([$p] + $tested | join(",")), (([$dependents[].name] | sort) - $tested | join(","))' "$meta_file"
}

shard_count_for() {
  local pkg=$1 features=$2 n=$3
  if [ "$pkg" = pallas-validate ]; then
    case $features in
      phase2,unstable) echo 12 ;;
      unstable) echo 10 ;;
      phase2) echo 6 ;;
      '') echo 6 ;;
      *) echo 8 ;;
    esac
  elif [ "$pkg" = u5c-chain-oracle ]; then
    case $features in
      unstable) echo 6 ;;
      '') echo 2 ;;
      *) echo 4 ;;
    esac
  elif [ "$n" -gt 150 ]; then
    echo 3
  else
    echo 1
  fi
}

cmd_plan() {
  local repo=${1:?repo} head=${2:?head} base=${3:?base}
  local workflow=${WORKFLOW:?WORKFLOW} exclude_file=${EXCLUDE:-$here/mutants-exclude} out=${OUT:?OUT}
  mkdir -p "$out" && out=$(cd "$out" && pwd)
  local notes="$out/plan-notes.log"
  : > "$notes"
  load_excludes "$exclude_file" || exit 1

  local mb
  mb=$(git -C "$repo" merge-base "$base" "$head") || { say "PROBLEM no merge base of $base and $head"; exit 1; }
  git -C "$repo" diff --no-color --no-ext-diff "$mb" "$head" > "$out/diff" || { say "PROBLEM diff failed"; exit 1; }
  printf '%s\n' "$mb" > "$out/merge-base"

  (cd "$repo" && cargo mutants --list --json --in-diff "$out/diff" ${exclude[@]+"${exclude[@]}"}) > "$out/list.json" 2> "$out/list.log"
  jq -e 'type == "array"' "$out/list.json" > /dev/null 2>&1 || { cat "$out/list.log"; say "PROBLEM mutants did not list"; exit 1; }

  (cd "$repo" && cargo metadata --no-deps --format-version 1 > "$out/meta.json" 2> /dev/null) || { say "PROBLEM cargo metadata failed"; exit 1; }
  local steps
  steps=$(read_workflow_steps "$workflow") || { say "PROBLEM workflow steps did not read from $workflow"; exit 1; }
  [ -n "$steps" ] || { say "PROBLEM no test steps read from $workflow"; exit 1; }

  local total
  total=$(jq length "$out/list.json")
  echo "PLAN total=$total merge_base=$mb workflow=$workflow" | tee -a "$notes"

  local shards_jsonl="$out/shards.jsonl"
  : > "$shards_jsonl"
  local pkg features n sc k feat_slug id left
  for pkg in $(jq -r '[.[].package] | unique | .[]' "$out/list.json"); do
    mapfile -t sets < <(feature_sets "$pkg" "$steps")
    if [ "${#sets[@]}" -eq 0 ]; then
      echo "PROBLEM $pkg has mutants and no test step of $workflow tests it" | tee -a "$notes"
      continue
    fi
    left=$(jq -r --arg p "$pkg" --arg used "$(printf '%s,' "${sets[@]}")" \
      '.packages[] | select(.name == $p) | .features as $f
      | def turned_on: . as $s | ([$s[] | ($f[.] // [])[] | sub("^dep:"; "") | select(contains("/") | not)] + $s | unique)
          | if . == $s then . else turned_on end;
      ($f | keys) - (["default"] + ($used | split(",")) | unique | turned_on) | join(" ")' "$out/meta.json")
    if [ -n "$left" ]; then
      echo "LEFT-OUT $pkg features $left, which no test step of $workflow turns on for it" | tee -a "$notes"
    fi
    n=$(jq --arg p "$pkg" '[.[] | select(.package == $p)] | length' "$out/list.json")
    for features in "${sets[@]}"; do
      sc=$(shard_count_for "$pkg" "$features" "$n")
      feat_slug=${features:-default}
      feat_slug=${feat_slug//,/-}
      for ((k = 0; k < sc; k++)); do
        id="${pkg}__${feat_slug}__${k}of${sc}"
        jq -cn --arg id "$id" --arg pkg "$pkg" --arg features "$features" --arg shard "$k/$sc" \
          --argjson pkg_mutants "$n" --argjson shard_count "$sc" \
          '{id: $id, pkg: $pkg, features: $features, shard: $shard, pkg_mutants: $pkg_mutants, shard_count: $shard_count}' >> "$shards_jsonl"
      done
    done
  done

  jq -s '.' "$shards_jsonl" > "$out/shards.json"
  local shard_total
  shard_total=$(jq length "$out/shards.json")
  echo "PLAN shards=$shard_total" | tee -a "$notes"
  if [ -n "${GITHUB_OUTPUT:-}" ]; then
    printf 'matrix=%s\n' "$(jq -c '.' "$out/shards.json")" >> "$GITHUB_OUTPUT"
    printf 'shard_count=%s\n' "$shard_total" >> "$GITHUB_OUTPUT"
  fi
}

cmd_shard() {
  local repo=${1:?repo} plan=${2:?plan} id=${3:?id} pkg=${4:?pkg} features=${5-} shard=${6:?shard}
  local exclude_file=${EXCLUDE:-$here/mutants-exclude} out=${OUT:?OUT}
  mkdir -p "$out" && out=$(cd "$out" && pwd)
  plan=$(cd "$plan" && pwd)
  local notes="$out/notes.log"
  : > "$notes"
  local problems=0
  note() { printf '%s\n' "$@" | tee -a "$notes"; }
  problem() { note "PROBLEM $*"; problems=$((problems + 1)); }

  load_excludes "$exclude_file" || problem "no exclusion file $exclude_file"

  local label="$id ($pkg with ${features:-default features}, shard $shard)"
  mapfile -t scope < <(test_scope "$pkg" "$features" "$plan/meta.json")

  (cd "$repo" && cargo mutants --list --json --in-diff "$plan/diff" --package "$pkg" --shard "$shard" --sharding round-robin ${exclude[@]+"${exclude[@]}"}) > "$out/want.json" 2> "$out/want.log"
  if jq -e 'type == "array"' "$out/want.json" > /dev/null 2>&1; then
    jq -r '.[].name' "$out/want.json" | sort > "$out/want"
  else
    cat "$out/want.log"
    problem "$label did not list shard mutants"
    : > "$out/want"
  fi

  local want_n
  want_n=$(count "$out/want")
  note "RUN $label, $want_n mutants"
  note "TESTS $pkg: ${scope[0]:-}"
  [ -z "${scope[1]:-}" ] || note "LEFT-OUT tests of ${scope[1]} in $id, which lack a feature of $features"

  local dir="$out/run"
  rm -rf "$dir"
  local args=(mutants --in-place --in-diff "$plan/diff" --package "$pkg")
  [ -z "$features" ] || args+=(--features "$features")
  args+=(--shard "$shard" --sharding round-robin --test-package "${scope[0]:-}" --timeout 120 --output "$dir" --no-shuffle --colors=never --annotations=none ${exclude[@]+"${exclude[@]}"})

  local began=$SECONDS
  (cd "$repo" && cargo "${args[@]}") > "$out/run.log" 2>&1
  local status=$?
  local elapsed=$((SECONDS - began))
  note "RAN $label in ${elapsed}s, exit $status"

  : > "$out/outcomes.tsv"
  : > "$out/got"
  local file="$dir/mutants.out/outcomes.json"
  local test_timeout='def test_timeout: (.scenario | type == "object" and (.Mutant | type == "object" and (.name | type == "string"))) and .summary == "Timeout" and (.phase_results | type == "array" and length > 0 and all(.[0:-1][]; type == "object" and .process_status == "Success") and (.[-1] | type == "object" and .phase == "Test" and .process_status == "Timeout"));'

  if ! jq -e '.outcomes | type == "array"' "$file" > /dev/null 2>&1; then
    tail -n 40 "$out/run.log"
    problem "$label wrote no outcomes file, exit $status"
  else
    local baseline other_timed odd
    baseline=$(jq -r '[.outcomes[] | select(.scenario == "Baseline") | .summary] | first // "absent"' "$file")
    mapfile -t test_timed < <(jq -r "$test_timeout .outcomes[] | select(test_timeout) | .scenario.Mutant.name" "$file")
    other_timed=$(jq "$test_timeout [.outcomes[] | select(.summary == \"Timeout\" and (test_timeout | not))] | length" "$file")
    odd=$(jq "$test_timeout [.outcomes[] | select(.scenario != \"Baseline\") | select(((.summary | IN(\"CaughtMutant\", \"MissedMutant\", \"Unviable\")) or test_timeout) | not)] | length" "$file")

    case $status in
      0 | 2) ;;
      3) [ "$other_timed" -eq 0 ] && [ "${#test_timed[@]}" -gt 0 ] || { tail -n 40 "$out/run.log"; problem "$label: a build or test timed out, exit 3"; } ;;
      4) tail -n 40 "$out/run.log"; problem "$label: the baseline build or tests failed, exit 4" ;;
      *) tail -n 40 "$out/run.log"; problem "$label: cargo-mutants exited $status" ;;
    esac
    [ "$baseline" = Success ] || problem "$label: baseline $baseline"
    [ "$other_timed" -eq 0 ] || problem "$label: $other_timed scenarios timed out"
    [ "$odd" -eq 0 ] || problem "$label: $odd mutants neither caught, missed, unviable nor a test timeout"

    if [ "${#test_timed[@]}" -gt 0 ]; then
      local name
      for name in "${test_timed[@]}"; do
        note "TIMEOUT $name in $label, counted caught"
      done
    fi

    jq -r '.outcomes[] | select(.scenario != "Baseline") | .scenario.Mutant.name' "$file" | sort > "$out/got"
    cmp -s "$out/want" "$out/got" || problem "$label tested $(count "$out/got") of the $(count "$out/want") listed mutants"

    jq -r --arg pkg "$pkg" --arg features "$features" --arg shard "$shard" \
      "$test_timeout .outcomes[] | select(.scenario != \"Baseline\") | [.scenario.Mutant.name, .summary, (if test_timeout then \"1\" else \"0\" end), \$pkg, \$features, \$shard] | @tsv" \
      "$file" > "$out/outcomes.tsv"

    cp "$file" "$out/outcomes.json"
    local f
    for f in caught.txt missed.txt unviable.txt timeout.txt; do
      [ -f "$dir/mutants.out/$f" ] && cp "$dir/mutants.out/$f" "$out/$f"
    done
  fi

  # Keep per mutant build logs only when a problem occurred, so shard artifacts stay small.
  if [ "$problems" -eq 0 ]; then
    rm -rf "$dir"
  fi

  jq -n --arg id "$id" --arg pkg "$pkg" --arg features "$features" --arg shard "$shard" \
    --argjson want "$want_n" --argjson got "$(count "$out/got")" \
    --argjson seconds "$elapsed" --argjson status "$status" --argjson problems "$problems" \
    '{id: $id, pkg: $pkg, features: $features, shard: $shard, want: $want, got: $got, seconds: $seconds, status: $status, problems: $problems}' > "$out/timing.json"

  [ "$problems" -eq 0 ] || exit 1
}

cmd_combine() {
  local plan=${1:?plan} shards_root=${2:?shards_root}
  local out=${OUT:?OUT}
  mkdir -p "$out" && out=$(cd "$out" && pwd)
  plan=$(cd "$plan" && pwd)
  shards_root=$(cd "$shards_root" && pwd)

  cp "$plan/list.json" "$out/list.json"
  cp "$plan/shards.json" "$out/shards.json"
  cp "$plan/diff" "$out/diff"

  local problems=0
  local all_notes="$out/all-notes.log"
  : > "$all_notes"
  [ -f "$plan/plan-notes.log" ] && cat "$plan/plan-notes.log" >> "$all_notes"

  : > "$out/outcomes.tsv"
  : > "$out/timings.jsonl"

  local id sdir
  while IFS= read -r id; do
    sdir="$shards_root/mutants-shard-$id"
    if [ ! -d "$sdir" ]; then
      echo "PROBLEM missing shard artifact directory for $id" | tee -a "$all_notes"
      problems=$((problems + 1))
      continue
    fi
    if [ -f "$sdir/notes.log" ]; then
      cat "$sdir/notes.log" >> "$all_notes"
    fi
    if [ -f "$sdir/outcomes.tsv" ]; then
      cat "$sdir/outcomes.tsv" >> "$out/outcomes.tsv"
    else
      echo "PROBLEM missing outcomes.tsv for $id" | tee -a "$all_notes"
      problems=$((problems + 1))
    fi
    if [ -f "$sdir/timing.json" ]; then
      cat "$sdir/timing.json" >> "$out/timings.jsonl"
    else
      echo "PROBLEM missing timing.json for $id" | tee -a "$all_notes"
      problems=$((problems + 1))
    fi
  done < <(jq -r '.[].id' "$plan/shards.json")

  jq -s '.' "$out/timings.jsonl" > "$out/timings.json"

  # Check every (pkg, features) shard union matches the full package mutant list.
  local pkg features union_file pkg_want
  while IFS=$'\t' read -r pkg features; do
    pkg_want="$out/pkg-want.tmp"
    union_file="$out/pkg-got.tmp"
    jq -r --arg p "$pkg" '.[] | select(.package == $p) | .name' "$plan/list.json" | sort > "$pkg_want"
    : > "$union_file"
    while IFS= read -r id; do
      sdir="$shards_root/mutants-shard-$id"
      [ -f "$sdir/got" ] && cat "$sdir/got" >> "$union_file"
    done < <(jq -r --arg p "$pkg" --arg f "$features" '.[] | select(.pkg == $p and .features == $f) | .id' "$plan/shards.json")
    sort "$union_file" -o "$union_file"
    if ! cmp -s "$pkg_want" "$union_file"; then
      echo "PROBLEM shard union for $pkg (${features:-default features}) has $(count "$union_file") outcomes against $(count "$pkg_want") listed mutants" | tee -a "$all_notes"
      problems=$((problems + 1))
    fi
  done < <(jq -r '[.[] | [.pkg, .features]] | unique[] | @tsv' "$plan/shards.json")
  rm -f "$out/pkg-want.tmp" "$out/pkg-got.tmp"

  local logged_problems
  logged_problems=$(awk '/^PROBLEM / { c++ } END { print c + 0 }' "$all_notes")
  [ "$logged_problems" -gt "$problems" ] && problems=$logged_problems

  # Caught when any run caught it or timed out in its test phase, unviable when no run caught it and one found it unviable, missed when every run missed it.
  awk -F'\t' '{ n[$1]++; if ($2 == "CaughtMutant" || $2 == "Timeout") c[$1]++; if ($3 == "1") t[$1]++; if ($2 == "Unviable") u[$1]++ }
    END { for (k in n) print k "\t" (c[k] > 0 ? "caught" : (u[k] > 0 ? "unviable" : "missed")) "\t" (t[k] + 0) }' "$out/outcomes.tsv" | sort > "$out/combined.tsv"

  local total missed caught unviable timed_mutants runs shard_count longest_s sum_s
  total=$(jq length "$plan/list.json")
  missed=$(awk -F'\t' '$2 == "missed"' "$out/combined.tsv" | count)
  caught=$(awk -F'\t' '$2 == "caught"' "$out/combined.tsv" | count)
  unviable=$(awk -F'\t' '$2 == "unviable"' "$out/combined.tsv" | count)
  timed_mutants=$(awk -F'\t' '$3 > 0' "$out/combined.tsv" | count)
  runs=$(jq '[.[] | [.pkg, .features]] | unique | length' "$plan/shards.json")
  shard_count=$(jq length "$plan/shards.json")
  longest_s=$(jq '[.[].seconds] | max // 0' "$out/timings.json")
  sum_s=$(jq '[.[].seconds] | add // 0' "$out/timings.json")

  jq -r --rawfile combined "$out/combined.tsv" '
    (reduce ($combined | split("\n")[] | split("\t") | select(.[1] == "missed") | .[0]) as $n ({}; .[$n] = true)) as $missed
    | .[] | select($missed[.name])
    | "MISSED \(.file):\(.span.start.line): \(.name | sub("^[^:]*:[0-9]+:[0-9]+: "; ""))"' "$plan/list.json" > "$out/missed.txt"

  awk '/^(PROBLEM |LEFT-OUT |TIMEOUT )/' "$all_notes" > "$out/diagnostics.txt"

  say "SUMMARY total=$total caught=$caught missed=$missed unviable=$unviable test_timeout_mutants=$timed_mutants runs=$runs shards=$shard_count longest_shard_s=$longest_s sum_shard_s=$sum_s problems=$problems"
  if [ "$problems" -gt 0 ]; then
    awk '/^PROBLEM /' "$all_notes" | head -n 50 | while IFS= read -r line; do say "$line"; done
    say "VERDICT mutants: FAILED $problems problems in $runs runs ($shard_count shards)"
    exit 1
  fi
  if [ "$missed" -eq 0 ]; then
    say "VERDICT mutants: CLEAN mutants=$total caught=$caught unviable=$unviable runs=$runs"
    exit 0
  fi
  say "VERDICT mutants: MISSED $missed of $total, caught=$caught unviable=$unviable runs=$runs"
  exit 1
}

case $mode in
  plan) cmd_plan "$@" ;;
  shard) cmd_shard "$@" ;;
  combine) cmd_combine "$@" ;;
  *) echo "unknown mode $mode" >&2; exit 2 ;;
esac
