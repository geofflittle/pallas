//! The judgement of every block followed so far, kept in chain order and cut back on rollback.

use std::collections::VecDeque;

use pallas_network::miniprotocols::Point;
use serde::Serialize;

use crate::judge::{Judgement, Link, Mapping, Reading, block_slot_and_previous, judge};
use crate::node::{RecentTx, recent_tx_from_block};

/// The judgements of the blocks followed so far, in chain order, with the bytes of the newest blocks and of the newest certifying block.
#[derive(Clone, Debug)]
pub struct Chain {
    judgements: Vec<Judgement>,
    kept: VecDeque<(usize, Vec<u8>)>,
    keep: usize,
    latest_certifying: Option<(usize, Vec<u8>)>,
}

/// The number of newest blocks whose bytes a chain keeps, the length of the page's feed.
pub const KEPT_BLOCKS: usize = 50;

impl Default for Chain {
    fn default() -> Self {
        Chain::keeping(KEPT_BLOCKS)
    }
}

/// The counts of each verdict over the followed blocks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Counts {
    pub blocks: usize,
    pub decoded: usize,
    pub linked: usize,
    pub broken: usize,
    pub waiting: usize,
    pub mapped: usize,
    pub base_decoded: usize,
    pub base_linked: usize,
    pub dijkstra_blocks: usize,
    pub dijkstra_linked: usize,
    pub dijkstra_base_linked: usize,
    pub dijkstra_waiting: usize,
}

impl Chain {
    /// An empty chain that keeps the bytes of its `keep` newest blocks.
    pub fn keeping(keep: usize) -> Self {
        Chain {
            judgements: Vec::new(),
            kept: VecDeque::new(),
            keep,
            latest_certifying: None,
        }
    }

    /// The judgement and bytes of the block at `index`, while its bytes are kept.
    pub fn block(&self, index: usize) -> Option<(&Judgement, &[u8])> {
        let bytes = self
            .kept
            .iter()
            .chain(&self.latest_certifying)
            .find(|(i, _)| *i == index)
            .map(|(_, bytes)| bytes.as_slice())?;
        Some((self.judgements.get(index)?, bytes))
    }

    /// The index of the newest block that carries a Leios certificate.
    pub fn latest_certifying(&self) -> Option<usize> {
        self.latest_certifying.as_ref().map(|(index, _)| *index)
    }

    /// The newest transaction with outputs found among the blocks whose bytes are kept.
    pub fn latest_transaction(&self) -> Option<RecentTx> {
        self.kept
            .iter()
            .rev()
            .find_map(|(index, bytes)| recent_tx_from_block(*index, bytes))
    }

    /// Judges a block that extends the chain and links its predecessor to the previous block hash in its header.
    pub fn forward(&mut self, block: &[u8]) -> Result<(), String> {
        let judgement = judge(block, None)?;
        let (_, previous) = block_slot_and_previous(block)?;
        if let Some(last) = self.judgements.last_mut() {
            last.link_to(Some(previous.as_deref().unwrap_or_default()));
        }
        let index = self.judgements.len();
        if judgement.leios_certificate == Some(true) {
            self.latest_certifying = Some((index, block.to_vec()));
        }
        self.judgements.push(judgement);
        self.kept.push_back((index, block.to_vec()));
        while self.kept.len() > self.keep {
            self.kept.pop_front();
        }
        Ok(())
    }

    /// Drops every block after the point a rollback names and sets the last block kept to waiting.
    pub fn backward(&mut self, point: &Point) {
        match point {
            Point::Origin => self.judgements.clear(),
            Point::Specific(slot, _) => self.judgements.retain(|j| j.slot <= *slot),
        }
        let length = self.judgements.len();
        self.kept.retain(|(index, _)| *index < length);
        if self
            .latest_certifying
            .as_ref()
            .is_some_and(|(index, _)| *index >= length)
        {
            self.latest_certifying = self
                .kept
                .iter()
                .rev()
                .find(|(index, _)| self.judgements[*index].leios_certificate == Some(true))
                .cloned();
        }
        if let Some(last) = self.judgements.last_mut() {
            last.link_to(None);
        }
    }

    /// The counts of each verdict, computed from the judgements.
    pub fn counts(&self) -> Counts {
        let mut counts = Counts {
            blocks: self.judgements.len(),
            decoded: 0,
            linked: 0,
            broken: 0,
            waiting: 0,
            mapped: 0,
            base_decoded: 0,
            base_linked: 0,
            dijkstra_blocks: 0,
            dijkstra_linked: 0,
            dijkstra_base_linked: 0,
            dijkstra_waiting: 0,
        };
        for j in &self.judgements {
            if j.base_hash.is_some() {
                counts.base_decoded += 1;
            }
            if j.base_linked() {
                counts.base_linked += 1;
            }
            if let Reading::Decoded { mapping, .. } = &j.reading {
                counts.decoded += 1;
                if *mapping == Mapping::Mapped {
                    counts.mapped += 1;
                }
            }
            match j.link {
                Link::Linked => counts.linked += 1,
                Link::Broken { .. } => counts.broken += 1,
                Link::Waiting => counts.waiting += 1,
            }
            if j.dijkstra {
                counts.dijkstra_blocks += 1;
                if j.base_linked() {
                    counts.dijkstra_base_linked += 1;
                }
                match j.link {
                    Link::Linked => counts.dijkstra_linked += 1,
                    Link::Waiting => counts.dijkstra_waiting += 1,
                    Link::Broken { .. } => {}
                }
            }
        }
        counts
    }

