//! Live node queries over a local socket, comparing merged pallas with the revision before 12/10.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base_pallas_network::facades::NodeClient as BaseNodeClient;
use base_pallas_network::miniprotocols::localstate::queries_v16 as base_q;
use base_pallas_network::miniprotocols::localtxsubmission::primitives::PseudoScript as BaseScript;
use pallas_codec::minicbor;
use pallas_network::facades::NodeClient;
use pallas_network::miniprotocols::localstate::queries_v16 as merged_v16;
use pallas_network::miniprotocols::localstate::queries_v16::dijkstra as merged_q;
use pallas_primitives::{conway, dijkstra};
use pallas_traverse::{MultiEraBlock, MultiEraOutput, MultiEraScriptRef};
use serde::Serialize;
use tokio::sync::watch;

use crate::follow::Shared;
use crate::leios::SharedLeios;

/// Default relay host and port.
pub const DEFAULT_RELAY: &str = "leios-node.play.dev.cardano.org:3001";

/// Default network magic for Musashi.
pub const DEFAULT_MAGIC: u64 = 164;

/// Default HTTP listen address.
pub const DEFAULT_LISTEN: &str = "127.0.0.1:8164";

/// Timeout applied to each local socket call.
const QUERY_TIMEOUT: Duration = Duration::from_secs(15);

/// Interval between healthy node query rounds.
const POLL_INTERVAL: Duration = Duration::from_secs(60);

/// Wait before retrying after a socket error or while waiting for the first block transaction.
const RETRY_INTERVAL: Duration = Duration::from_secs(10);

/// Parsed command line arguments of the server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub relay: String,
    pub magic: u64,
    pub listen: String,
    pub node_socket: Option<String>,
    pub from_origin: bool,
}

/// Parses optional positional arguments `[relay [magic [listen]]]`, `--node-socket <path>` and `--from-origin`.
pub fn parse_args(args: &[String]) -> Result<Config, String> {
    let mut positional: Vec<String> = Vec::new();
    let mut node_socket: Option<String> = None;
    let mut from_origin = false;
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        if arg == "--node-socket" {
            let Some(path) = args.get(i + 1) else {
                return Err("--node-socket requires a socket path".to_string());
            };
            node_socket = Some(path.clone());
            i += 2;
        } else if let Some(path) = arg.strip_prefix("--node-socket=") {
            if path.is_empty() {
                return Err("--node-socket requires a socket path".to_string());
            }
            node_socket = Some(path.to_string());
            i += 1;
        } else if arg == "--from-origin" {
            from_origin = true;
            i += 1;
        } else if arg.starts_with("--") {
            return Err(format!("unknown flag {arg}"));
        } else {
            positional.push(arg.clone());
            i += 1;
        }
    }
    let relay = positional
        .first()
        .cloned()
        .unwrap_or_else(|| DEFAULT_RELAY.to_string());
    let magic = match positional.get(1) {
        Some(m) => m
            .parse::<u64>()
            .map_err(|_| format!("network magic is not a number: {m}"))?,
        None => DEFAULT_MAGIC,
    };
    let listen = positional
        .get(2)
        .cloned()
        .unwrap_or_else(|| DEFAULT_LISTEN.to_string());
    Ok(Config {
        relay,
        magic,
        listen,
        node_socket,
        from_origin,
    })
}

/// Shared live node query state read by the server.
pub type SharedNode = Arc<Mutex<NodeState>>;

/// Whether a local node socket is configured, and its newest query snapshot.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NodeState {
    #[default]
    Disconnected,
    Connected(Box<NodeSnapshot>),
}

impl NodeState {
    /// Initial state for a configured socket before the first poll completes.
    pub fn configured() -> Self {
        NodeState::Connected(Box::new(NodeSnapshot {
            checked_at_ms: None,
            era: None,
            error: None,
            pparams: None,
            utxo: None,
        }))
    }
}

/// The newest local state query results from one socket.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct NodeSnapshot {
    pub checked_at_ms: Option<u64>,
    pub era: Option<u16>,
    pub error: Option<String>,
    pub pparams: Option<PParamsComparison>,
    pub utxo: Option<UtxoComparison>,
}

/// Outcome of one query against the node.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum QueryOutcome<T> {
    Ok { value: T },
    Error { message: String },
}

/// One named protocol parameter value.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct NamedValue {
    pub name: &'static str,
    pub value: String,
}

/// Length of one Plutus language cost model.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CostModelLength {
    pub language: String,
    pub length: usize,
}

/// Current protocol parameters decoded by merged pallas (`queries_v16::dijkstra`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MergedPParams {
    pub protocol_version: String,
    pub fields_decoded: usize,
    pub values: Vec<NamedValue>,
    pub cost_models: Vec<CostModelLength>,
}

/// Current protocol parameters decoded by pallas before 12/10 (`queries_v16`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct BeforePParams {
    pub protocol_version: Option<String>,
    pub fields_decoded: usize,
    pub named_cost_models: usize,
    pub unknown_cost_models: usize,
    pub cost_models: Vec<CostModelLength>,
    pub verbatim: String,
}

/// Merged and Before 12/10 answers to `GetCurrentPParams`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PParamsComparison {
    pub merged: QueryOutcome<MergedPParams>,
    pub before: QueryOutcome<BeforePParams>,
    pub before_summary: String,
}

/// One recent transaction read from a followed block or endorser block, with its outputs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RecentTx {
    pub source: String,
    pub block_slot: u64,
    pub tx_hash: String,
    pub outputs: Vec<OutputSummary>,
}

/// Normalized transaction output fields compared between a block and the node UTxO query.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct OutputSummary {
    pub index: u64,
    pub address: String,
    pub lovelace: u64,
    pub assets: Vec<String>,
    pub datum: String,
    pub script_ref: String,
}

