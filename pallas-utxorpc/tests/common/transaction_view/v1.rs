//! Renders a v1 transaction in the form of the node view.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use pallas_addresses::Address;
use pallas_utxorpc::v1::spec::cardano as u5c;

use super::super::common;
use super::super::effects::natural;
use super::super::values::u5c_datum;
use super::*;

type Common = u5c::TxCommon;

fn blank() -> u5c::Tx {
    u5c::Tx {
        common: Some(u5c::TxCommon::default()),
        ..Default::default()
    }
}

fn bound(slot: Option<u64>) -> Option<u64> {
    slot
}

fn held_quantity(x: &u5c::Asset) -> u64 {
    natural(x.quantity.as_ref())
}

fn minted(x: &u5c::Asset) -> i64 {
    quantity(x.quantity.as_ref())
}

fn served_redeemers(c: &Common) -> Vec<&u5c::Redeemer> {
    c.witnesses.iter().flat_map(|w| &w.redeemers).collect()
}

fn bls_key(p: &u5c::PoolRegistrationCert) -> Value {
    json!(p.bls_key.as_ref().map(|k| json!({
        "blsPossessionProof": hex::encode(&k.bls_possession_proof),
        "blsPubKey": hex::encode(&k.bls_pubkey),
    })))
}

/// Renders the compared keys that only some schemas hold.
fn render_other(key: &str, c: &Common) -> Value {
    match key {
        "voters" => Value::Object(
            c.votes
                .iter()
                .map(|v| {
                    let votes: Map<String, Value> = v
                        .votes
                        .iter()
                        .map(|p| {
                            let id = p.gov_action_id.as_ref().expect("a voted action id");
                            let decision = match p.vote {
                                1 => "VoteNo",
                                2 => "VoteYes",
                                3 => "Abstain",
                                other => panic!("the u5c vote {other}"),
                            };
                            (
                                format!(
                                    "{}#{}",
                                    hex::encode(&id.transaction_id),
                                    id.governance_action_index
                                ),
                                json!({"anchor": anchor(p.anchor.as_ref()), "decision": decision}),
                            )
                        })
                        .collect();
                    (voter(v.voter.as_ref()), Value::Object(votes))
                })
                .collect(),
        ),
        "currentTreasuryValue" => match &c.treasury_value {
            Some(v) => json!(natural(Some(v))),
            None => Value::Null,
        },
        "treasuryDonation" => json!(natural(c.treasury_donation.as_ref())),
        other => panic!("no rendering for the view key {other}"),
    }
}

fn voter(v: Option<&u5c::voter_votes::Voter>) -> String {
    use u5c::voter_votes::Voter as V;
    match v.expect("a voter") {
        V::ConstitutionalCommittee(c) => format!("committee-{}", credential_key(Some(c))),
        V::Drep(c) => format!("drep-{}", credential_key(Some(c))),
        V::Spo(h) => format!("stakepool-keyHash-{}", hex::encode(h)),
    }
}

fn native_keys(n: &u5c::NativeScript, keys: &mut Vec<String>) {
    use u5c::native_script::NativeScript as N;
    match n.native_script.as_ref().expect("a native script") {
        N::ScriptPubkeyHash(h) => keys.push(hex::encode(h)),
        N::ScriptAll(l) | N::ScriptAny(l) => l.items.iter().for_each(|i| native_keys(i, keys)),
        N::ScriptNOfK(k) => k.scripts.iter().for_each(|i| native_keys(i, keys)),
        N::InvalidBefore(_) | N::InvalidHereafter(_) | N::ScriptRequireGuard(_) => {}
    }
}

