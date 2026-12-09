#!/usr/bin/env bash
# Writes dijkstra-generated-values.txt and dijkstra-generated-readings.txt from the decode records of the reference writer.
# Usage: dijkstra-generated-readings.sh <decode.jsonl>
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)

# Each generated value the ledger accepted, as its name and its hex when $write is "values", and otherwise one line per leaf of the ledger's reading of it: the name, the path from the root, the leaf's kind and the leaf.
program=$(cat <<'JQ'
def key_text:
  if type == "object" and keys == ["cbor"] then .cbor
  elif type == "string" then tojson
  else error("a map key that is not CBOR: \(tojson)")
  end;
def flat($p):
  if type == "object" then
    if keys == ["cbor"] then "\($p) cbor \(.cbor)"
    elif keys == ["set"] then .set[] | flat($p + "[]")
    elif keys == ["oset"] then .oset | to_entries[] | .key as $i | .value | flat($p + "[\($i)]")
    elif keys == ["map"] then .map[] | (.[0] | key_text) as $k | .[1] | flat($p + "{\($k)}")
    elif keys == ["omap"] then .omap | to_entries[] | .key as $i | .value as $kv | ($kv[0] | flat($p + "[\($i)].key")), ($kv[1] | flat($p + "[\($i)].value"))
    else to_entries[] | .key as $k | .value | flat($p + "." + $k)
    end
  elif type == "array" then to_entries[] | .key as $i | .value | flat($p + "[\($i)]")
  elif type == "null" then "\($p) null"
  elif type == "boolean" then "\($p) bool \(.)"
  elif type == "string" and (test("\n") | not) then "\($p) text \(.)"
  else error("a leaf of no known kind at \($p): \(tojson)")
  end;
select(
  (.class | IN("tx", "body", "wits", "ppu", "block", "eb"))
  and (.variant | test("^(arb|cddl|cddl-plain) [0-9]+$"))
  and (.reference | type == "object")
  and .reference.accepts != null
)
| "\(.class)-\(.variant | gsub(" "; "-"))" as $name
| if $write == "values" then "\($name) \(.input)"
  else .reference.accepts | flat("$") | "\($name) \(.)"
  end
JQ
)

jq -r --arg write values "$program" "$1" > "$here/dijkstra-generated-values.txt"
jq -r --arg write readings "$program" "$1" > "$here/dijkstra-generated-readings.txt"
