//! Renders a v1alpha transaction in the form of the node view.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use pallas_addresses::Address;
use pallas_utxorpc::v1alpha::spec::cardano as u5c;

use super::super::values::{integer, small, u5c_readers};
use super::*;

/// The compared keys v1alpha does not hold, each beside the reason.
pub const UNHELD: [(&str, &str); 3] = [
    (
        "currentTreasuryValue",
        "the transaction message has no treasury value field",
    ),
    (
        "treasuryDonation",
        "the transaction message has no treasury donation field",
    ),
    ("voters", "the transaction message has no votes field"),
];

/// The view purpose of a redeemer that v1alpha serves at no item, since its proposal message has no redeemer field.
const PROPOSING: &str = "submitting a proposal following proposal policy";

fn held(key: &str, value: Value) -> Value {
    match (key, before_v1_value(key, value)) {
        ("redeemers", Value::Array(redeemers)) => Value::Array(
            redeemers
                .into_iter()
                .filter(|r| r["purpose"].get(PROPOSING).is_none())
                .collect(),
        ),
        (_, value) => value,
    }
}

/// Renders the compared keys that only some schemas hold.
fn render_other(key: &str, _: &Common) -> Value {
    panic!("no rendering for the view key {key}")
}

fn held_quantity(x: &u5c::Asset) -> u64 {
    match &x.quantity {
        Some(u5c::asset::Quantity::OutputCoin(q)) => natural(Some(q)),
        other => panic!("the output asset quantity {other:?}"),
    }
}

fn minted(x: &u5c::Asset) -> i64 {
    match &x.quantity {
        Some(u5c::asset::Quantity::MintCoin(q)) => quantity(Some(q)),
        other => panic!("the minted asset quantity {other:?}"),
    }
}

fn served_redeemers(c: &Common) -> Vec<&u5c::Redeemer> {
    let inputs = c.inputs.iter().map(|x| &x.redeemer);
    let mint = c.mint.iter().map(|x| &x.redeemer);
    let withdrawals = c.withdrawals.iter().map(|x| &x.redeemer);
    let certificates = c.certificates.iter().map(|x| &x.redeemer);
    inputs
        .chain(mint)
        .chain(withdrawals)
        .chain(certificates)
        .flatten()
        .collect()
}

fn native_keys(n: &u5c::NativeScript, keys: &mut Vec<String>) {
    use u5c::native_script::NativeScript as N;
    match n.native_script.as_ref().expect("a native script") {
        N::ScriptPubkey(h) => keys.push(hex::encode(h)),
        N::ScriptAll(l) | N::ScriptAny(l) => l.items.iter().for_each(|i| native_keys(i, keys)),
        N::ScriptNOfK(k) => k.scripts.iter().for_each(|i| native_keys(i, keys)),
        N::InvalidBefore(_) | N::InvalidHereafter(_) => {}
    }
}

u5c_readers!();
renderer!();
before_v1_renderer!();
