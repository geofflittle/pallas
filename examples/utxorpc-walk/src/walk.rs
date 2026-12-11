//! Counting what the UTxO RPC mapper does to every transaction of a chain.
//!
//! Everything here is pure, so what the walk concludes can be tested without
//! a chain.

use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::Once;

use pallas_traverse::{Era, MultiEraBlock, MultiEraTx};
use pallas_utxorpc::{LedgerContext, TxoRef, UtxoMap};

/// A transaction the mapper did not survive, with everything needed to find it
/// again on the chain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MappingPanic {
    pub slot: u64,
    pub block: String,
    pub tx_index: usize,
    pub tx: String,
    /// Whether the transaction came from the certified endorser block rather
    /// than from the ranking block's own body.
    pub endorser: bool,
    pub message: String,
}

/// What one block's transactions did when they were offered to the mapper.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockReading {
    pub slot: u64,
    pub block: String,
    pub txs_decoded: usize,
    pub txs_mapped: usize,
    pub panics: Vec<MappingPanic>,
}

impl BlockReading {
    /// Every transaction that was decoded either mapped or panicked, and the
    /// two counts are what says which. A reading where they do not add up has
    /// lost a transaction somewhere and is not a reading of this block.
    pub fn accounts_for_every_transaction(&self) -> bool {
        self.txs_mapped + self.panics.len() == self.txs_decoded
    }
}

/// How the mapper is driven over one transaction.
///
/// A trait rather than the mapper itself, so the counting can be tested
/// against a mapper that panics where a test wants one, which no real chain
/// can be relied on to provide.
pub trait TxMapper {
    /// Offers one transaction to the mapper. Panicking is the failure this
    /// walk exists to count, so nothing is returned.
    fn map_tx(&self, tx: &MultiEraTx);
}

// Where the most recent panic came from.
//
// The payload a caught panic carries has the message but not the file and
// line, and the default hook prints every panic to stderr, which over a chain
// walk buries the summary. The hook writes here instead and the payload is
// read back beside it.
thread_local! {
    static LAST_PANIC: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Replaces the panic hook with one that records where a panic came from
/// instead of printing it.
///
/// Installed by the reading itself rather than by the caller, because a walk
/// that forgot to install it would report every panic without the one piece of
/// it that names the code at fault, and would print a backtrace per caught
/// panic over the whole chain.
fn install_panic_hook() {
    static ONCE: Once = Once::new();

    ONCE.call_once(|| {
        std::panic::set_hook(Box::new(|info| {
            let at = info
                .location()
                .map(|l| format!("{}:{}", l.file(), l.line()))
                .unwrap_or_else(|| "unknown location".to_string());

            LAST_PANIC.with(|slot| *slot.borrow_mut() = Some(at));
        }));
    });
}

fn panic_message(payload: Box<dyn std::any::Any + Send>) -> String {
    let said = if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        // A panic payload that is neither kind of string is reported as the
        // unusual thing it is, because an empty message here would read as a
        // panic with nothing wrong with it.
        "panic payload was not a string".to_string()
    };

    let at = LAST_PANIC.with(|slot| slot.borrow_mut().take());

    match at {
        Some(at) => format!("{said} (at {at})"),
        None => said,
    }
}

/// Offers every transaction of a block to the mapper and counts what happened.
///
/// `endorser_from` is the index at which the certified endorser block's
/// transactions begin, so a panic says which side of the certificate it came
/// from. Pass the block's own transaction count when there is no endorser
/// block.
pub fn read_block<M: TxMapper>(
    block: &MultiEraBlock,
    mapper: &M,
    endorser_from: usize,
) -> BlockReading {
    install_panic_hook();

    let txs = block.txs();

    let mut reading = BlockReading {
        slot: block.slot(),
        block: block.hash().to_string(),
        txs_decoded: txs.len(),
        txs_mapped: 0,
        panics: Vec::new(),
    };

    for (index, tx) in txs.iter().enumerate() {
        match catch_unwind(AssertUnwindSafe(|| mapper.map_tx(tx))) {
            Ok(()) => reading.txs_mapped += 1,
            Err(payload) => reading.panics.push(MappingPanic {
                slot: reading.slot,
                block: reading.block.clone(),
                tx_index: index,
                tx: tx.hash().to_string(),
                endorser: index >= endorser_from,
                message: panic_message(payload),
            }),
        }
    }

    reading
}

