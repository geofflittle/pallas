//! Counts what one revision of pallas traverse reads from a chain written by the `dump_chain` example.
//!
//! Usage: ladder-count <dump dir>
//! Prints one `COUNTED` line. A count the revision has no accessor for prints as `none`.

use std::env;
use std::fs;

use pallas_traverse::{Era, MultiEraBlock};

fn main() {
    let args: Vec<String> = env::args().collect();
    let [_, dump] = args.as_slice() else {
        panic!("usage: ladder-count <dump dir>");
    };
    let bytes = fs::read(format!("{dump}/blocks.bin")).expect("blocks.bin");
    let named = fs::read_to_string(format!("{dump}/named.tsv")).expect("named.tsv");
    let mut named = named
        .lines()
        .map(|l| l.split('\t').nth(2).expect("a named hash"));

    let (mut blocks, mut decoded, mut linked, mut dijkstra) = (0usize, 0usize, 0usize, 0usize);
    let (mut transactions, mut header_version, mut transaction_fields) = (0usize, 0usize, 0usize);
    let (mut mapped, mut holding_fields) = (0usize, 0usize);
    let mut at = 0;
    while at < bytes.len() {
        let length = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        let block = &bytes[at + 4..at + 4 + length];
        at += 4 + length;
        blocks += 1;
        let next_names = named.next().expect("a line per block");
        let Ok(block) = MultiEraBlock::decode(block) else {
            continue;
        };
        decoded += 1;
        if block.hash().to_string() == next_names {
            linked += 1;
        }
        if block.era() == Era::Dijkstra {
            dijkstra += 1;
        }
        if header_version_read(&block) {
            header_version += 1;
        }
        if mapped_v1(&block) {
            mapped += 1;
        }
        for tx in block.txs() {
            transactions += 1;
            if transaction_fields_read(&tx) {
                transaction_fields += 1;
            }
            if holds_fields(&tx) {
                holding_fields += 1;
            }
        }
    }
    let or_none = |count: usize, read: bool| {
        if read {
            count.to_string()
        } else {
            "none".to_string()
        }
    };
    let holding_fields = if cfg!(feature = "holding-fields") {
        format!(" transactions_holding_fields={holding_fields}")
    } else {
        String::new()
    };
    println!(
        "COUNTED blocks={blocks} decoded={decoded} linked={linked} dijkstra={dijkstra} header_version={} transactions={transactions} transaction_fields={}{holding_fields} mapped_v1={}",
        or_none(header_version, cfg!(feature = "header-version")),
        or_none(transaction_fields, cfg!(feature = "transaction-fields")),
        or_none(mapped, cfg!(feature = "v1")),
    );
}

/// Whether the transaction's body bytes hold any of the keys 7, 11, 21, 22 and 24 to 27, read by the generic CBOR decoder.
#[cfg(feature = "holding-fields")]
fn holds_fields(tx: &pallas_traverse::MultiEraTx) -> bool {
    use pallas_codec::minicbor::{Decoder, data::Type};
    use pallas_traverse::MultiEraTx;

    let body = match tx {
        MultiEraTx::Conway(x) => x.transaction_body.raw_cbor(),
        MultiEraTx::Dijkstra(x) => x.transaction_body.raw_cbor(),
        _ => panic!("a transaction body of an era this count does not read"),
    };
    let mut d = Decoder::new(body);
    let length = d.map().expect("a transaction body map");
    let mut entries = 0u64;
    let mut holds = false;
    loop {
        match length {
            Some(n) if entries == n => break,
            None if d.datatype().expect("a body entry") == Type::Break => break,
            _ => {}
        }
        let key = d.u64().expect("a body key");
        holds |= [7, 11, 21, 22, 24, 25, 26, 27].contains(&key);
        d.skip().expect("a body value");
        entries += 1;
    }
    holds
}

/// Whether the transaction's body bytes hold any of the keys 7, 11, 21, 22 and 24 to 27, read by the generic CBOR decoder.
#[cfg(not(feature = "holding-fields"))]
fn holds_fields(_: &pallas_traverse::MultiEraTx) -> bool {
    false
}

/// The ledger the mapper reads, which resolves no output and knows no slot time.
#[cfg(feature = "v1")]
#[derive(Clone)]
struct ChainLedger;

#[cfg(feature = "v1")]
impl pallas_utxorpc::LedgerContext for ChainLedger {
    fn get_utxos(&self, _refs: &[pallas_utxorpc::TxoRef]) -> Option<pallas_utxorpc::UtxoMap> {
        None
    }

    fn get_slot_timestamp(&self, _slot: u64) -> Option<u64> {
        None
    }
}

/// Whether this revision maps the block onto a UTxO RPC v1 message that serializes, without a panic.
#[cfg(feature = "v1")]
fn mapped_v1(block: &MultiEraBlock) -> bool {
    let mapper = pallas_utxorpc::v1::Mapper::new(ChainLedger);
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| mapper.map_block(block)))
        .is_ok_and(|mapped| serde_json::to_value(&mapped).is_ok())
}

/// Whether this revision maps the block onto a UTxO RPC v1 message that serializes, without a panic.
#[cfg(not(feature = "v1"))]
fn mapped_v1(_: &MultiEraBlock) -> bool {
    false
}

/// Whether this revision reads a header version from the block.
#[cfg(feature = "header-version")]
fn header_version_read(block: &MultiEraBlock) -> bool {
    block.header().header_version_info().is_some()
}

/// Whether this revision reads a header version from the block.
#[cfg(not(feature = "header-version"))]
fn header_version_read(_: &MultiEraBlock) -> bool {
    false
}

/// Whether this revision reads any of the body keys 7, 11, 21, 22 and 24 to 27 from the transaction.
#[cfg(feature = "transaction-fields")]
fn transaction_fields_read(tx: &pallas_traverse::MultiEraTx) -> bool {
    tx.auxiliary_data_hash().is_some()
        || tx.script_data_hash().is_some()
        || tx.treasury_value().is_some()
        || tx.donation().is_some()
        || tx.required_top_level_guards().is_some()
        || tx.direct_deposits().is_some()
        || tx.account_balance_intervals().is_some()
        || tx.starting_account_balance_intervals().is_some()
}

/// Whether this revision reads any of the body keys 7, 11, 21, 22 and 24 to 27 from the transaction.
#[cfg(not(feature = "transaction-fields"))]
fn transaction_fields_read(_: &pallas_traverse::MultiEraTx) -> bool {
    false
}
