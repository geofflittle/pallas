//! Captures consecutive blocks from a node, with the hash the node records for each, as test fixtures.
//!
//! Usage: capture_fixtures <host:port> <network magic> <slot> <hash> <count> <out dir>
//! Writes the `count` blocks after the point `slot`, `hash` as `<out dir>/<k>.cbor`, and
//! `<out dir>/expected.tsv`, one line per block: k, slot, the previous block hash in the next header.

use std::env;
use std::fs;

use chain_judge::judge::header_slot_and_previous;
use pallas_network::facades::PeerClient;
use pallas_network::miniprotocols::Point;
use pallas_network::miniprotocols::chainsync::NextResponse;

#[tokio::main]
async fn main() {
    let args: Vec<String> = env::args().collect();
    let [_, addr, magic, slot, hash, count, out] = args.as_slice() else {
        panic!(
            "usage: capture_fixtures <host:port> <network magic> <slot> <hash> <count> <out dir>"
        );
    };
    let magic: u64 = magic.parse().expect("network magic is a number");
    let slot: u64 = slot.parse().expect("slot is a number");
    let hash = hex::decode(hash).expect("hash is hex");
    let count: usize = count.parse().expect("count is a number");

    let mut peer = PeerClient::connect(addr.as_str(), magic)
        .await
        .expect("handshake with the node");
    let (found, _) = peer
        .chainsync()
        .find_intersect(vec![Point::Specific(slot, hash)])
        .await
        .expect("intersect");
    assert!(found.is_some(), "the node does not hold the point");

    let mut headers: Vec<(u64, Vec<u8>)> = Vec::new();
    while headers.len() < count + 1 {
        match peer
            .chainsync()
            .request_next()
            .await
            .expect("chainsync next")
        {
            NextResponse::RollForward(h, _) => {
                let (slot, previous) =
                    header_slot_and_previous(&h.cbor).expect("header read by position");
                headers.push((
                    slot,
                    previous.expect("a header after the point has a previous block hash"),
                ));
            }
            NextResponse::RollBackward(_, _) => {}
            NextResponse::Await => {
                panic!("the tip is fewer than {} blocks after the point", count + 1)
            }
        }
    }

    let range = (
        Point::Specific(headers[0].0, headers[1].1.clone()),
        Point::Specific(headers[count - 1].0, headers[count].1.clone()),
    );
    let bodies = peer
        .blockfetch()
        .fetch_range(range)
        .await
        .expect("blockfetch range");
    assert_eq!(bodies.len(), count, "blockfetch returned a short range");

    fs::create_dir_all(out).expect("create out dir");
    let mut expected = String::new();
    for (k, body) in bodies.iter().enumerate() {
        fs::write(format!("{out}/{k}.cbor"), body).expect("write a block");
        expected.push_str(&format!(
            "{k}\t{}\t{}\n",
            headers[k].0,
            hex::encode(&headers[k + 1].1)
        ));
    }
    fs::write(format!("{out}/expected.tsv"), expected).expect("write expected.tsv");
    println!("CAPTURED count={count} from={addr}");
}
