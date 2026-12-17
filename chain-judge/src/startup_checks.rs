//! Startup checks for merged Dijkstra UTxO scripts (#920), UTxO RPC mapping (#924), validation parameters (#923), reward account order (#922), mempool round trip (#928) and open PR #938.

use std::borrow::Cow;
use std::panic::{AssertUnwindSafe, catch_unwind};

use base_pallas_network::miniprotocols::localstate::queries_v16 as base_q;
use base_pallas_traverse as base_trv;
use pallas_codec::minicbor;
use pallas_network::miniprotocols::localstate::queries_v16::dijkstra as merged_q;
use pallas_primitives::{
    alonzo::{ExUnitPrices, ExUnits, RationalNumber},
    conway::{DRepVotingThresholds, PoolVotingThresholds},
    dijkstra,
};
use pallas_traverse::{
    Era, MultiEraGovAction, MultiEraParamUpdate, MultiEraRedeemerTag, MultiEraTx,
};
use pallas_utxorpc::v1beta::spec::cardano as u5c_v1beta;
use pallas_utxorpc::{LedgerContext, TxoRef, UtxoMap};
use pallas_validate::{
    phase1::validate_tx,
    utils::{
        CertState, DijkstraProtParams, Environment, MultiEraProtocolParameters, UTxOs,
        ValidationError,
    },
};
use pr938_pallas_traverse as pr938_trv;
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

/// Startup check of holding Dijkstra protocol parameters in `pallas-validate` (#923).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DijkstraParamsCheck {
    pub type_name: &'static str,
    pub protocol_version: usize,
    pub leios_committee_size: u16,
    pub peras_cert_boost: u16,
    pub dijkstra_tx_outcome: String,
    pub conway_tx_outcome: String,
    pub before_status: &'static str,
}

/// Startup check of ordering raw reward accounts with `cmp_reward_accounts` (#922).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RewardOrderCheck {
    pub accounts_total: usize,
    pub merged_matched: usize,
    pub expected_order: Vec<String>,
    pub merged_order: Vec<String>,
    pub before_status: &'static str,
    pub sorted_set_note: &'static str,
}

/// The open PR #938 revision that `pr938-pallas-utxorpc` builds from.
pub const PR938_REVISION: &str = "5512f3a3c";

/// Result of one UTxO RPC mapping call run inside `catch_unwind`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MapCallOutcome {
    Mapped { summary: String },
    Panicked,
}

/// Outcome of mapping one Dijkstra input onto UTxO RPC v1beta on the merged revision and on PR #938.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UtxoRpcMapCase {
    pub name: &'static str,
    pub source: &'static str,
    pub merged: MapCallOutcome,
    pub open_pr: MapCallOutcome,
}

/// Startup check of mapping Dijkstra proposals, guarding redeemers and protocol parameters onto UTxO RPC v1alpha and v1beta (#938).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UtxoRpcBeforeV1Check {
    pub pr: u32,
    pub revision: &'static str,
    pub cases: Vec<UtxoRpcMapCase>,
    pub merged_mapped: usize,
    pub merged_panicked: usize,
    pub open_pr_mapped: usize,
    pub open_pr_panicked: usize,
}

/// Outcome of decoding and writing back a Dijkstra mempool transaction at one pallas revision.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MempoolRoundTripOutcome {
    Encoded {
        bytes_len: usize,
        array_elements: Option<u64>,
        matches_input: bool,
        added_validity_flag: bool,
        auto_decode_matches_input: bool,
    },
    Error {
        message: String,
    },
}

/// Startup check of reading a Dijkstra mempool transaction and writing it back at both revisions (#928).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MempoolRoundTripCheck {
    pub pr: u32,
    pub source: &'static str,
    pub input_bytes_len: usize,
    pub input_elements: u64,
    pub before: MempoolRoundTripOutcome,
    pub merged: MempoolRoundTripOutcome,
}

/// All startup capability checks computed once when the server boots.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StartupChecks {
    pub utxo_scripts: UtxoScriptsCheck,
    pub governance_map: GovernanceMapCheck,
    pub dijkstra_params: DijkstraParamsCheck,
    pub reward_order: RewardOrderCheck,
    pub mempool_roundtrip: MempoolRoundTripCheck,
    pub utxorpc_before_v1: UtxoRpcBeforeV1Check,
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