/// The parameters an update sets, under the names the view prints.
fn parameters(u: u5c::PParamsUpdate) -> Value {
    use u5c::max_pledge_leverage_update::Update as Leverage;
    use u5c::peras_bootstrap_round_update::Update as Round;
    let u5c::PParamsUpdate {
        min_fee_coefficient,
        min_fee_constant,
        max_block_body_size,
        max_tx_size,
        max_block_header_size,
        stake_key_deposit,
        pool_deposit,
        pool_retirement_epoch_bound,
        desired_number_of_pools,
        pool_influence,
        monetary_expansion,
        treasury_expansion,
        min_pool_cost,
        coins_per_utxo_byte,
        cost_models: models,
        prices: unit_prices,
        max_execution_units_per_transaction,
        max_execution_units_per_block,
        max_value_size,
        collateral_percentage,
        max_collateral_inputs,
        pool_voting_thresholds,
        drep_voting_thresholds,
        min_committee_size,
        committee_term_limit,
        governance_action_validity_period,
        governance_action_deposit,
        drep_deposit,
        drep_inactivity_period,
        min_fee_script_ref_cost_per_byte,
        max_ref_script_size_per_block,
        max_ref_script_size_per_tx,
        ref_script_cost_stride,
        ref_script_cost_multiplier,
        max_pledge_leverage,
        min_pool_margin,
        leios_announcement_period_length,
        leios_vote_period_length,
        leios_diffusion_period_length,
        leios_committee_size,
        leios_quorum_stake_threshold,
        max_endorser_block_references_size,
        max_endorser_block_txs_size,
        max_endorser_block_execution_units,
        max_ref_script_size_per_endorser_block,
        peras_min_candidate_block_age,
        peras_healing_factor,
        peras_cert_boost,
        peras_target_committee_size,
        peras_bootstrap_round,
        peras_quorum_threshold_safety_margin,
        ref_inputs_cost_per_multi_asset_policy,
        ref_inputs_cost_per_datum_byte,
    } = u;
    let coin = |c: u5c::BigInt| json!(natural(Some(&c)));
    let fraction = |r: u5c::RationalNumber| ratio(&r);
    let number = |n: u64| json!(n);
    let small = |n: u32| json!(n);
    let mut out = Map::new();
    let mut set = |name: &str, value: Option<Value>| {
        if let Some(value) = value {
            out.insert(name.into(), value);
        }
    };
    set("txFeePerByte", min_fee_coefficient.map(coin));
    set("txFeeFixed", min_fee_constant.map(coin));
    set("maxBlockBodySize", max_block_body_size.map(number));
    set("maxTxSize", max_tx_size.map(number));
    set("maxBlockHeaderSize", max_block_header_size.map(number));
    set("stakeAddressDeposit", stake_key_deposit.map(coin));
    set("stakePoolDeposit", pool_deposit.map(coin));
    set(
        "poolRetireMaxEpoch",
        pool_retirement_epoch_bound.map(number),
    );
    set("stakePoolTargetNum", desired_number_of_pools.map(number));
    set("poolPledgeInfluence", pool_influence.map(fraction));
    set("monetaryExpansion", monetary_expansion.map(fraction));
    set("treasuryCut", treasury_expansion.map(fraction));
    set("minPoolCost", min_pool_cost.map(coin));
    set("utxoCostPerByte", coins_per_utxo_byte.map(coin));
    set("costModels", models.map(cost_models));
    set("executionUnitPrices", unit_prices.map(prices));
    set(
        "maxTxExecutionUnits",
        max_execution_units_per_transaction.map(units),
    );
    set(
        "maxBlockExecutionUnits",
        max_execution_units_per_block.map(units),
    );
    set("maxValueSize", max_value_size.map(number));
    set("collateralPercentage", collateral_percentage.map(number));
    set("maxCollateralInputs", max_collateral_inputs.map(number));
    set(
        "poolVotingThresholds",
        pool_voting_thresholds.map(|t| thresholds(&POOL_THRESHOLDS, t)),
    );
    set(
        "dRepVotingThresholds",
        drep_voting_thresholds.map(|t| thresholds(&DREP_THRESHOLDS, t)),
    );
    set("committeeMinSize", min_committee_size.map(small));
    set("committeeMaxTermLength", committee_term_limit.map(number));
    set(
        "govActionLifetime",
        governance_action_validity_period.map(number),
    );
    set("govActionDeposit", governance_action_deposit.map(coin));
    set("dRepDeposit", drep_deposit.map(coin));
    set("dRepActivity", drep_inactivity_period.map(number));
    set(
        "minFeeRefScriptCostPerByte",
        min_fee_script_ref_cost_per_byte.map(fraction),
    );
    set(
        "maxRefScriptSizePerBlock",
        max_ref_script_size_per_block.map(number),
    );
    set(
        "maxRefScriptSizePerTx",
        max_ref_script_size_per_tx.map(number),
    );
    set("refScriptCostStride", ref_script_cost_stride.map(number));
    set(
        "refScriptCostMultiplier",
        ref_script_cost_multiplier.map(fraction),
    );
    set(
        "maxPledgeLeverage",
        max_pledge_leverage.map(|l| match l.update {
            Some(Leverage::Leverage(r)) => ratio(&r),
            other => panic!("no view form seen for the pledge leverage {other:?}"),
        }),
    );
    set("minPoolMargin", min_pool_margin.map(fraction));
    set(
        "leiosAnnouncementPeriodLength",
        leios_announcement_period_length.map(number),
    );
    set(
        "leiosVotePeriodLength",
        leios_vote_period_length.map(number),
    );
    set(
        "leiosDiffusionPeriodLength",
        leios_diffusion_period_length.map(number),
    );
    set("leiosCommitteeSize", leios_committee_size.map(small));
    set(
        "leiosQuorumStakeThreshold",
        leios_quorum_stake_threshold.map(fraction),
    );
    set(
        "maxEndorserBlockReferencesSize",
        max_endorser_block_references_size.map(number),
    );
    set(
        "maxEndorserBlockTxsSize",
        max_endorser_block_txs_size.map(number),
    );
    set(
        "maxEndorserBlockExecutionUnits",
        max_endorser_block_execution_units.map(units),
    );
    set(
        "maxRefScriptSizePerEndorserBlock",
        max_ref_script_size_per_endorser_block.map(number),
    );
    set(
        "perasMinCandidateBlockAge",
        peras_min_candidate_block_age.map(number),
    );
    set("perasHealingFactor", peras_healing_factor.map(fraction));
    set("perasCertBoost", peras_cert_boost.map(small));
    set(
        "perasTargetCommitteeSize",
        peras_target_committee_size.map(small),
    );
    set(
        "perasBootstrapRound",
        peras_bootstrap_round.map(|r| match r.update {
            Some(Round::Round(n)) => json!(n),
            other => panic!("no view form seen for the bootstrap round {other:?}"),
        }),
    );
    set(
        "perasQuorumThresholdSafetyMargin",
        peras_quorum_threshold_safety_margin.map(fraction),
    );
    set(
        "refInputsCostPerMultiAssetPolicy",
        ref_inputs_cost_per_multi_asset_policy.map(coin),
    );
    set(
        "refInputsCostPerDatumByte",
        ref_inputs_cost_per_datum_byte.map(coin),
    );
    Value::Object(out)
}

renderer!();
