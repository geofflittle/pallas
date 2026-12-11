//! Walk a Leios chain from origin and offer every transaction on it to the
//! UTxO RPC mapper.
//!
//! On this chain most transactions do not ride the ranking block. They ride
//! the endorser block a later ranking block certifies, which arrives over a
//! different mini protocol. So the walk follows both: chain sync and block
//! fetch for the ranking chain, leios fetch for each certified endorser block,
//! and it splices the two back together the way a follower applying the chain
//! does before anything is mapped.
//!
//! Run with:
//!
//! ```sh
//! utxorpc-walk --relay <host:port> --magic 164
//! ```

mod walk;

use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

use pallas_crypto::hash::Hash;
use pallas_network2::behavior::initiator::{
    Config as HandshakeConfig, HandshakeBehavior, InitiatorBehavior, InitiatorCommand,
    InitiatorEvent,
};
use pallas_network2::behavior::AnyMessage;
use pallas_network2::interface::TcpInterface;
use pallas_network2::protocol::handshake::n2n::{VersionTable, LEIOS_MIN_VERSION};
use pallas_network2::protocol::{leiosfetch, leiosnotify, EbId, Point};
use pallas_network2::{Manager, PeerId};
use pallas_traverse::leios::{
    resolve_certified_block, unwrap_tx, AnnouncedEndorserBlock, CertificationTracker,
    EndorserBlockBody,
};
use pallas_traverse::{MultiEraBlock, MultiEraHeader};
use pallas_utxorpc::v1beta::Mapper;
use tokio::select;

use walk::{read_block, BlockUtxos, MappingPanic, TxMapper, Walk};

/// How many transactions one leios fetch request asks for.
///
/// The bitmap addresses transactions in windows of sixty four, and the fetch
/// pages one window at a time, so an endorser block carrying a thousand
/// transactions costs about sixteen round trips on a channel that allows one
/// request at a time.
const TXS_PER_REQUEST: usize = 64;

/// How many block bodies one block fetch range asks for.
const BLOCKS_PER_RANGE: usize = 200;

/// How long the walk waits with nothing arriving before it concludes the peer
/// has stopped talking.
const IDLE_TIMEOUT: Duration = Duration::from_secs(120);

/// How long a block fetch range may have bodies outstanding before the walk
/// stops rather than wait on a body that is not coming.
const RANGE_TIMEOUT: Duration = Duration::from_secs(90);

/// How long the walk may go without mapping a block, mapping a transaction or
/// finishing an endorser block before it stops and says so.
///
/// The other two timeouts are armed by an input that did not arrive, and a
/// walk that holds every body it asked for while one endorser block stays
/// unfinished is short of nothing they watch. The longest an endorser block
/// can legitimately hold the front of the queue is its window count times one
/// round trip, and four thousand transactions at sixty four a window and
/// seventy milliseconds a round trip is under five seconds.
const STALL_TIMEOUT: Duration = Duration::from_secs(300);

/// A ranking block seen on chain sync, and the endorser block its header
/// certifies if it certifies one.
struct Pending {
    point: Point,
    hash: Hash<32>,
    certified: Option<AnnouncedEndorserBlock>,
}

/// An endorser block fetch in progress.
struct EbFetch {
    announced: AnnouncedEndorserBlock,
    id: EbId,
    /// How many transactions the body committed to, once the body has come
    /// back. Held apart from an empty transaction list, because an endorser
    /// block with no transactions and one whose body has not arrived need
    /// opposite answers.
    entries: Option<usize>,
    txs: Vec<Vec<u8>>,
    started: Instant,
    /// The transaction range asked for and not yet answered.
    ///
    /// Without it the same window goes back on the wire on every pass of the
    /// run loop, and the loop turns on every event, so one endorser block is
    /// asked for many times over. Every answer after the first arrives for a
    /// fetch that has already moved on and is discarded.
    asked: Option<std::ops::Range<usize>>,
}

/// What became of one certified endorser block.
enum EbOutcome {
    /// Its transactions, in endorser block order, envelopes stripped.
    Fetched(Vec<Vec<u8>>),
    /// No peer served it. Its transactions were never offered to the mapper.
    Unserved(String),
}

/// Drives the real mapper over one transaction.
struct RealMapper(Mapper<BlockUtxos>);

impl TxMapper for RealMapper {
    fn map_tx(&self, tx: &pallas_traverse::MultiEraTx) {
        let _ = self.0.map_tx(tx);
    }
}

