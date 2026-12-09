//! The judgement of every block followed so far, kept in chain order and cut back on rollback.

use pallas_network::miniprotocols::Point;
use serde::Serialize;

use crate::judge::{Judgement, Link, Mapping, Reading, block_slot_and_previous, judge};

/// The judgements of the blocks followed so far, in chain order.
#[derive(Clone, Debug, Default)]
pub struct Chain {
    judgements: Vec<Judgement>,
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
}

impl Chain {
    /// Judges a block that extends the chain and links its predecessor to the previous hash its header names.
    pub fn forward(&mut self, block: &[u8]) -> Result<(), String> {
        let judgement = judge(block, None)?;
        let (_, previous) = block_slot_and_previous(block)?;
        if let Some(last) = self.judgements.last_mut() {
            last.link_to(Some(previous.as_deref().unwrap_or_default()));
        }
        self.judgements.push(judgement);
        Ok(())
    }

    /// Drops every block after the point a rollback names and sets the last block kept to waiting.
    pub fn backward(&mut self, point: &Point) {
        match point {
            Point::Origin => self.judgements.clear(),
            Point::Specific(slot, _) => self.judgements.retain(|j| j.slot <= *slot),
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
        };
        for j in &self.judgements {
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
}
