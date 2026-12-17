//! Builds one small Plutus spend with list and map redeemers at startup using PR #937, without submitting it.

use std::str::FromStr;

use pallas_codec::minicbor::{Decoder, data::Type};
use pr937_pallas_addresses::Address;
use pr937_pallas_crypto::hash::Hash;
use pr937_pallas_txbuilder::{BuildConway, ExUnits, Input, Output, ScriptKind, StagingTransaction};
use serde::Serialize;

use crate::marks::{Run, marked};

/// The open PR #937 revision that `pallas-txbuilder` builds from.
pub const PR937_REVISION: &str = "230320d9a";

/// The ledger rejection message for list encoded redeemers starting at protocol version 12.
pub const PV12_LIST_ERROR: &str = "List encoding of redeemers not supported starting with PV 12";

/// Testnet address used for the unsubmitted example spend.
const EXAMPLE_ADDRESS: &str = "addr_test1qz2fxv2umyhttkxyxp8x0dlpdt3k6cwng5pxj3jhsydzer3jcu5d8ps7zex2k2xt3uqxgjqnnj83ws8lhrn648jjxtwq2ytjqp";

/// One built transaction variant and its witness set redeemer bytes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct BuiltVariant {
    pub method: &'static str,
    pub encoding: &'static str,
    pub tx_hash: String,
    pub tx_bytes_len: usize,
    pub redeemer_hex: String,
    pub redeemer_marked: Vec<Run>,
}

/// Comparison of list form and map form redeemer encodings for the same Plutus spend.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TxBuilderComparison {
    pub pr: u32,
    pub revision: &'static str,
    pub submitted: bool,
    pub pv12_list_error: &'static str,
    pub list_form: BuiltVariant,
    pub map_form: BuiltVariant,
}

/// Builds the same small Plutus spend with `build_conway_raw` and `build_conway_raw_with_redeemer_map`.
pub fn build_comparison() -> TxBuilderComparison {
    let address = Address::from_str(EXAMPLE_ADDRESS).expect("example testnet address is valid");
    let spend_input = Input::new(Hash::<32>::from([0x11; 32]), 0);
    let staging = StagingTransaction::new()
        .input(spend_input.clone())
        .output(Output::new(address, 2_000_000))
        .fee(200_000)
        .datum(vec![0x01])
        .add_spend_redeemer(
            spend_input,
            vec![0x09],
            Some(ExUnits {
                mem: 1_000,
                steps: 500_000,
            }),
        )
        .add_language(ScriptKind::PlutusV3, vec![1, 2, 3, 4]);

    let built_list = staging
        .clone()
        .build_conway_raw()
        .expect("list form spend builds");
    let built_map = staging
        .build_conway_raw_with_redeemer_map()
        .expect("map form spend builds");

    let list_redeemer = witness_redeemer_bytes(&built_list.tx_bytes.0)
        .expect("list form witness set holds key 5 redeemers");
    let map_redeemer = witness_redeemer_bytes(&built_map.tx_bytes.0)
        .expect("map form witness set holds key 5 redeemers");

    let list_hex = hex::encode(list_redeemer);
    let map_hex = hex::encode(map_redeemer);

    TxBuilderComparison {
        pr: 937,
        revision: PR937_REVISION,
        submitted: false,
        pv12_list_error: PV12_LIST_ERROR,
        list_form: BuiltVariant {
            method: "build_conway_raw",
            encoding: cbor_container_kind(list_redeemer),
            tx_hash: hex::encode(built_list.tx_hash.0),
            tx_bytes_len: built_list.tx_bytes.0.len(),
            redeemer_marked: marked(&list_hex, &map_hex),
            redeemer_hex: list_hex,
        },
        map_form: BuiltVariant {
            method: "build_conway_raw_with_redeemer_map",
            encoding: cbor_container_kind(map_redeemer),
            tx_hash: hex::encode(built_map.tx_hash.0),
            tx_bytes_len: built_map.tx_bytes.0.len(),
            redeemer_marked: marked(&map_hex, &hex::encode(list_redeemer)),
            redeemer_hex: map_hex,
        },
    }
}

/// Extracts the raw CBOR slice of witness set key 5 (redeemers) from a built transaction.
fn witness_redeemer_bytes(tx_bytes: &[u8]) -> Result<&[u8], String> {
    let mut d = Decoder::new(tx_bytes);
    d.array().map_err(|e| e.to_string())?;
    d.skip().map_err(|e| e.to_string())?;
    let map_len = d.map().map_err(|e| e.to_string())?;
    let mut remaining = map_len;
    loop {
        match remaining {
            Some(0) => return Err("witness set has no key 5".to_string()),
            Some(n) => remaining = Some(n - 1),
            None => {
                if matches!(d.datatype(), Ok(Type::Break)) {
                    return Err("witness set has no key 5".to_string());
                }
            }
        }
        let key = d.u64().map_err(|e| e.to_string())?;
        let start = d.position();
        d.skip().map_err(|e| e.to_string())?;
        let end = d.position();
        if key == 5 {
            return Ok(&tx_bytes[start..end]);
        }
    }
}

/// Names whether a CBOR value starts as a list or a map.
fn cbor_container_kind(bytes: &[u8]) -> &'static str {
    let d = Decoder::new(bytes);
    match d.datatype() {
        Ok(Type::Array | Type::ArrayIndef) => "CBOR list",
        Ok(Type::Map | Type::MapIndef) => "CBOR map",
        _ => "other CBOR",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_list_and_map_redeemer_bytes_for_the_same_plutus_spend() {
        let cmp = build_comparison();
        assert_eq!(cmp.pr, 937);
        assert!(!cmp.submitted);
        assert_eq!(
            cmp.pv12_list_error,
            "List encoding of redeemers not supported starting with PV 12"
        );
        assert_eq!(cmp.list_form.method, "build_conway_raw");
        assert_eq!(cmp.list_form.encoding, "CBOR list");
        assert_eq!(cmp.map_form.method, "build_conway_raw_with_redeemer_map");
        assert_eq!(cmp.map_form.encoding, "CBOR map");
        assert_ne!(cmp.list_form.redeemer_hex, cmp.map_form.redeemer_hex);
        assert_ne!(cmp.list_form.tx_hash, cmp.map_form.tx_hash);

        let list_bytes = hex::decode(&cmp.list_form.redeemer_hex).unwrap();
        let map_bytes = hex::decode(&cmp.map_form.redeemer_hex).unwrap();
        assert_eq!(list_bytes[0] >> 5, 4, "list starts with CBOR array");
        assert_eq!(map_bytes[0] >> 5, 5, "map starts with CBOR map");
    }
}