/// What the walk has seen so far.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Walk {
    pub blocks: u64,
    pub txs_decoded: u64,
    pub txs_mapped: u64,
    /// Endorser blocks the chain certified, counted from the headers rather
    /// than from what a peer served.
    ///
    /// Without this an endorser side that was never reached at all counts the
    /// same as a chain that certified nothing, and the first is a walk that
    /// says nothing about almost every transaction on this chain.
    pub endorser_blocks_certified: u64,
    /// Endorser blocks whose transactions were fetched and offered to the
    /// mapper along with their certifying block.
    pub endorser_blocks_applied: u64,
    /// Endorser blocks the chain certified that no peer would serve. Their
    /// transactions were never offered to the mapper, so they are the part of
    /// the chain this walk did not cover.
    pub endorser_blocks_unserved: u64,
    pub endorser_txs: u64,
    /// Input lookups the mapper made that were answered from the same block.
    pub inputs_resolved: u64,
    /// Input lookups that could not be answered, because the output they name
    /// was created in an earlier block this walk no longer holds.
    pub inputs_unresolved: u64,
    pub first_slot: Option<u64>,
    pub last_slot: Option<u64>,
    pub panics: Vec<MappingPanic>,
    /// The slot the peer called its tip when it last said, and None while no
    /// peer has said.
    ///
    /// A walk that stopped early, because a peer went quiet or because it was
    /// asked for a fixed number of blocks, has said nothing about the chain
    /// after the block it stopped on. A walk no peer ever told a tip to cannot
    /// tell the two apart at all, so that is a third state rather than a zero.
    pub tip_slot: Option<u64>,
    /// Block bodies that arrived carrying a hash no header the walk was
    /// waiting on had.
    ///
    /// A walk that takes each body to be the answer to the oldest request it
    /// has out loses that alignment the first time a peer sends a body the
    /// range did not ask for, and every count still reads whole afterwards,
    /// because each body decodes and each transaction in it maps. What is
    /// wrong is which block the counts are about, and with it the certificate
    /// each block is given.
    pub bodies_unmatched: u64,
    /// Block bodies the peer sent that answered no request the walk had out.
    /// None of them was mapped, so no other count here is about them.
    pub bodies_unasked: u64,
    /// Block bodies that would not decode.
    ///
    /// Such a block is never offered to the mapper, so it adds no transaction
    /// and no panic, and a walk that hit one would otherwise summarise exactly
    /// like a walk that did not.
    pub bodies_undecodable: u64,
    /// How long the walk went without any count here changing, once it went
    /// long enough to be called stopped.
    ///
    /// Every other reason a walk ends is the absence of an input, a body that
    /// did not come or a peer that said nothing, and a walk holding every body
    /// it asked for while it waits on an endorser block is in neither of those
    /// states. It advances by nothing and reads, from its own counts, exactly
    /// like a walk that is working.
    pub stalled_seconds: Option<u64>,
}

impl Walk {
    pub fn record(&mut self, reading: BlockReading, endorser_txs: usize, endorser_block: bool) {
        assert!(
            reading.accounts_for_every_transaction(),
            "a block reading lost a transaction between decoding and mapping"
        );

        self.blocks += 1;
        self.txs_decoded += reading.txs_decoded as u64;
        self.txs_mapped += reading.txs_mapped as u64;
        self.endorser_txs += endorser_txs as u64;

        if endorser_block {
            self.endorser_blocks_applied += 1;
        }

        if self.first_slot.is_none() {
            self.first_slot = Some(reading.slot);
        }
        self.last_slot = Some(reading.slot);

        self.panics.extend(reading.panics);
    }

    /// Records a header that certified an endorser block, whatever becomes of
    /// the fetch afterwards.
    pub fn record_certified_endorser_block(&mut self) {
        self.endorser_blocks_certified += 1;
    }

    /// Records a certified endorser block that no peer would serve.
    pub fn record_unserved_endorser_block(&mut self) {
        self.endorser_blocks_unserved += 1;
    }

    /// Records a block body that matched no header the walk was waiting on.
    pub fn record_unmatched_body(&mut self) {
        self.bodies_unmatched += 1;
    }

    /// Records a block body the peer sent that answered no request the walk
    /// had out. It was not mapped, so no count here is about it.
    pub fn record_unasked_body(&mut self) {
        self.bodies_unasked += 1;
    }

    /// Records a block body that would not decode, so nothing could be said
    /// about the block it holds.
    pub fn record_undecodable_body(&mut self) {
        self.bodies_undecodable += 1;
    }

    /// Records that the walk stopped advancing for this many seconds.
    pub fn record_stall(&mut self, seconds: u64) {
        self.stalled_seconds = Some(seconds);
    }

    /// The counts a stall is measured against. A walk that advances changes at
    /// least one of them, and a walk waiting on an endorser block changes none.
    pub fn progress(&self) -> (u64, u64, u64) {
        (self.blocks, self.txs_mapped, self.endorser_blocks_applied)
    }

