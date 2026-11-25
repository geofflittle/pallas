#!/usr/bin/env bash
# Writes chain-index.js, the endorser transaction count and time of every 50th block, from the grpcurl tables of the full scan and the sampled scan.
# Usage: bash chain-index.sh <chain-table.jsonl> <chain-sample.jsonl> > chain-index.js
set -euo pipefail

echo "// Endorser transactions and time of every 50th Musashi block, saved from Dolos by grpcurl and written by chain-index.sh."
jq -c '{height: (.height | tonumber), endorserTxs: .origin.endorser, ms: (.timestamp | tonumber)}' "$1" "$2" \
  | jq -s -r '
      map(select(.height % 50 == 0)) | sort_by(.height) | unique_by(.height)
      | if ([.[].height] != [range(0; (.[-1].height + 1); 50)]) then error("the samples are not every 50th height from 0") else . end
      | .[0].ms as $start
      | {step: 50, startMs: $start, endorserTxs: map(.endorserTxs), seconds: map((.ms - $start) / 1000)}
      | "window.chainIndex = \(tojson);"'
