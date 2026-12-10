#!/bin/sh
# Records what each revision of the pallas stack reads from the chain and from the 360 generated values, into data/ladder.tsv.
# Usage: run.sh <pallas checkout> <work dir> <cargo target dir>
# The checkout holds the stack revisions and the generated values reader at fdeb2c2bd.
# Each revision builds alone in the target dir, which is removed before the next.
# The transactions holding a body field come from the body bytes, not the revision's model, so only the stack head counts them.
# Expected: one line per revision, the base and #914 and #911 refusing some generated values and #875 onward reading all 360 alike.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
crate=$(dirname "$here")
pallas=$1
work=$2
target=$3
reader=fdeb2c2bd
relay=leios-node.play.dev.cardano.org:3001
magic=164
mkdir -p "$work"
date=$(date +%Y-%m-%d)

if [ ! -f "$work/dump/named.tsv" ]; then
  (cd "$crate" && CARGO_TARGET_DIR=$target cargo run -q --release --example dump_chain -- "$relay" "$magic" "$work/dump")
fi

show() { git -C "$pallas" show "$reader:$1"; }
for test_data in dijkstra-generated-values.txt dijkstra-generated-readings.txt; do
  show "test_data/$test_data" > "$work/$test_data"
done
{
  cat "$here/generated_head.rs"
  show pallas-primitives/src/dijkstra/tests.rs | sed -n 375,391p
  show pallas-primitives/src/dijkstra/tests.rs | sed -n 2983,4802p
  cat "$here/generated_writer.rs"
} > "$work/reader.rs"

out=$crate/data/ladder.tsv
: > "$out"
: > "$work/order"
# revision, the PR it heads (0 for the base), the count crate features it builds with.
while read -r revision pr features; do
  rm -rf "$target"
  tree=$work/pallas-$revision
  rm -rf "$tree"
  mkdir -p "$tree"
  git -C "$pallas" archive "$revision" | tar -x -C "$tree"
  cp "$work"/dijkstra-generated-*.txt "$tree/test_data/"
  cp "$work/reader.rs" "$tree/pallas-primitives/src/dijkstra/ladder.rs"
  if [ -f "$here/reader-$revision.patch" ]; then
    patch -s "$tree/pallas-primitives/src/dijkstra/ladder.rs" "$here/reader-$revision.patch"
  fi
  printf '\n#[cfg(test)]\nmod ladder;\n' >> "$tree/pallas-primitives/src/dijkstra/mod.rs"
  (cd "$tree" && CARGO_TARGET_DIR=$target GENERATED_LADDER_OUT=$work/generated-$revision.tsv \
    cargo test -q -p pallas-primitives --features unstable --lib write_generated_ladder -- --ignored >/dev/null)

  # The count crate builds inside the tree, beside the pallas crates it reads with.
  cp -R "$here/count" "$tree/ladder-count"
  counted=$(cd "$tree/ladder-count" && CARGO_TARGET_DIR=$target cargo run -q --release ${features:+--features "$features"} -- "$work/dump")
  generated=$(awk -F'\t' '{n[$2]++} END {printf "generated_equal=%d generated_differs=%d generated_refused=%d", n["equal"], n["differs"], n["refused"]}' "$work/generated-$revision.tsv")
  printf '%s\t%s\t%s\t%s %s\n' "$revision" "$pr" "$date" "${counted#COUNTED }" "$generated" >> "$out"
  echo "$pr" >> "$work/order"
  cp "$work/generated-$revision.tsv" "$work/generated-$pr.tsv"
  rm -rf "$tree" "$target"
done <<EOF
1cc2fe8ba 0
4de00c6e9 914 header-version
ed55eade6 911 header-version
a843c0a9c 875 header-version
0df2d10f7 915 header-version,transaction-fields
bc0b2ed8b 835 header-version,transaction-fields,holding-fields,v1
EOF

# Each generated value the base does not read as the ledger does, with the first PR at whose head it does.
base_out=$crate/data/generated-base.tsv
: > "$base_out"
awk -F'\t' '$2 != "equal" {print $1}' "$work/generated-0.tsv" | while read -r name; do
  for pr in $(cat "$work/order"); do
    if awk -F'\t' -v n="$name" '$1 == n && $2 == "equal" {found = 1} END {exit !found}' "$work/generated-$pr.tsv"; then
      awk -F'\t' -v n="$name" -v p="$pr" '$1 == n {printf "%s\t%s\t%s\t%s\n", n, $2, p, substr($3, 1, 160)}' "$work/generated-0.tsv" >> "$base_out"
      break
    fi
  done
done
cat "$out"
wc -l "$base_out"