    /// Records the slot a peer called its tip.
    ///
    /// The tip only ever moves forward on this chain, and a peer that rolled
    /// back reports the older slot, so the walk keeps the furthest one it was
    /// told and is measured against that.
    pub fn note_tip(&mut self, slot: u64) {
        match self.tip_slot {
            Some(known) if known >= slot => {}
            _ => self.tip_slot = Some(slot),
        }
    }

    pub fn verdict(&self) -> Verdict {
        if self.blocks == 0 {
            return Verdict::NoBlocks;
        }

        if self.txs_decoded == 0 {
            return Verdict::NoTransactions {
                blocks: self.blocks,
            };
        }

        if !self.panics.is_empty() {
            return Verdict::Panicked {
                blocks: self.blocks,
                txs_decoded: self.txs_decoded,
                txs_mapped: self.txs_mapped,
                panics: self.panics.len() as u64,
            };
        }

        // A panic is reported ahead of this, because it names the block it
        // happened in by the hash of that block rather than by whichever
        // request the body answered, so it stands whatever the pairing did.
        if self.bodies_unmatched > 0 {
            return Verdict::Mispaired {
                blocks: self.blocks,
                txs_mapped: self.txs_mapped,
                bodies_unmatched: self.bodies_unmatched,
            };
        }

        if self.bodies_undecodable > 0 {
            return Verdict::BodyRefused {
                blocks: self.blocks,
                txs_mapped: self.txs_mapped,
                bodies_undecodable: self.bodies_undecodable,
            };
        }

        // A stall is reported ahead of coverage. A stalled walk is short of the
        // tip as well, and of the two facts the stall is the one that says why.
        if let Some(seconds) = self.stalled_seconds {
            return Verdict::Stalled {
                blocks: self.blocks,
                txs_mapped: self.txs_mapped,
                last_slot: self.last_slot,
                seconds,
            };
        }

        // Coverage is settled before the reasons a covered walk can still be
        // unclean, because a walk that stopped in the first hour has not
        // earned any of them.
        match (self.tip_slot, self.last_slot) {
            (None, _) => {
                return Verdict::TipUnknown {
                    blocks: self.blocks,
                    txs_mapped: self.txs_mapped,
                }
            }
            (Some(tip), Some(last)) if last < tip => {
                return Verdict::StoppedShort {
                    blocks: self.blocks,
                    txs_mapped: self.txs_mapped,
                    last_slot: last,
                    tip_slot: tip,
                }
            }
            _ => {}
        }

        if self.endorser_blocks_certified == 0 {
            return Verdict::RankingChainOnly {
                blocks: self.blocks,
                txs_mapped: self.txs_mapped,
            };
        }

        // Refusals are not counted on their own, because an endorser block
        // that was certified and never even asked for is in no refusal and
        // leaves every count looking whole.
        if self.endorser_blocks_applied != self.endorser_blocks_certified {
            return Verdict::Incomplete {
                blocks: self.blocks,
                txs_mapped: self.txs_mapped,
                endorser_blocks_certified: self.endorser_blocks_certified,
                endorser_blocks_applied: self.endorser_blocks_applied,
                endorser_blocks_unserved: self.endorser_blocks_unserved,
            };
        }

        Verdict::Mapped {
            blocks: self.blocks,
            txs_mapped: self.txs_mapped,
            endorser_blocks_applied: self.endorser_blocks_applied,
            endorser_txs: self.endorser_txs,
        }
    }
}

