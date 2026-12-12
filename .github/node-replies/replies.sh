#!/usr/bin/env bash
# Steps the node replies workflow shares between its jobs, one per subcommand.
# Usage: replies.sh config <dir> | write <socket> <dir> <note fields as a JSON object> | tip <container> | relay-tip <relay>
set -euo pipefail

: "${CONFIG_URL:?}" "${MAGIC:?}" "${IMAGE:=}"

# Downloads the published config.json and topology.json into <dir>, with every file they name.
config() {
  local dir=$1 file
  mkdir -p "$dir"
  curl -fsS --retry 3 "$CONFIG_URL/config.json" -o "$dir/config.json"
  curl -fsS --retry 3 "$CONFIG_URL/topology.json" -o "$dir/topology.json"
  local files
  files=$(jq -r 'to_entries[] | select(.key | endswith("GenesisFile")) | .value' "$dir/config.json"
    jq -r '.peerSnapshotFile // empty' "$dir/topology.json")
  if [ -z "$files" ]; then
    echo "::error::$CONFIG_URL/config.json names no genesis file"
    exit 1
  fi
  for file in $files; do
    if [[ $file == */* ]]; then
      echo "::error::$file is not a file name beside config.json"
      exit 1
    fi
    curl -fsS --retry 3 "$CONFIG_URL/$file" -o "$dir/$file"
  done
  ls -l "$dir"
}

# Writes the replies of the node at <socket> into <dir> with the writer cargo built, and adds the note fields to source.json.
write() {
  local socket=$1 dir=$2 note=$3
  sudo target/debug/node-query-replies "$socket" "$MAGIC" "$dir" 600
  sudo chown -R "$(id -u):$(id -g)" "$dir"
  jq --argjson note "$note" '. + $note' "$dir/source.json" > "$dir/source.json.new"
  mv "$dir/source.json.new" "$dir/source.json"
  cat "$dir/source.json"
}

# Prints the slot and block number of the tip of the node in <container>.
tip() {
  docker exec -e CARDANO_NODE_SOCKET_PATH=/ipc/node.socket "$1" cardano-cli query tip --testnet-magic "$MAGIC" \
    | jq -r '"\(.slot) \(.block)"'
}

# Prints the slot and block number of the tip <relay> serves over node to node chain sync.
relay_tip() {
  timeout 60 docker run --rm --entrypoint cardano-cli "$IMAGE" \
    ping --mode tip -m "$MAGIC" -c 1 -q -j --color never "$1:3001" | jq -r '"\(.slotNo) \(.blockNo)"'
}

case ${1:-} in
  config) config "$2" ;;
  write) write "$2" "$3" "$4" ;;
  tip) tip "$2" ;;
  relay-tip) relay_tip "$2" ;;
  *) echo "unknown step '${1:-}'" >&2; exit 2 ;;
esac