/// Whether a block output matches the node's live UTxO answer, differs or was already spent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputStatus {
    Same,
    Differs,
    Spent,
}

/// One transaction output from a block beside the node's answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ComparedOutput {
    pub index: u64,
    pub status: OutputStatus,
    pub from_block: OutputSummary,
    pub from_node: Option<OutputSummary>,
}

/// Answer of pallas before 12/10 to `GetUTxOByTxIn`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct BeforeUtxo {
    pub returned: usize,
    pub outputs: Vec<OutputSummary>,
    pub verbatim: String,
}

/// Merged and Before 12/10 answers to `GetUTxOByTxIn` for one recent block transaction.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UtxoComparison {
    pub source: String,
    pub block_slot: u64,
    pub tx_hash: String,
    pub merged: QueryOutcome<Vec<ComparedOutput>>,
    pub before: QueryOutcome<BeforeUtxo>,
    pub before_summary: String,
}

/// Summarizes the merged Dijkstra protocol parameters reply.
pub fn summarize_merged_pparams(pp: &merged_q::ProtocolParam) -> MergedPParams {
    let coin = |c: &merged_q::Coin| u64::from(c);
    let values = vec![
        NamedValue {
            name: "Min fee A",
            value: format!("{} lovelace per byte", pp.minfee_a),
        },
        NamedValue {
            name: "Min fee B",
            value: format!("{} lovelace", pp.minfee_b),
        },
        NamedValue {
            name: "Max block body size",
            value: format!("{} bytes", pp.max_block_body_size),
        },
        NamedValue {
            name: "Max transaction size",
            value: format!("{} bytes", pp.max_transaction_size),
        },
        NamedValue {
            name: "Key deposit",
            value: format!("{} lovelace", coin(&pp.key_deposit)),
        },
        NamedValue {
            name: "Pool deposit",
            value: format!("{} lovelace", coin(&pp.pool_deposit)),
        },
        NamedValue {
            name: "Coins per UTxO byte",
            value: format!("{} lovelace", coin(&pp.ada_per_utxo_byte)),
        },
        NamedValue {
            name: "Max tx execution units",
            value: format!(
                "mem {}, steps {}",
                pp.max_tx_ex_units.mem, pp.max_tx_ex_units.steps
            ),
        },
        NamedValue {
            name: "Leios committee size",
            value: pp.leios_committee_size.to_string(),
        },
    ];

    let cm = &pp.cost_models_for_script_languages;
    let mut cost_models = Vec::new();
    for (name, model) in [
        ("Plutus V1", &cm.plutus_v1),
        ("Plutus V2", &cm.plutus_v2),
        ("Plutus V3", &cm.plutus_v3),
        ("Plutus V4", &cm.plutus_v4),
    ] {
        if let Some(m) = model {
            cost_models.push(CostModelLength {
                language: name.to_string(),
                length: m.len(),
            });
        }
    }
    for (key, model) in &cm.unknown {
        cost_models.push(CostModelLength {
            language: format!("Language {key}"),
            length: model.len(),
        });
    }

    MergedPParams {
        protocol_version: format!("{}.{}", pp.protocol_version.0, pp.protocol_version.1),
        fields_decoded: 54,
        values,
        cost_models,
    }
}

/// Counts how many of the 31 optional fields of `base_q::ProtocolParam` are populated.
fn count_before_pparams_fields(pp: &base_q::ProtocolParam) -> usize {
    [
        pp.minfee_a.is_some(),
        pp.minfee_b.is_some(),
        pp.max_block_body_size.is_some(),
        pp.max_transaction_size.is_some(),
        pp.max_block_header_size.is_some(),
        pp.key_deposit.is_some(),
        pp.pool_deposit.is_some(),
        pp.maximum_epoch.is_some(),
        pp.desired_number_of_stake_pools.is_some(),
        pp.pool_pledge_influence.is_some(),
        pp.expansion_rate.is_some(),
        pp.treasury_growth_rate.is_some(),
        pp.protocol_version.is_some(),
        pp.min_pool_cost.is_some(),
        pp.ada_per_utxo_byte.is_some(),
        pp.cost_models_for_script_languages.is_some(),
        pp.execution_costs.is_some(),
        pp.max_tx_ex_units.is_some(),
        pp.max_block_ex_units.is_some(),
        pp.max_value_size.is_some(),
        pp.collateral_percentage.is_some(),
        pp.max_collateral_inputs.is_some(),
        pp.pool_voting_thresholds.is_some(),
        pp.drep_voting_thresholds.is_some(),
        pp.min_committee_size.is_some(),
        pp.committee_term_limit.is_some(),
        pp.governance_action_validity_period.is_some(),
        pp.governance_action_deposit.is_some(),
        pp.drep_deposit.is_some(),
        pp.drep_inactivity_period.is_some(),
        pp.minfee_refscript_cost_per_byte.is_some(),
    ]
    .into_iter()
    .filter(|present| *present)
    .count()
}