/// What a finished walk says about the mapper.
///
/// Every variant carries the counts it rests on, because "the walk found
/// nothing wrong" is the same sentence whether the walk covered the chain or
/// never started, and those demand opposite answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// No block reached the mapper. This says nothing about the mapper.
    NoBlocks,

    /// Blocks reached the mapper and not one of them carried a transaction, so
    /// the mapper was never called.
    NoTransactions { blocks: u64 },

    /// At least one transaction was not survived.
    Panicked {
        blocks: u64,
        txs_decoded: u64,
        txs_mapped: u64,
        panics: u64,
    },

    /// The walk stopped advancing and stayed that way, so where it got to is
    /// where it got to and the chain after it went unread.
    ///
    /// This is not the same as a peer going quiet. The walk can hold every
    /// body it asked for and still advance by nothing, waiting on one endorser
    /// block, and then no input is missing for any timer to notice.
    Stalled {
        blocks: u64,
        txs_mapped: u64,
        last_slot: Option<u64>,
        seconds: u64,
    },

    /// Blocks were mapped and no peer ever said where the chain ends, so how
    /// much of it this walk covered is unknown.
    TipUnknown { blocks: u64, txs_mapped: u64 },

    /// Every transaction the walk reached was mapped, and the walk stopped
    /// before the slot a peer called its tip, so the chain after that block
    /// went unread.
    StoppedShort {
        blocks: u64,
        txs_mapped: u64,
        last_slot: u64,
        tip_slot: u64,
    },

    /// The walk reached the tip and not one header certified an endorser
    /// block, so the mapper was shown only the ranking chain.
    ///
    /// Almost every transaction on this chain rides an endorser block, so this
    /// is a walk that says nothing about the mapping that matters, and it
    /// prints the same zero panics as one that covered both sides.
    RankingChainOnly { blocks: u64, txs_mapped: u64 },

    /// Every transaction offered to the mapper was mapped, and the endorser
    /// blocks offered are fewer than the chain certified, so the transactions
    /// of the difference were never offered at all.
    Incomplete {
        blocks: u64,
        txs_mapped: u64,
        endorser_blocks_certified: u64,
        endorser_blocks_applied: u64,
        endorser_blocks_unserved: u64,
    },

    /// A block was about to be mapped under another block's hash, so which
    /// block the counts are about is not known.
    ///
    /// Every other verdict here says what the mapper did. This one says
    /// whether the walk knows which blocks it was done to.
    Mispaired {
        blocks: u64,
        txs_mapped: u64,
        bodies_unmatched: u64,
    },

    /// A block on the chain would not decode, so the mapper was never even
    /// offered it.
    BodyRefused {
        blocks: u64,
        txs_mapped: u64,
        bodies_undecodable: u64,
    },

    /// Every transaction of every block walked, on both sides of every
    /// certificate, was mapped.
    Mapped {
        blocks: u64,
        txs_mapped: u64,
        endorser_blocks_applied: u64,
        endorser_txs: u64,
    },
}

impl Verdict {
    /// Whether the walk covered the chain and the mapper survived all of it.
    /// The only verdict that may be read as the mapper passing.
    pub fn is_clean(&self) -> bool {
        matches!(self, Verdict::Mapped { .. })
    }
}

/// A ledger context that answers from the block being mapped.
///
/// A context that answers nothing leaves the mapper's resolved input path
/// untaken, so a walk under one says nothing about that path however many
/// blocks it covers. This one holds the outputs of the block's own
/// transactions, which is what a transaction spending inside its own block or
/// its own endorser block asks for, and counts what it could and could not
/// answer so the walk can say how far the path was exercised rather than
/// implying it was.
#[derive(Clone, Default)]
pub struct BlockUtxos {
    utxos: Rc<UtxoMap>,
    tally: Rc<RefCell<(u64, u64)>>,
}

impl BlockUtxos {
    /// Indexes every output of every transaction handed in.
    pub fn of(txs: &[MultiEraTx], era: Era) -> Self {
        let mut utxos = UtxoMap::new();

        for tx in txs {
            for (index, output) in tx.outputs().iter().enumerate() {
                utxos.insert((tx.hash(), index as u32), (era, output.encode()));
            }
        }

        Self {
            utxos: Rc::new(utxos),
            tally: Rc::new(RefCell::new((0, 0))),
        }
    }

    /// Lookups answered and lookups missed, in that order.
    pub fn tally(&self) -> (u64, u64) {
        *self.tally.borrow()
    }
}

impl LedgerContext for BlockUtxos {
    fn get_utxos(&self, refs: &[TxoRef]) -> Option<UtxoMap> {
        let mut found = UtxoMap::new();
        let mut missed = 0u64;

        for r in refs {
            match self.utxos.get(r) {
                Some(utxo) => {
                    found.insert(*r, utxo.clone());
                }
                None => missed += 1,
            }
        }

        let mut tally = self.tally.borrow_mut();
        tally.0 += found.len() as u64;
        tally.1 += missed;

        Some(found)
    }

    fn get_slot_timestamp(&self, _slot: u64) -> Option<u64> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A mapper that panics on the transaction indices named and maps the
    /// rest, so the counting can be driven both ways from one test.
    struct PanicsOn(Vec<usize>, RefCell<usize>);

    impl PanicsOn {
        fn new(indices: &[usize]) -> Self {
            Self(indices.to_vec(), RefCell::new(0))
        }
    }

    impl TxMapper for PanicsOn {
        fn map_tx(&self, _tx: &MultiEraTx) {
            let mut seen = self.1.borrow_mut();
            let index = *seen;
            *seen += 1;
            drop(seen);

            if self.0.contains(&index) {
                panic!("the mapper gave up on transaction {index}");
            }
        }
    }

    /// A real Dijkstra block off this chain, the era every block of the walk
    /// is in.
    fn dijkstra_block() -> Vec<u8> {
        hex::decode(include_str!("../../../test_data/dijkstra12.block").trim())
            .expect("the fixture is hex")
    }

