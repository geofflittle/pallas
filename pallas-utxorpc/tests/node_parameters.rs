#![cfg(feature = "unstable")]

use pallas_primitives::RationalNumber;
use pallas_utxorpc::v1::spec::cardano as u5c;
use pallas_validate::utils::MultiEraProtocolParameters;
use serde_json::{Value, json};

pub mod common;

use common::{fields, fixture, mapper};

fn node() -> Value {
    let path = fixture("protocol-parameters.json");
    serde_json::from_slice(&std::fs::read(path).expect("the parameter fixture")).expect("json")
}

fn genesis() -> Value {
    json!({"systemStart": "2026-10-18T00:00:00Z", "epochLength": 21600, "slotLength": 1})
}

fn ratio(numerator: u64, denominator: u64) -> RationalNumber {
    RationalNumber {
        numerator,
        denominator,
    }
}

#[test]
fn rational_reads_the_decimal_the_node_prints() {
    assert_eq!(fields::rational(&json!(0.0577)), ratio(577, 10000));
    assert_eq!(fields::rational(&json!(7.21e-05)), ratio(721, 10_000_000));
    assert_eq!(fields::rational(&json!(0.5)), ratio(1, 2));
    assert_eq!(fields::rational(&json!(3)), ratio(3, 1));
    assert_eq!(fields::rational(&json!(0)), ratio(0, 1));
}

fn u5c_ratio(x: &Value) -> Option<u5c::RationalNumber> {
    let r = fields::rational(x);
    Some(u5c::RationalNumber {
        numerator: r.numerator as i32,
        denominator: r.denominator as u32,
    })
}

fn uint(pp: &Value, key: &str) -> u64 {
    pp[key]
        .as_u64()
        .unwrap_or_else(|| panic!("an integer at {key}"))
}

fn u5c_coin(pp: &Value, key: &str) -> Option<u5c::BigInt> {
    Some(u5c::BigInt {
        big_int: Some(u5c::big_int::BigInt::Int(uint(pp, key) as i64)),
    })
}

/// Maps the node's parameters as Conway parameters and sets the fields the Conway arm leaves unset, leaving the pledge leverage absent.
fn conway_with_every_field() -> u5c::PParams {
    let pp = node();
    let conway = fields::conway_params(&pp, &genesis());
    #[allow(deprecated)]
    let mut mapped = mapper().map_pparams(MultiEraProtocolParameters::Conway(conway));
    let v4 = pp["costModels"]["PlutusV4"]
        .as_array()
        .expect("a PlutusV4 model");
    mapped.cost_models.get_or_insert_default().plutus_v4 = Some(u5c::CostModel {
        values: v4.iter().map(|c| c.as_i64().expect("an entry")).collect(),
    });
    let units = &pp["maxEndorserBlockExecutionUnits"];
    u5c::PParams {
        max_ref_script_size_per_block: Some(uint(&pp, "maxRefScriptSizePerBlock")),
        max_ref_script_size_per_tx: Some(uint(&pp, "maxRefScriptSizePerTx")),
        ref_script_cost_stride: Some(uint(&pp, "refScriptCostStride")),
        ref_script_cost_multiplier: u5c_ratio(&pp["refScriptCostMultiplier"]),
        min_pool_margin: u5c_ratio(&pp["minPoolMargin"]),
        leios_announcement_period_length: Some(uint(&pp, "leiosAnnouncementPeriodLength")),
        leios_vote_period_length: Some(uint(&pp, "leiosVotePeriodLength")),
        leios_diffusion_period_length: Some(uint(&pp, "leiosDiffusionPeriodLength")),
        leios_committee_size: Some(uint(&pp, "leiosCommitteeSize") as u32),
        leios_quorum_stake_threshold: u5c_ratio(&pp["leiosQuorumStakeThreshold"]),
        max_endorser_block_references_size: Some(uint(&pp, "maxEndorserBlockReferencesSize")),
        max_endorser_block_txs_size: Some(uint(&pp, "maxEndorserBlockTxsSize")),
        max_endorser_block_execution_units: Some(u5c::ExUnits {
            memory: uint(units, "memory"),
            steps: uint(units, "steps"),
        }),
        max_ref_script_size_per_endorser_block: Some(uint(&pp, "maxRefScriptSizePerEndorserBlock")),
        peras_min_candidate_block_age: Some(uint(&pp, "perasMinCandidateBlockAge")),
        peras_healing_factor: u5c_ratio(&pp["perasHealingFactor"]),
        peras_cert_boost: Some(uint(&pp, "perasCertBoost") as u32),
        peras_target_committee_size: Some(uint(&pp, "perasTargetCommitteeSize") as u32),
        peras_bootstrap_round: pp["perasBootstrapRound"].as_u64(),
        peras_quorum_threshold_safety_margin: u5c_ratio(&pp["perasQuorumThresholdSafetyMargin"]),
        ref_inputs_cost_per_multi_asset_policy: u5c_coin(&pp, "refInputsCostPerMultiAssetPolicy"),
        ref_inputs_cost_per_datum_byte: u5c_coin(&pp, "refInputsCostPerDatumByte"),
        ..mapped
    }
}

