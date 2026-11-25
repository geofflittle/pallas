# The fields the page shows, projected from grpcurl's JSON of utxorpc v1 replies.

def b64hex:
  explode
  | map(if . >= 65 and . <= 90 then . - 65
        elif . >= 97 and . <= 122 then . - 71
        elif . >= 48 and . <= 57 then . + 4
        elif . == 43 then 62
        elif . == 47 then 63
        elif . == 61 then empty
        else error("not base64") end)
  | [range(0; length; 4) as $i | .[$i:$i + 4]]
  | map(. as $group
        | (reduce $group[] as $c (0; . * 64 + $c)) as $v
        | if ($group | length) == 4 then [($v / 65536 | floor), (($v / 256 | floor) % 256), ($v % 256)]
          elif ($group | length) == 3 then ($v / 4 | floor) as $w | [($w / 256 | floor), ($w % 256)]
          elif ($group | length) == 2 then [($v / 16 | floor)]
          else error("base64 group of one character") end)
  | flatten
  | map("0123456789abcdef"[(. / 16 | floor):(. / 16 | floor) + 1] + "0123456789abcdef"[(. % 16):(. % 16) + 1])
  | join("");

def bytes: (. // "") | b64hex;

def summary:
  .cardano as $block
  | $block.header as $header
  | ($block.body.tx // []) as $txs
  | ($header.bodyContainsLeiosCertificate // false) as $flag
  | ($block.body.leiosCertificate != null) as $certificate
  | (if $flag and $certificate then "certifies"
     elif ($flag | not) and ($certificate | not) then "none"
     else "inconsistent" end) as $state
  | {
      slot: ($header.slot // "0"),
      height: ($header.height // "0"),
      hash: ($header.hash | bytes),
      txCount: ($txs | length),
      headerFlag: $flag,
      bodyCertificate: $certificate,
      certificate: $state,
      origin: (if $state == "certifies" then {endorser: ($txs | length), own: 0}
               elif $state == "none" then {endorser: 0, own: ($txs | length)}
               else null end),
      announcement: (if $header.endorserBlockAnnouncement == null then null
                     else {referencesHash: ($header.endorserBlockAnnouncement.referencesHash | bytes),
                           referencesSize: ($header.endorserBlockAnnouncement.referencesSize // 0)} end),
      firstTxHashes: [$txs[:5][] | .common.hash | bytes]
    };

def subs:
  [(.cardano.body.tx // [])[]
   | select((.subTransactions // []) | length > 0)
   | {
       tx: (.common.hash | bytes),
       subs: [.subTransactions[] | {
         hash: (.hash | bytes),
         inputs: [(.inputs // [])[] | {
           txHash: (.txHash | bytes),
           index: (.outputIndex // 0),
           asOutput: (if .asOutput == null then null
                      else {address: (.asOutput.address | bytes), coin: (.asOutput.coin.int // null)} end)
         }],
         outputCount: ((.outputs // []) | length)
       }]
     }];

def event:
  if .apply then {kind: "apply", block: (.apply | summary)}
  elif .undo then {kind: "undo", block: (.undo | summary)}
  elif .reset then {kind: "reset", slot: (.reset.slot // "0"), hash: (.reset.hash | bytes)}
  else error("a FollowTip message holds no action") end;
