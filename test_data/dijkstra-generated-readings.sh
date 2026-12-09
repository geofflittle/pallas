#!/usr/bin/env bash
# Writes dijkstra-generated-values.txt and dijkstra-generated-readings.txt from the decode records of the reference writer.
# Usage: dijkstra-generated-readings.sh <decode.jsonl>
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
jq -r --arg write values -f "$here/dijkstra-generated-readings.jq" "$1" > "$here/dijkstra-generated-values.txt"
jq -r --arg write readings -f "$here/dijkstra-generated-readings.jq" "$1" > "$here/dijkstra-generated-readings.txt"
