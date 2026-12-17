//! Follows the relay's Leios overlay with `pallas-network2` and fetches the newest endorser block and its transactions.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use pallas_codec::minicbor::{Decoder, data::Type};
use pallas_network2::behavior::initiator::{
    Config as HandshakeConfig, HandshakeBehavior, InitiatorBehavior, InitiatorCommand,
    InitiatorEvent,
};
use pallas_network2::interface::TcpInterface;
use pallas_network2::protocol::handshake::n2n::{LEIOS_MIN_VERSION, VersionTable};
use pallas_network2::protocol::{AnyCbor, EbId, Point, leiosfetch, leiosnotify};
use pallas_network2::{Manager, PeerId};
use pallas_traverse::MultiEraTx;
use serde::Serialize;
use tokio::sync::watch;

use crate::node::{RecentTx, recent_tx_from_eb_tx};

/// Fewest bytes one transaction entry takes in an endorser block body map.
const MIN_ENTRY_SIZE: usize = 35;

/// Interval for `pallas-network2` housekeeping ticks.
const HOUSEKEEPING_INTERVAL: Duration = Duration::from_millis(500);

/// Timeout for reading the relay tip on a fresh connection.
const TIP_TIMEOUT: Duration = Duration::from_secs(30);

/// Wait before reconnecting after a Leios connection error.
const RECONNECT_WAIT: Duration = Duration::from_secs(10);

/// Idle timeout before reconnecting a silent Leios overlay connection.
const IDLE_TIMEOUT: Duration = Duration::from_secs(180);

/// Maximum number of tracked endorser block bodies retained in memory.
const MAX_TRACKED_BODIES: usize = 64;

/// Maximum number of recent endorser block transactions kept for UTxO queries.
const MAX_RECENT_TXS: usize = 20;

/// Shared state of the Leios endorser block follower.
pub type SharedLeios = Arc<Mutex<LeiosState>>;

/// Current Leios overlay state shown on the page.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct LeiosState {
    pub peer_version: Option<u64>,
    pub latest: Option<EndorserBlockSummary>,
    pub error: Option<String>,
    #[serde(skip)]
    pub recent_txs: VecDeque<RecentTx>,
}

/// Summary of the newest endorser block fetched from the relay.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct EndorserBlockSummary {
    pub slot: u64,
    pub hash: String,
    pub body_bytes: usize,
    pub listed_txs: usize,
    pub fetched_txs: Option<usize>,
    pub decoded_txs: Option<usize>,
    pub fetched_at_ms: u64,
}

/// Tracks endorser block bodies and transaction offers regardless of arrival order.
#[derive(Default)]
pub struct LeiosTracker {
    bodies: HashMap<EbId, (usize, usize)>,
    early_offers: HashSet<EbId>,
}

impl LeiosTracker {
    /// Handles one `pallas-network2` event, updating `state` and returning commands to send.
    pub fn handle_event(
        &mut self,
        state: &mut LeiosState,
        event: InitiatorEvent,
        now_ms: u64,
    ) -> Vec<InitiatorCommand> {
        match event {
            InitiatorEvent::PeerInitialized(_pid, (version, _data)) => {
                state.peer_version = Some(version);
                if version < LEIOS_MIN_VERSION {
                    state.error = Some(format!(
                        "relay negotiated node-to-node v{version}, below Leios v{LEIOS_MIN_VERSION}"
                    ));
                } else {
                    state.error = None;
                }
                Vec::new()
            }
            InitiatorEvent::IntersectionFound(pid, _, _)
            | InitiatorEvent::BlockHeaderReceived(pid, _, _)
            | InitiatorEvent::RollbackReceived(pid, _, _) => {
                vec![InitiatorCommand::ContinueSync(pid)]
            }
            InitiatorEvent::EbNotification(pid, notification) => match notification {
                leiosnotify::Notification::BlockOffer(eb_id, _size) => {
                    vec![InitiatorCommand::FetchEb(pid, eb_id)]
                }
                leiosnotify::Notification::BlockTxsOffer(eb_id) => {
                    if let Some((_, listed)) = self.bodies.get(&eb_id).copied() {
                        if listed > 0 {
                            vec![InitiatorCommand::FetchEbTxs(
                                pid,
                                eb_id,
                                leiosfetch::Bitmaps::all(listed),
                            )]
                        } else {
                            Vec::new()
                        }
                    } else {
                        self.early_offers.insert(eb_id);
                        Vec::new()
                    }
                }
                leiosnotify::Notification::BlockAnnouncement(_)
                | leiosnotify::Notification::Votes(_) => Vec::new(),
            },
            InitiatorEvent::EbFetched(pid, eb_id, response) => match response {
                leiosfetch::Response::Block(body) => {
                    let body_bytes = body.raw_bytes().len();
                    let listed = eb_tx_count(body.raw_bytes());
                    if self.bodies.len() >= MAX_TRACKED_BODIES {
                        self.bodies.clear();
                    }
                    self.bodies.insert(eb_id.clone(), (body_bytes, listed));
                    let (slot, hash) = eb_slot_and_hash(&eb_id);
                    let empty = listed == 0;
                    if state.latest.is_none() || empty {
                        state.latest = Some(EndorserBlockSummary {
                            slot,
                            hash,
                            body_bytes,
                            listed_txs: listed,
                            fetched_txs: empty.then_some(0),
                            decoded_txs: empty.then_some(0),
                            fetched_at_ms: now_ms,
                        });
                    }
                    state.error = None;
                    let offered = self.early_offers.remove(&eb_id);
                    if offered && listed > 0 {
                        vec![InitiatorCommand::FetchEbTxs(
                            pid,
                            eb_id,
                            leiosfetch::Bitmaps::all(listed),
                        )]
                    } else {
                        Vec::new()
                    }
                }
                leiosfetch::Response::BlockTxs { txs } => {
                    let (slot, hash) = eb_slot_and_hash(&eb_id);
                    let (body_bytes, listed_txs) =
                        self.bodies.get(&eb_id).copied().unwrap_or((0, txs.len()));
                    let fetched = txs.len();
                    let decoded = count_decoded_txs(&txs);
                    if let Some(recent) = txs
                        .iter()
                        .find_map(|tx| recent_tx_from_eb_tx(slot, &hash, tx.raw_bytes()))
                    {
                        state.recent_txs.push_back(recent);
                        while state.recent_txs.len() > MAX_RECENT_TXS {
                            state.recent_txs.pop_front();
                        }
                    }
                    state.latest = Some(EndorserBlockSummary {
                        slot,
                        hash,
                        body_bytes,
                        listed_txs,
                        fetched_txs: Some(fetched),
                        decoded_txs: Some(decoded),
                        fetched_at_ms: now_ms,
                    });
                    state.error = None;
                    Vec::new()
                }
            },
            _ => Vec::new(),
        }
    }
}

