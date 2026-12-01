//! Renders a v1beta transaction in the form of the node view.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use pallas_addresses::Address;
use pallas_utxorpc::v1beta::spec::cardano as u5c;

use super::super::values::{integer, small, u5c_readers};
use super::*;

/// The compared keys v1beta does not hold, each beside the reason.
pub const UNHELD: [(&str, &str); 2] = [
    (
        "currentTreasuryValue",
        "the transaction message has no treasury value field",
    ),
    (
        "treasuryDonation",
        "the transaction message has no treasury donation field",
    ),
];

fn held(key: &str, value: Value) -> Value {
    before_v1_value(key, value)
}

/// Renders the compared keys that only some schemas hold.
fn render_other(key: &str, c: &Common) -> Value {
    match key {
        "voters" => votes(c),
        other => panic!("no rendering for the view key {other}"),
    }
}

fn native_keys(n: &u5c::NativeScript, keys: &mut Vec<String>) {
    use u5c::native_script::NativeScript as N;
    match n.native_script.as_ref().expect("a native script") {
        N::ScriptPubkeyHash(h) => keys.push(hex::encode(h)),
        N::ScriptAll(l) | N::ScriptAny(l) => l.items.iter().for_each(|i| native_keys(i, keys)),
        N::ScriptNOfK(k) => k.scripts.iter().for_each(|i| native_keys(i, keys)),
        N::InvalidBefore(_) | N::InvalidHereafter(_) => {}
    }
}

u5c_readers!();
renderer!();
since_v1beta_renderer!();
before_v1_renderer!();
