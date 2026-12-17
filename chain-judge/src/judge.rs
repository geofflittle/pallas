//! Judges one block with pallas: whether it decodes, whether its hash is the previous block hash in the next header, and whether it maps onto UTxO RPC v1.

use pallas_codec::minicbor::Decoder;
use std::panic::{self, AssertUnwindSafe};

use pallas_codec::minicbor::data::Type;
use pallas_traverse::MultiEraBlock;
use pr835_pallas_utxorpc::{LedgerContext, TxoRef, UtxoMap};
use serde::Serialize;

/// What pallas made of one block, and whether its hash is the previous block hash in the next header.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Judgement {
    pub slot: u64,
    pub dijkstra: bool,
    pub leios_certificate: Option<bool>,
    pub reading: Reading,
    pub link: Link,
    pub base_hash: Option<String>,
}

/// Whether pallas decodes a block, and what it read when it does.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Reading {
    Decoded {
        height: u64,
        hash: String,
        transactions: usize,
        mapping: Mapping,
    },
    Undecoded {
        error: String,
    },
}

/// Whether the UTxO RPC v1 mapper maps a decoded block.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Mapping {
    Mapped,
    Failed { error: String },
}

/// Whether a block's pallas hash is the previous block hash in its successor's header.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Link {
    Linked,
    Broken { expected: String },
    Waiting,
}

/// Judges a block given the previous block hash in its successor's header, or `None` while it has no successor.
pub fn judge(block: &[u8], next_previous: Option<&[u8]>) -> Result<Judgement, String> {
    let (slot, _) = block_slot_and_previous(block)?;
    let reading = match MultiEraBlock::decode(block) {
        Ok(decoded) => Reading::Decoded {
            height: decoded.number(),
            hash: decoded.hash().to_string(),
            transactions: decoded.txs().len(),
            mapping: map_v1(block),
        },
        Err(err) => Reading::Undecoded {
            error: err.to_string(),
        },
    };
    let mut judgement = Judgement {
        slot,
        dijkstra: block_is_dijkstra(block),
        leios_certificate: carries_leios_certificate(block),
        reading,
        link: Link::Waiting,
        base_hash: base_pallas_traverse::MultiEraBlock::decode(block)
            .ok()
            .map(|b| b.hash().to_string()),
    };
    judgement.link_to(next_previous);
    Ok(judgement)
}

impl Judgement {
    /// Sets the link from the previous block hash in the successor's header, or to waiting with no successor.
    pub fn link_to(&mut self, next_previous: Option<&[u8]>) {
        self.link = match (next_previous, &self.reading) {
            (None, _) => Link::Waiting,
            (Some(expected), Reading::Decoded { hash, .. }) if *hash == hex::encode(expected) => {
                Link::Linked
            }
            (Some(expected), _) => Link::Broken {
                expected: hex::encode(expected),
            },
        };
    }

    /// Whether the base's hash of the block is the previous block hash in the next header.
    pub fn base_linked(&self) -> bool {
        self.base_hash.is_some() && self.base_hash == self.node_hash()
    }

    /// The hash the node records for the block, known once its successor's header arrives.
    pub fn node_hash(&self) -> Option<String> {
        match (&self.link, &self.reading) {
            (Link::Linked, Reading::Decoded { hash, .. }) => Some(hash.clone()),
            (Link::Broken { expected }, _) => Some(expected.clone()),
            _ => None,
        }
    }
}

/// The ledger the mapper reads, which resolves no output and knows no slot time.
#[derive(Clone)]
struct ChainLedger;

impl LedgerContext for ChainLedger {
    fn get_utxos(&self, _refs: &[TxoRef]) -> Option<UtxoMap> {
        None
    }

    fn get_slot_timestamp(&self, _slot: u64) -> Option<u64> {
        None
    }
}

/// Whether a block decodes and maps onto UTxO RPC v1 at PR #835 and serializes.
fn map_v1(block: &[u8]) -> Mapping {
    match mapped_v1(block) {
        Ok(_) => Mapping::Mapped,
        Err(error) => Mapping::Failed { error },
    }
}

