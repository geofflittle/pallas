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
const BATCH: usize = 100;

/// Points of recent blocks a reconnect offers the node to intersect at.
const RECONNECT_POINTS: usize = 20;

/// Wait before a reconnect after the connection fails.
const RECONNECT_WAIT: Duration = Duration::from_secs(10);

/// The followed chain and the state of the connection that follows it.
#[derive(Debug, Default)]
pub struct Followed {
    pub chain: Chain,
    pub at_tip: bool,
    pub tip_height: Option<u64>,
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
pub async fn follow(
    addr: String,
    magic: u64,
    from_origin: bool,
    shared: Shared,
    changed: watch::Sender<()>,
) {
    loop {
        let err = follow_once(&addr, magic, from_origin, &shared, &changed)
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
    from_origin: bool,
    shared: &Shared,
    changed: &watch::Sender<()>,
) -> Result<(), String> {
    let mut peer = PeerClient::connect(addr, magic)
        .await
        .map_err(|e| format!("connect: {e}"))?;
    let recent = shared.lock().unwrap().chain.recent_points(RECONNECT_POINTS);
    let empty_chain = shared.lock().unwrap().chain.judgements().is_empty();
    if !from_origin && empty_chain {
        let tip_point = peer
            .chainsync()
            .intersect_tip()
            .await
            .map_err(|e| format!("intersect tip: {e}"))?;
        eprintln!("INTERSECT tip={tip_point:?}");
        if matches!(tip_point, Point::Specific(_, _)) {
            let body = peer
                .blockfetch()
                .fetch_single(tip_point)
                .await
                .map_err(|e| format!("fetch tip block: {e}"))?;
            let mut f = shared.lock().unwrap();
            f.chain.forward(&body)?;
            f.last_block_at_ms = Some(now_ms());
            f.error = None;
        } else {
            shared.lock().unwrap().error = None;
        }
    } else {
        let mut points = recent;
        points.push(Point::Origin);
        let (found, tip) = peer
            .chainsync()
            .find_intersect(points)
            .await
            .map_err(|e| format!("intersect: {e}"))?;
        eprintln!("INTERSECT found={found:?} tip_block={}", tip.1);
        let mut f = shared.lock().unwrap();
        f.chain.backward(&found.unwrap_or(Point::Origin));
        f.tip_height = Some(tip.1);
        f.error = None;
    }
    changed.send_replace(());

    let mut pending: Vec<Seen> = Vec::new();
    let mut awaited = false;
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
                if let Some((count, hash)) = fetchable(&pending, &tip.0, awaited)? {
                    fetch(&mut peer, &pending[..count], &hash, tip.1, shared).await?;
                    pending.drain(..count);
                    changed.send_replace(());
                }
            }
            NextResponse::RollBackward(point, tip) => {
                if let Point::Specific(slot, _) = &point {
                    pending.retain(|s| s.slot <= *slot);
                } else {
                    pending.clear();
                }
                let mut f = shared.lock().unwrap();
                f.chain.backward(&point);
                f.tip_height = Some(tip.1);
                drop(f);
                changed.send_replace(());
            }
            NextResponse::Await => {
                awaited = true;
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

/// How many of the pending headers to fetch now, and the hash of the last of them.
fn fetchable(
    pending: &[Seen],
    tip: &Point,
    awaited: bool,
) -> Result<Option<(usize, Vec<u8>)>, String> {
    let held = if awaited { 1 } else { BATCH };
    let Some(last) = pending.last() else {
        return Ok(None);
    };
    match tip {
        Point::Specific(tip_slot, tip_hash) if *tip_slot == last.slot => {
            Ok(Some((pending.len(), tip_hash.clone())))
        }
        _ if pending.len() > held => {
            let hash = last
                .previous
                .clone()
                .ok_or("a header after the first has no previous block hash")?;
            Ok(Some((pending.len() - 1, hash)))
        }
        _ => Ok(None),
    }
}

/// Fetches the blocks of `seen`, the last of which has hash `last_hash`, and adds each to the chain.
async fn fetch(
    peer: &mut PeerClient,
    seen: &[Seen],
    last_hash: &[u8],
    tip_height: u64,
    shared: &Shared,
) -> Result<(), String> {
    let hash_of = |i: usize| -> Result<Vec<u8>, String> {
        match seen.get(i + 1) {
            Some(next) => next
                .previous
                .clone()
                .ok_or_else(|| "a header after the first has no previous block hash".to_string()),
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
        f.tip_height = Some(tip_height);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(slots: &[u64]) -> Vec<Seen> {
        slots
            .iter()
            .map(|s| Seen {
                slot: *s,
                previous: Some(vec![*s as u8 - 1]),
            })
            .collect()
    }

    #[test]
    fn catching_up_fetches_everything_once_the_tip_names_the_last_header() {
        let pending = seen(&[10, 11, 12]);
        let tip = Point::Specific(12, vec![0xaa]);
        assert_eq!(
            fetchable(&pending, &tip, false).unwrap(),
            Some((3, vec![0xaa]))
        );
    }

    #[test]
    fn catching_up_holds_a_short_run_of_headers_the_tip_is_past() {
        let pending = seen(&[10, 11, 12]);
        let tip = Point::Specific(90, vec![0xaa]);
        assert_eq!(fetchable(&pending, &tip, false).unwrap(), None);
    }

    #[test]
    fn at_the_tip_a_header_whose_tip_names_its_predecessor_fetches_the_predecessor() {
        let pending = seen(&[11, 12]);
        let tip = Point::Specific(11, vec![11]);
        assert_eq!(
            fetchable(&pending, &tip, true).unwrap(),
            Some((1, vec![11]))
        );
    }

    #[test]
    fn at_the_tip_one_header_with_no_known_hash_waits() {
        let pending = seen(&[12]);
        let tip = Point::Specific(11, vec![11]);
        assert_eq!(fetchable(&pending, &tip, true).unwrap(), None);
    }
}