struct Walker {
    network: Manager<TcpInterface<AnyMessage>, InitiatorBehavior, AnyMessage>,
    peer: Option<PeerId>,
    tracker: CertificationTracker,

    /// Headers seen, in chain order, whose bodies have not been asked for.
    announced: VecDeque<Pending>,
    /// Blocks asked for and not yet mapped, in chain order, named by their own
    /// hash.
    order: VecDeque<Hash<32>>,
    /// What each block asked for certifies, by that block's own hash.
    ///
    /// A body is matched to the certificate of the block it actually is, not
    /// to the certificate of whichever request it arrived in the position of.
    certs: HashMap<Hash<32>, Option<AnnouncedEndorserBlock>>,
    /// Bodies that have arrived, by their own hash.
    bodies: HashMap<Hash<32>, Vec<u8>>,
    /// Blocks of the range on the wire whose bodies have not arrived.
    awaiting: HashSet<Hash<32>>,
    /// When the range on the wire was asked for.
    range_started: Instant,

    eb_queue: VecDeque<AnnouncedEndorserBlock>,
    eb_active: Option<EbFetch>,
    eb_done: HashMap<Hash<32>, EbOutcome>,

    walk: Walk,
    inputs_resolved: u64,
    inputs_missed: u64,
    headers_done: bool,
    last_event: Instant,
    reported_at: u64,
    started: Instant,
    stop_after: Option<u64>,
    /// Slots to report in full whatever the mapper does with them.
    watch: Vec<u64>,
    /// Block numbers to report the same way, for a block named by its height
    /// rather than by its slot.
    watch_numbers: Vec<u64>,
    /// How long one endorser block fetch may go unanswered before the walk
    /// counts it unserved and moves on.
    eb_timeout: Duration,
    /// The counts as they stood when the walk last advanced, and when that was.
    progress_seen: (u64, u64, u64),
    progress_at: Instant,
}

impl Walker {
    fn new(
        magic: u64,
        stop_after: Option<u64>,
        watch: Vec<u64>,
        watch_numbers: Vec<u64>,
        eb_timeout: Duration,
    ) -> Self {
        let behavior = InitiatorBehavior {
            handshake: HandshakeBehavior::new(HandshakeConfig {
                supported_version: VersionTable::v11_and_above_with_query(magic, false),
            }),
            ..Default::default()
        };

        Self {
            network: Manager::new(TcpInterface::new(), behavior),
            peer: None,
            tracker: CertificationTracker::default(),
            announced: VecDeque::new(),
            order: VecDeque::new(),
            certs: HashMap::new(),
            bodies: HashMap::new(),
            awaiting: HashSet::new(),
            range_started: Instant::now(),
            eb_queue: VecDeque::new(),
            eb_active: None,
            eb_done: HashMap::new(),
            walk: Walk::default(),
            inputs_resolved: 0,
            inputs_missed: 0,
            headers_done: false,
            last_event: Instant::now(),
            reported_at: 0,
            started: Instant::now(),
            stop_after,
            watch,
            watch_numbers,
            eb_timeout,
            progress_seen: (0, 0, 0),
            progress_at: Instant::now(),
        }
    }

    fn handle_header(&mut self, cbor: &[u8], variant: u8, subtag: Option<u8>, tip_slot: u64) {
        self.walk.note_tip(tip_slot);

        let header = match MultiEraHeader::decode(variant, subtag, cbor) {
            Ok(h) => h,
            Err(e) => {
                tracing::error!(error = %e, variant, "a header did not decode, the walk stops here");
                self.headers_done = true;
                return;
            }
        };

        let slot = header.slot();
        let hash = header.hash();

        let outcome = match self.tracker.observe(&header) {
            Ok(outcome) => outcome,
            Err(e) => {
                tracing::error!(slot, error = %e, "the certification walk refused a header");
                self.headers_done = true;
                return;
            }
        };

        if let Some(eb) = &outcome.announced {
            tracing::debug!(slot, eb = %eb.hash, size = eb.size, "endorser block announced");
        }

        if let Some(eb) = &outcome.certified {
            self.walk.record_certified_endorser_block();
            self.eb_queue.push_back(eb.clone());
        }

        self.announced.push_back(Pending {
            point: Point::Specific(slot, hash.to_vec()),
            hash,
            certified: outcome.certified,
        });

        if slot >= tip_slot {
            tracing::info!(slot, tip_slot, "chain sync reached the peer's tip");
            self.headers_done = true;
        }

        if let Some(limit) = self.stop_after {
            if self.walk.blocks + self.announced.len() as u64 >= limit {
                self.headers_done = true;
            }
        }
    }

