#!/bin/sh
# Writes one image of the top of the demo page once every card holds a live value.
set -eu
out=$1
url=${2:-http://127.0.0.1:8164}
for i in $(seq 1 240); do
  ready=$(curl -s -m 10 "$url/state" | jq -r '(.at_tip and .error==null and .node.error==null and .leios.error==null) and ([.new_cards[],.review_cards[]|.before.tone,.now.tone]|all(.=="pass" or .=="fail"))')
  [ "$ready" = true ] && break
  [ "$i" = 240 ] && { echo "a card never filled" >&2; exit 1; }
  sleep 5
done
"/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" --headless=new --disable-gpu --hide-scrollbars --force-device-scale-factor=2 --user-data-dir="$(mktemp -d)" --window-size=1440,940 --timeout=6000 --screenshot="$out" "$url/" 2>/dev/null
test -s "$out"
