//! Writes every block of the chain a node serves, from its first block to the tip, with the previous block hash in the next header for each.
//!
//! Usage: dump_chain <host:port> <network magic> <out dir>
//! Writes `<out dir>/blocks.bin`, each block as a four byte big endian length and its bytes, and
//! `<out dir>/named.tsv`, one line per block: k, slot, the previous block hash in the next header.

use std::env;
use std::fs;
use std::io::Write;

use chain_judge::judge::header_slot_and_previous;
use pallas_network::facades::PeerClient;
use pallas_network::miniprotocols::Point;
use pallas_network::miniprotocols::chainsync::NextResponse;

const BATCH: usize = 500;

#[tokio::main]
async fn main() {
    let args: Vec<String> = env::args().collect();
    let [_, addr, magic, out] = args.as_slice() else {
        panic!("usage: dump_chain <host:port> <network magic> <out dir>");
    };
    let mut peer = PeerClient::connect(addr.as_str(), magic.parse().expect("magic"))
        .await
        .expect("handshake with the node");
    peer.chainsync()
        .find_intersect(vec![Point::Origin])
        .await
        .expect("intersect");

    let mut headers: Vec<(u64, Option<Vec<u8>>)> = Vec::new();
    loop {
        match peer
            .chainsync()
            .request_next()
            .await
            .expect("chainsync next")
        {
            NextResponse::RollForward(h, _) => {
                headers.push(header_slot_and_previous(&h.cbor).expect("header read by position"))
            }
            NextResponse::RollBackward(Point::Specific(slot, _), _) => {
                headers.retain(|(s, _)| *s <= slot)
            }
            NextResponse::RollBackward(_, _) => headers.clear(),
            NextResponse::Await => break,
        }
    }
    eprintln!("HEADERS n={} at the tip", headers.len());

    fs::create_dir_all(out).expect("out dir");
    let mut blocks = fs::File::create(format!("{out}/blocks.bin")).expect("blocks.bin");
    let mut named = String::new();
    let last = headers.len() - 1;
    let mut start = 0;
    while start < last {
        let end = (start + BATCH).min(last);
        let point = |k: usize| Point::Specific(headers[k].0, headers[k + 1].1.clone().unwrap());
        let bodies = peer
            .blockfetch()
            .fetch_range((point(start), point(end - 1)))
            .await
            .expect("blockfetch");
        assert_eq!(bodies.len(), end - start, "short range");
        for (offset, body) in bodies.iter().enumerate() {
            let k = start + offset;
            let length = u32::try_from(body.len()).expect("a block under 4 GiB");
            blocks.write_all(&length.to_be_bytes()).expect("write");
            blocks.write_all(body).expect("write");
            let next_names = hex::encode(headers[k + 1].1.as_ref().unwrap());
            named.push_str(&format!("{k}\t{}\t{next_names}\n", headers[k].0));
        }
        start = end;
    }
    fs::write(format!("{out}/named.tsv"), named).expect("named.tsv");
    println!("DUMPED blocks={last}");
}
