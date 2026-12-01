#!/usr/bin/env bash
# Fails unless two directories hold views of the same transactions and each pair prints the same value for every key both print, apart from the known differences.
#   bash test_data/musashi/agree.sh <views dir> <cross check views dir>
set -euo pipefail
shopt -s nullglob
[[ $# -eq 2 ]] || {
  echo "usage: agree.sh <views dir> <cross check views dir>" >&2
  exit 2
}

# cardano-cli 11.3.1.0 and 11.7.0.0 render certificates differently: DRep and pool parameter key names, pool ids and reward accounts in bech32, the margin as a fraction.
known='{
  "9bfad6d0ff711e1943efdd5c283076ea805a6697c465522e4672fdef4e131b91": ["certificates"],
  "d390d607d12ca6a69967679c21b3d2e84915be6926d1a5257477e7d1d95aea20": ["certificates"],
  "dfbeca532c2de9a8d914df1f641647b26bb61f8ce213f212aefb653bd1424ffa": ["certificates"],
  "f527628c1e06f9d77e2df0f85b567b9427e5b4b5cb2dfa6160cf364cefebc336": ["certificates"]
}'

if ! diff <(cd "$1" && ls) <(cd "$2" && ls) >&2; then
  echo "FAIL: the two directories hold views of different transactions" >&2
  exit 1
fi

# shellcheck disable=SC2016
pair='
def view: if length == 1 and (.[0] | type) == "object" then .[0] else error("not one JSON object") end;
($a | view) as $x | ($b | view) as $y
| ($known[$name] // []) as $k
| [$x | keys[] | select(. as $key | $y | has($key))] as $both
| [$both[] | select($x[.] != $y[.])] as $differ
| [$both | length, ($differ - $k | join(", ")), ($k - $differ | join(", "))] | join("\u001f")'

views=0
keys=0
differing=0
for view in "$1"/*.json; do
  name=$(basename "$view" .json)
  result=$(jq -n -r --slurpfile a "$view" --slurpfile b "$2/$name.json" --argjson known "$known" --arg name "$name" "$pair")
  IFS=$'\x1f' read -r shared differ gone <<<"$result"
  if ((shared == 0)); then
    echo "$name: the two views share no key" >&2
    differing=$((differing + 1))
  elif [[ -n $differ || -n $gone ]]; then
    [[ -z $differ ]] || echo "$name: the two views differ on $differ" >&2
    [[ -z $gone ]] || echo "$name: the known difference in $gone no longer shows" >&2
    differing=$((differing + 1))
  fi
  views=$((views + 1))
  keys=$((keys + shared))
done

if ((views == 0)); then
  echo "FAIL: no view to compare in $1" >&2
  exit 1
fi
for name in $(jq -r 'keys[]' <<<"$known"); do
  if [[ ! -e "$1/$name.json" ]]; then
    echo "$name: a known difference names a transaction with no view" >&2
    differing=$((differing + 1))
  fi
done
if ((differing > 0)); then
  echo "FAIL: $differing of $views transactions have views that differ" >&2
  exit 1
fi
echo "PASS: $views transactions agree on $keys keys both views print, with $(jq length <<<"$known") known differences"