/// Summarizes the Before 12/10 protocol parameters reply verbatim.
pub fn summarize_before_pparams(pp: &base_q::ProtocolParam) -> BeforePParams {
    let protocol_version = pp.protocol_version.map(|(maj, min)| format!("{maj}.{min}"));
    let fields_decoded = count_before_pparams_fields(pp);
    let mut cost_models = Vec::new();
    let mut named_cost_models = 0;
    let mut unknown_cost_models = 0;
    if let Some(cm) = &pp.cost_models_for_script_languages {
        for (name, model) in [
            ("Plutus V1", &cm.plutus_v1),
            ("Plutus V2", &cm.plutus_v2),
            ("Plutus V3", &cm.plutus_v3),
        ] {
            if let Some(m) = model {
                named_cost_models += 1;
                cost_models.push(CostModelLength {
                    language: name.to_string(),
                    length: m.len(),
                });
            }
        }
        for (key, model) in cm.unknown.iter() {
            unknown_cost_models += 1;
            cost_models.push(CostModelLength {
                language: format!("Language {key}"),
                length: model.len(),
            });
        }
    }
    let models_desc = if cost_models.is_empty() {
        "none".to_string()
    } else {
        cost_models
            .iter()
            .map(|m| format!("{}={}", m.language, m.length))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let verbatim = format!(
        "Ok(ProtocolParam {{ protocol_version: {:?}, minfee_a: {:?}, minfee_b: {:?}, max_block_body_size: {:?}, max_transaction_size: {:?}, cost_models: [{}], fields: {} of 54 }})",
        pp.protocol_version,
        pp.minfee_a,
        pp.minfee_b,
        pp.max_block_body_size,
        pp.max_transaction_size,
        models_desc,
        fields_decoded
    );
    BeforePParams {
        protocol_version,
        fields_decoded,
        named_cost_models,
        unknown_cost_models,
        cost_models,
        verbatim,
    }
}

/// Describes the Before 12/10 protocol parameters result in plain counts beside Merged.
pub fn summarize_before_pparams_comparison(
    merged: &QueryOutcome<MergedPParams>,
    before: &QueryOutcome<BeforePParams>,
) -> String {
    let QueryOutcome::Ok { value: b } = before else {
        return "Query returned an error before decoding protocol parameters.".to_string();
    };
    let total = match merged {
        QueryOutcome::Ok { value: m } => m.fields_decoded,
        QueryOutcome::Error { .. } => 54,
    };
    if let QueryOutcome::Ok { value: m } = merged
        && b.fields_decoded == m.fields_decoded
        && b.cost_models == m.cost_models
    {
        return format!(
            "Reads all {total} parameters and the same cost models as Merged, with no difference."
        );
    }
    let dropped = total.saturating_sub(b.fields_decoded);
    let named_word = if b.named_cost_models == 1 {
        "cost model"
    } else {
        "cost models"
    };
    if b.unknown_cost_models > 0 {
        format!(
            "Reads {} of {} parameters, dropping {}, with {} named {} and {} unnamed.",
            b.fields_decoded,
            total,
            dropped,
            b.named_cost_models,
            named_word,
            b.unknown_cost_models
        )
    } else {
        format!(
            "Reads {} of {} parameters, dropping {}, with {} named {}.",
            b.fields_decoded, total, dropped, b.named_cost_models, named_word
        )
    }
}

/// Describes the Before 12/10 UTxO result in plain counts beside Merged.
pub fn summarize_before_utxo_comparison(
    merged: &QueryOutcome<Vec<ComparedOutput>>,
    before: &QueryOutcome<BeforeUtxo>,
) -> String {
    let QueryOutcome::Ok { value: b } = before else {
        return "Query returned an error on this transaction.".to_string();
    };
    let QueryOutcome::Ok { value: m_items } = merged else {
        let word = if b.returned == 1 { "output" } else { "outputs" };
        return format!("Returned {} {}.", b.returned, word);
    };
    let mut merged_node: Vec<&OutputSummary> = m_items
        .iter()
        .filter_map(|o| o.from_node.as_ref())
        .collect();
    merged_node.sort_by_key(|o| o.index);
    let mut before_node: Vec<&OutputSummary> = b.outputs.iter().collect();
    before_node.sort_by_key(|o| o.index);
    if merged_node == before_node {
        if b.returned == 0 {
            "Returns the same 0 unspent outputs as Merged, with no difference on this transaction."
                .to_string()
        } else {
            let word = if b.returned == 1 { "output" } else { "outputs" };
            format!(
                "Reads the same {} {} as Merged, with no difference on this transaction.",
                b.returned, word
            )
        }
    } else {
        format!(
            "Returns {} of {} unspent outputs, differing from Merged on this transaction.",
            b.returned,
            merged_node.len()
        )
    }
}

/// Extracts the last transaction with outputs from a decoded Praos block.
pub fn recent_tx_from_block(block_index: usize, block: &[u8]) -> Option<RecentTx> {
    let decoded = MultiEraBlock::decode(block).ok()?;
    let block_slot = decoded.slot();
    let tx = decoded
        .txs()
        .into_iter()
        .rev()
        .find(|tx| !tx.outputs().is_empty())?;
    let outputs = tx
        .outputs()
        .iter()
        .enumerate()
        .map(|(i, o)| output_from_block(o, i as u64))
        .collect();
    Some(RecentTx {
        source: format!("Praos block {block_index}"),
        block_slot,
        tx_hash: tx.hash().to_string(),
        outputs,
    })
}

/// Extracts a transaction with outputs from raw CBOR fetched inside a Leios endorser block.
pub fn recent_tx_from_eb_tx(slot: u64, eb_hash: &str, tx_cbor: &[u8]) -> Option<RecentTx> {
    let tx = pallas_traverse::MultiEraTx::decode(tx_cbor).ok()?;
    let outputs: Vec<OutputSummary> = tx
        .outputs()
        .iter()
        .enumerate()
        .map(|(i, o)| output_from_block(o, i as u64))
        .collect();
    if outputs.is_empty() {
        return None;
    }
    let short_hash = &eb_hash[..eb_hash.len().min(16)];
    Some(RecentTx {
        source: format!("Endorser block {short_hash}"),
        block_slot: slot,
        tx_hash: tx.hash().to_string(),
        outputs,
    })
}

/// Normalizes one transaction output read from a block.
fn output_from_block(output: &MultiEraOutput<'_>, index: u64) -> OutputSummary {
    let address = output
        .address()
        .map(|a| hex::encode(a.to_vec()))
        .unwrap_or_else(|_| "unreadable".to_string());
    let value = output.value();
    let lovelace = value.coin();
    let mut assets = Vec::new();
    for policy in value.assets() {
        let policy_hex = policy.policy().to_string();
        for asset in policy.assets() {
            let name_hex = hex::encode(asset.name());
            if let Some(qty) = asset.output_coin() {
                assets.push(format!("{policy_hex}.{name_hex}: {qty}"));
            }
        }
    }
    assets.sort();
    let datum = match output.datum() {
        None => "none".to_string(),
        Some(conway::DatumOption::Hash(h)) => format!("hash {h}"),
        Some(conway::DatumOption::Data(d)) => {
            format!("inline {} bytes", d.raw_cbor().len())
        }
    };
    let script_ref = match output.multi_era_script_ref() {
        None => "none".to_string(),
        Some(MultiEraScriptRef::Conway(s)) => match s.as_ref() {
            conway::ScriptRef::NativeScript(_) => "NativeScript".to_string(),
            conway::ScriptRef::PlutusV1Script(b) => format!("PlutusV1 ({} bytes)", b.0.len()),
            conway::ScriptRef::PlutusV2Script(b) => format!("PlutusV2 ({} bytes)", b.0.len()),
            conway::ScriptRef::PlutusV3Script(b) => format!("PlutusV3 ({} bytes)", b.0.len()),
        },
        Some(MultiEraScriptRef::Dijkstra(s)) => match s.as_ref() {
            dijkstra::ScriptRef::NativeScript(_) => "NativeScript".to_string(),
            dijkstra::ScriptRef::PlutusV1Script(b) => format!("PlutusV1 ({} bytes)", b.0.len()),
            dijkstra::ScriptRef::PlutusV2Script(b) => format!("PlutusV2 ({} bytes)", b.0.len()),
            dijkstra::ScriptRef::PlutusV3Script(b) => format!("PlutusV3 ({} bytes)", b.0.len()),
            dijkstra::ScriptRef::PlutusV4Script(b) => format!("PlutusV4 ({} bytes)", b.0.len()),
        },
        Some(_) => "other".to_string(),
    };
    OutputSummary {
        index,
        address,
        lovelace,
        assets,
        datum,
        script_ref,
    }
}

/// Normalizes one transaction output returned by merged `queries_v16::dijkstra::get_utxo_by_txin`.
fn output_from_merged(output: &merged_q::TransactionOutput, index: u64) -> OutputSummary {
    match output {
        merged_q::TransactionOutput::Legacy(o) => {
            let (lovelace, assets) = merged_value(&o.amount);
            let datum = o
                .datum_hash
                .map_or_else(|| "none".to_string(), |h| format!("hash {h}"));
            OutputSummary {
                index,
                address: hex::encode(&o.address[..]),
                lovelace,
                assets,
                datum,
                script_ref: "none".to_string(),
            }
        }
        merged_q::TransactionOutput::Current(o) => {
            let (lovelace, assets) = merged_value(&o.amount);
            let datum = match &o.inline_datum {
                None => "none".to_string(),
                Some(merged_q::DatumOption::Hash(h)) => format!("hash {h}"),
                Some(merged_q::DatumOption::Data(d)) => {
                    let len = minicbor::to_vec(&d.0).map(|b| b.len()).unwrap_or(0);
                    format!("inline {len} bytes")
                }
            };
            let script_ref = match &o.script_ref {
                None => "none".to_string(),
                Some(w) => match &w.0 {
                    merged_q::ScriptRef::NativeScript(_) => "NativeScript".to_string(),
                    merged_q::ScriptRef::PlutusV1Script(b) => {
                        format!("PlutusV1 ({} bytes)", b.0.len())
                    }
                    merged_q::ScriptRef::PlutusV2Script(b) => {
                        format!("PlutusV2 ({} bytes)", b.0.len())
                    }
                    merged_q::ScriptRef::PlutusV3Script(b) => {
                        format!("PlutusV3 ({} bytes)", b.0.len())
                    }
                    merged_q::ScriptRef::PlutusV4Script(b) => {
                        format!("PlutusV4 ({} bytes)", b.0.len())
                    }
                },
            };
            OutputSummary {
                index,
                address: hex::encode(&o.address[..]),
                lovelace,
                assets,
                datum,
                script_ref,
            }
        }
    }
}

/// Extracts lovelace and sorted multi-assets from a merged `queries_v16::Value`.
fn merged_value(value: &merged_q::Value) -> (u64, Vec<String>) {
    match value {
        merged_q::Value::Coin(c) => (u64::from(c), Vec::new()),
        merged_q::Value::Multiasset(c, ma) => {
            let mut assets = Vec::new();
            for (policy, names) in ma.iter() {
                for (name, qty) in names.iter() {
                    assets.push(format!(
                        "{policy}.{}: {}",
                        hex::encode(&name[..]),
                        u64::from(qty)
                    ));
                }
            }
            assets.sort();
            (u64::from(c), assets)
        }
    }
}

/// Normalizes one transaction output returned by Before 12/10 `queries_v16::get_utxo_by_txin`.
fn output_from_before(output: &base_q::TransactionOutput, index: u64) -> OutputSummary {
    match output {
        base_q::TransactionOutput::Legacy(o) => {
            let (lovelace, assets) = before_value(&o.amount);
            let datum = o
                .datum_hash
                .map_or_else(|| "none".to_string(), |h| format!("hash {h}"));
            OutputSummary {
                index,
                address: hex::encode(&o.address[..]),
                lovelace,
                assets,
                datum,
                script_ref: "none".to_string(),
            }
        }
        base_q::TransactionOutput::Current(o) => {
            let (lovelace, assets) = before_value(&o.amount);
            let datum = match &o.inline_datum {
                None => "none".to_string(),
                Some(base_q::DatumOption::Hash(h)) => format!("hash {h}"),
                Some(base_q::DatumOption::Data(d)) => {
                    let len = minicbor::to_vec(&d.0).map(|b| b.len()).unwrap_or(0);
                    format!("inline {len} bytes")
                }
            };
            let script_ref = match &o.script_ref {
                None => "none".to_string(),
                Some(w) => match &w.0 {
                    BaseScript::NativeScript(_) => "NativeScript".to_string(),
                    BaseScript::PlutusV1Script(b) => format!("PlutusV1 ({} bytes)", b.0.len()),
                    BaseScript::PlutusV2Script(b) => format!("PlutusV2 ({} bytes)", b.0.len()),
                    BaseScript::PlutusV3Script(b) => format!("PlutusV3 ({} bytes)", b.0.len()),
                },
            };
            OutputSummary {
                index,
                address: hex::encode(&o.address[..]),
                lovelace,
                assets,
                datum,
                script_ref,
            }
        }
    }
}

/// Extracts lovelace and sorted multi-assets from a Before 12/10 `queries_v16::Value`.
fn before_value(value: &base_q::Value) -> (u64, Vec<String>) {
    match value {
        base_q::Value::Coin(c) => (u64::from(c), Vec::new()),
        base_q::Value::Multiasset(c, ma) => {
            let mut assets = Vec::new();
            for (policy, names) in ma.iter() {
                for (name, qty) in names.iter() {
                    assets.push(format!(
                        "{policy}.{}: {}",
                        hex::encode(&name[..]),
                        u64::from(qty)
                    ));
                }
            }
            assets.sort();
            (u64::from(c), assets)
        }
    }
}

/// Compares outputs read from a block against outputs returned by `get_utxo_by_txin`.
pub fn compare_outputs(
    from_block: &[OutputSummary],
    from_node: &[(u64, OutputSummary)],
) -> Vec<ComparedOutput> {
    from_block
        .iter()
        .map(|block_out| {
            let found = from_node
                .iter()
                .find(|(idx, _)| *idx == block_out.index)
                .map(|(_, o)| o.clone());
            let status = match &found {
                None => OutputStatus::Spent,
                Some(node_out) if node_out == block_out => OutputStatus::Same,
                Some(_) => OutputStatus::Differs,
            };
            ComparedOutput {
                index: block_out.index,
                status,
                from_block: block_out.clone(),
                from_node: found,
            }
        })
        .collect()
}

/// Polls the configured local node socket every minute, reconnecting on any failure.
pub async fn poll_node(
    socket: String,
    magic: u64,
    followed: Shared,
    leios: SharedLeios,
    shared_node: SharedNode,
    changed: watch::Sender<()>,
) {
    loop {
        let mut candidates = Vec::new();
        if let Some(tx) = followed.lock().unwrap().chain.latest_transaction() {
            candidates.push(tx);
        }
        {
            let guard = leios.lock().unwrap();
            for tx in guard.recent_txs.iter().rev() {
                candidates.push(tx.clone());
            }
        }
        let snapshot = poll_once(&socket, magic, candidates).await;
        let has_unspent = snapshot
            .utxo
            .as_ref()
            .and_then(|u| match &u.merged {
                QueryOutcome::Ok { value } => Some(
                    value
                        .iter()
                        .any(|o| matches!(o.status, OutputStatus::Same | OutputStatus::Differs)),
                ),
                QueryOutcome::Error { .. } => None,
            })
            .unwrap_or(false);
        let healthy = snapshot.error.is_none() && has_unspent;
        if let Some(err) = &snapshot.error {
            eprintln!("NODE error={err}");
        }
        *shared_node.lock().unwrap() = NodeState::Connected(Box::new(snapshot));
        changed.send_replace(());
        tokio::time::sleep(if healthy {
            POLL_INTERVAL
        } else {
            RETRY_INTERVAL
        })
        .await;
    }
}

/// Runs one local state query round with merged pallas and pallas before 12/10.
async fn poll_once(socket: &str, magic: u64, candidates: Vec<RecentTx>) -> NodeSnapshot {
    let checked_at_ms = Some(now_ms());
    let (era, merged_pparams, picked_tx, merged_utxo, merged_err) =
        query_merged(socket, magic, &candidates).await;
    let (before_pparams, before_utxo) = match era {
        Some(e) => query_before(socket, magic, e, picked_tx.as_ref()).await,
        None => {
            let msg = merged_err
                .clone()
                .unwrap_or_else(|| "could not determine current era".to_string());
            (
                QueryOutcome::Error {
                    message: msg.clone(),
                },
                picked_tx
                    .as_ref()
                    .map(|_| QueryOutcome::Error { message: msg }),
            )
        }
    };
    let before_pparams_summary =
        summarize_before_pparams_comparison(&merged_pparams, &before_pparams);
    let pparams = Some(PParamsComparison {
        merged: merged_pparams,
        before: before_pparams,
        before_summary: before_pparams_summary,
    });
    let utxo = match (picked_tx, merged_utxo, before_utxo) {
        (Some(tx), Some(merged), Some(before)) => {
            let before_summary = summarize_before_utxo_comparison(&merged, &before);
            Some(UtxoComparison {
                source: tx.source,
                block_slot: tx.block_slot,
                tx_hash: tx.tx_hash,
                merged,
                before,
                before_summary,
            })
        }
        _ => None,
    };
    NodeSnapshot {
        checked_at_ms,
        era,
        error: merged_err.map(|e| redact_socket(socket, &e)),
        pparams,
        utxo,
    }
}

/// Queries protocol parameters and optionally UTxOs using merged pallas (`36bd77d15`).
async fn query_merged(
    socket: &str,
    magic: u64,
    candidates: &[RecentTx],
) -> (
    Option<u16>,
    QueryOutcome<MergedPParams>,
    Option<RecentTx>,
    Option<QueryOutcome<Vec<ComparedOutput>>>,
    Option<String>,
) {
    let fallback_tx = candidates.first().cloned();
    let connect = tokio::time::timeout(QUERY_TIMEOUT, NodeClient::connect(socket, magic)).await;
    let mut client = match connect {
        Ok(Ok(c)) => c,
        Ok(Err(e)) => {
            let msg = redact_socket(socket, &format!("connect: {e}"));
            return (
                None,
                QueryOutcome::Error {
                    message: msg.clone(),
                },
                fallback_tx.clone(),
                fallback_tx.map(|_| QueryOutcome::Error {
                    message: msg.clone(),
                }),
                Some(msg),
            );
        }
        Err(_) => {
            let msg = "connect timed out".to_string();
            return (
                None,
                QueryOutcome::Error {
                    message: msg.clone(),
                },
                fallback_tx.clone(),
                fallback_tx.map(|_| QueryOutcome::Error {
                    message: msg.clone(),
                }),
                Some(msg),
            );
        }
    };

    let acq = tokio::time::timeout(QUERY_TIMEOUT, client.statequery().acquire(None)).await;
    if let Err(msg) = flatten_timeout(acq, "acquire") {
        client.abort().await;
        return (
            None,
            QueryOutcome::Error {
                message: msg.clone(),
            },
            fallback_tx.clone(),
            fallback_tx.map(|_| QueryOutcome::Error {
                message: msg.clone(),
            }),
            Some(msg),
        );
    }

    let era_res = tokio::time::timeout(
        QUERY_TIMEOUT,
        merged_v16::get_current_era(client.statequery()),
    )
    .await;
    let era = match flatten_timeout(era_res, "get_current_era") {
        Ok(e) => e,
        Err(msg) => {
            client.abort().await;
            return (
                None,
                QueryOutcome::Error {
                    message: msg.clone(),
                },
                fallback_tx.clone(),
                fallback_tx.map(|_| QueryOutcome::Error {
                    message: msg.clone(),
                }),
                Some(msg),
            );
        }
    };

    let pp_res = tokio::time::timeout(
        QUERY_TIMEOUT,
        merged_q::get_current_pparams(client.statequery(), era),
    )
    .await;
    let merged_pparams = match flatten_timeout(pp_res, "get_current_pparams") {
        Ok(pp) => QueryOutcome::Ok {
            value: summarize_merged_pparams(&pp),
        },
        Err(message) => QueryOutcome::Error { message },
    };

    let mut picked_tx = None;
    let mut merged_utxo = None;
    for tx in candidates.iter().take(12) {
        let outcome = match build_merged_txins(tx) {
            Err(message) => QueryOutcome::Error { message },
            Ok(txins) => {
                let res = tokio::time::timeout(
                    QUERY_TIMEOUT,
                    merged_q::get_utxo_by_txin(client.statequery(), era, txins),
                )
                .await;
                match flatten_timeout(res, "get_utxo_by_txin") {
                    Ok(pairs) => {
                        let node_outputs: Vec<(u64, OutputSummary)> = pairs
                            .iter()
                            .map(|(utxo, out)| {
                                let idx = u64::from(&utxo.index);
                                (idx, output_from_merged(out, idx))
                            })
                            .collect();
                        QueryOutcome::Ok {
                            value: compare_outputs(&tx.outputs, &node_outputs),
                        }
                    }
                    Err(message) => QueryOutcome::Error { message },
                }
            }
        };
        let found_unspent = matches!(
            &outcome,
            QueryOutcome::Ok { value }
                if value.iter().any(|o| matches!(o.status, OutputStatus::Same | OutputStatus::Differs))
        );
        if found_unspent || picked_tx.is_none() {
            picked_tx = Some(tx.clone());
            merged_utxo = Some(outcome);
            if found_unspent {
                break;
            }
        }
    }

    let _ = tokio::time::timeout(QUERY_TIMEOUT, client.statequery().send_release()).await;
    client.abort().await;

    (Some(era), merged_pparams, picked_tx, merged_utxo, None)
}

/// Queries protocol parameters and optionally UTxOs using pallas before 12/10 (`1cc2fe8ba`).
async fn query_before(
    socket: &str,
    magic: u64,
    era: u16,
    recent: Option<&RecentTx>,
) -> (
    QueryOutcome<BeforePParams>,
    Option<QueryOutcome<BeforeUtxo>>,
) {
    let connect = tokio::time::timeout(QUERY_TIMEOUT, BaseNodeClient::connect(socket, magic)).await;
    let mut client = match connect {
        Ok(Ok(c)) => c,
        Ok(Err(e)) => {
            let msg = redact_socket(socket, &format!("connect: {e}"));
            return (
                QueryOutcome::Error {
                    message: msg.clone(),
                },
                recent.map(|_| QueryOutcome::Error { message: msg }),
            );
        }
        Err(_) => {
            let msg = "connect timed out".to_string();
            return (
                QueryOutcome::Error {
                    message: msg.clone(),
                },
                recent.map(|_| QueryOutcome::Error { message: msg }),
            );
        }
    };

    let acq = tokio::time::timeout(QUERY_TIMEOUT, client.statequery().acquire(None)).await;
    if let Err(msg) = flatten_timeout(acq, "acquire") {
        client.abort().await;
        return (
            QueryOutcome::Error {
                message: msg.clone(),
            },
            recent.map(|_| QueryOutcome::Error { message: msg }),
        );
    }

    let pp_res = tokio::time::timeout(
        QUERY_TIMEOUT,
        base_q::get_current_pparams(client.statequery(), era),
    )
    .await;
    let before_pparams = match flatten_timeout(pp_res, "get_current_pparams") {
        Ok(pp) => QueryOutcome::Ok {
            value: summarize_before_pparams(&pp),
        },
        Err(message) => QueryOutcome::Error { message },
    };

    let before_utxo = match recent {
        None => None,
        Some(tx) => {
            let outcome = match build_before_txins(tx) {
                Err(message) => QueryOutcome::Error { message },
                Ok(txins) => {
                    let res = tokio::time::timeout(
                        QUERY_TIMEOUT,
                        base_q::get_utxo_by_txin(client.statequery(), era, txins),
                    )
                    .await;
                    match flatten_timeout(res, "get_utxo_by_txin") {
                        Ok(pairs) => {
                            let outputs: Vec<OutputSummary> = pairs
                                .iter()
                                .map(|(utxo, out)| {
                                    let idx = u64::from(&utxo.index);
                                    output_from_before(out, idx)
                                })
                                .collect();
                            let verbatim = format!(
                                "Ok({} UTxOs returned: {})",
                                outputs.len(),
                                outputs
                                    .iter()
                                    .map(|o| format!(
                                        "#{}: {} lovelace, datum {}, script {}",
                                        o.index, o.lovelace, o.datum, o.script_ref
                                    ))
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            );
                            QueryOutcome::Ok {
                                value: BeforeUtxo {
                                    returned: outputs.len(),
                                    outputs,
                                    verbatim,
                                },
                            }
                        }
                        Err(message) => QueryOutcome::Error { message },
                    }
                }
            };
            Some(outcome)
        }
    };

    let _ = tokio::time::timeout(QUERY_TIMEOUT, client.statequery().send_release()).await;
    client.abort().await;

    (before_pparams, before_utxo)
}

/// Builds the merged `TxIns` set for every output of `tx`.
fn build_merged_txins(tx: &RecentTx) -> Result<merged_v16::TxIns, String> {
    let bytes: [u8; 32] = hex::decode(&tx.tx_hash)
        .map_err(|e| format!("tx hash hex: {e}"))?
        .try_into()
        .map_err(|_| "tx hash is not 32 bytes".to_string())?;
    let hash = pallas_crypto::hash::Hash::<32>::from(bytes);
    let mut set = BTreeSet::new();
    for out in &tx.outputs {
        set.insert(merged_v16::TransactionInput {
            transaction_id: hash,
            index: out.index,
        });
    }
    Ok(set)
}

/// Builds the Before 12/10 `TxIns` set for every output of `tx`.
fn build_before_txins(tx: &RecentTx) -> Result<base_q::TxIns, String> {
    let bytes: [u8; 32] = hex::decode(&tx.tx_hash)
        .map_err(|e| format!("tx hash hex: {e}"))?
        .try_into()
        .map_err(|_| "tx hash is not 32 bytes".to_string())?;
    let hash = base_pallas_crypto::hash::Hash::<32>::from(bytes);
    let mut set = BTreeSet::new();
    for out in &tx.outputs {
        set.insert(base_q::TransactionInput {
            transaction_id: hash,
            index: out.index,
        });
    }
    Ok(set)
}

/// Replaces the configured local socket path in an error string so it never appears in `/state` or on the page.
fn redact_socket(socket: &str, message: &str) -> String {
    if socket.is_empty() {
        message.to_string()
    } else {
        message.replace(socket, "local node socket")
    }
}

/// Flattens a timeout wrapped result into a plain error string.
fn flatten_timeout<T, E: std::fmt::Display>(
    res: Result<Result<T, E>, tokio::time::error::Elapsed>,
    label: &str,
) -> Result<T, String> {
    match res {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(e)) => Err(format!("{label}: {e}")),
        Err(_) => Err(format!("{label}: timed out")),
    }
}