/// The UTxO RPC v1 message of a block decoded and mapped at PR #835 as JSON, with a panic caught and returned as its message.
pub fn mapped_v1(block: &[u8]) -> Result<serde_json::Value, String> {
    let decoded =
        pr835_pallas_traverse::MultiEraBlock::decode(block).map_err(|e| format!("decode: {e}"))?;
    let mapper = pr835_pallas_utxorpc::v1::Mapper::new(ChainLedger);
    match panic::catch_unwind(AssertUnwindSafe(|| mapper.map_block(&decoded))) {
        Ok(mapped) => serde_json::to_value(&mapped).map_err(|e| format!("serialize: {e}")),
        Err(payload) => {
            let message = payload
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| payload.downcast_ref::<String>().cloned())
                .unwrap_or_default();
            Err(format!("panic: {message}"))
        }
    }
}

/// Whether a block's era wrapper carries the Dijkstra era tag.
fn block_is_dijkstra(block: &[u8]) -> bool {
    let mut d = Decoder::new(block);
    d.array().ok().is_some() && d.u64().ok() == Some(DIJKSTRA_ERA_TAG)
}

/// Whether a Dijkstra block in its era wrapper carries a Leios certificate, read by position, or `None` when the bytes do not hold that position.
fn carries_leios_certificate(block: &[u8]) -> Option<bool> {
    let mut d = Decoder::new(block);
    d.array().ok()?;
    if d.u64().ok()? != DIJKSTRA_ERA_TAG {
        return Some(false);
    }
    d.array().ok()?;
    d.skip().ok()?;
    d.array().ok()?;
    d.skip().ok()?;
    Some(d.datatype().ok()? != Type::Null)
}

/// The tag of the Dijkstra era in a block's era wrapper.
const DIJKSTRA_ERA_TAG: u64 = 8;

/// The slot and previous hash of a header of the Shelley form or later, read by position.
pub fn header_slot_and_previous(header: &[u8]) -> Result<(u64, Option<Vec<u8>>), String> {
    let mut d = Decoder::new(header);
    slot_and_previous(&mut d)
}

/// The slot and previous hash of the header of a block in its era wrapper, read by position.
pub fn block_slot_and_previous(block: &[u8]) -> Result<(u64, Option<Vec<u8>>), String> {
    let mut d = Decoder::new(block);
    d.array().map_err(|e| e.to_string())?;
    d.u64().map_err(|e| e.to_string())?;
    d.array().map_err(|e| e.to_string())?;
    slot_and_previous(&mut d)
}

