# Outputs spent and referenced by conway1.tx

`conway1.tx` is Cardano mainnet transaction
`c89ae560d5592d56aa11f795ecd6fa3f98676181fcdc2716295d68032d8c36aa` (block 10984089, slot
137803474, epoch 516, protocol version 9.0). It withdraws 0 lovelace from the script reward
account `f196f5c1bee23481335ff4aece32fe1dfa1aa40a944a66d2d6edc9a9a5` and carries two spend
redeemers and one reward redeemer.

Each file in `conway1-inputs/` is the hex CBOR of a mainnet transaction that produced one of
its inputs or reference inputs, named by its transaction hash, as the Koios `tx_cbor` endpoint
returned it.

| Transaction | Block | Holds |
|---|---|---|
| `14f21123920de0ab51306f060daf332b2bc3daeba0a5933616cfd0a6fa05d57f` | 10984089 | input 0 |
| `455363dd5e1a5b321908bb7ff6840c4a6c35d1d6b83eec5b2164ec741f5f7bac` | 10984087 | input 0 |
| `b91eda29d145ab6c0bc0d6b7093cb24b131440b7b015033205476f39c690a51f` | 10665022 | reference inputs 0 and 1 |
| `c4a540ac2e06c217dd4fb3f39ca3863da394ba134677dafa9b98830ca71d584d` | 10712329 | reference input 3 |