    /// MUST FIRE: a walk that reached no block does not read as a walk that
    /// found nothing wrong.
    ///
    /// This is the defect the whole shape exists to refuse. A summary that
    /// reported only a panic count would print zero here, which is the same
    /// thing it prints after covering the chain.
    #[test]
    fn a_walk_that_reached_no_block_says_so_rather_than_reading_clean() {
        let walk = Walk::default();

        assert_eq!(walk.verdict(), Verdict::NoBlocks);
        assert!(!walk.verdict().is_clean());
    }

    /// MUST FIRE: a walk over blocks that carried no transaction never called
    /// the mapper, and says that rather than passing it.
    #[test]
    fn a_walk_of_empty_blocks_says_the_mapper_was_never_called() {
        let mut walk = Walk::default();

        for slot in [10u64, 20, 30] {
            walk.record(
                BlockReading {
                    slot,
                    block: format!("{slot:064x}"),
                    txs_decoded: 0,
                    txs_mapped: 0,
                    panics: Vec::new(),
                },
                0,
                false,
            );
        }

        assert_eq!(walk.verdict(), Verdict::NoTransactions { blocks: 3 });
        assert!(!walk.verdict().is_clean());
    }

    /// MUST FIRE: a certified endorser block no peer served leaves the chain
    /// uncovered, and the verdict says so rather than reporting the ranking
    /// blocks it did cover as a clean walk.
    ///
    /// On this chain almost every transaction is in an endorser block, so a
    /// walk that fetched none of them and mapped the few that ride the ranking
    /// chain would otherwise print the same verdict as a complete one.
    #[test]
    fn a_walk_that_could_not_fetch_an_endorser_block_does_not_read_clean() {
        let mut walk = Walk::default();

        walk.record(
            BlockReading {
                slot: 100,
                block: "aa".repeat(32),
                txs_decoded: 2,
                txs_mapped: 2,
                panics: Vec::new(),
            },
            0,
            false,
        );
        walk.record_certified_endorser_block();
        walk.record_unserved_endorser_block();
        walk.note_tip(100);

        assert_eq!(
            walk.verdict(),
            Verdict::Incomplete {
                blocks: 1,
                txs_mapped: 2,
                endorser_blocks_certified: 1,
                endorser_blocks_applied: 0,
                endorser_blocks_unserved: 1,
            }
        );
        assert!(!walk.verdict().is_clean());
    }

    /// MUST FIRE: a walk that reached the tip and saw no certificate at all
    /// says the mapper was shown only the ranking chain.
    ///
    /// This is the verdict the whole endorser side turns on. If the header
    /// walk stops recognising this chain's certificates, every endorser
    /// transaction silently leaves the walk and the summary still reads zero
    /// panics over fifty thousand blocks.
    #[test]
    fn a_walk_that_saw_no_certificate_says_only_the_ranking_chain_was_mapped() {
        let mut walk = Walk::default();

        walk.record(
            BlockReading {
                slot: 500,
                block: "ee".repeat(32),
                txs_decoded: 3,
                txs_mapped: 3,
                panics: Vec::new(),
            },
            0,
            false,
        );
        walk.note_tip(500);

        assert_eq!(
            walk.verdict(),
            Verdict::RankingChainOnly {
                blocks: 1,
                txs_mapped: 3,
            }
        );
        assert!(!walk.verdict().is_clean());
    }

    /// MUST FIRE: a walk that certified more endorser blocks than it applied
    /// is incomplete by the difference, whether or not any fetch was refused.
    ///
    /// Counting only refusals leaves an endorser block that was certified and
    /// never even asked for out of every count, and the walk reads clean.
    #[test]
    fn a_walk_that_applied_fewer_endorser_blocks_than_it_certified_is_incomplete() {
        let mut walk = Walk::default();

        walk.record(
            BlockReading {
                slot: 500,
                block: "ff".repeat(32),
                txs_decoded: 3,
                txs_mapped: 3,
                panics: Vec::new(),
            },
            0,
            true,
        );
        walk.note_tip(500);
        walk.record_certified_endorser_block();
        walk.record_certified_endorser_block();

        assert_eq!(
            walk.verdict(),
            Verdict::Incomplete {
                blocks: 1,
                txs_mapped: 3,
                endorser_blocks_certified: 2,
                endorser_blocks_applied: 1,
                endorser_blocks_unserved: 0,
            }
        );
        assert!(!walk.verdict().is_clean());
    }