/// The slot and previous hash at the decoder's position, the start of a header.
fn slot_and_previous(d: &mut Decoder) -> Result<(u64, Option<Vec<u8>>), String> {
    d.array().map_err(|e| e.to_string())?;
    d.array().map_err(|e| e.to_string())?;
    d.u64().map_err(|e| e.to_string())?;
    let slot = d.u64().map_err(|e| e.to_string())?;
    let previous = match d.datatype().map_err(|e| e.to_string())? {
        Type::Null => {
            d.skip().map_err(|e| e.to_string())?;
            None
        }
        _ => Some(d.bytes().map_err(|e| e.to_string())?.to_vec()),
    };
    Ok((slot, previous))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Three consecutive w49 blocks captured from IOG's relay, the second certifying, with the hash the node records for each.
    pub(crate) fn fixtures() -> Vec<(Vec<u8>, u64, String)> {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures");
        std::fs::read_to_string(format!("{dir}/expected.tsv"))
            .unwrap()
            .lines()
            .map(|line| {
                let f: Vec<&str> = line.split('\t').collect();
                let block = std::fs::read(format!("{dir}/{}.cbor", f[0])).unwrap();
                (block, f[1].parse().unwrap(), f[2].to_string())
            })
            .collect()
    }

    fn previous_of(block: &[u8]) -> Vec<u8> {
        block_slot_and_previous(block).unwrap().1.unwrap()
    }

    fn decoded(j: &Judgement) -> (u64, &str, usize, &Mapping) {
        match &j.reading {
            Reading::Decoded {
                height,
                hash,
                transactions,
                mapping,
            } => (*height, hash, *transactions, mapping),
            Reading::Undecoded { error } => panic!("the block does not decode: {error}"),
        }
    }

    #[test]
    fn the_base_links_a_block_only_where_its_hash_is_the_one_the_next_header_names() {
        let (block, _, node_hash) = fixtures().remove(1);
        let mut j = judge(&block, Some(&hex::decode(&node_hash).unwrap())).unwrap();
        let base_hash = j.base_hash.clone().expect("the base reads the block");
        assert_ne!(base_hash, node_hash);
        assert!(!j.base_linked());
        j.link_to(Some(&hex::decode(&base_hash).unwrap()));
        assert!(j.base_linked());
        j.link_to(None);
        assert!(!j.base_linked());
    }

    #[test]
    fn each_fixture_decodes_hashes_to_the_node_hash_and_maps() {
        let f = fixtures();
        for (k, (block, slot, node_hash)) in f.iter().enumerate() {
            let next = f.get(k + 1).map(|(b, _, _)| previous_of(b));
            let j = judge(block, next.as_deref()).unwrap();
            assert_eq!(j.slot, *slot);
            let (_, hash, _, mapping) = decoded(&j);
            assert_eq!(hash, node_hash, "block {k}");
            assert_eq!(mapping, &Mapping::Mapped, "block {k}");
        }
    }

    #[test]
    fn consecutive_fixtures_are_one_height_apart() {
        let f = fixtures();
        let h0 = decoded(&judge(&f[0].0, None).unwrap()).0;
        let h1 = decoded(&judge(&f[1].0, None).unwrap()).0;
        assert_eq!(h1, h0 + 1);
    }

    #[test]
    fn a_block_links_when_its_successor_names_its_hash() {
        let f = fixtures();
        let j = judge(&f[0].0, Some(&previous_of(&f[1].0))).unwrap();
        assert_eq!(j.link, Link::Linked);
    }

    #[test]
    fn a_flipped_expected_hash_breaks_the_link() {
        let f = fixtures();
        let mut expected = previous_of(&f[1].0);
        expected[0] ^= 0xff;
        let j = judge(&f[0].0, Some(&expected)).unwrap();
        assert_eq!(
            j.link,
            Link::Broken {
                expected: hex::encode(&expected)
            }
        );
    }

    #[test]
    fn the_tip_waits_for_its_successor() {
        let f = fixtures();
        let j = judge(&f[2].0, None).unwrap();
        assert_eq!(j.link, Link::Waiting);
    }

    #[test]
    fn the_certifying_fixture_alone_carries_a_leios_certificate() {
        let f = fixtures();
        let carries: Vec<Option<bool>> = f
            .iter()
            .map(|(b, _, _)| judge(b, None).unwrap().leios_certificate)
            .collect();
        assert_eq!(carries, vec![Some(false), Some(true), Some(false)]);
    }

    #[test]
    fn a_whole_block_decodes() {
        let f = fixtures();
        let j = judge(&f[0].0, None).unwrap();
        assert!(matches!(j.reading, Reading::Decoded { .. }));
    }

    #[test]
    fn a_block_cut_by_one_byte_does_not_decode_and_breaks_its_link() {
        let f = fixtures();
        let cut = &f[0].0[..f[0].0.len() - 1];
        let next = previous_of(&f[1].0);
        let j = judge(cut, Some(&next)).unwrap();
        assert!(
            matches!(j.reading, Reading::Undecoded { .. }),
            "{:?}",
            j.reading
        );
        assert_eq!(
            j.link,
            Link::Broken {
                expected: hex::encode(&next)
            }
        );
    }
}
