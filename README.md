# Leios demo page

A static page that shows the Leios testnet (Musashi) as the public Dolos endpoint `https://u5c.musashi.sundae.fi` serves it over utxorpc v1 and grpc-web.

Open `index.html` in a browser. It loads its packages from jsDelivr and reads the endpoint directly.

The Replay button fetches the blocks between the heights in the `data-from-height` and `data-to-height` attributes of the replay section, then plays them at the `data-speed` multiple of the time they took to produce. A chart above the table adds one bar per block as it plays, split into the transactions in the block itself and those arriving through its endorser block, with a row each for announcements and certificates.

## Check

The check compares what `block-view.js` reads over grpc-web with grpcurl's answers for the same blocks.

```
bash check/expected.sh      # grpcurl and jq, writes check/expected/*.json
npm ci && npm run check     # node 20 or later, prints "check: 6 of 6 cases agree"
```