    /// MUST NOT FIRE: a walk that applied every endorser block it certified is
    /// clean, so the two refusals above refuse a short endorser side rather
    /// than every endorser side.
    #[test]
    fn a_walk_that_applied_every_endorser_block_it_certified_reads_clean() {
        let mut walk = Walk::default();

        walk.record(
            BlockReading {
                slot: 500,
                block: "ab".repeat(32),
                txs_decoded: 5,
                txs_mapped: 5,
                panics: Vec::new(),
            },
            4,
            true,
        );
        walk.note_tip(500);
        walk.record_certified_endorser_block();

        assert_eq!(
            walk.verdict(),
            Verdict::Mapped {
                blocks: 1,
                txs_mapped: 5,
                endorser_blocks_applied: 1,
                endorser_txs: 4,
            }
        );
        assert!(walk.verdict().is_clean());
    }

    /// MUST FIRE: a walk that took in a body belonging to no header it asked
    /// for cannot say which block its counts are about, and refuses rather
    /// than reporting them.
    ///
    /// This is the defect this chain produces. A peer sends a body the range
    /// did not ask for, every later body is then taken to be the answer to an
    /// older request, and the counts stay whole while ceasing to be about the
    /// blocks they name.
    #[test]
    fn a_walk_that_took_in_a_body_it_never_asked_for_does_not_read_clean() {
        let mut walk = Walk::default();

        walk.record(
            BlockReading {
                slot: 500,
                block: "ac".repeat(32),
                txs_decoded: 5,
                txs_mapped: 5,
                panics: Vec::new(),
            },
            4,
            true,
        );
        walk.note_tip(500);
        walk.record_certified_endorser_block();
        walk.record_unmatched_body();

        assert_eq!(
            walk.verdict(),
            Verdict::Mispaired {
                blocks: 1,
                txs_mapped: 5,
                bodies_unmatched: 1,
            }
        );
        assert!(!walk.verdict().is_clean());
    }

    /// MUST FIRE: a block the walk could not decode at all is said, rather
    /// than passing as a block the walk covered.
    ///
    /// A body that does not decode never reaches the mapper, so it adds no
    /// panic and no transaction, and the summary of a walk that hit one reads
    /// exactly like the summary of a walk that did not.
    #[test]
    fn a_block_that_would_not_decode_does_not_read_clean() {
        let mut walk = Walk::default();

        walk.record(
            BlockReading {
                slot: 500,
                block: "ae".repeat(32),
                txs_decoded: 5,
                txs_mapped: 5,
                panics: Vec::new(),
            },
            4,
            true,
        );
        walk.note_tip(500);
        walk.record_certified_endorser_block();
        walk.record_undecodable_body();

        assert_eq!(
            walk.verdict(),
            Verdict::BodyRefused {
                blocks: 1,
                txs_mapped: 5,
                bodies_undecodable: 1,
            }
        );
        assert!(!walk.verdict().is_clean());
    }

    /// MUST NOT FIRE: a body the peer sent that the walk had not asked for was
    /// never mapped, so it is reported and does not make the walk unclean.
    ///
    /// This is the other half of the pairing refusal. A peer that sends more
    /// than it was asked for is the condition that made the pairing slip on
    /// the real chain, and once bodies are matched by their own hash it costs
    /// the walk nothing, so refusing it would refuse a correct walk.
    #[test]
    fn a_body_the_peer_sent_unasked_is_counted_and_does_not_make_the_walk_unclean() {
        let mut walk = Walk::default();

        walk.record(
            BlockReading {
                slot: 500,
                block: "af".repeat(32),
                txs_decoded: 5,
                txs_mapped: 5,
                panics: Vec::new(),
            },
            4,
            true,
        );
        walk.note_tip(500);
        walk.record_certified_endorser_block();
        walk.record_unasked_body();

        assert_eq!(walk.bodies_unasked, 1);
        assert!(walk.verdict().is_clean());
    }

    /// MUST NOT FIRE: a walk every one of whose bodies answered a header it
    /// asked for is clean, so the refusal above is about a slipped pairing
    /// rather than about fetching bodies at all.
    #[test]
    fn a_walk_whose_every_body_answered_a_header_reads_clean() {
        let mut walk = Walk::default();

        walk.record(
            BlockReading {
                slot: 500,
                block: "ad".repeat(32),
                txs_decoded: 5,
                txs_mapped: 5,
                panics: Vec::new(),
            },
            4,
            true,
        );
        walk.note_tip(500);
        walk.record_certified_endorser_block();

        assert_eq!(walk.bodies_unmatched, 0);
        assert!(walk.verdict().is_clean());
    }

