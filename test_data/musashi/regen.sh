#!/usr/bin/env bash
# Writes views/<transaction>.json with the cardano-cli of the rc-2026w45 node image, after the cardano-cli 11.7.0.0 release views the same transactions and agree.sh passes.
#   bash test_data/musashi/regen.sh
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
doc=$here/../dijkstra-fixtures.md

# Prints the sha256 the fixtures doc lists for the binary $1, refusing when it lists none.
sha256_of() {
  local digest
  digest=$(grep -F "| \`$1\` |" "$doc" | grep -oE '[0-9a-f]{64}' || true)
  if [[ ! $digest =~ ^[0-9a-f]{64}$ ]]; then
    echo "dijkstra-fixtures.md lists no sha256 for $1" >&2
    exit 1
  fi
  echo "$digest"
}

case "$(uname -s) $(uname -m)" in
"Linux x86_64") platform=x86_64-linux ;;
"Linux aarch64") platform=aarch64-linux ;;
*)
  echo "cardano-cli 11.7.0.0 has no release asset for $(uname -s) $(uname -m)" >&2
  exit 1
  ;;
esac
asset=cardano-cli-11.7.0.0-$platform.tar.gz
asset_sha256=$(sha256_of "$asset")
image=ghcr.io/input-output-hk/ouroboros-leios/cardano-node-testnet
image=$image@sha256:$(sha256_of "$image")

mapfile -t rows < <(grep -E '^\| [0-9a-f]{64} \|' "$doc")
if ((${#rows[@]} == 0)); then
  echo "dijkstra-fixtures.md lists no transaction" >&2
  exit 1
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/transactions" "$work/views" "$work/cross"

curl -fsSL -o "$work/cli.tar.gz" "https://github.com/IntersectMBO/cardano-cli/releases/download/cardano-cli-11.7.0.0/$asset"
if ! echo "$asset_sha256  $work/cli.tar.gz" | sha256sum --check --status; then
  echo "$asset does not have the sha256 $asset_sha256" >&2
  exit 1
fi
tar xzf "$work/cli.tar.gz" -C "$work" "cardano-cli-$platform"
chmod +x "$work/cardano-cli-$platform"
docker pull --quiet "$image" >/dev/null

writer() {
  docker run --rm --network none --user "$(id -u):$(id -g)" -v "$work/transactions":/transactions:ro \
    --entrypoint cardano-cli "$image" "$@"
}
cross() { "$work/cardano-cli-$platform" "$@"; }

for row in "${rows[@]}"; do
  IFS='|' read -r _ id file offset length _ <<<"${row// /}"
  hex=$(<"$here/$file")
  if [[ -n ${offset:-} ]]; then
    item=${hex:$((offset * 2)):$((length * 2))}
    # A block transaction is [body, witness set, auxiliary data, validity flag], and the cli reads the first three as a transaction.
    if [[ $item != 84*f5 ]]; then
      echo "$file holds no valid block transaction of $length bytes at byte $offset" >&2
      exit 1
    fi
    hex=83${item:2:-2}
  fi
  printf '{"type":"Tx DijkstraEra","description":"","cborHex":"%s"}' "$hex" >"$work/transactions/$id.json"
  txid=$(cross dijkstra transaction txid --tx-file "$work/transactions/$id.json" --output-json | jq -r .txhash)
  if [[ $txid != "$id" ]]; then
    echo "$file holds the transaction $txid where $id is expected" >&2
    exit 1
  fi
  writer debug transaction view --output-json --tx-file "/transactions/$id.json" >"$work/views/$id.json"
  cross debug transaction view --output-json --tx-file "$work/transactions/$id.json" >"$work/cross/$id.json"
done

bash "$here/agree.sh" "$work/views" "$work/cross"
rm -f "$here"/views/*.json
cp "$work"/views/*.json "$here/views/"