    /// Asks for the next range of block bodies, if there is one and the wire
    /// is free.
    fn request_blocks(&mut self) {
        if !self.awaiting.is_empty() || self.announced.is_empty() || self.peer.is_none() {
            return;
        }

        let take = self.announced.len().min(BLOCKS_PER_RANGE);
        let first = self.announced[0].point.clone();
        let last = self.announced[take - 1].point.clone();

        for _ in 0..take {
            let p = self.announced.pop_front().expect("just counted");
            self.certs.insert(p.hash, p.certified);
            self.order.push_back(p.hash);
            self.awaiting.insert(p.hash);
        }

        self.range_started = Instant::now();
        self.network
            .execute(InitiatorCommand::RequestBlocks((first, last)));
    }

    /// Issues the next leios fetch request the active endorser block needs.
    fn drive_eb(&mut self) {
        let Some(peer) = self.peer.clone() else {
            return;
        };

        if self.eb_active.is_none() {
            let Some(announced) = self.eb_queue.pop_front() else {
                return;
            };

            let id: EbId = Point::Specific(announced.slot, announced.hash.to_vec());

            self.network
                .execute(InitiatorCommand::FetchEb(peer, id.clone()));

            self.eb_active = Some(EbFetch {
                announced,
                id,
                entries: None,
                txs: Vec::new(),
                started: Instant::now(),
                asked: None,
            });

            return;
        }

        let active = self.eb_active.as_mut().expect("just checked");

        if active.asked.is_some() {
            return;
        }

        let Some(entries) = active.entries else {
            return;
        };

        if active.txs.len() >= entries {
            return;
        }

        let from = active.txs.len();
        let want = (entries - from).min(TXS_PER_REQUEST);
        let range = from..from + want;
        let bitmaps = leiosfetch::Bitmaps::from_indices(range.clone());
        let id = active.id.clone();
        active.asked = Some(range);

        self.network
            .execute(InitiatorCommand::FetchEbTxs(peer, id, bitmaps));
    }

    fn finish_eb(&mut self, outcome: EbOutcome) {
        let active = self.eb_active.take().expect("an endorser block was active");

        if let EbOutcome::Unserved(why) = &outcome {
            tracing::warn!(
                slot = active.announced.slot,
                eb = %active.announced.hash,
                why,
                "no peer served this endorser block"
            );
            self.walk.record_unserved_endorser_block();
        }

        self.eb_done.insert(active.announced.hash, outcome);
    }

    fn handle_eb_fetched(&mut self, id: EbId, response: leiosfetch::Response) {
        let Some(active) = self.eb_active.as_mut() else {
            tracing::warn!("an endorser block arrived with none asked for");
            return;
        };

        if active.id != id {
            tracing::warn!("an endorser block arrived that was not the one asked for");
            return;
        }

        match response {
            leiosfetch::Response::Block(body) => {
                let announcement = pallas_primitives::dijkstra::EbAnnouncement {
                    eb_hash: active.announced.hash,
                    eb_size: active.announced.size,
                };

                match EndorserBlockBody::decode_announced(body.raw_bytes(), &announcement) {
                    Ok(decoded) => {
                        active.entries = Some(decoded.len());
                        tracing::debug!(
                            slot = active.announced.slot,
                            txs = decoded.len(),
                            "endorser block body fetched"
                        );
                    }
                    Err(e) => {
                        self.finish_eb(EbOutcome::Unserved(format!("body refused: {e}")));
                    }
                }
            }
            leiosfetch::Response::BlockTxs { txs } => {
                active.asked = None;

                if txs.is_empty() {
                    self.finish_eb(EbOutcome::Unserved(
                        "the peer served an empty transaction reply".to_string(),
                    ));
                    return;
                }

                for tx in txs {
                    match unwrap_tx(tx.raw_bytes()) {
                        Ok(inner) => active.txs.push(inner.to_vec()),
                        Err(e) => {
                            self.finish_eb(EbOutcome::Unserved(format!("tx envelope: {e}")));
                            return;
                        }
                    }
                }

                let want = active.entries.unwrap_or(0);

                if active.txs.len() >= want {
                    let txs = std::mem::take(&mut active.txs);
                    self.finish_eb(EbOutcome::Fetched(txs));
                }
            }
        }
    }

