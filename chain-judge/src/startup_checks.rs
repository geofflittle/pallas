//! Startup checks for merged Dijkstra UTxO scripts (#920) and UTxO RPC governance and parameter update mapping (#924).

use std::borrow::Cow;

use base_pallas_network::miniprotocols::localstate::queries_v16 as base_q;
use pallas_codec::minicbor;
use pallas_network::miniprotocols::localstate::queries_v16::dijkstra as merged_q;
use pallas_primitives::dijkstra;
use pallas_traverse::{MultiEraGovAction, MultiEraParamUpdate};
use pallas_utxorpc::v1beta::spec::cardano as u5c_v1beta;
use pallas_utxorpc::{LedgerContext, TxoRef, UtxoMap};
use serde::Serialize;

use crate::node::QueryOutcome;

/// Outcome of decoding one UTxO query reply holding a Dijkstra reference script on both revisions.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UtxoScriptCase {
    pub name: &'static str,
    pub source: &'static str,
    pub before: QueryOutcome<String>,
    pub merged: QueryOutcome<String>,
}

/// Startup comparison of decoding Dijkstra UTxO replies with Plutus V4 and guard scripts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UtxoScriptsCheck {
    pub cases: Vec<UtxoScriptCase>,
    pub before_decoded: usize,
    pub merged_decoded: usize,
}

/// Startup check of mapping one Dijkstra governance action and one parameter update onto UTxO RPC v1beta.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct GovernanceMapCheck {
    pub gov_action: String,
    pub param_update: String,
    pub before_status: &'static str,
}

/// All startup capability checks computed once when the server boots.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StartupChecks {
    pub utxo_scripts: UtxoScriptsCheck,
    pub governance_map: GovernanceMapCheck,
}

#[derive(Clone)]
struct EmptyLedger;

impl LedgerContext for EmptyLedger {
    fn get_utxos(&self, _refs: &[TxoRef]) -> Option<UtxoMap> {
        None
    }

    fn get_slot_timestamp(&self, _slot: u64) -> Option<u64> {
        None
    }
}

/// Builds a `UTxOByAddress` CBOR reply holding one output with the given script reference CBOR hex, matching `queries_v16/dijkstra.rs` tests at e5714a924.
fn utxo_reply_with_script_ref(script_ref_hex: &str) -> Vec<u8> {
    let input = format!("825820{}01", "00".repeat(32));
    let address = format!("00581d61{}", "00".repeat(28));
    let coin = "011a000f4240";
    let len = script_ref_hex.len() / 2;
    let header = if len < 24 {
        format!("{:02x}", 0x40 + len)
    } else {
        format!("58{len:02x}")
    };
    let output = format!("a3{address}{coin}03d818{header}{script_ref_hex}");
    hex::decode(format!("a1{input}{output}")).expect("valid UTxO reply hex")
}

/// Decodes one UTxO reply on both revisions and formats the script reference or decode error.
fn check_utxo_script_case(
    name: &'static str,
    source: &'static str,
    bytes: &[u8],
) -> UtxoScriptCase {
    let before = match base_pallas_codec::minicbor::decode::<base_q::UTxOByAddress>(bytes) {
        Ok(utxo) => QueryOutcome::Ok {
            value: format!("{} output(s) decoded", utxo.len()),
        },
        Err(err) => QueryOutcome::Error {
            message: err.to_string(),
        },
    };
    let merged = match minicbor::decode::<merged_q::UTxOByAddress>(bytes) {
        Ok(utxo) => {
            let desc = utxo
                .first()
                .map(|(_, out)| match out {
                    merged_q::TransactionOutput::Current(o) => match o.script_ref.as_deref() {
                        Some(merged_q::ScriptRef::PlutusV4Script(s)) => {
                            format!("PlutusV4Script ({} bytes)", s.0.len())
                        }
                        Some(merged_q::ScriptRef::NativeScript(
                            merged_q::NativeScript::ScriptRequireGuard(_),
                        )) => "NativeScript::ScriptRequireGuard".to_string(),
                        Some(other) => format!("{other:?}"),
                        None => "no script ref".to_string(),
                    },
                    merged_q::TransactionOutput::Legacy(_) => "Legacy output".to_string(),
                })
                .unwrap_or_else(|| "empty reply".to_string());
            QueryOutcome::Ok { value: desc }
        }
        Err(err) => QueryOutcome::Error {
            message: err.to_string(),
        },
    };
    UtxoScriptCase {
        name,
        source,
        before,
        merged,
    }
}