/// Milliseconds since the Unix epoch.
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::judge::tests::fixtures;
    use pallas_codec::minicbor;

    const PPARAMS_FIXTURE: &[u8] = include_bytes!("../fixtures/get-current-pparams.cbor");

    fn out(index: u64, lovelace: u64) -> OutputSummary {
        OutputSummary {
            index,
            address: "60aa".to_string(),
            lovelace,
            assets: Vec::new(),
            datum: "none".to_string(),
            script_ref: "none".to_string(),
        }
    }

    #[test]
    fn parse_args_reads_defaults_positionals_and_node_socket_flag() {
        let def = parse_args(&[]).unwrap();
        assert_eq!(def.relay, DEFAULT_RELAY);
        assert_eq!(def.magic, DEFAULT_MAGIC);
        assert_eq!(def.listen, DEFAULT_LISTEN);
        assert_eq!(def.node_socket, None);

        let args: Vec<String> = [
            "relay:3001",
            "164",
            "127.0.0.1:8165",
            "--node-socket",
            "/tmp/node.socket",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        let cfg = parse_args(&args).unwrap();
        assert_eq!(cfg.relay, "relay:3001");
        assert_eq!(cfg.listen, "127.0.0.1:8165");
        assert_eq!(cfg.node_socket.as_deref(), Some("/tmp/node.socket"));

        let eq_args = vec![
            "--node-socket=/tmp/eq.socket".to_string(),
            "--from-origin".to_string(),
        ];
        let eq_cfg = parse_args(&eq_args).unwrap();
        assert_eq!(eq_cfg.node_socket.as_deref(), Some("/tmp/eq.socket"));
        assert!(eq_cfg.from_origin);
        assert!(!def.from_origin);

        assert!(parse_args(&["--node-socket".to_string()]).is_err());
        assert!(parse_args(&["--unknown".to_string()]).is_err());
    }

    #[test]
    fn compare_outputs_marks_same_differs_and_spent() {
        let block = vec![out(0, 2_000_000), out(1, 5_000_000), out(2, 1_500_000)];
        let node = vec![(0, out(0, 2_000_000)), (1, out(1, 4_999_999))];
        let compared = compare_outputs(&block, &node);
        assert_eq!(compared.len(), 3);
        assert_eq!(compared[0].status, OutputStatus::Same);
        assert_eq!(compared[1].status, OutputStatus::Differs);
        assert_eq!(compared[2].status, OutputStatus::Spent);
        assert_eq!(compared[2].from_node, None);
    }

    #[test]
    fn merged_pparams_reads_version_builder_values_and_plutus_v4_cost_model() {
        let pp: merged_q::ProtocolParam = minicbor::decode(PPARAMS_FIXTURE).unwrap();
        let summary = summarize_merged_pparams(&pp);
        assert_eq!(summary.protocol_version, "12.0");
        assert_eq!(summary.fields_decoded, 54);
        assert!(summary.values.len() >= 8);
        assert!(
            summary
                .cost_models
                .iter()
                .any(|m| m.language == "Plutus V4" && m.length > 0),
            "{:?}",
            summary.cost_models
        );
    }

    #[test]
    fn before_pparams_decodes_fixture_without_plutus_v4_or_dijkstra_fields() {
        let pp: base_q::ProtocolParam = minicbor::decode(PPARAMS_FIXTURE).unwrap();
        let summary = summarize_before_pparams(&pp);
        assert_eq!(summary.fields_decoded, 31);
        assert!(
            !summary
                .cost_models
                .iter()
                .any(|m| m.language == "Plutus V4")
        );
        assert!(!summary.verbatim.is_empty());
    }

    #[test]
    fn recent_tx_reads_outputs_from_a_fixture_block() {
        let found = fixtures()
            .into_iter()
            .enumerate()
            .rev()
            .find_map(|(i, (bytes, _, _))| recent_tx_from_block(i, &bytes))
            .expect("fixtures hold at least one transaction with outputs");
        assert!(!found.outputs.is_empty());
        assert_eq!(found.tx_hash.len(), 64);
    }

    #[test]
    fn node_state_json_omits_socket_path() {
        let state = NodeState::configured();
        let json = serde_json::to_value(&state).unwrap();
        assert!(json.get("socket").is_none(), "{json}");
        let raw = serde_json::to_string(&state).unwrap();
        assert!(!raw.contains("/tmp/"), "{raw}");
        assert_eq!(
            redact_socket("/tmp/secret.socket", "connect /tmp/secret.socket: refused"),
            "connect local node socket: refused"
        );
    }

    #[test]
    fn before_pparams_summary_states_live_counts_and_notices_equal_answers() {
        let merged_pp: merged_q::ProtocolParam = minicbor::decode(PPARAMS_FIXTURE).unwrap();
        let before_pp: base_q::ProtocolParam = minicbor::decode(PPARAMS_FIXTURE).unwrap();
        let merged = QueryOutcome::Ok {
            value: summarize_merged_pparams(&merged_pp),
        };
        let before = QueryOutcome::Ok {
            value: summarize_before_pparams(&before_pp),
        };
        let summary = summarize_before_pparams_comparison(&merged, &before);
        assert!(summary.contains("31 of 54"), "{summary}");
        assert!(summary.contains("23"), "{summary}");
        assert!(summary.contains("3 named"), "{summary}");
        assert!(summary.contains("1 unnamed"), "{summary}");
        assert!(!summary.contains("Ok("), "{summary}");

        let same_before = QueryOutcome::Ok {
            value: BeforePParams {
                protocol_version: Some("12.0".to_string()),
                fields_decoded: 54,
                named_cost_models: 4,
                unknown_cost_models: 0,
                cost_models: match &merged {
                    QueryOutcome::Ok { value } => value.cost_models.clone(),
                    QueryOutcome::Error { .. } => unreachable!(),
                },
                verbatim: "raw".to_string(),
            },
        };
        let same_summary = summarize_before_pparams_comparison(&merged, &same_before);
        assert!(same_summary.contains("no difference"), "{same_summary}");
    }

    #[test]
    fn before_utxo_summary_claims_no_difference_when_outputs_match_merged() {
        let block = vec![out(0, 2_000_000), out(1, 5_000_000)];
        let node = vec![(0, out(0, 2_000_000))];
        let merged = QueryOutcome::Ok {
            value: compare_outputs(&block, &node),
        };
        let same_before = QueryOutcome::Ok {
            value: BeforeUtxo {
                returned: 1,
                outputs: vec![out(0, 2_000_000)],
                verbatim: "Ok(1 UTxOs returned)".to_string(),
            },
        };
        let same_summary = summarize_before_utxo_comparison(&merged, &same_before);
        assert!(same_summary.contains("same 1 output"), "{same_summary}");
        assert!(same_summary.contains("no difference"), "{same_summary}");
        assert!(!same_summary.contains("Ok("), "{same_summary}");

        let diff_before = QueryOutcome::Ok {
            value: BeforeUtxo {
                returned: 1,
                outputs: vec![out(0, 1_999_999)],
                verbatim: "Ok(1 UTxOs returned)".to_string(),
            },
        };
        let diff_summary = summarize_before_utxo_comparison(&merged, &diff_before);
        assert!(diff_summary.contains("differing"), "{diff_summary}");

        let err_before: QueryOutcome<BeforeUtxo> = QueryOutcome::Error {
            message: "decode failed".to_string(),
        };
        let err_summary = summarize_before_utxo_comparison(&merged, &err_before);
        assert!(err_summary.contains("error"), "{err_summary}");
    }
}