    fn handle_body(&mut self, body: Vec<u8>) {
        let (hash, slot) = match MultiEraBlock::decode(&body) {
            Ok(block) => (block.hash(), block.slot()),
            Err(e) => {
                tracing::error!(error = %e, "a block body did not decode");
                self.walk.record_undecodable_body();
                return;
            }
        };

        if !self.awaiting.remove(&hash) {
            tracing::warn!(
                slot,
                %hash,
                "a block body arrived that answered no request the walk had out"
            );
            self.walk.record_unasked_body();
            return;
        }

        self.bodies.insert(hash, body);
    }

    /// Maps every block whose endorser block has been settled one way or the
    /// other, in chain order.
    fn map_ready(&mut self) {
        while let Some(&hash) = self.order.front() {
            if !self.bodies.contains_key(&hash) {
                return;
            }

            let needs = self
                .certs
                .get(&hash)
                .and_then(|c| c.as_ref())
                .map(|eb| eb.hash);

            let resolved = match needs {
                None => None,
                Some(eb_hash) => match self.eb_done.get(&eb_hash) {
                    None => return,
                    Some(EbOutcome::Fetched(txs)) => Some(txs.clone()),
                    Some(EbOutcome::Unserved(_)) => {
                        // The endorser block is lost, so this block is mapped
                        // with only the transactions it carries itself, and
                        // the walk has already recorded that the rest were
                        // never offered.
                        None
                    }
                },
            };

            self.order.pop_front();
            self.certs.remove(&hash);
            let body = self.bodies.remove(&hash).expect("just looked at it");
            self.map_one(hash, body, resolved);
        }
    }

    /// Maps one block, named by the hash the walk asked for it under.
    fn map_one(&mut self, asked_for: Hash<32>, body: Vec<u8>, eb_txs: Option<Vec<Vec<u8>>>) {
        let endorser_count = eb_txs.as_ref().map(|t| t.len()).unwrap_or(0);

        let cbor = match &eb_txs {
            None => body,
            Some(txs) => {
                let refs: Vec<&[u8]> = txs.iter().map(|t| t.as_slice()).collect();

                match resolve_certified_block(&body, &refs) {
                    Ok(spliced) => spliced,
                    Err(e) => {
                        tracing::error!(
                            %asked_for,
                            error = %e,
                            "a certified block would not take its endorser transactions"
                        );
                        body
                    }
                }
            }
        };

        let block = match MultiEraBlock::decode(&cbor) {
            Ok(b) => b,
            Err(e) => {
                tracing::error!(%asked_for, error = %e, "a block did not decode");
                self.walk.record_undecodable_body();
                return;
            }
        };

        // The counts below are about the block this cbor decodes to. Nothing
        // downstream can tell that block from the one the walk meant to fetch,
        // so the two are compared here while both are still in hand.
        if block.hash() != asked_for {
            tracing::error!(
                %asked_for,
                got = %block.hash(),
                slot = block.slot(),
                "a block was about to be mapped under another block's hash"
            );
            self.walk.record_unmatched_body();
            return;
        }

        let txs = block.txs();
        let own = txs.len().saturating_sub(endorser_count);

        let ledger = BlockUtxos::of(&txs, block.era());
        let mapper = RealMapper(Mapper::new(ledger.clone()));

        let reading = read_block(&block, &mapper, own);

        for p in &reading.panics {
            report_panic(p);
        }

        if self.watch.contains(&block.slot()) || self.watch_numbers.contains(&block.number()) {
            println!(
                "WATCH slot={} block={} number={} decoded={} mapped={} endorser_txs={} own_txs={}",
                block.slot(),
                block.hash(),
                block.number(),
                reading.txs_decoded,
                reading.txs_mapped,
                endorser_count,
                own
            );
        }

        let (resolved, missed) = ledger.tally();
        self.inputs_resolved += resolved;
        self.inputs_missed += missed;

        self.walk
            .record(reading, endorser_count, eb_txs.is_some());

        if self.walk.blocks - self.reported_at >= 1000 {
            self.reported_at = self.walk.blocks;
            println!(
                "at slot {} after {} blocks: {} txs mapped, {} endorser blocks certified, {} applied, {} unserved, {} panics, {:.0}s",
                block.slot(),
                self.walk.blocks,
                self.walk.txs_mapped,
                self.walk.endorser_blocks_certified,
                self.walk.endorser_blocks_applied,
                self.walk.endorser_blocks_unserved,
                self.walk.panics.len(),
                self.started.elapsed().as_secs_f64(),
            );
        }
    }