    /// MUST FIRE: a walk that stopped advancing does not read clean, and the
    /// verdict names how long it stood still and where.
    ///
    /// Every other stop this walk can take is an input that did not arrive. A
    /// walk holding every body it asked for, waiting on one endorser block,
    /// is missing no input at all, so it keeps every count it had and reads
    /// exactly like a walk still working.
    #[test]
    fn a_walk_that_stopped_advancing_does_not_read_clean() {
        let mut walk = Walk::default();

        walk.record(
            BlockReading {
                slot: 700,
                block: "be".repeat(32),
                txs_decoded: 9,
                txs_mapped: 9,
                panics: Vec::new(),
            },
            8,
            true,
        );
        walk.note_tip(700);
        walk.record_certified_endorser_block();
        walk.record_stall(900);

        assert_eq!(
            walk.verdict(),
            Verdict::Stalled {
                blocks: 1,
                txs_mapped: 9,
                last_slot: Some(700),
                seconds: 900,
            }
        );
        assert!(!walk.verdict().is_clean());
    }

    /// MUST NOT FIRE: the same walk without the stall reads clean, so the new
    /// verdict rests on the stall and on nothing else the walk did.
    #[test]
    fn a_walk_that_kept_advancing_reads_clean() {
        let mut walk = Walk::default();

        walk.record(
            BlockReading {
                slot: 700,
                block: "be".repeat(32),
                txs_decoded: 9,
                txs_mapped: 9,
                panics: Vec::new(),
            },
            8,
            true,
        );
        walk.note_tip(700);
        walk.record_certified_endorser_block();

        assert_eq!(walk.stalled_seconds, None);
        assert!(walk.verdict().is_clean());
    }

    /// MUST FIRE: the counts a stall is measured against move when the walk
    /// maps a block, and a watchdog comparing them is what arms the stall.
    #[test]
    fn progress_changes_when_a_block_is_mapped() {
        let mut walk = Walk::default();
        let before = walk.progress();

        walk.record(
            BlockReading {
                slot: 701,
                block: "cf".repeat(32),
                txs_decoded: 1,
                txs_mapped: 1,
                panics: Vec::new(),
            },
            0,
            false,
        );

        assert_ne!(before, walk.progress());
    }

    /// MUST FIRE: a walk that stopped before the slot a peer called its tip
    /// does not read clean, and the verdict names both slots.
    ///
    /// The mapper is only measured on the blocks the walk reached. A walk cut
    /// short by a quiet peer maps a few thousand blocks and reports the same
    /// zero panics as one that covered the whole chain, which reads as the
    /// mapper surviving a chain it was never shown.
    #[test]
    fn a_walk_that_stopped_before_the_tip_does_not_read_clean() {
        let mut walk = Walk::default();

        walk.record(
            BlockReading {
                slot: 6900,
                block: "bb".repeat(32),
                txs_decoded: 16,
                txs_mapped: 16,
                panics: Vec::new(),
            },
            0,
            false,
        );
        walk.note_tip(1_145_040);

        assert_eq!(
            walk.verdict(),
            Verdict::StoppedShort {
                blocks: 1,
                txs_mapped: 16,
                last_slot: 6900,
                tip_slot: 1_145_040,
            }
        );
        assert!(!walk.verdict().is_clean());
    }

    /// MUST FIRE: a walk no peer ever told a tip to says that, rather than
    /// counting an unheard tip as one it reached.
    ///
    /// Slot zero is a real slot on this chain, so a tip held as a number has no
    /// value that means nobody said.
    #[test]
    fn a_walk_that_was_never_told_a_tip_does_not_read_clean() {
        let mut walk = Walk::default();

        walk.record(
            BlockReading {
                slot: 6900,
                block: "cc".repeat(32),
                txs_decoded: 16,
                txs_mapped: 16,
                panics: Vec::new(),
            },
            0,
            false,
        );

        assert_eq!(
            walk.verdict(),
            Verdict::TipUnknown {
                blocks: 1,
                txs_mapped: 16,
            }
        );
        assert!(!walk.verdict().is_clean());
    }

    /// MUST NOT FIRE: a walk whose last block is the slot the peer called its
    /// tip is not refused for stopping short.
    ///
    /// Without this the tip check passes by refusing every walk, and the clean
    /// verdict becomes unreachable.
    #[test]
    fn a_walk_that_reached_the_tip_is_not_refused_for_stopping_short() {
        let mut walk = Walk::default();

        walk.record(
            BlockReading {
                slot: 1_145_040,
                block: "dd".repeat(32),
                txs_decoded: 16,
                txs_mapped: 16,
                panics: Vec::new(),
            },
            0,
            true,
        );
        walk.note_tip(1_145_040);
        walk.record_certified_endorser_block();

        assert_eq!(
            walk.verdict(),
            Verdict::Mapped {
                blocks: 1,
                txs_mapped: 16,
                endorser_blocks_applied: 1,
                endorser_txs: 0,
            }
        );
        assert!(walk.verdict().is_clean());
    }

