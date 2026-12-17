//! Follows the relay's Leios overlay with `pallas-network2` and fetches the newest endorser block and its transactions.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base_pallas_network2::behavior::initiator::{
    Config as BaseHandshakeConfig, DisconnectReason as BaseDisconnectReason,
    HandshakeBehavior as BaseHandshakeBehavior, InitiatorBehavior as BaseInitiatorBehavior,
    InitiatorCommand as BaseInitiatorCommand, InitiatorEvent as BaseInitiatorEvent,
};
use base_pallas_network2::interface::TcpInterface as BaseTcpInterface;
use base_pallas_network2::protocol::handshake::n2n::VersionTable as BaseVersionTable;
use base_pallas_network2::protocol::{
    Point as BasePoint, leiosfetch as base_leiosfetch, leiosnotify as base_leiosnotify,
};
use base_pallas_network2::{Manager as BaseManager, PeerId as BasePeerId};
use pallas_codec::minicbor::{Decoder, data::Type};
use pallas_crypto::hash::Hasher;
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

/// Timeout for the one-shot Before 12/10 Leios fetch probe against the relay.
const BEFORE_PROBE_TIMEOUT: Duration = Duration::from_secs(15);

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
    pub before_probe: Option<BeforeLeiosProbe>,
    #[serde(skip)]
    pub recent_txs: VecDeque<RecentTx>,
}

/// Result of running the Before 12/10 `pallas-network2` (1cc2fe8ba) once against the relay.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct BeforeLeiosProbe {
    pub headline: String,
    pub detail: String,
    pub negotiated_version: Option<u64>,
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

/// Tracks the one-shot Before 12/10 `pallas-network2` relay probe until it finishes or disconnects.
#[derive(Default)]
pub struct BeforeLeiosTracker {
    negotiated_version: Option<u64>,
}

impl BeforeLeiosTracker {
    /// Handles one event from `base-pallas-network2`, returning commands and a final probe outcome when decided.
    pub fn on_event(
        &mut self,
        event: BaseInitiatorEvent,
    ) -> (Vec<BaseInitiatorCommand>, Option<BeforeLeiosProbe>) {
        match event {
            BaseInitiatorEvent::PeerInitialized(_pid, (version, _)) => {
                self.negotiated_version = Some(version);
                (Vec::new(), None)
            }
            BaseInitiatorEvent::IntersectionFound(pid, _, _)
            | BaseInitiatorEvent::BlockHeaderReceived(pid, _, _)
            | BaseInitiatorEvent::RollbackReceived(pid, _, _) => {
                (vec![BaseInitiatorCommand::ContinueSync(pid)], None)
            }
            BaseInitiatorEvent::EbNotification(
                pid,
                base_leiosnotify::Notification::BlockOffer(eb_id, _),
            ) => (vec![BaseInitiatorCommand::FetchEb(pid, eb_id)], None),
            BaseInitiatorEvent::EbFetched(_pid, eb_id, base_leiosfetch::Response::Block(body)) => {
                let actual = Hasher::<256>::hash(body.raw_bytes());
                let expected = match &eb_id {
                    BasePoint::Specific(_, hash) => hash.as_slice(),
                    BasePoint::Origin => &[],
                };
                if actual.as_slice() != expected {
                    let probe = BeforeLeiosProbe {
                        headline: "Block hash mismatch".to_string(),
                        detail: format!(
                            "Fetched {} bytes, Blake2b-256 {} does not match requested hash {} (tag 24 kept in bytes).",
                            body.raw_bytes().len(),
                            hex::encode(&actual[..8]),
                            hex::encode(&expected[..expected.len().min(8)]),
                        ),
                        negotiated_version: self.negotiated_version,
                    };
                    (Vec::new(), Some(probe))
                } else {
                    let probe = BeforeLeiosProbe {
                        headline: "Fetched endorser block".to_string(),
                        detail: format!(
                            "Fetched {} bytes whose hash matched the requested endorser block.",
                            body.raw_bytes().len()
                        ),
                        negotiated_version: self.negotiated_version,
                    };
                    (Vec::new(), Some(probe))
                }
            }
            BaseInitiatorEvent::PeerDisconnected(_pid, reason) => {
                let reason_word = match reason {
                    BaseDisconnectReason::Closed => "closed",
                    BaseDisconnectReason::Errored => "errored",
                    _ => "disconnected",
                };
                let probe = match self.negotiated_version {
                    Some(v) => BeforeLeiosProbe {
                        headline: "No endorser block".to_string(),
                        detail: format!(
                            "Negotiated node-to-node version {v} (1cc2fe8ba offers up to version 15, Leios needs 16) and peer {reason_word} before delivering an endorser block."
                        ),
                        negotiated_version: Some(v),
                    },
                    None => BeforeLeiosProbe {
                        headline: "No endorser block".to_string(),
                        detail: format!(
                            "Connection {reason_word} during handshake (1cc2fe8ba offers up to version 15, Leios needs 16)."
                        ),
                        negotiated_version: None,
                    },
                };
                (Vec::new(), Some(probe))
            }
            _ => (Vec::new(), None),
        }
    }

