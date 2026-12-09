//! Follows a node's chain from origin over chainsync and blockfetch, past the tip, judging each block into a shared chain.

use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use pallas_network::facades::PeerClient;
use pallas_network::miniprotocols::Point;
use pallas_network::miniprotocols::chainsync::NextResponse;
use tokio::sync::watch;

use crate::chain::Chain;
use crate::judge::{block_slot_and_previous, header_slot_and_previous};

/// Blocks asked for in one blockfetch range while catching up.
const BATCH: usize = 500;

/// Points of recent blocks a reconnect offers the node to intersect at.
const RECONNECT_POINTS: usize = 20;

/// Wait before a reconnect after the connection fails.
const RECONNECT_WAIT: Duration = Duration::from_secs(10);

/// The followed chain and the state of the connection that follows it.
#[derive(Debug, Default)]
pub struct Followed {
    pub chain: Chain,
    pub at_tip: bool,
    pub last_block_at_ms: Option<u64>,
    pub error: Option<String>,
}

/// The followed chain as the follower and the server share it.
pub type Shared = Arc<Mutex<Followed>>;

/// A header chainsync delivered, read by position.
struct Seen {
    slot: u64,
    previous: Option<Vec<u8>>,
}

/// Follows the node at `addr` for as long as the program runs, reconnecting after a failure, and signals `changed` on every change.
pub async fn follow(addr: String, magic: u64, shared: Shared, changed: watch::Sender<()>) {
    loop {
        let err = follow_once(&addr, magic, &shared, &changed)
            .await
            .unwrap_err();
        eprintln!("FOLLOW error={err}");
        {
            let mut f = shared.lock().unwrap();
            f.error = Some(err);
            f.at_tip = false;
        }
        changed.send_replace(());
        tokio::time::sleep(RECONNECT_WAIT).await;
    }
}

/// Follows the node over one connection until it fails.
async fn follow_once(
    addr: &str,
    magic: u64,
    shared: &Shared,
    changed: &watch::Sender<()>,
) -> Result<(), String> {
    let mut peer = PeerClient::connect(addr, magic)
        .await
        .map_err(|e| format!("connect: {e}"))?;
    let mut points = shared.lock().unwrap().chain.recent_points(RECONNECT_POINTS);
    points.push(Point::Origin);
    let (found, _) = peer
        .chainsync()
        .find_intersect(points)
        .await
        .map_err(|e| format!("intersect: {e}"))?;
    {
        let mut f = shared.lock().unwrap();
        f.chain.backward(&found.unwrap_or(Point::Origin));
        f.error = None;
    }
    changed.send_replace(());

    let mut pending: Vec<Seen> = Vec::new();
    loop {
        let next = peer
            .chainsync()
            .request_or_await_next()
            .await
            .map_err(|e| format!("chainsync: {e}"))?;
        match next {
            NextResponse::RollForward(header, tip) => {
                let (slot, previous) = header_slot_and_previous(&header.cbor)?;
                pending.push(Seen { slot, previous });
                match tip.0 {
                    Point::Specific(tip_slot, tip_hash) if tip_slot == slot => {
                        fetch(&mut peer, &pending, &tip_hash, shared).await?;
                        pending.clear();
                        changed.send_replace(());
                    }
                    _ if pending.len() > BATCH => {
                        let last = pending.pop().expect("pending holds more than a batch");
                        let hash = last
                            .previous
                            .clone()
                            .ok_or("a header after the first names no previous block")?;
                        fetch(&mut peer, &pending, &hash, shared).await?;
                        pending = vec![last];
                        changed.send_replace(());
                    }
                    _ => {}
                }
            }
            NextResponse::RollBackward(point, _) => {
                if let Point::Specific(slot, _) = &point {
                    pending.retain(|s| s.slot <= *slot);
                } else {
                    pending.clear();
                }
                shared.lock().unwrap().chain.backward(&point);
                changed.send_replace(());
            }
            NextResponse::Await => {
                let mut f = shared.lock().unwrap();
                f.at_tip = true;
                let c = f.chain.counts();
                eprintln!(
                    "AWAIT blocks={} decoded={} linked={} broken={} waiting={} mapped={}",
                    c.blocks, c.decoded, c.linked, c.broken, c.waiting, c.mapped
                );
                drop(f);
                changed.send_replace(());
            }
        }
    }
}

/// Fetches the blocks of `seen`, the last of which has hash `last_hash`, and adds each to the chain.
async fn fetch(
    peer: &mut PeerClient,
    seen: &[Seen],
    last_hash: &[u8],
    shared: &Shared,
) -> Result<(), String> {
    let hash_of = |i: usize| -> Result<Vec<u8>, String> {
        match seen.get(i + 1) {
            Some(next) => next
                .previous
                .clone()
                .ok_or_else(|| "a header after the first names no previous block".to_string()),
            None => Ok(last_hash.to_vec()),
        }
    };
    let last = seen.len() - 1;
    let range = (
        Point::Specific(seen[0].slot, hash_of(0)?),
        Point::Specific(seen[last].slot, hash_of(last)?),
    );
    let bodies = peer
        .blockfetch()
        .fetch_range(range)
        .await
        .map_err(|e| format!("blockfetch: {e}"))?;
    if bodies.len() != seen.len() {
        return Err(format!(
            "blockfetch returned {} blocks for a range of {}",
            bodies.len(),
            seen.len()
        ));
    }
    for (s, body) in seen.iter().zip(&bodies) {
        let (slot, previous) = block_slot_and_previous(body)?;
        if slot != s.slot || previous != s.previous {
            return Err(format!("the block at slot {slot} differs from its header"));
        }
        let mut f = shared.lock().unwrap();
        f.chain.forward(body)?;
        f.last_block_at_ms = Some(now_ms());
    }
    Ok(())
}

/// Milliseconds since the Unix epoch.
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or_default()
}
