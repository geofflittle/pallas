#!/usr/bin/env bash
# Writes check/expected/<case>.json, the fields the page should show for each case, from grpcurl replies of the endpoint.
# Usage: bash check/expected.sh [host:port]
set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
endpoint=${1:-u5c.musashi.sundae.fi:443}
out="$here/expected"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$out"
rm -f "$out"/*.json

lib='include "expected"; '
project() { jq -L "$here" "$@"; }
call() { grpcurl -max-msg-sz 200000000 -max-time 120 -d "$2" "$endpoint" "utxorpc.v1.sync.SyncService/$1"; }

# jq's base64 decoding must agree with the system decoder before any expected value is trusted.
sample=AZz+K4/adgPUfi2pjLmYs3yUL+b9YcONFCaNx1PXNqs=
mine=$(project -rn --arg s "$sample" "$lib"'$s | b64hex')
system=$(printf '%s' "$sample" | base64 --decode | xxd -p -c 256)
[[ "$mine" == "$system" ]] || { echo "jq base64 decoding gives $mine, the system decoder $system" >&2; exit 1; }

# Writes one block case: the block a reference names, and for a certifying block its parent by height.
block_case() {
  local name=$1 ref=$2 height
  call FetchBlock "{\"ref\":$ref}" > "$work/block.json"
  jq -e '.block.cardano.header' "$work/block.json" > /dev/null
  if [[ $(project -r "$lib"'.block | summary | .certificate' "$work/block.json") == certifies ]]; then
    height=$(jq -r '.block.cardano.header.height' "$work/block.json")
    call FetchBlock "{\"ref\":{\"height\":$((height - 1))}}" > "$work/parent.json"
  else
    echo '{"block":null}' > "$work/parent.json"
  fi
  project -n --arg name "$name" --slurpfile b "$work/block.json" --slurpfile p "$work/parent.json" "$lib"'
    ($b[0].block) as $block | ($p[0].block) as $parent
    | {case: $name,
       ref: {slot: $block.cardano.header.slot, hash: $block.cardano.header.hash},
       block: ($block | summary),
       subTransactions: ($block | subs),
       announcer: (if $parent == null then null
                   else {previous: ($parent | summary | .hash), announcer: ($parent | summary)} end)}' \
    > "$out/$name.json"
  echo "wrote $name"
}

block_case demo-205422 '{"slot":205422}'
block_case subs-368793 '{"slot":368793}'
block_case subs-783572 '{"slot":783572}'
block_case certifying-146191 '{"height":146191}'
block_case tip "$(call ReadTip '{}' | jq -c '.tip | {slot, hash}')"

# The stream case: the first four FollowTip messages from the block at height 146188.
call FetchBlock '{"ref":{"height":146188}}' | jq -c '.block.cardano.header | {slot, hash}' > "$work/intersect.json"
grpcurl -max-msg-sz 200000000 -max-time 10 -d "{\"intersect\":[$(cat "$work/intersect.json")]}" \
  "$endpoint" utxorpc.v1.sync.SyncService/FollowTip > "$work/stream.json" 2> "$work/stream.err" || true
jq -c . "$work/stream.json" > "$work/messages.json"
head -n 4 "$work/messages.json" > "$work/events.json"
[[ $(wc -l < "$work/events.json") -eq 4 ]] || { echo "FollowTip gave fewer than four messages" >&2; cat "$work/stream.err" >&2; exit 1; }
project -n --slurpfile i "$work/intersect.json" --slurpfile e "$work/events.json" \
  "$lib"'{case: "stream-146188", intersect: $i[0], events: [$e[] | event]}' > "$out/stream-146188.json"
echo "wrote stream-146188"