    fn done(&self) -> bool {
        self.headers_done
            && self.announced.is_empty()
            && self.order.is_empty()
            && self.awaiting.is_empty()
            && self.eb_queue.is_empty()
            && self.eb_active.is_none()
    }

    fn handle(&mut self, event: InitiatorEvent) {
        self.last_event = Instant::now();

        match event {
            InitiatorEvent::PeerInitialized(pid, (version, _)) => {
                tracing::info!(%pid, version, "peer initialized");

                if version < LEIOS_MIN_VERSION {
                    tracing::error!(
                        version,
                        min = LEIOS_MIN_VERSION,
                        "the peer negotiated a version with no endorsement layer, \
                         so no endorser block can be fetched and the walk would \
                         cover only the ranking chain"
                    );
                    self.headers_done = true;
                    return;
                }

                self.peer = Some(pid);
                self.network
                    .execute(InitiatorCommand::StartSync(vec![Point::Origin]));
            }
            InitiatorEvent::IntersectionFound(pid, point, tip) => {
                self.walk.note_tip(tip_slot(&tip.0));
                tracing::info!(?point, tip_slot = tip_slot(&tip.0), "intersection found");
                self.network.execute(InitiatorCommand::ContinueSync(pid));
            }
            InitiatorEvent::BlockHeaderReceived(pid, header, tip) => {
                let subtag = header.byron_prefix.map(|(subtag, _)| subtag);
                let cbor = header.cbor.clone();
                self.handle_header(&cbor, header.variant, subtag, tip_slot(&tip.0));

                if !self.headers_done {
                    self.network.execute(InitiatorCommand::ContinueSync(pid));
                }
            }
            InitiatorEvent::RollbackReceived(pid, point, _) => {
                tracing::warn!(?point, "the peer rolled the walk back");
                self.network.execute(InitiatorCommand::ContinueSync(pid));
            }
            InitiatorEvent::BlockBodyReceived(_, body) => {
                self.handle_body(body);
            }
            InitiatorEvent::EbFetched(_, id, response) => {
                self.handle_eb_fetched(id, response);
            }
            InitiatorEvent::EbNotification(_, notification) => {
                if let leiosnotify::Notification::BlockOffer(id, _) = notification {
                    tracing::debug!(?id, "an endorser block was offered");
                }
            }
            other => tracing::debug!(?other, "unhandled event"),
        }
    }

    /// Drives the walk to its end.
    ///
    /// A queued block range and a queued chainsync continuation both go on the
    /// wire from the housekeeping pass, so `tick` bounds how often the walk can
    /// ask for more, and the whole walk runs no faster than it.
    async fn run(&mut self, tick: Duration) {
        let mut housekeeping = tokio::time::interval(tick);

        loop {
            self.request_blocks();
            self.drive_eb();
            self.map_ready();

            if self.done() {
                return;
            }

            if let Some(active) = &self.eb_active {
                if active.started.elapsed() > self.eb_timeout {
                    self.finish_eb(EbOutcome::Unserved(format!(
                        "no answer in {}ms",
                        self.eb_timeout.as_millis()
                    )));
                    continue;
                }
            }

            if !self.awaiting.is_empty() && self.range_started.elapsed() > RANGE_TIMEOUT {
                tracing::error!(
                    outstanding = self.awaiting.len(),
                    seconds = RANGE_TIMEOUT.as_secs(),
                    "a block fetch range went unfinished, the walk stops here rather \
                     than count the blocks after it"
                );
                return;
            }

            let progress = self.walk.progress();
            if progress != self.progress_seen {
                self.progress_seen = progress;
                self.progress_at = Instant::now();
            } else if self.progress_at.elapsed() > STALL_TIMEOUT {
                let seconds = self.progress_at.elapsed().as_secs();
                tracing::error!(
                    seconds,
                    blocks = self.walk.blocks,
                    "the walk stopped advancing, it stops here and says so"
                );
                self.walk.record_stall(seconds);
                return;
            }

            if self.last_event.elapsed() > IDLE_TIMEOUT {
                tracing::error!(
                    seconds = IDLE_TIMEOUT.as_secs(),
                    "the peer stopped answering, the walk stops here"
                );
                return;
            }

            select! {
                _ = housekeeping.tick() => {
                    self.network.execute(InitiatorCommand::Housekeeping);
                }
                event = self.network.poll_next() => {
                    if let Some(event) = event {
                        self.handle(event);
                    }
                }
                _ = tokio::time::sleep(Duration::from_millis(500)) => {}
            }
        }
    }
}