/// Runs the #920 UTxO script decode check on the Plutus V4 and guard script test bytes from `queries_v16/dijkstra.rs`.
pub fn check_utxo_scripts() -> UtxoScriptsCheck {
    let v4_bytes = utxo_reply_with_script_ref("820446450101002499");
    let guard_hex = format!("820082068200581c{}", "00".repeat(28));
    let guard_bytes = utxo_reply_with_script_ref(&guard_hex);

    let cases = vec![
        check_utxo_script_case(
            "Plutus V4 reference script",
            "pallas-network queries_v16/dijkstra.rs:668",
            &v4_bytes,
        ),
        check_utxo_script_case(
            "Guard native script",
            "pallas-network queries_v16/dijkstra.rs:508",
            &guard_bytes,
        ),
    ];
    let before_decoded = cases
        .iter()
        .filter(|c| matches!(c.before, QueryOutcome::Ok { .. }))
        .count();
    let merged_decoded = cases
        .iter()
        .filter(|c| matches!(c.merged, QueryOutcome::Ok { .. }))
        .count();
    UtxoScriptsCheck {
        cases,
        before_decoded,
        merged_decoded,
    }
}

/// Runs the #924 UTxO RPC mapping check on one Dijkstra governance action and one Dijkstra parameter update.
pub fn check_governance_map() -> GovernanceMapCheck {
    let mapper = pallas_utxorpc::v1beta::Mapper::new(EmptyLedger);

    let action = dijkstra::GovAction::HardForkInitiation(None, (12, 0));
    let mapped_action = mapper.map_gov_action(&MultiEraGovAction::from_dijkstra(&action));
    let gov_action = match mapped_action.governance_action {
        Some(u5c_v1beta::governance_action::GovernanceAction::HardForkInitiationAction(hf)) => {
            match hf.protocol_version {
                Some(v) => format!("HardForkInitiationAction (PV {}.{})", v.major, v.minor),
                None => "HardForkInitiationAction".to_string(),
            }
        }
        other => format!("unexpected governance action: {other:?}"),
    };

    let update_cbor = [0xa1, 0x12, 0xa1, 0x03, 0x82, 0x07, 0x08];
    let update: dijkstra::ProtocolParamUpdate =
        minicbor::decode(&update_cbor).expect("valid Dijkstra parameter update CBOR");
    let mapped_update =
        mapper.map_pparams_update(&MultiEraParamUpdate::Dijkstra(Box::new(Cow::Owned(update))));
    let param_update = match mapped_update
        .cost_models
        .as_ref()
        .and_then(|cm| cm.plutus_v4.as_ref())
    {
        Some(v4) => format!(
            "ParamUpdate (Plutus V4 cost model: {} params)",
            v4.values.len()
        ),
        None => "ParamUpdate (no Plutus V4 cost model)".to_string(),
    };

    GovernanceMapCheck {
        gov_action,
        param_update,
        before_status: "No method accepts Dijkstra governance actions or parameter updates",
    }
}

/// Runs the startup checks for UTxO script decoding and UTxO RPC Dijkstra mapping.
pub fn run() -> StartupChecks {
    StartupChecks {
        utxo_scripts: check_utxo_scripts(),
        governance_map: check_governance_map(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utxo_script_replies_decode_on_merged_and_fail_before_12_10() {
        let checks = run();
        let u = &checks.utxo_scripts;
        assert_eq!(u.cases.len(), 2);
        assert_eq!(u.before_decoded, 0);
        assert_eq!(u.merged_decoded, 2);
        assert!(
            matches!(&u.cases[0].before, QueryOutcome::Error { message } if !message.is_empty()),
            "{:?}",
            u.cases[0].before
        );
        assert!(
            matches!(&u.cases[0].merged, QueryOutcome::Ok { value } if value.contains("PlutusV4Script")),
            "{:?}",
            u.cases[0].merged
        );
        assert!(
            matches!(&u.cases[1].before, QueryOutcome::Error { message } if !message.is_empty()),
            "{:?}",
            u.cases[1].before
        );
        assert!(
            matches!(&u.cases[1].merged, QueryOutcome::Ok { value } if value.contains("ScriptRequireGuard")),
            "{:?}",
            u.cases[1].merged
        );
    }

    #[test]
    fn dijkstra_gov_action_and_param_update_map_on_merged() {
        let checks = run();
        let g = &checks.governance_map;
        assert_eq!(g.gov_action, "HardForkInitiationAction (PV 12.0)");
        assert_eq!(
            g.param_update,
            "ParamUpdate (Plutus V4 cost model: 2 params)"
        );
        assert!(!g.before_status.is_empty());
    }
}
