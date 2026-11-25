# Leios demo page

A static page that shows the Leios testnet (Musashi) as the public Dolos endpoint `https://u5c.musashi.sundae.fi` serves it over utxorpc v1 and grpc-web.

Open `index.html` in a browser. It loads its packages from jsDelivr and reads the endpoint directly.

The scrubber shows `data-window` blocks from the height under its slider, starting at `data-start-height`, each fetched live and split into the transactions in the block itself and those arriving through its endorser block. A line joins each announcement to the next block when that block carries a certificate, which is the block that certifies it under CIP-164. Play advances one block at a time at the `data-speed` multiple of the chain's own pace. Every call to the endpoint waits in one queue that starts at most four a second.

The strip under the slider is drawn from `chain-index.js`, a saved sample of every 50th block, not from live calls. `bash chain-index.sh <chain-table.jsonl> <chain-sample.jsonl> > chain-index.js` writes it from grpcurl tables of the chain.

## Check

The check compares what `block-view.js` reads over grpc-web with grpcurl's answers for the same blocks.

```
bash check/expected.sh      # grpcurl and jq, writes check/expected/*.json
npm ci && npm run check     # node 20 or later, prints "check: 6 of 6 cases agree"
```