/// Counts transaction references in an endorser block body CBOR map.
pub fn eb_tx_count(body: &[u8]) -> usize {
    let mut d = Decoder::new(body);
    let entries = match d.map() {
        Ok(Some(n)) => n as usize,
        Ok(None) => {
            let mut n = 0;
            while !matches!(d.datatype(), Ok(Type::Break)) {
                if d.skip().is_err() || d.skip().is_err() {
                    break;
                }
                n += 1;
            }
            n
        }
        Err(_) => 0,
    };
    entries.min(body.len() / MIN_ENTRY_SIZE)
}

/// Counts how many fetched endorser block transactions decode with `pallas_traverse::MultiEraTx`.
pub fn count_decoded_txs(txs: &[AnyCbor]) -> usize {
    txs.iter()
        .filter(|tx| MultiEraTx::decode(tx.raw_bytes()).is_ok())
        .count()
}

/// Extracts slot and hex hash from an endorser block point.
fn eb_slot_and_hash(eb: &EbId) -> (u64, String) {
    match eb {
        Point::Origin => (0, "origin".to_string()),
        Point::Specific(slot, hash) => (*slot, hex::encode(hash)),
    }
}

/// Builds a `pallas-network2` behavior proposing versions v11 to v16 for `magic`.
fn leios_behavior(magic: u64) -> InitiatorBehavior {
    InitiatorBehavior {
        handshake: HandshakeBehavior::new(HandshakeConfig {
            supported_version: VersionTable::v11_and_above_with_query(magic, false),
        }),
        ..Default::default()
    }
}

/// Reads the relay's current tip from an intersection at origin on a short connection.
async fn relay_tip(peer: PeerId, magic: u64) -> Result<Point, String> {
    let mut network = Manager::new(TcpInterface::new(), leios_behavior(magic));
    network.execute(InitiatorCommand::IncludePeer(peer));
    network.execute(InitiatorCommand::StartSync(vec![Point::Origin]));
    let mut housekeeping = tokio::time::interval(HOUSEKEEPING_INTERVAL);

    let fut = async {
        loop {
            tokio::select! {
                _ = housekeeping.tick() => {
                    network.execute(InitiatorCommand::Housekeeping);
                }
                evt = network.poll_next() => {
                    if let Some(InitiatorEvent::IntersectionFound(_, _, tip)) = evt {
                        return Ok(tip.0);
                    }
                }
            }
        }
    };
    tokio::time::timeout(TIP_TIMEOUT, fut)
        .await
        .map_err(|_| "reading relay tip timed out".to_string())?
}

/// Follows the relay's Leios overlay forever, reconnecting on any failure.
pub async fn follow_leios(
    relay: String,
    magic: u64,
    shared: SharedLeios,
    changed: watch::Sender<()>,
) {
    loop {
        let err = follow_leios_once(&relay, magic, &shared, &changed)
            .await
            .unwrap_err();
        eprintln!("LEIOS error={err}");
        shared.lock().unwrap().error = Some(err);
        changed.send_replace(());
        tokio::time::sleep(RECONNECT_WAIT).await;
    }
}