#[derive(Clone)]
struct Pr938EmptyLedger;

impl pr938_pallas_utxorpc::LedgerContext for Pr938EmptyLedger {
    fn get_utxos(
        &self,
        _refs: &[pr938_pallas_utxorpc::TxoRef],
    ) -> Option<pr938_pallas_utxorpc::UtxoMap> {
        None
    }

    fn get_slot_timestamp(&self, _slot: u64) -> Option<u64> {
        None
    }
}

/// Formats an unsigned integer with ASCII comma thousands separators.
fn fmt_u64(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Builds a `UTxOByAddress` CBOR reply holding one output with the given script reference CBOR hex, matching `queries_v16/dijkstra.rs` tests at 36bd77d15.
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

fn ratio(numerator: u64, denominator: u64) -> RationalNumber {
    RationalNumber {
        numerator,
        denominator,
    }
}

fn reward_account(header: u8, fill: u8) -> Vec<u8> {
    let mut account = vec![fill; 29];
    account[0] = header;
    account
}

/// Builds a Conway transaction CBOR holding the given reward accounts in its withdrawal map.
fn conway_tx_with_withdrawals(accounts: &[Vec<u8>]) -> Vec<u8> {
    let mut map_entries = String::new();
    for account in accounts {
        map_entries.push_str("581d");
        map_entries.push_str(&hex::encode(account));
        map_entries.push_str("0a");
    }
    let map_header = format!("{:02x}", 0xa0 + accounts.len());
    hex::decode(format!(
        "84a400d9010281825820{}000180021903e805{}{}a0f5f6",
        "11".repeat(32),
        map_header,
        map_entries,
    ))
    .expect("valid Conway withdrawal transaction hex")
}

/// Runs the #923 validation check by holding `DijkstraProtParams` and calling `validate_tx`.
pub fn check_dijkstra_params() -> DijkstraParamsCheck {
    let leios_committee_size = 900;
    let peras_cert_boost = 0;
    let pp = MultiEraProtocolParameters::Dijkstra(DijkstraProtParams {
        system_start: "2026-09-07T00:00:00Z".parse().expect("valid system start"),
        epoch_length: 21_600,
        slot_length: 2,
        minfee_a: 44,
        minfee_b: 155_381,
        max_block_body_size: 90_112,
        max_transaction_size: 16_384,
        max_block_header_size: 1_100,
        key_deposit: 2_000_000,
        pool_deposit: 500_000_000,
        desired_number_of_stake_pools: 500,
        protocol_version: (12, 0),
        min_pool_cost: 170_000_000,
        ada_per_utxo_byte: 4_310,
        cost_models_for_script_languages: dijkstra::CostModels {
            plutus_v1: None,
            plutus_v2: None,
            plutus_v3: None,
            plutus_v4: None,
            unknown: Default::default(),
        },
        execution_costs: ExUnitPrices {
            mem_price: ratio(577, 10_000),
            step_price: ratio(721, 10_000_000),
        },
        max_tx_ex_units: ExUnits {
            mem: 14_000_000,
            steps: 10_000_000_000,
        },
        max_block_ex_units: ExUnits {
            mem: 62_000_000,
            steps: 20_000_000_000,
        },
        max_value_size: 5_000,
        collateral_percentage: 150,
        max_collateral_inputs: 3,
        expansion_rate: ratio(3, 1_000),
        treasury_growth_rate: ratio(1, 5),
        maximum_epoch: 18,
        pool_pledge_influence: ratio(3, 10),
        pool_voting_thresholds: PoolVotingThresholds {
            motion_no_confidence: ratio(51, 100),
            committee_normal: ratio(51, 100),
            committee_no_confidence: ratio(51, 100),
            hard_fork_initiation: ratio(51, 100),
            security_voting_threshold: ratio(51, 100),
        },
        drep_voting_thresholds: DRepVotingThresholds {
            motion_no_confidence: ratio(67, 100),
            committee_normal: ratio(67, 100),
            committee_no_confidence: ratio(3, 5),
            update_constitution: ratio(3, 4),
            hard_fork_initiation: ratio(3, 5),
            pp_network_group: ratio(67, 100),
            pp_economic_group: ratio(67, 100),
            pp_technical_group: ratio(67, 100),
            pp_governance_group: ratio(3, 4),
            treasury_withdrawal: ratio(67, 100),
        },
        min_committee_size: 7,
        committee_term_limit: 146,
        governance_action_validity_period: 6,
        governance_action_deposit: 100_000_000_000,
        drep_deposit: 500_000_000,
        drep_inactivity_period: 20,
        minfee_refscript_cost_per_byte: ratio(15, 1),
        max_ref_script_size_per_block: 1_048_576,
        max_ref_script_size_per_tx: 204_800,
        ref_script_cost_stride: 25_600,
        ref_script_cost_multiplier: ratio(6, 5),
        max_pledge_leverage: None,
        min_pool_margin: ratio(3, 200),
        leios_announcement_period_length: 1_000,
        leios_vote_period_length: 4_000,
        leios_diffusion_period_length: 7_000,
        leios_committee_size,
        leios_quorum_stake_threshold: ratio(3, 4),
        max_endorser_block_references_size: 12_500_000,
        max_endorser_block_txs_size: 12_500_000,
        max_endorser_block_ex_units: ExUnits {
            mem: 2_000_000_000,
            steps: 2_000_000_000_000,
        },
        max_ref_script_size_per_endorser_block: 1_048_576,
        peras_min_candidate_block_age: 0,
        peras_healing_factor: ratio(1, 1),
        peras_cert_boost,
        peras_target_committee_size: 0,
        peras_bootstrap_round: None,
        peras_quorum_threshold_safety_margin: ratio(0, 1),
        ref_inputs_cost_per_multi_asset_byte: 0,
        ref_inputs_cost_per_datum_byte: 0,
    });
    let protocol_version = pp.protocol_version();
    let env = Environment {
        prot_params: pp,
        prot_magic: 164,
        block_slot: 0,
        network_id: 0,
        acnt: None,
    };

    let dijkstra_cbor = hex::decode("83a3008001800200a0f6").expect("valid Dijkstra tx hex");
    let dijkstra_tx = MultiEraTx::decode_for_era(Era::Dijkstra, &dijkstra_cbor)
        .expect("minimal Dijkstra tx decodes");
    let dijkstra_tx_outcome = match validate_tx(
        &dijkstra_tx,
        0,
        &env,
        &UTxOs::new(),
        &mut CertState::default(),
    ) {
        Err(ValidationError::UnsupportedEra) => "UnsupportedEra".to_string(),
        Err(other) => format!("{other:?}"),
        Ok(()) => "Ok".to_string(),
    };

    let conway_cbor = conway_tx_with_withdrawals(&[reward_account(0xe0, 1)]);
    let conway_tx =
        MultiEraTx::decode_for_era(Era::Conway, &conway_cbor).expect("minimal Conway tx decodes");
    let conway_tx_outcome = match validate_tx(
        &conway_tx,
        0,
        &env,
        &UTxOs::new(),
        &mut CertState::default(),
    ) {
        Err(ValidationError::TxAndProtParamsDiffer) => "TxAndProtParamsDiffer".to_string(),
        Err(other) => format!("{other:?}"),
        Ok(()) => "Ok".to_string(),
    };

    DijkstraParamsCheck {
        type_name: "MultiEraProtocolParameters::Dijkstra(DijkstraProtParams)",
        protocol_version,
        leios_committee_size,
        peras_cert_boost,
        dijkstra_tx_outcome,
        conway_tx_outcome,
        before_status: "MultiEraProtocolParameters ends at Conway, no Dijkstra variant or unstable feature",
    }
}

/// Runs the #922 reward account order check on four accounts against the expected ledger order.
pub fn check_reward_order() -> RewardOrderCheck {
    let testnet_script = reward_account(0xf0, 2);
    let testnet_key = reward_account(0xe0, 1);
    let mainnet_script = reward_account(0xf1, 2);
    let mainnet_key = reward_account(0xe1, 1);

    let label = |raw: &[u8]| -> String {
        if raw == testnet_script.as_slice() {
            "testnet script (f002..)".to_string()
        } else if raw == testnet_key.as_slice() {
            "testnet key (e001..)".to_string()
        } else if raw == mainnet_script.as_slice() {
            "mainnet script (f102..)".to_string()
        } else if raw == mainnet_key.as_slice() {
            "mainnet key (e101..)".to_string()
        } else {
            hex::encode(raw)
        }
    };

    let expected_order = vec![
        label(&testnet_script),
        label(&testnet_key),
        label(&mainnet_script),
        label(&mainnet_key),
    ];

    let tx_cbor = conway_tx_with_withdrawals(&[
        testnet_script.clone(),
        testnet_key.clone(),
        mainnet_script.clone(),
        mainnet_key.clone(),
    ]);

    let merged_tx = MultiEraTx::decode_for_era(Era::Conway, &tx_cbor)
        .expect("merged Conway withdrawal tx decodes");
    let merged_withdrawals = merged_tx.withdrawals();
    let mut merged_accounts: Vec<&[u8]> = merged_withdrawals
        .collect::<Vec<_>>()
        .into_iter()
        .map(|(raw, _)| raw)
        .collect();
    merged_accounts.sort_by(|a, b| pallas_traverse::withdrawals::cmp_reward_accounts(a, b));
    let merged_order: Vec<String> = merged_accounts.into_iter().map(label).collect();

    let merged_matched = merged_order
        .iter()
        .zip(&expected_order)
        .filter(|(a, b)| a == b)
        .count();

    RewardOrderCheck {
        accounts_total: expected_order.len(),
        merged_matched,
        expected_order,
        merged_order,
        before_status: "pallas_validate::phase2::script_context::sort_reward_accounts already ordered reward accounts like the ledger behind the phase2 feature and panicked on bytes that are not a reward account.",
        sorted_set_note: "MultiEraTx::withdrawals_sorted_set still sorts by raw bytes at both revisions.",
    }
}

/// Builds identical `DijkstraProtParams` for a `pallas-primitives` and `pallas-validate` crate pair.
macro_rules! sample_dijkstra_pparams {
    ($primitives:ident, $validate:ident) => {{
        let r = |numerator: u64, denominator: u64| $primitives::alonzo::RationalNumber {
            numerator,
            denominator,
        };
        $validate::utils::MultiEraProtocolParameters::Dijkstra(
            $validate::utils::DijkstraProtParams {
                system_start: "2026-10-18T00:00:00Z".parse().expect("valid system start"),
                epoch_length: 3_600,
                slot_length: 1,
                minfee_a: 44,
                minfee_b: 155_381,
                max_block_body_size: 90_112,
                max_transaction_size: 16_384,
                max_block_header_size: 1_100,
                key_deposit: 2_000_000,
                pool_deposit: 500_000_000,
                desired_number_of_stake_pools: 500,
                protocol_version: (12, 1),
                min_pool_cost: 170_000_000,
                ada_per_utxo_byte: 4_310,
                cost_models_for_script_languages: $primitives::dijkstra::CostModels {
                    plutus_v1: Some(vec![101, 102]),
                    plutus_v2: Some(vec![201, 202]),
                    plutus_v3: Some(vec![301, 302]),
                    plutus_v4: Some(vec![401, 402]),
                    unknown: Default::default(),
                },
                execution_costs: $primitives::alonzo::ExUnitPrices {
                    mem_price: r(577, 10_000),
                    step_price: r(721, 10_000_000),
                },
                max_tx_ex_units: $primitives::alonzo::ExUnits {
                    mem: 14_000_000,
                    steps: 10_000_000_000,
                },
                max_block_ex_units: $primitives::alonzo::ExUnits {
                    mem: 62_000_000,
                    steps: 20_000_000_000,
                },
                max_value_size: 5_000,
                collateral_percentage: 150,
                max_collateral_inputs: 3,
                expansion_rate: r(3, 1_000),
                treasury_growth_rate: r(1, 5),
                maximum_epoch: 18,
                pool_pledge_influence: r(3, 10),
                pool_voting_thresholds: $primitives::conway::PoolVotingThresholds {
                    motion_no_confidence: r(1, 51),
                    committee_normal: r(1, 52),
                    committee_no_confidence: r(1, 53),
                    hard_fork_initiation: r(1, 54),
                    security_voting_threshold: r(1, 55),
                },
                drep_voting_thresholds: $primitives::conway::DRepVotingThresholds {
                    motion_no_confidence: r(1, 61),
                    committee_normal: r(1, 62),
                    committee_no_confidence: r(1, 63),
                    update_constitution: r(1, 64),
                    hard_fork_initiation: r(1, 65),
                    pp_network_group: r(1, 66),
                    pp_economic_group: r(1, 67),
                    pp_technical_group: r(1, 68),
                    pp_governance_group: r(1, 69),
                    treasury_withdrawal: r(1, 70),
                },
                min_committee_size: 7,
                committee_term_limit: 146,
                governance_action_validity_period: 6,
                governance_action_deposit: 100_000_000_000,
                drep_deposit: 500_000_001,
                drep_inactivity_period: 20,
                minfee_refscript_cost_per_byte: r(15, 1),
                max_ref_script_size_per_block: 1_048_576,
                max_ref_script_size_per_tx: 204_800,
                ref_script_cost_stride: 25_600,
                ref_script_cost_multiplier: r(6, 5),
                max_pledge_leverage: Some(r(10, 1)),
                min_pool_margin: r(3, 200),
                leios_announcement_period_length: 1_000,
                leios_vote_period_length: 4_000,
                leios_diffusion_period_length: 7_000,
                leios_committee_size: 900,
                leios_quorum_stake_threshold: r(3, 4),
                max_endorser_block_references_size: 100_000,
                max_endorser_block_txs_size: 1_000_000,
                max_endorser_block_ex_units: $primitives::alonzo::ExUnits {
                    mem: 310_000_000,
                    steps: 100_000_000_000,
                },
                max_ref_script_size_per_endorser_block: 4_000_000,
                peras_min_candidate_block_age: 30,
                peras_healing_factor: r(3, 2),
                peras_cert_boost: 5,
                peras_target_committee_size: 400,
                peras_bootstrap_round: Some(9),
                peras_quorum_threshold_safety_margin: r(1, 10),
                ref_inputs_cost_per_multi_asset_byte: 1_001,
                ref_inputs_cost_per_datum_byte: 15,
            },
        )
    }};
}

/// Runs one UTxO RPC mapping call inside `catch_unwind` and discards any panic payload.
fn catch_map<T>(call: impl FnOnce() -> T, summarize: impl FnOnce(T) -> String) -> MapCallOutcome {
    match catch_unwind(AssertUnwindSafe(call)) {
        Ok(mapped) => MapCallOutcome::Mapped {
            summary: summarize(mapped),
        },
        Err(_) => MapCallOutcome::Panicked,
    }
}

fn summarize_proposal(proposal: u5c_v1beta::GovernanceActionProposal) -> String {
    let deposit = match proposal.deposit.and_then(|d| d.big_int) {
        Some(u5c_v1beta::big_int::BigInt::Int(n)) if n >= 0 => fmt_u64(n as u64),
        Some(other) => format!("{other:?}"),
        None => "none".to_string(),
    };
    match proposal
        .gov_action
        .as_ref()
        .and_then(|g| g.governance_action.as_ref())
    {
        Some(u5c_v1beta::governance_action::GovernanceAction::ParameterChangeAction(pc)) => {
            let policy = hex::encode(&pc.policy_hash);
            let prefix = &policy[..policy.len().min(8)];
            format!("ParameterChangeAction (deposit {deposit}, policy {prefix}..)")
        }
        other => format!("GovernanceActionProposal (deposit {deposit}, {other:?})"),
    }
}

fn summarize_redeemer(redeemer: u5c_v1beta::Redeemer) -> String {
    let purpose = match u5c_v1beta::RedeemerPurpose::try_from(redeemer.purpose) {
        Ok(u5c_v1beta::RedeemerPurpose::Unspecified) => "Unspecified",
        Ok(u5c_v1beta::RedeemerPurpose::Spend) => "Spend",
        Ok(u5c_v1beta::RedeemerPurpose::Mint) => "Mint",
        Ok(u5c_v1beta::RedeemerPurpose::Cert) => "Cert",
        Ok(u5c_v1beta::RedeemerPurpose::Reward) => "Reward",
        Ok(u5c_v1beta::RedeemerPurpose::Vote) => "Vote",
        Ok(u5c_v1beta::RedeemerPurpose::Propose) => "Propose",
        Err(_) => "unknown",
    };
    let cbor_prefix = hex::encode(&redeemer.original_cbor[..redeemer.original_cbor.len().min(3)]);
    format!(
        "Redeemer ({purpose}, index {}, original_cbor {cbor_prefix}..)",
        redeemer.index
    )
}

fn summarize_pparams(params: u5c_v1beta::PParams) -> String {
    let pv = match params.protocol_version {
        Some(v) => format!("PV {}.{}", v.major, v.minor),
        None => "no PV".to_string(),
    };
    let v4 = params
        .cost_models
        .as_ref()
        .and_then(|cm| cm.plutus_v4.as_ref())
        .map(|m| format!("Plutus V4: {} params", m.values.len()))
        .unwrap_or_else(|| "no Plutus V4".to_string());
    format!(
        "PParams ({pv}, max tx {} bytes, {v4})",
        fmt_u64(params.max_tx_size)
    )
}

/// Runs the #938 check comparing merged `pallas-utxorpc` against open PR #938 on three Dijkstra inputs.
pub fn check_utxorpc_before_v1() -> UtxoRpcBeforeV1Check {
    let merged_mapper = pallas_utxorpc::v1beta::Mapper::new(EmptyLedger);
    let pr938_mapper = pr938_pallas_utxorpc::v1beta::Mapper::new(Pr938EmptyLedger);

    let proposal_cbor = hex::decode(include_str!("../fixtures/dijkstra-param-change.tx").trim())
        .expect("valid dijkstra-param-change.tx hex");
    let merged_proposal_tx = MultiEraTx::decode_for_era(Era::Dijkstra, &proposal_cbor)
        .expect("merged decodes dijkstra-param-change.tx");
    let merged_proposals = merged_proposal_tx.gov_proposals();
    let merged_proposal = catch_map(
        || merged_mapper.map_gov_proposal(&merged_proposals[0]),
        summarize_proposal,
    );
    let pr938_proposal_tx =
        pr938_trv::MultiEraTx::decode_for_era(pr938_trv::Era::Dijkstra, &proposal_cbor)
            .expect("pr938 decodes dijkstra-param-change.tx");
    let pr938_proposals = pr938_proposal_tx.gov_proposals();
    let open_pr_proposal = catch_map(
        || pr938_mapper.map_gov_proposal(&pr938_proposals[0]),
        summarize_proposal,
    );

    let redeemer_cbor =
        hex::decode(include_str!("../fixtures/dijkstra-guarding-redeemer.tx").trim())
            .expect("valid dijkstra-guarding-redeemer.tx hex");
    let merged_redeemer_tx = MultiEraTx::decode_for_era(Era::Dijkstra, &redeemer_cbor)
        .expect("merged decodes dijkstra-guarding-redeemer.tx");
    let merged_redeemers = merged_redeemer_tx.redeemers();
    let merged_guarding = merged_redeemers
        .iter()
        .find(|r| r.multi_era_tag() == MultiEraRedeemerTag::Guarding)
        .expect("merged fixture holds guarding redeemer");
    let merged_redeemer = catch_map(
        || merged_mapper.map_redeemer(merged_guarding),
        summarize_redeemer,
    );
    let pr938_redeemer_tx =
        pr938_trv::MultiEraTx::decode_for_era(pr938_trv::Era::Dijkstra, &redeemer_cbor)
            .expect("pr938 decodes dijkstra-guarding-redeemer.tx");
    let pr938_redeemers = pr938_redeemer_tx.redeemers();
    let pr938_guarding = pr938_redeemers
        .iter()
        .find(|r| r.multi_era_tag() == pr938_trv::MultiEraRedeemerTag::Guarding)
        .expect("pr938 fixture holds guarding redeemer");
    let open_pr_redeemer = catch_map(
        || pr938_mapper.map_redeemer(pr938_guarding),
        summarize_redeemer,
    );

    let merged_pp = sample_dijkstra_pparams!(pallas_primitives, pallas_validate);
    let merged_pparams = catch_map(|| merged_mapper.map_pparams(merged_pp), summarize_pparams);
    let pr938_pp = sample_dijkstra_pparams!(pr938_pallas_primitives, pr938_pallas_validate);
    let open_pr_pparams = catch_map(|| pr938_mapper.map_pparams(pr938_pp), summarize_pparams);

    let cases = vec![
        UtxoRpcMapCase {
            name: "Parameter change proposal",
            source: "test_data/dijkstra-param-change.tx",
            merged: merged_proposal,
            open_pr: open_pr_proposal,
        },
        UtxoRpcMapCase {
            name: "Guarding redeemer",
            source: "test_data/dijkstra-guarding-redeemer.tx",
            merged: merged_redeemer,
            open_pr: open_pr_redeemer,
        },
        UtxoRpcMapCase {
            name: "Dijkstra protocol parameters",
            source: "DijkstraProtParams (PV 12.1)",
            merged: merged_pparams,
            open_pr: open_pr_pparams,
        },
    ];
    let merged_mapped = cases
        .iter()
        .filter(|c| matches!(c.merged, MapCallOutcome::Mapped { .. }))
        .count();
    let merged_panicked = cases
        .iter()
        .filter(|c| matches!(c.merged, MapCallOutcome::Panicked))
        .count();
    let open_pr_mapped = cases
        .iter()
        .filter(|c| matches!(c.open_pr, MapCallOutcome::Mapped { .. }))
        .count();
    let open_pr_panicked = cases
        .iter()
        .filter(|c| matches!(c.open_pr, MapCallOutcome::Panicked))
        .count();

    UtxoRpcBeforeV1Check {
        pr: 938,
        revision: PR938_REVISION,
        cases,
        merged_mapped,
        merged_panicked,
        open_pr_mapped,
        open_pr_panicked,
    }
}

/// Reads the definite length of a top level CBOR array.
fn cbor_array_len(bytes: &[u8]) -> Option<u64> {
    minicbor::Decoder::new(bytes).array().ok().flatten()
}

/// Checks whether `encoded` is `input` turned from a three element mempool array into a four element array ending with CBOR true (`0xf5`).
fn appended_validity_flag(input: &[u8], encoded: &[u8]) -> bool {
    input.first() == Some(&0x83)
        && encoded.len() == input.len() + 1
        && encoded.first() == Some(&0x84)
        && encoded[1..input.len()] == input[1..]
        && encoded.last() == Some(&0xf5)
}

/// Runs the #928 check comparing Dijkstra mempool transaction round trip bytes across both revisions.
pub fn check_mempool_roundtrip() -> MempoolRoundTripCheck {
    let input_bytes = hex::decode(include_str!("../fixtures/dijkstra-sub-batch.tx").trim())
        .expect("valid dijkstra-sub-batch.tx hex");
    let input_elements = cbor_array_len(&input_bytes).expect("mempool fixture is a CBOR array");

    let before = match base_trv::MultiEraTx::decode_for_era(base_trv::Era::Dijkstra, &input_bytes) {
        Ok(tx) => {
            let encoded = tx.encode();
            let auto_decode_matches_input = base_trv::MultiEraTx::decode(&input_bytes)
                .ok()
                .is_some_and(|auto_tx| auto_tx.encode() == input_bytes);
            MempoolRoundTripOutcome::Encoded {
                bytes_len: encoded.len(),
                array_elements: cbor_array_len(&encoded),
                matches_input: encoded == input_bytes,
                added_validity_flag: appended_validity_flag(&input_bytes, &encoded),
                auto_decode_matches_input,
            }
        }
        Err(err) => MempoolRoundTripOutcome::Error {
            message: err.to_string(),
        },
    };

    let merged = match MultiEraTx::decode_for_era(Era::Dijkstra, &input_bytes) {
        Ok(tx) => {
            let encoded = tx.encode();
            let auto_decode_matches_input = MultiEraTx::decode(&input_bytes)
                .ok()
                .is_some_and(|auto_tx| auto_tx.encode() == input_bytes);
            MempoolRoundTripOutcome::Encoded {
                bytes_len: encoded.len(),
                array_elements: cbor_array_len(&encoded),
                matches_input: encoded == input_bytes,
                added_validity_flag: appended_validity_flag(&input_bytes, &encoded),
                auto_decode_matches_input,
            }
        }
        Err(err) => MempoolRoundTripOutcome::Error {
            message: err.to_string(),
        },
    };

    MempoolRoundTripCheck {
        pr: 928,
        source: "test_data/dijkstra-sub-batch.tx",
        input_bytes_len: input_bytes.len(),
        input_elements,
        before,
        merged,
    }
}

/// Runs all startup capability checks for merged Dijkstra features and open PR #938.
pub fn run() -> StartupChecks {
    StartupChecks {
        utxo_scripts: check_utxo_scripts(),
        governance_map: check_governance_map(),
        dijkstra_params: check_dijkstra_params(),
        reward_order: check_reward_order(),
        mempool_roundtrip: check_mempool_roundtrip(),
        utxorpc_before_v1: check_utxorpc_before_v1(),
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

    #[test]
    fn dijkstra_params_check_holds_pv12_and_reports_unsupported_era() {
        let checks = run();
        let p = &checks.dijkstra_params;
        assert_eq!(
            p.type_name,
            "MultiEraProtocolParameters::Dijkstra(DijkstraProtParams)"
        );
        assert_eq!(p.protocol_version, 12);
        assert_eq!(p.leios_committee_size, 900);
        assert_eq!(p.dijkstra_tx_outcome, "UnsupportedEra");
        assert_eq!(p.conway_tx_outcome, "TxAndProtParamsDiffer");
        assert!(!p.before_status.is_empty());
    }

    #[test]
    fn reward_order_check_orders_accounts_with_cmp_reward_accounts() {
        let checks = run();
        let r = &checks.reward_order;
        assert_eq!(r.accounts_total, 4);
        assert_eq!(r.merged_matched, 4);
        assert_eq!(r.merged_order, r.expected_order);
        assert!(r.merged_order[0].starts_with("testnet script"));
        assert!(r.before_status.contains("sort_reward_accounts"));
        assert!(r.before_status.contains("phase2"));
        assert!(r.sorted_set_note.contains("withdrawals_sorted_set"));
    }

    #[test]
    fn utxorpc_before_v1_panics_on_merged_and_maps_on_pr938() {
        let checks = run();
        let u = &checks.utxorpc_before_v1;
        assert_eq!(u.pr, 938);
        assert_eq!(u.revision, PR938_REVISION);
        assert_eq!(u.cases.len(), 3);
        assert_eq!(u.merged_mapped, 0);
        assert_eq!(u.merged_panicked, 3);
        assert_eq!(u.open_pr_mapped, 3);
        assert_eq!(u.open_pr_panicked, 0);
        for case in &u.cases {
            assert_eq!(case.merged, MapCallOutcome::Panicked, "{}", case.name);
        }
        assert!(
            matches!(&u.cases[0].open_pr, MapCallOutcome::Mapped { summary } if summary.contains("ParameterChangeAction") && summary.contains("100,000,000,000")),
            "{:?}",
            u.cases[0].open_pr
        );
        assert!(
            matches!(&u.cases[1].open_pr, MapCallOutcome::Mapped { summary } if summary.contains("Unspecified") && summary.contains("3723616606")),
            "{:?}",
            u.cases[1].open_pr
        );
        assert!(
            matches!(&u.cases[2].open_pr, MapCallOutcome::Mapped { summary } if summary.contains("PV 12.1") && summary.contains("Plutus V4")),
            "{:?}",
            u.cases[2].open_pr
        );
        let serialized = serde_json::to_string(u).unwrap();
        assert!(!serialized.contains("unimplemented"), "{serialized}");
        assert!(!serialized.contains("not yet implemented"), "{serialized}");
    }

    #[test]
    fn mempool_tx_roundtrip_keeps_three_element_form_on_merged_and_adds_flag_before_12_10() {
        let checks = run();
        let m = &checks.mempool_roundtrip;
        assert_eq!(m.pr, 928);
        assert_eq!(m.source, "test_data/dijkstra-sub-batch.tx");
        assert_eq!(m.input_bytes_len, 1152);
        assert_eq!(m.input_elements, 3);
        assert_eq!(
            m.before,
            MempoolRoundTripOutcome::Encoded {
                bytes_len: 1153,
                array_elements: Some(4),
                matches_input: false,
                added_validity_flag: true,
                auto_decode_matches_input: false,
            }
        );
        assert_eq!(
            m.merged,
            MempoolRoundTripOutcome::Encoded {
                bytes_len: 1152,
                array_elements: Some(3),
                matches_input: true,
                added_validity_flag: false,
                auto_decode_matches_input: true,
            }
        );
    }
}