    /// Produces the probe outcome when the timeout elapses before a block or disconnect.
    pub fn on_timeout(&self) -> BeforeLeiosProbe {
        match self.negotiated_version {
            Some(v) => BeforeLeiosProbe {
                headline: "No endorser block".to_string(),
                detail: format!(
                    "Negotiated node-to-node version {v} (1cc2fe8ba offers up to version 15, Leios needs 16), no endorser block arrived within {} s.",
                    BEFORE_PROBE_TIMEOUT.as_secs()
                ),
                negotiated_version: Some(v),
            },
            None => BeforeLeiosProbe {
                headline: "No endorser block".to_string(),
                detail: format!(
                    "Handshake did not complete within {} s (1cc2fe8ba offers up to version 15, Leios needs 16).",
                    BEFORE_PROBE_TIMEOUT.as_secs()
                ),
                negotiated_version: None,
            },
        }
    }
}

/// Runs one Leios overlay probe with `base-pallas-network2` (1cc2fe8ba) against the relay.
pub async fn probe_before_leios(relay: &str, magic: u64) -> BeforeLeiosProbe {
    let peer: BasePeerId = match relay.parse() {
        Ok(p) => p,
        Err(e) => {
            return BeforeLeiosProbe {
                headline: "Invalid relay address".to_string(),
                detail: format!("invalid relay address {relay}: {e}"),
                negotiated_version: None,
            };
        }
    };
    let behavior = BaseInitiatorBehavior {
        handshake: BaseHandshakeBehavior::new(BaseHandshakeConfig {
            supported_version: BaseVersionTable::v11_and_above_with_query(magic, false),
        }),
        ..Default::default()
    };
    let mut network = BaseManager::new(BaseTcpInterface::new(), behavior);
    network.execute(BaseInitiatorCommand::IncludePeer(peer));
    network.execute(BaseInitiatorCommand::StartSync(vec![BasePoint::Origin]));

    let mut housekeeping = tokio::time::interval(HOUSEKEEPING_INTERVAL);
    let mut tracker = BeforeLeiosTracker::default();
    let deadline = tokio::time::sleep(BEFORE_PROBE_TIMEOUT);
    tokio::pin!(deadline);

    loop {
        tokio::select! {
            _ = &mut deadline => return tracker.on_timeout(),
            _ = housekeeping.tick() => {
                network.execute(BaseInitiatorCommand::Housekeeping);
            }
            evt = network.poll_next() => {
                let Some(evt) = evt else {
                    continue;
                };
                let (commands, done) = tracker.on_event(evt);
                if let Some(probe) = done {
                    return probe;
                }
                for cmd in commands {
                    network.execute(cmd);
                }
            }
        }
    }
}

/// Follows the relay's Leios overlay forever, reconnecting on any failure.
pub async fn follow_leios(
    relay: String,
    magic: u64,
    shared: SharedLeios,
    changed: watch::Sender<()>,
) {
    {
        let relay = relay.clone();
        let shared = shared.clone();
        let changed = changed.clone();
        tokio::spawn(async move {
            let probe = probe_before_leios(&relay, magic).await;
            eprintln!(
                "LEIOS before_probe headline={:?} detail={:?}",
                probe.headline, probe.detail
            );
            shared.lock().unwrap().before_probe = Some(probe);
            changed.send_replace(());
        });
    }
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

    #[test]
    fn leios_detail_section_attributes_each_pr_in_one_sentence() {
        let page = include_str!("../page/index.html");
        let section = page
            .split("<section id=\"leios\">")
            .nth(1)
            .and_then(|s| s.split("</section>").next())
            .expect("leios section present");
        for needle in ["#921", "txpipe with Pascal Grange", "#876", "#918"] {
            assert!(section.contains(needle), "missing {needle} in {section}");
        }
        assert!(
            !page.contains("with merged pallas-network2 (#876, #918)"),
            "version 16 line must not credit only #876 and #918"
        );
    }

    #[test]
    fn before_leios_probe_summarizes_disconnect_and_hash_mismatch() {
        let mut tracker = BeforeLeiosTracker::default();
        let pid = base_pallas_network2::PeerId {
            host: "relay".to_string(),
            port: 3001,
        };
        let vdata = base_pallas_network2::protocol::handshake::n2n::VersionData::new(
            164,
            true,
            Some(0),
            Some(false),
        );
        assert!(
            tracker
                .on_event(
                    base_pallas_network2::behavior::initiator::InitiatorEvent::PeerInitialized(
                        pid.clone(),
                        (15, vdata),
                    )
                )
                .1
                .is_none()
        );
        let (_, done) = tracker.on_event(
            base_pallas_network2::behavior::initiator::InitiatorEvent::PeerDisconnected(
                pid,
                base_pallas_network2::behavior::initiator::DisconnectReason::Errored,
            ),
        );
        let done = done.expect("disconnect ends the before probe");
        assert_eq!(done.negotiated_version, Some(15));
        assert_eq!(done.headline, "No endorser block");
        assert!(done.detail.contains("version 15"), "{}", done.detail);
        assert!(done.detail.contains("Leios needs 16"), "{}", done.detail);
        assert_eq!(tracker.on_timeout().headline, "No endorser block");

        let base_pallas_network2::protocol::leiosfetch::Message::Block(eb) =
            base_pallas_codec::minicbor::decode(W49_BLOCK).unwrap()
        else {
            panic!("w49 block decodes as raw AnyCbor with tag 24 intact");
        };
        assert_eq!(
            eb.raw_bytes()[0],
            0xd8,
            "before 12/10 leaves CBOR tag 24 in EB body bytes"
        );
    }
}