    /// The points of the newest blocks whose node hash is known, newest first, for a reconnect to intersect at.
    pub fn recent_points(&self, count: usize) -> Vec<Point> {
        self.judgements
            .iter()
            .rev()
            .filter_map(|j| {
                j.node_hash()
                    .map(|h| Point::Specific(j.slot, hex::decode(h).unwrap_or_default()))
            })
            .take(count)
            .collect()
    }

    /// The judgements in chain order.
    pub fn judgements(&self) -> &[Judgement] {
        &self.judgements
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::judge::tests::fixtures;

    fn blocks() -> Vec<Vec<u8>> {
        fixtures().into_iter().map(|(b, _, _)| b).collect()
    }

    fn point_of(block: &[u8]) -> Point {
        let (slot, _) = block_slot_and_previous(block).unwrap();
        Point::Specific(slot, vec![])
    }

    fn counts(
        blocks: usize,
        decoded: usize,
        linked: usize,
        broken: usize,
        waiting: usize,
        mapped: usize,
    ) -> Counts {
        Counts {
            blocks,
            decoded,
            linked,
            broken,
            waiting,
            mapped,
            base_decoded: decoded,
            base_linked: 0,
            dijkstra_blocks: blocks,
            dijkstra_linked: linked,
            dijkstra_base_linked: 0,
            dijkstra_waiting: waiting,
        }
    }

    #[test]
    fn forward_steps_link_each_block_but_the_tip() {
        let b = blocks();
        let mut chain = Chain::default();
        for block in &b {
            chain.forward(block).unwrap();
        }
        assert_eq!(chain.counts(), counts(3, 3, 2, 0, 1, 3));
    }

    #[test]
    fn the_base_reads_every_fixture_and_links_none_of_them() {
        let b = blocks();
        let mut chain = Chain::default();
        for block in &b {
            chain.forward(block).unwrap();
        }
        let c = chain.counts();
        assert_eq!((c.base_decoded, c.base_linked), (3, 0));
    }

    #[test]
    fn a_rollback_drops_later_blocks_and_the_last_kept_waits() {
        let b = blocks();
        let mut chain = Chain::default();
        for block in &b {
            chain.forward(block).unwrap();
        }
        chain.backward(&point_of(&b[0]));
        assert_eq!(chain.counts(), counts(1, 1, 0, 0, 1, 1));
        chain.forward(&b[1]).unwrap();
        assert_eq!(chain.counts(), counts(2, 2, 1, 0, 1, 2));
        chain.backward(&Point::Origin);
        assert_eq!(chain.counts(), counts(0, 0, 0, 0, 0, 0));
    }

    #[test]
    fn a_block_that_does_not_decode_counts_as_neither_decoded_mapped_nor_linked() {
        let b = blocks();
        let mut chain = Chain::default();
        chain.forward(&b[0][..b[0].len() - 1]).unwrap();
        chain.forward(&b[1]).unwrap();
        chain.forward(&b[2]).unwrap();
        assert_eq!(chain.counts(), counts(3, 2, 1, 1, 1, 2));
    }

    #[test]
    fn a_chain_keeps_the_bytes_of_its_newest_blocks_only() {
        let b = blocks();
        let mut chain = Chain::keeping(2);
        for block in &b {
            chain.forward(block).unwrap();
        }
        assert!(chain.block(0).is_none());
        assert_eq!(chain.block(2).map(|(_, bytes)| bytes), Some(&b[2][..]));
        assert_eq!(chain.block(1).map(|(_, bytes)| bytes), Some(&b[1][..]));
    }

    #[test]
    fn the_newest_certifying_block_stays_after_newer_blocks_push_it_out() {
        let b = blocks();
        let mut chain = Chain::keeping(1);
        for block in &b {
            chain.forward(block).unwrap();
        }
        assert_eq!(chain.latest_certifying(), Some(1));
        let (judgement, bytes) = chain.block(1).unwrap();
        assert_eq!(judgement.leios_certificate, Some(true));
        assert_eq!(bytes, &b[1][..]);
    }

    #[test]
    fn a_rollback_drops_the_bytes_of_the_blocks_it_drops() {
        let b = blocks();
        let mut chain = Chain::keeping(3);
        for block in &b {
            chain.forward(block).unwrap();
        }
        chain.backward(&point_of(&b[0]));
        assert!(chain.block(1).is_none());
        assert!(chain.block(2).is_none());
        assert_eq!(chain.latest_certifying(), None);
        assert!(chain.block(0).is_some());
    }

    #[test]
    fn dijkstra_counts_exclude_blocks_from_earlier_eras() {
        let b = blocks();
        let non_dijkstra = hex::decode("82078181830001f6").unwrap();
        let mut chain = Chain::default();
        chain.forward(&non_dijkstra).unwrap();
        for block in &b {
            chain.forward(block).unwrap();
        }
        let c = chain.counts();
        assert_eq!(c.blocks, 4);
        assert_eq!(c.dijkstra_blocks, 3);
        assert_eq!(c.dijkstra_linked, 2);
        assert_eq!(c.dijkstra_base_linked, 0);
        assert_eq!(c.dijkstra_waiting, 1);
    }
}