    /// MUST FIRE: a transaction the mapper panics on is reported with the slot,
    /// the block, the index and the message, and the walk is not clean.
    ///
    /// MUST NOT FIRE: the transactions on either side of it still count as
    /// mapped, so one bad transaction is not reported as a whole bad block.
    #[test]
    fn a_transaction_the_mapper_panics_on_is_reported_with_where_it_was() {
        let cbor = dijkstra_block();
        let block = MultiEraBlock::decode(&cbor).expect("the fixture decodes");
        let count = block.txs().len();
        assert!(count >= 2, "fixture precondition, got {count}");

        let reading = read_block(&block, &PanicsOn::new(&[1]), count);

        assert_eq!(reading.txs_decoded, count);
        assert_eq!(reading.txs_mapped, count - 1);
        assert_eq!(reading.panics.len(), 1);

        let one = &reading.panics[0];
        assert_eq!(one.slot, block.slot());
        assert_eq!(one.block, block.hash().to_string());
        assert_eq!(one.tx_index, 1);
        assert_eq!(one.tx, block.txs()[1].hash().to_string());
        assert!(!one.endorser, "this one rode the ranking block");
        assert!(
            one.message.contains("gave up on transaction 1"),
            "the message the mapper panicked with is carried, got {}",
            one.message
        );
        assert!(
            one.message.contains("walk.rs:"),
            "the place it panicked is carried, got {}",
            one.message
        );

        let mut walk = Walk::default();
        walk.record(reading, 0, false);

        assert_eq!(
            walk.verdict(),
            Verdict::Panicked {
                blocks: 1,
                txs_decoded: count as u64,
                txs_mapped: count as u64 - 1,
                panics: 1,
            }
        );
    }

    /// MUST FIRE: a panic on a transaction that came out of the endorser block
    /// is marked as one, because the two sides of a certificate are fetched
    /// over different protocols and a defect on one is not a defect on the
    /// other.
    #[test]
    fn a_panic_on_an_endorser_transaction_says_which_side_it_came_from() {
        let cbor = dijkstra_block();
        let block = MultiEraBlock::decode(&cbor).expect("the fixture decodes");

        // Every transaction of this block treated as though it arrived with
        // the certificate, which is how a certifying block on this chain
        // carries them.
        let reading = read_block(&block, &PanicsOn::new(&[0]), 0);

        assert_eq!(reading.panics.len(), 1);
        assert!(reading.panics[0].endorser);
    }

    /// MUST NOT FIRE: a mapper that survives every transaction produces no
    /// panic and a clean verdict, so the refusals above are refusing the wrong
    /// walk rather than every walk.
    #[test]
    fn a_walk_the_mapper_survives_reads_clean() {
        let cbor = dijkstra_block();
        let block = MultiEraBlock::decode(&cbor).expect("the fixture decodes");
        let count = block.txs().len();

        let reading = read_block(&block, &PanicsOn::new(&[]), count);

        assert_eq!(reading.txs_mapped, count);
        assert!(reading.panics.is_empty());

        let mut walk = Walk::default();
        let slot = reading.slot;
        walk.record(reading, 0, true);
        walk.note_tip(slot);
        walk.record_certified_endorser_block();

        assert_eq!(
            walk.verdict(),
            Verdict::Mapped {
                blocks: 1,
                txs_mapped: count as u64,
                endorser_blocks_applied: 1,
                endorser_txs: 0,
            }
        );
        assert!(walk.verdict().is_clean());
    }

    /// MUST FIRE: the real mapper, not an injected one, maps every transaction
    /// of a real block.
    ///
    /// An injected mapper can be made to pass by a counting bug that never
    /// calls it, so one case drives the mapper this walk exists to measure.
    #[test]
    fn the_real_mapper_maps_every_transaction_of_a_real_block() {
        let cbor = dijkstra_block();
        let block = MultiEraBlock::decode(&cbor).expect("the fixture decodes");
        let count = block.txs().len();

        let ledger = BlockUtxos::of(&block.txs(), block.era());
        let mapper = pallas_utxorpc::v1beta::Mapper::new(ledger.clone());

        let reading = read_block(&block, &RealMapper(mapper), count);

        assert_eq!(reading.txs_mapped, count, "{:?}", reading.panics);
        assert!(reading.panics.is_empty());

        let (resolved, missed) = ledger.tally();
        assert!(
            resolved + missed > 0,
            "the mapper asked the ledger for nothing, so the resolve path went untaken"
        );
    }

    struct RealMapper(pallas_utxorpc::v1beta::Mapper<BlockUtxos>);

    impl TxMapper for RealMapper {
        fn map_tx(&self, tx: &MultiEraTx) {
            let _ = self.0.map_tx(tx);
        }
    }
}