fn tip_slot(point: &Point) -> u64 {
    match point {
        Point::Origin => 0,
        Point::Specific(slot, _) => *slot,
    }
}

fn report_panic(p: &MappingPanic) {
    println!(
        "PANIC slot={} block={} tx_index={} tx={} endorser={} message={}",
        p.slot, p.block, p.tx_index, p.tx, p.endorser, p.message
    );
}

fn arg(name: &str) -> Option<String> {
    let args: Vec<String> = std::env::args().collect();
    let at = args.iter().position(|a| a == name)?;
    args.get(at + 1).cloned()
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let relay = arg("--relay").unwrap_or_else(|| "leios-node.play.dev.cardano.org:3001".to_string());
    let magic: u64 = arg("--magic")
        .unwrap_or_else(|| "164".to_string())
        .parse()
        .expect("--magic is a number");
    let stop_after = arg("--blocks").map(|b| b.parse().expect("--blocks is a number"));
    let tick = Duration::from_millis(
        arg("--housekeeping-ms")
            .unwrap_or_else(|| "3000".to_string())
            .parse()
            .expect("--housekeeping-ms is a number"),
    );
    let watch: Vec<u64> = arg("--watch-slots")
        .map(|s| {
            s.split(',')
                .map(|x| x.parse().expect("--watch-slots is a comma separated list"))
                .collect()
        })
        .unwrap_or_default();
    let watch_numbers: Vec<u64> = arg("--watch-blocks")
        .map(|s| {
            s.split(',')
                .map(|x| x.parse().expect("--watch-blocks is a comma separated list"))
                .collect()
        })
        .unwrap_or_default();
    let eb_timeout = Duration::from_millis(
        arg("--eb-timeout-ms")
            .unwrap_or_else(|| "30000".to_string())
            .parse()
            .expect("--eb-timeout-ms is a number"),
    );

    let mut walker = Walker::new(magic, stop_after, watch, watch_numbers, eb_timeout);

    let peer: PeerId = relay.parse().expect("--relay is host:port");
    tracing::info!(%relay, magic, "connecting");
    walker.network.execute(InitiatorCommand::IncludePeer(peer));

    let started = Instant::now();
    walker.run(tick).await;
    let elapsed = started.elapsed();

    let w = &walker.walk;
    let verdict = w.verdict();

    println!();
    println!("blocks {}", w.blocks);
    println!(
        "seconds {:.1} housekeeping_ms {} blocks_per_second {:.1}",
        elapsed.as_secs_f64(),
        tick.as_millis(),
        w.blocks as f64 / elapsed.as_secs_f64().max(0.001)
    );
    println!(
        "peer tip {}",
        w.tip_slot
            .map(|s| s.to_string())
            .unwrap_or("never said".into())
    );
    println!(
        "slots {} to {}",
        w.first_slot.map(|s| s.to_string()).unwrap_or("none".into()),
        w.last_slot.map(|s| s.to_string()).unwrap_or("none".into())
    );
    println!("transactions decoded {}", w.txs_decoded);
    println!("transactions mapped {}", w.txs_mapped);
    println!("endorser transactions {}", w.endorser_txs);
    println!("endorser blocks certified {}", w.endorser_blocks_certified);
    println!("endorser blocks applied {}", w.endorser_blocks_applied);
    println!("endorser blocks unserved {}", w.endorser_blocks_unserved);
    println!(
        "input lookups answered {} missed {}",
        walker.inputs_resolved, walker.inputs_missed
    );
    println!("bodies unmatched {}", w.bodies_unmatched);
    println!("bodies unasked {}", w.bodies_unasked);
    println!("bodies undecodable {}", w.bodies_undecodable);
    println!("panics {}", w.panics.len());

    for p in &w.panics {
        report_panic(p);
    }

    println!("VERDICT {verdict:?}");
    println!("CLEAN {}", verdict.is_clean());

    if !verdict.is_clean() {
        std::process::exit(1);
    }
}
