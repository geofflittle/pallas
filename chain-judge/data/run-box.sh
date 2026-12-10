#!/usr/bin/env bash
# Runs PR 21's readings test at its head and writes the generated values detail, on a builder box.
# Usage: bash run-box.sh <ssh name> <chosen value names, comma separated>
# Prints the test's own output, then the detail file, which goes to chain-judge/data/generated.tsv.
set -euo pipefail
box=$1
chosen=$2
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
base=bc0b2ed8bd8a3d9ee3f5d601b5ab28d48907e79f
head=fdeb2c2bd82a21bb29c343797d06e1ca4d4a0e30
scp -q "$here/write_generated_detail.rs" "$box:/opt/work/write_generated_detail.rs"
ssh "$box" bash -s "$base" "$head" "$chosen" <<'REMOTE'
set -euo pipefail
base=$1
head=$2
chosen=$3
cd /opt/work
[ -d pallas-pr21 ] || git clone -q https://github.com/geofflittle/pallas pallas-pr21
cd pallas-pr21
git fetch -q origin "$base" "$head"
# The head is the stack head the page names, with only tests and test data added.
git merge-base --is-ancestor "$base" "$head"
if git diff --name-only "$base" "$head" | grep -vE '^(test_data/|pallas-primitives/src/dijkstra/tests\.rs$)'; then
  echo "the head changes more than tests and test data" >&2
  exit 1
fi
git checkout -q --force "$head"
git clean -qfd
git submodule update -q --init cardano-blueprint
echo "HEAD $(git rev-parse HEAD)"
export CARGO_TARGET_DIR=/opt/work/pallas-pr21-target
echo "RUN the PR's own test"
cargo test -q -p pallas-primitives --all-features generated_values_read_as_the_ledger_reads_them 2>&1 | grep -E 'running|test result|passed|failed' || true
cat /opt/work/write_generated_detail.rs >> pallas-primitives/src/dijkstra/tests.rs
echo "RUN write_generated_detail"
GENERATED_DETAIL_OUT=/opt/work/generated.tsv GENERATED_DETAIL_CHOSEN="$chosen" \
  cargo test -q -p pallas-primitives --all-features write_generated_detail -- --ignored 2>&1 | grep -E 'test result|panicked|error' || true
git checkout -q -- pallas-primitives/src/dijkstra/tests.rs
echo "VALUES $(grep -c '^value' /opt/work/generated.tsv) EQUAL $(grep -c 'equal$' /opt/work/generated.tsv)"
REMOTE
scp -q "$box:/opt/work/generated.tsv" "$here/generated.tsv"