/// Runs one Leios overlay session until it goes idle or errors.
async fn follow_leios_once(
    relay: &str,
    magic: u64,
    shared: &SharedLeios,
    changed: &watch::Sender<()>,
) -> Result<(), String> {
    let peer: PeerId = relay
        .parse()
        .map_err(|e| format!("invalid relay address {relay}: {e}"))?;
    let tip = relay_tip(peer.clone(), magic).await?;

    let mut network = Manager::new(TcpInterface::new(), leios_behavior(magic));
    network.execute(InitiatorCommand::IncludePeer(peer));
    network.execute(InitiatorCommand::StartSync(vec![tip, Point::Origin]));

    let mut housekeeping = tokio::time::interval(HOUSEKEEPING_INTERVAL);
    let mut tracker = LeiosTracker::default();
    let mut last_event = tokio::time::Instant::now();

    loop {
        tokio::select! {
            _ = housekeeping.tick() => {
                if last_event.elapsed() > IDLE_TIMEOUT {
                    return Err("Leios overlay connection went idle".to_string());
                }
                network.execute(InitiatorCommand::Housekeeping);
            }
            evt = network.poll_next() => {
                let Some(evt) = evt else {
                    continue;
                };
                last_event = tokio::time::Instant::now();
                let (commands, updated) = {
                    let mut state = shared.lock().unwrap();
                    let before = state.clone();
                    let commands = tracker.handle_event(&mut state, evt, now_ms());
                    let updated = *state != before;
                    (commands, updated)
                };
                for command in commands {
                    network.execute(command);
                }
                if updated {
                    changed.send_replace(());
                }
            }
        }
    }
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
    use pallas_codec::minicbor;
    use pallas_network2::PeerId;
    use pallas_network2::protocol::{Point, leiosfetch, leiosnotify};

    const W49_BLOCK: &[u8] = include_bytes!("../fixtures/fetch-block.cbor");
    const W49_TXS: &[u8] = include_bytes!("../fixtures/fetch-block-txs.cbor");

    fn peer() -> PeerId {
        PeerId {
            host: "relay".to_string(),
            port: 3001,
        }
    }

    #[test]
    fn decodes_captured_w49_endorser_block_and_transactions() {
        let leiosfetch::Message::Block(eb) = minicbor::decode(W49_BLOCK).unwrap() else {
            panic!("fixture is Block");
        };
        let listed = eb_tx_count(eb.raw_bytes());
        assert!(listed > 0, "expected transactions listed in EB body");

        let leiosfetch::Message::BlockTxs { txs } = minicbor::decode(W49_TXS).unwrap() else {
            panic!("fixture is BlockTxs");
        };
        assert!(!txs.is_empty());
        assert_eq!(count_decoded_txs(&txs), txs.len());
    }

    #[test]
    fn tracker_fetches_txs_whether_offer_arrives_before_or_after_body() {
        let leiosfetch::Message::Block(eb) = minicbor::decode(W49_BLOCK).unwrap() else {
            panic!("fixture is Block");
        };
        let leiosfetch::Message::BlockTxs { txs } = minicbor::decode(W49_TXS).unwrap() else {
            panic!("fixture is BlockTxs");
        };
        let eb_id = Point::Specific(765082, vec![0xab; 32]);
        let mut tracker = LeiosTracker::default();
        let mut state = LeiosState::default();

        let cmds = tracker.handle_event(
            &mut state,
            InitiatorEvent::EbNotification(
                peer(),
                leiosnotify::Notification::BlockTxsOffer(eb_id.clone()),
            ),
            1000,
        );
        assert!(cmds.is_empty());

        let cmds = tracker.handle_event(
            &mut state,
            InitiatorEvent::EbFetched(peer(), eb_id.clone(), leiosfetch::Response::Block(eb)),
            2000,
        );
        assert_eq!(cmds.len(), 1);
        assert!(matches!(cmds[0], InitiatorCommand::FetchEbTxs(_, _, _)));

        let fetched_len = txs.len();
        tracker.handle_event(
            &mut state,
            InitiatorEvent::EbFetched(peer(), eb_id, leiosfetch::Response::BlockTxs { txs }),
            3000,
        );
        let latest = state.latest.expect("latest EB summary recorded");
        assert_eq!(latest.slot, 765082);
        assert_eq!(latest.hash, hex::encode([0xab; 32]));
        assert!(latest.listed_txs > 0);
        assert_eq!(latest.fetched_txs, Some(fetched_len));
        assert_eq!(latest.decoded_txs, Some(fetched_len));
        assert_eq!(state.recent_txs.len(), 1);
        assert!(!state.recent_txs[0].outputs.is_empty());
    }

    #[test]
    fn page_does_not_call_endorser_block_reading_the_next_milestone() {
        let page = include_str!("../page/index.html");
        assert!(!page.contains("next milestone"));
    }
}