fn names(x: Vec<(&'static str, Value, Value)>) -> Vec<&'static str> {
    x.into_iter().map(|m| m.0).collect()
}

#[test]
fn parameters_that_hold_every_node_value_agree_on_every_field() {
    let mapped = conway_with_every_field();
    assert_eq!(
        names(fields::param_mismatches(&mapped, &node())),
        Vec::<&str>::new()
    );
}

fn dijkstra_mapped(pp: &Value) -> u5c::PParams {
    #[allow(deprecated)]
    mapper().map_pparams(MultiEraProtocolParameters::Dijkstra(
        fields::dijkstra_params(pp, &genesis()),
    ))
}

#[test]
fn the_dijkstra_mapping_agrees_with_the_node_on_every_field() {
    let pp = node();
    let mapped = dijkstra_mapped(&pp);
    assert_eq!(
        names(fields::param_mismatches(&mapped, &pp)),
        Vec::<&str>::new()
    );
}

#[test]
fn a_pledge_leverage_cap_the_node_reports_reaches_u5c_and_agrees() {
    let mut pp = node();
    pp["maxPledgeLeverage"] = json!(5);
    let mapped = dijkstra_mapped(&pp);
    assert_eq!(mapped.max_pledge_leverage, u5c_ratio(&json!(5)));
    assert_eq!(
        names(fields::param_mismatches(&mapped, &pp)),
        Vec::<&str>::new()
    );
}

#[test]
fn a_pledge_leverage_cap_the_node_reports_and_u5c_leaves_absent_is_named() {
    let mut pp = node();
    pp["maxPledgeLeverage"] = json!(5);
    let mapped = conway_with_every_field();
    assert_eq!(mapped.max_pledge_leverage, None);
    assert_eq!(
        names(fields::param_mismatches(&mapped, &pp)),
        vec!["max_pledge_leverage"]
    );
}

#[test]
fn a_pledge_leverage_cap_u5c_holds_against_a_node_null_is_named() {
    let pp = node();
    assert_eq!(pp["maxPledgeLeverage"], Value::Null);
    let mut mapped = conway_with_every_field();
    mapped.max_pledge_leverage = u5c_ratio(&json!(5));
    assert_eq!(
        names(fields::param_mismatches(&mapped, &pp)),
        vec!["max_pledge_leverage"]
    );
}

#[test]
fn an_absent_pledge_leverage_against_a_node_without_the_key_is_named() {
    let mut pp = node();
    pp.as_object_mut()
        .expect("an object")
        .remove("maxPledgeLeverage");
    let mapped = conway_with_every_field();
    assert_eq!(
        names(fields::param_mismatches(&mapped, &pp)),
        vec!["max_pledge_leverage"]
    );
}

#[test]
fn a_parameter_that_differs_from_the_node_is_named() {
    let mut mapped = conway_with_every_field();
    mapped.max_tx_size += 1;
    mapped.drep_voting_thresholds = None;
    let named: Vec<&str> = fields::param_mismatches(&mapped, &node())
        .into_iter()
        .map(|m| m.0)
        .collect();
    assert_eq!(named, vec!["max_tx_size", "drep_voting_thresholds"]);
}

fn text(x: &str) -> Value {
    serde_json::from_str(x).expect("a JSON text")
}

fn fraction(numerator: i64, denominator: u64) -> Value {
    json!({"numerator": numerator, "denominator": denominator})
}

#[test]
fn same_holds_equal_numbers_in_every_form_the_node_prints() {
    assert!(fields::same(&text("5.77e-2"), &fraction(577, 10000)));
    assert!(fields::same(&text("7.21e-5"), &text("0.0000721")));
    assert!(fields::same(&text("1.2"), &fraction(6, 5)));
    assert!(fields::same(&fraction(1, 3), &fraction(2, 6)));
    assert!(fields::same(&text("-12"), &text("-12")));
    assert!(fields::same(
        &text("18446744073709551615"),
        &text("18446744073709551615")
    ));
    assert!(fields::same(
        &json!({"priceMemory": fraction(577, 10000)}),
        &json!({"priceMemory": text("5.77e-2")})
    ));
}

#[test]
fn same_names_an_integer_one_apart() {
    assert!(!fields::same(&text("100000000000"), &text("100000000001")));
    assert!(!fields::same(
        &text("18446744073709551615"),
        &text("18446744073709551614")
    ));
    assert!(!fields::same(&text("-12"), &text("12")));
}

#[test]
fn same_names_a_ratio_apart_past_the_nineteenth_decimal() {
    assert!(!fields::same(
        &text("0.3333333333333333333"),
        &text("0.33333333333333333333")
    ));
    assert!(!fields::same(
        &text("0.3333333333333333333"),
        &fraction(1, 3)
    ));
    assert!(!fields::same(
        &text("5.77e-2"),
        &fraction(577_000_001, 10_000_000_000)
    ));
}

#[test]
fn same_fails_a_value_outside_its_classes() {
    assert!(!fields::same(&Value::Null, &Value::Null));
    assert!(!fields::same(&json!("5"), &json!(5)));
    assert!(!fields::same(&json!(true), &json!(1)));
    assert!(!fields::same(&fraction(1, 0), &fraction(1, 0)));
    assert!(!fields::same(
        &json!({"numerator": 1.5, "denominator": 2}),
        &json!({"numerator": 1.5, "denominator": 2})
    ));
    assert!(!fields::same(
        &fraction(1, 2),
        &json!({"memory": 1, "steps": 2})
    ));
}

#[test]
fn a_deposit_fifty_lovelace_off_is_named() {
    let mut mapped = conway_with_every_field();
    let deposit = uint(&node(), "govActionDeposit");
    mapped.governance_action_deposit = Some(u5c::BigInt {
        big_int: Some(u5c::big_int::BigInt::Int((deposit + 50) as i64)),
    });
    assert_eq!(
        names(fields::param_mismatches(&mapped, &node())),
        vec!["governance_action_deposit"]
    );
}

#[test]
fn endorser_block_steps_a_hundred_off_are_named() {
    let mut mapped = conway_with_every_field();
    mapped
        .max_endorser_block_execution_units
        .as_mut()
        .expect("endorser block units")
        .steps += 100;
    assert_eq!(
        names(fields::param_mismatches(&mapped, &node())),
        vec!["max_endorser_block_execution_units"]
    );
}

#[test]
fn node_keys_without_a_field_leave_out_every_compared_key() {
    let pp = node();
    let without = fields::node_keys_without_field(&pp);
    let keys = pp.as_object().expect("an object").len();
    assert_eq!(without.len() + fields::NODE_KEYS_WITH_FIELD.len(), keys);
    assert!(
        without
            .iter()
            .all(|k| !fields::NODE_KEYS_WITH_FIELD.contains(&k.as_str()))
    );
}
