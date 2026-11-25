# Leios demo page

A static page that shows the Leios testnet (Musashi) as the public Dolos endpoint `https://u5c.musashi.sundae.fi` serves it over utxorpc v1 and grpc-web.

Open `index.html` in a browser. It loads its packages from jsDelivr and reads the endpoint directly.

## Check

The check compares what `block-view.js` reads over grpc-web with grpcurl's answers for the same blocks.

```
bash check/expected.sh      # grpcurl and jq, writes check/expected/*.json
npm ci && npm run check     # node 20 or later, prints "check: 6 of 6 cases agree"
```
