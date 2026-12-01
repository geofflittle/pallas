//! Compares a u5c transaction with the view `cardano-cli debug transaction view --output-json` prints of the same transaction.

use serde_json::{Map, Value, json};

use super::values::Token;

/// The view keys this comparison renders from u5c.
pub const COMPARED: [&str; 16] = [
    "inputs",
    "outputs",
    "collateral inputs",
    "return collateral",
    "fee",
    "validity range",
    "metadata",
    "auxiliary scripts",
    "withdrawals",
    "mint",
    "certificates",
    "governance actions",
    "voters",
    "redeemers",
    "currentTreasuryValue",
    "treasuryDonation",
];

/// The view keys this comparison leaves unjudged, each beside the reason.
pub const UNJUDGED: [(&str, &str); 7] = [
    (
        "era",
        "the era of the block, which u5c holds outside the transaction",
    ),
    (
        "total collateral",
        "body key 17, which the coverage check compares with the block bytes",
    ),
    (
        "reference inputs",
        "body key 18, which the coverage check counts",
    ),
    (
        "required signers (payment key hashes needed for scripts)",
        "body key 14, which the guards value report judges",
    ),
    (
        "witnesses",
        "the key witnesses, outside the transaction body",
    ),
    (
        "scripts",
        "the witness scripts, outside the transaction body",
    ),
    ("datums", "the witness datums, outside the transaction body"),
];

/// One compared view key, its value as the node printed it, and the same key rendered from u5c.
#[derive(Clone, Debug, PartialEq)]
pub struct Comparison {
    pub key: &'static str,
    pub node: Value,
    pub u5c: Value,
}

impl Comparison {
    /// Tells whether the node and u5c values are equal.
    pub fn agrees(&self) -> bool {
        self.node == self.u5c
    }
}

/// The compared keys a schema holds, which are those its list of unheld keys leaves out.
fn held_keys(unheld: &[(&str, &str)]) -> Vec<&'static str> {
    COMPARED
        .into_iter()
        .filter(|key| !unheld.iter().any(|(k, _)| k == key))
        .collect()
}

/// Each compared key a schema holds beside the node's value, reduced by `held` to what the schema can hold, and the value `render` gives it, panicking on a view key neither list names.
fn compare_with(
    view: &Value,
    unheld: &[(&str, &str)],
    held: fn(&str, Value) -> Value,
    render: impl Fn(&str) -> Value,
) -> Vec<Comparison> {
    let view = view.as_object().expect("a view is a JSON object");
    for key in view.keys() {
        assert!(
            COMPARED.contains(&key.as_str()) || UNJUDGED.iter().any(|(k, _)| k == key),
            "the view key {key} is in neither the compared nor the unjudged list"
        );
    }
    held_keys(unheld)
        .into_iter()
        .map(|key| {
            let node = view
                .get(key)
                .unwrap_or_else(|| panic!("the view lacks the key {key}"));
            Comparison {
                key,
                node: floats(&held(key, node_value(key, node))),
                u5c: render(key),
            }
        })
        .collect()
}

/// The view names of the parameters the `PParams` message of the schemas before v1 holds.
const BEFORE_V1_PARAMETERS: [&str; 30] = [
    "txFeePerByte",
    "txFeeFixed",
    "maxBlockBodySize",
    "maxTxSize",
    "maxBlockHeaderSize",
    "stakeAddressDeposit",
    "stakePoolDeposit",
    "poolRetireMaxEpoch",
    "stakePoolTargetNum",
    "poolPledgeInfluence",
    "monetaryExpansion",
    "treasuryCut",
    "minPoolCost",
    "utxoCostPerByte",
    "costModels",
    "executionUnitPrices",
    "maxTxExecutionUnits",
    "maxBlockExecutionUnits",
    "maxValueSize",
    "collateralPercentage",
    "maxCollateralInputs",
    "poolVotingThresholds",
    "dRepVotingThresholds",
    "committeeMinSize",
    "committeeMaxTermLength",
    "govActionLifetime",
    "govActionDeposit",
    "dRepDeposit",
    "dRepActivity",
    "minFeeRefScriptCostPerByte",
];

/// The parameters of a view's parameter change that the schemas before v1 hold.
fn before_v1_parameters(parameters: Map<String, Value>) -> Map<String, Value> {
    parameters
        .into_iter()
        .filter(|(name, _)| BEFORE_V1_PARAMETERS.contains(&name.as_str()))
        .collect()
}

/// The node's value for one key reduced to what the schemas before v1 hold, which lack a pool BLS key and every parameter after the DRep inactivity period.
fn before_v1_value(key: &str, mut value: Value) -> Value {
    match key {
        "certificates" => {
            for c in value.as_array_mut().into_iter().flatten() {
                if let Some(p) = c.pointer_mut("/Pool registration/pool params/blsKey") {
                    *p = Value::Null;
                }
            }
        }
        "governance actions" => {
            for p in value.as_array_mut().into_iter().flatten() {
                let action = &mut p["governance action"];
                if action["tag"] == "ParameterChange" {
                    let parameters = &mut action["contents"][1];
                    *parameters = match parameters.take() {
                        Value::Object(m) => Value::Object(before_v1_parameters(m)),
                        other => panic!("the view parameters are {other}"),
                    };
                }
            }
        }
        _ => {}
    }
    value
}

/// The parameters of a parameter change proposal the view prints, panicking on a form other than a map.
fn node_parameters(p: &Value) -> Map<String, Value> {
    match floats(&p["governance action"]["contents"][1]) {
        Value::Object(m) => m,
        other => panic!("the view parameters are {other}"),
    }
}

/// The node's value for one key, reduced to what u5c can hold where the view prints more.
fn node_value(key: &str, value: &Value) -> Value {
    match key {
        "redeemers" => sorted(
            value
                .as_array()
                .expect("the view redeemers are a list")
                .iter()
                .map(|r| {
                    let purpose = r["purpose"].as_object().expect("a redeemer purpose object");
                    let (kind, target) = purpose.iter().next().expect("a redeemer purpose");
                    let target = match kind.as_str() {
                        "spending script witnessed input"
                        | "minting currency with policy id"
                        | "withdrawing reward from script address" => target.clone(),
                        "validating certificate with script credentials" => {
                            target["credential"].clone()
                        }
                        "submitting a proposal following proposal policy" => {
                            target["deposit"].clone()
                        }
                        other => panic!("no u5c form for the redeemer purpose {other}"),
                    };
                    json!({"purpose": {kind.as_str(): target}, "redeemer": r["redeemer"]})
                })
                .collect(),
        ),
        "inputs" | "collateral inputs" => sorted(
            value
                .as_array()
                .unwrap_or_else(|| panic!("the view {key} are a list"))
                .clone(),
        ),
        "outputs" => Value::Array(
            value
                .as_array()
                .expect("the view outputs are a list")
                .iter()
                .map(node_output)
                .collect(),
        ),
        "return collateral" => node_output(value),
        "auxiliary scripts" => match value {
            Value::Null => Value::Null,
            Value::String(shown) => node_scripts(shown),
            other => panic!("the view auxiliary scripts are {other}"),
        },
        _ => value.clone(),
    }
}

/// A view value with each number written with a fraction or an exponent read as the nearest f64.
fn floats(value: &Value) -> Value {
    match value {
        Value::Number(n) if n.to_string().contains(['.', 'e', 'E']) => {
            json!(n.as_f64().expect("a number"))
        }
        Value::Array(items) => Value::Array(items.iter().map(floats).collect()),
        Value::Object(fields) => {
            Value::Object(fields.iter().map(|(k, v)| (k.clone(), floats(v))).collect())
        }
        other => other.clone(),
    }
}

/// The native script key hashes and the versioned Plutus scripts the Haskell show of the auxiliary scripts names.
fn node_scripts(shown: &str) -> Value {
    let mut keys = Vec::new();
    for part in shown.split("unKeyHash = \"").skip(1) {
        keys.push(part.split('"').next().expect("a key hash").to_owned());
    }
    let mut plutus = Vec::new();
    for part in shown.split("(PlutusV").skip(1) {
        let (version, rest) = part.split_once(',').expect("a Plutus version");
        let list = rest.split(')').next().expect("a Plutus script list");
        for (i, s) in list.split('"').enumerate() {
            if i % 2 == 1 {
                plutus.push(json!([version.parse::<u64>().expect("a version"), s]));
            }
        }
    }
    assert!(
        !keys.is_empty() || !plutus.is_empty(),
        "no script read from the view auxiliary scripts {shown}"
    );
    script_summary(keys, plutus)
}

fn script_summary(mut keys: Vec<String>, plutus: Vec<Value>) -> Value {
    keys.sort();
    json!({"native key hashes": keys, "plutus": sorted(plutus)})
}

fn sorted(mut values: Vec<Value>) -> Value {
    values.sort_by_key(|v| v.to_string());
    Value::Array(values)
}

fn network(reward_account: &[u8]) -> &'static str {
    match reward_account[0] & 0x0f {
        0 => "Testnet",
        1 => "Mainnet",
        other => panic!("the network id {other}"),
    }
}

/// An asset name as the view prints it, in hex and then in ASCII.
fn asset_name(name: &[u8]) -> String {
    let ascii: String = name.iter().map(|b| *b as char).collect();
    format!("asset {} ({ascii})", hex::encode(name))
}

/// The detailed schema JSON of the datum whose preorder tokens follow, panicking on a form no view shows.
fn data(tokens: &mut std::slice::Iter<Token>) -> Value {
    match tokens.next().expect("a datum token") {
        Token::Array(n) => json!({"list": (0..*n).map(|_| data(tokens)).collect::<Vec<_>>()}),
        Token::Integer { negative, n } => json!({"int": number(&signed(*negative, n).to_string())}),
        other => panic!("no view form seen for the datum token {other:?}"),
    }
}

/// The JSON number whose text is the decimal integer `text`.
fn number(text: &str) -> Value {
    Value::Number(text.parse().expect("a decimal integer"))
}

/// A view datum with each number written as its decimal integer, panicking on a number with a fraction.
fn exact(value: &Value) -> Value {
    match value {
        Value::Number(n) => {
            let text = n.to_string();
            let (mantissa, exponent) = text.split_once(['e', 'E']).unwrap_or((&text, "0"));
            let exponent: usize = exponent
                .trim_start_matches('+')
                .parse()
                .unwrap_or_else(|_| panic!("the datum number {text} has a negative exponent"));
            let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
            let fraction = fraction.trim_end_matches('0');
            let zeros = exponent
                .checked_sub(fraction.len())
                .unwrap_or_else(|| panic!("the datum number {text} is not an integer"));
            let digits = format!("{whole}{fraction}{}", "0".repeat(zeros));
            let v: i128 = digits.parse().expect("an integer within i128");
            number(&v.to_string())
        }
        Value::Array(items) => Value::Array(items.iter().map(exact).collect()),
        Value::Object(fields) => {
            Value::Object(fields.iter().map(|(k, v)| (k.clone(), exact(v))).collect())
        }
        other => other.clone(),
    }
}

/// An output of the view with its datum numbers written as decimal integers.
fn node_output(o: &Value) -> Value {
    let mut o = o.clone();
    if let Some(d) = o.get_mut("datum") {
        *d = exact(d);
    }
    o
}

fn account(reward_account: &[u8]) -> Value {
    let hash = hex::encode(&reward_account[1..]);
    let credential = if reward_account[0] & 0x10 != 0 {
        json!({"scriptHash": hash})
    } else {
        json!({"keyHash": hash})
    };
    json!({"credential": credential, "network": network(reward_account)})
}

fn guardrail(hash: &[u8]) -> Value {
    match hash {
        [] => Value::Null,
        hash => json!(hex::encode(hash)),
    }
}

/// A ratio as the view prints it, a decimal when its lowest terms have a denominator of only twos and fives and a fraction otherwise.
fn ratio_parts(n: u64, d: u64) -> Value {
    let (mut a, mut b) = (n, d);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    let (n, d) = (n / a, d / a);
    assert!(d > 1, "no view form seen for the whole ratio {n}/{d}");
    let mut rest = d;
    for p in [2, 5] {
        while rest % p == 0 {
            rest /= p;
        }
    }
    if rest == 1 {
        json!(n as f64 / d as f64)
    } else {
        json!({"denominator": d, "numerator": n})
    }
}

/// The view names of the pool voting thresholds, in the order of the CDDL rule `pool_voting_thresholds`.
const POOL_THRESHOLDS: [&str; 5] = [
    "motionNoConfidence",
    "committeeNormal",
    "committeeNoConfidence",
    "hardForkInitiation",
    "ppSecurityGroup",
];

/// The view names of the DRep voting thresholds, in the order of the CDDL rule `drep_voting_thresholds`.
const DREP_THRESHOLDS: [&str; 10] = [
    "motionNoConfidence",
    "committeeNormal",
    "committeeNoConfidence",
    "updateToConstitution",
    "hardForkInitiation",
    "ppNetworkGroup",
    "ppEconomicGroup",
    "ppTechnicalGroup",
    "ppGovGroup",
    "treasuryWithdrawal",
];

fn at<T>(items: &[T], i: usize) -> &T {
    items
        .get(i)
        .unwrap_or_else(|| panic!("no item at the redeemer index {i}"))
}

/// The Haskell show of the datum whose preorder tokens follow.
fn shown(tokens: &mut std::slice::Iter<Token>) -> String {
    match tokens.next().expect("a datum token").clone() {
        Token::Constr {
            tag,
            any_constructor,
            fields,
        } => {
            let index = match tag {
                121..=127 => tag - 121,
                1280..=1400 => tag - 1280 + 7,
                102 => any_constructor,
                other => panic!("the constructor tag {other}"),
            };
            format!("Constr {index} [{}]", items(tokens, fields, shown))
        }
        Token::Map(n) => format!(
            "Map [{}]",
            items(tokens, n, |t| format!("({},{})", shown(t), shown(t)))
        ),
        Token::Array(n) => format!("List [{}]", items(tokens, n, shown)),
        Token::Integer { negative, n } => match signed(negative, &n) {
            v if v < 0 => format!("I ({v})"),
            v => format!("I {v}"),
        },
        other => panic!("no view form seen for the datum token {other:?}"),
    }
}

/// The value of a datum integer token, panicking beyond `i128`.
fn signed(negative: bool, n: &[u8]) -> i128 {
    assert!(n.len() < 16, "an integer beyond i128");
    let v = n.iter().fold(0i128, |acc, b| (acc << 8) | i128::from(*b));
    if negative { -1 - v } else { v }
}

fn items(
    tokens: &mut std::slice::Iter<Token>,
    n: usize,
    item: impl Fn(&mut std::slice::Iter<Token>) -> String,
) -> String {
    (0..n).map(|_| item(tokens)).collect::<Vec<_>>().join(",")
}

/// Defines the rendering of a transaction of the schema the caller names `u5c`, over the schema specific functions the caller defines.
macro_rules! renderer {
    () => {
        /// Each compared key of a node view beside its rendering from the u5c transaction, panicking on a view key neither list names.
        pub fn compare(view: &Value, tx: &u5c::Tx) -> Vec<Comparison> {
            compare_with(view, &UNHELD, held, |key| render(key, tx))
        }

        /// The value a u5c transaction that holds no field renders for each compared key the schema holds.
        pub fn empty() -> Vec<Comparison> {
            let tx = blank();
            held_keys(&UNHELD)
                .into_iter()
                .map(|key| Comparison {
                    key,
                    node: Value::Null,
                    u5c: render(key, &tx),
                })
                .collect()
        }

        /// The parameters of each parameter change a view prints beside those u5c renders for the same proposal.
        pub fn parameter_changes(
            view: &Value,
            tx: &u5c::Tx,
        ) -> Vec<(Map<String, Value>, Map<String, Value>)> {
            let shown = view["governance actions"]
                .as_array()
                .expect("the view governance actions are a list");
            let held = &common(tx).proposals;
            assert_eq!(shown.len(), held.len(), "the view and u5c proposal counts");
            shown
                .iter()
                .zip(held)
                .filter(|(p, _)| p["governance action"]["tag"] == "ParameterChange")
                .map(|(p, q)| {
                    let u5c = match &proposal(q)["governance action"]["contents"][1] {
                        Value::Object(m) => m.clone(),
                        _ => Map::new(),
                    };
                    (held_parameters(node_parameters(p)), u5c)
                })
                .collect()
        }

        /// One compared key rendered from a u5c transaction in the form the view prints.
        fn render(key: &str, tx: &u5c::Tx) -> Value {
            let c = common(tx);
            let aux = c.auxiliary.as_ref();
            let collateral = tx.collateral.as_ref();
            match key {
                "inputs" => inputs(&c.inputs),
                "outputs" => Value::Array(c.outputs.iter().map(output).collect()),
                "collateral inputs" => inputs(collateral.map_or(&[], |c| &c.collateral)),
                "return collateral" => collateral
                    .and_then(|c| c.collateral_return.as_ref())
                    .map_or(Value::Null, output),
                "fee" => json!(format!("{} Lovelace", natural(tx.fee.as_ref()))),
                "validity range" => {
                    let v = c.validity.clone().unwrap_or_default();
                    json!({"lower bound": bound(v.start), "upper bound": bound(v.ttl)})
                }
                "metadata" => match aux.map(|a| &a.metadata) {
                    Some(m) if !m.is_empty() => Value::Object(
                        m.iter()
                            .map(|m| (m.label.to_string(), metadatum(m.value.as_ref())))
                            .collect(),
                    ),
                    _ => Value::Null,
                },
                "auxiliary scripts" => match aux.map(|a| &a.scripts) {
                    Some(s) if !s.is_empty() => u5c_scripts(s),
                    _ => Value::Null,
                },
                "withdrawals" if c.withdrawals.is_empty() => Value::Null,
                "withdrawals" => Value::Array(
                    c.withdrawals
                        .iter()
                        .map(|w| {
                            let script = w.reward_account[0] & 0x10 != 0;
                            let kind = if script {
                                "stake credential script hash"
                            } else {
                                "stake credential key hash"
                            };
                            json!({
                                "address": Address::from_bytes(&w.reward_account).expect("a reward account").to_bech32().expect("bech32"),
                                "amount": format!("{} Lovelace", natural(w.coin.as_ref())),
                                "network": network(&w.reward_account),
                                kind: hex::encode(&w.reward_account[1..]),
                            })
                        })
                        .collect(),
                ),
                "mint" if c.mint.is_empty() => Value::Null,
                "mint" => Value::Object(
                    c.mint
                        .iter()
                        .map(|m| {
                            let assets: Map<String, Value> = m
                                .assets
                                .iter()
                                .map(|a| (asset_name(&a.name), json!(minted(a))))
                                .collect();
                            (format!("policy {}", hex::encode(&m.policy_id)), Value::Object(assets))
                        })
                        .collect(),
                ),
                "certificates" if c.certificates.is_empty() => Value::Null,
                "certificates" => Value::Array(c.certificates.iter().map(certificate).collect()),
                "governance actions" => Value::Array(c.proposals.iter().map(proposal).collect()),
                "redeemers" => sorted(
                    served_redeemers(c)
                        .into_iter()
                        .map(|r| redeemer(c, r))
                        .collect(),
                ),
                other => render_other(other, c),
            }
        }

        /// An input as the view names it, its transaction id and its index joined by a hash sign.
        fn input(i: &u5c::TxInput) -> String {
            format!("{}#{}", hex::encode(&i.tx_hash), i.output_index)
        }

        /// A set of inputs in the view's form, sorted since a set holds no order.
        fn inputs(inputs: &[u5c::TxInput]) -> Value {
            sorted(inputs.iter().map(|i| json!(input(i))).collect())
        }

        /// An output in the form the view prints, panicking on an address, datum or script form no view shows.
        fn output(o: &u5c::TxOutput) -> Value {
            let a = &o.address[..];
            let header = *a.first().expect("an address");
            if !matches!(header >> 4, 6 | 7) {
                panic!("no view form seen for the address header {header:#04x}");
            }
            if let Some(s) = &o.script {
                panic!("no view form seen for the reference script {s:?}");
            }
            let payment = if header & 0x10 != 0 {
                "payment credential script hash"
            } else {
                "payment credential key hash"
            };
            let mut amount = Map::new();
            amount.insert("lovelace".into(), json!(natural(o.coin.as_ref())));
            for m in &o.assets {
                let policy = amount
                    .entry(format!("policy {}", hex::encode(&m.policy_id)))
                    .or_insert_with(|| json!({}));
                for x in &m.assets {
                    policy[asset_name(&x.name)] = json!(held_quantity(x));
                }
            }
            json!({
                "address": Address::from_bytes(a).expect("an address").to_bech32().expect("bech32"),
                "address era": "Shelley",
                "amount": amount,
                "datum": datum(o.datum.as_ref()),
                "network": network(a),
                payment: hex::encode(&a[1..]),
                "reference script": null,
                "stake reference": null,
            })
        }

        /// The datum of an output in the form the view prints, panicking on a form no view shows.
        fn datum(d: Option<&u5c::Datum>) -> Value {
            match d {
                None => Value::Null,
                Some(u5c::Datum {
                    payload: Some(p), ..
                }) => data(&mut u5c_datum(p).iter()),
                Some(d) if d.hash.is_empty() => Value::Null,
                Some(d) => panic!("no view form seen for the datum {d:?}"),
            }
        }

        fn quantity(x: Option<&u5c::BigInt>) -> i64 {
            match x.and_then(|x| x.big_int.as_ref()) {
                Some(u5c::big_int::BigInt::Int(v)) => *v,
                other => panic!("the asset quantity {other:?}"),
            }
        }

        /// A metadatum in the form the view prints, with bytes as a list of hex octets and a map as a list of pairs.
        fn metadatum(x: Option<&u5c::Metadatum>) -> Value {
            use u5c::metadatum::Metadatum as M;
            match x.and_then(|x| x.metadatum.as_ref()).expect("a metadatum") {
                M::Int(i) => json!(i),
                M::Bytes(b) => {
                    let octets: Vec<String> = b.iter().map(|b| format!("0x{b:02x}")).collect();
                    json!(format!("[{}]", octets.join(", ")))
                }
                M::Text(t) => json!(t),
                M::Array(a) => Value::Array(a.items.iter().map(|i| metadatum(Some(i))).collect()),
                M::Map(m) => Value::Array(
                    m.pairs
                        .iter()
                        .map(|p| json!([metadatum(p.key.as_ref()), metadatum(p.value.as_ref())]))
                        .collect(),
                ),
            }
        }

        fn u5c_scripts(scripts: &[u5c::Script]) -> Value {
            use u5c::script::Script as S;
            let mut keys = Vec::new();
            let mut plutus = Vec::new();
            for s in scripts {
                match s.script.as_ref().expect("a script") {
                    S::Native(n) => native_keys(n, &mut keys),
                    S::PlutusV1(b) => plutus.push(json!([1, STANDARD.encode(b)])),
                    S::PlutusV2(b) => plutus.push(json!([2, STANDARD.encode(b)])),
                    S::PlutusV3(b) => plutus.push(json!([3, STANDARD.encode(b)])),
                    S::PlutusV4(b) => plutus.push(json!([4, STANDARD.encode(b)])),
                }
            }
            script_summary(keys, plutus)
        }

        fn credential(c: Option<&u5c::StakeCredential>) -> Value {
            use u5c::stake_credential::StakeCredential as C;
            match c
                .and_then(|c| c.stake_credential.as_ref())
                .expect("a credential")
            {
                C::AddrKeyHash(h) => json!({"keyHash": hex::encode(h)}),
                C::ScriptHash(h) => json!({"scriptHash": hex::encode(h)}),
            }
        }

        fn anchor(a: Option<&u5c::Anchor>) -> Value {
            match a {
                Some(a) => json!({"dataHash": hex::encode(&a.content_hash), "url": a.url}),
                None => Value::Null,
            }
        }

        fn drep(d: Option<&u5c::DRep>) -> Value {
            use u5c::d_rep::Drep as D;
            match d.and_then(|d| d.drep.as_ref()).expect("a DRep") {
                D::Abstain(true) => json!("drep-alwaysAbstain"),
                D::NoConfidence(true) => json!("drep-alwaysNoConfidence"),
                other => panic!("no view form seen for the DRep {other:?}"),
            }
        }

        fn certificate(c: &u5c::Certificate) -> Value {
            use u5c::certificate::Certificate as C;
            let pool = |h: &[u8]| json!({"delegatee type": "stake", "key hash": hex::encode(h)});
            let vote = |d| json!({"DRep": drep(d), "delegatee type": "vote"});
            let both = |h: &[u8], d| json!({"DRep": drep(d), "delegatee type": "stake vote", "key hash": hex::encode(h)});
            match c.certificate.as_ref().expect("a certificate") {
                C::RegCert(r) => json!({"Stake address registration": {
                    "deposit": natural(r.coin.as_ref()),
                    "stake credential": credential(r.stake_credential.as_ref()),
                }}),
                C::UnregCert(r) => json!({"Stake address deregistration": {
                    "refund": natural(r.coin.as_ref()),
                    "stake credential": credential(r.stake_credential.as_ref()),
                }}),
                C::StakeDelegation(d) => json!({"Stake address delegation": {
                    "delegatee": pool(&d.pool_keyhash),
                    "stake credential": credential(d.stake_credential.as_ref()),
                }}),
                C::VoteDelegCert(d) => json!({"Stake address delegation": {
                    "delegatee": vote(d.drep.as_ref()),
                    "stake credential": credential(d.stake_credential.as_ref()),
                }}),
                C::StakeVoteDelegCert(d) => json!({"Stake address delegation": {
                    "delegatee": both(&d.pool_keyhash, d.drep.as_ref()),
                    "stake credential": credential(d.stake_credential.as_ref()),
                }}),
                C::StakeRegDelegCert(d) => json!({"Stake address registration and delegation": {
                    "delegatee": pool(&d.pool_keyhash),
                    "deposit": natural(d.coin.as_ref()),
                    "stake credential": credential(d.stake_credential.as_ref()),
                }}),
                C::VoteRegDelegCert(d) => json!({"Stake address registration and delegation": {
                    "delegatee": vote(d.drep.as_ref()),
                    "deposit": natural(d.coin.as_ref()),
                    "stake credential": credential(d.stake_credential.as_ref()),
                }}),
                C::StakeVoteRegDelegCert(d) => json!({"Stake address registration and delegation": {
                    "delegatee": both(&d.pool_keyhash, d.drep.as_ref()),
                    "deposit": natural(d.coin.as_ref()),
                    "stake credential": credential(d.stake_credential.as_ref()),
                }}),
                C::RegDrepCert(d) => json!({"Drep registration certificate": {
                    "anchor": anchor(d.anchor.as_ref()),
                    "certificate": credential(d.drep_credential.as_ref()),
                    "deposit": natural(d.coin.as_ref()),
                }}),
                C::UnregDrepCert(d) => json!({"Drep unregistration certificate": {
                    "certificate": credential(d.drep_credential.as_ref()),
                    "refund": natural(d.coin.as_ref()),
                }}),
                C::UpdateDrepCert(d) => json!({"Drep certificate update": {
                    "Drep credential": credential(d.drep_credential.as_ref()),
                    "anchor": anchor(d.anchor.as_ref()),
                }}),
                C::PoolRetirement(r) => json!({"Pool retirement": {
                    "epoch": r.epoch,
                    "stake pool key hash": hex::encode(&r.pool_keyhash),
                }}),
                C::PoolRegistration(p) => pool_registration(p),
                other => panic!("no view form seen for the certificate {other:?}"),
            }
        }

        fn pool_registration(p: &u5c::PoolRegistrationCert) -> Value {
            if let Some(m) = &p.pool_metadata {
                panic!("no view form seen for the pool metadata {m:?}");
            }
            json!({"Pool registration": {"pool params": {
                    "accountAddress": account(&p.reward_account),
                    "blsKey": bls_key(p),
                    "cost": natural(p.cost.as_ref()),
                    "margin": p.margin.as_ref().map(|m| f64::from(m.numerator) / f64::from(m.denominator)),
                    "metadata": null,
                    "owners": p.pool_owners.iter().map(hex::encode).collect::<Vec<_>>(),
                    "pledge": natural(p.pledge.as_ref()),
                    "poolId": hex::encode(&p.operator),
                    "relays": p.relays.iter().map(relay).collect::<Vec<_>>(),
                    "vrf": hex::encode(&p.vrf_keyhash),
            }}})
        }

        fn relay(r: &u5c::Relay) -> Value {
            if r.ip_v4.is_empty() && r.ip_v6.is_empty() && !r.dns_name.is_empty() && r.port != 0 {
                json!({"single host name": {"dnsName": r.dns_name, "port": r.port}})
            } else {
                panic!("no view form seen for the relay {r:?}")
            }
        }

        /// The credential a certificate names, which the view prints as the target of its redeemer.
        fn certificate_credential(c: &u5c::Certificate) -> Value {
            use u5c::certificate::Certificate as C;
            let s = match c.certificate.as_ref().expect("a certificate") {
                C::RegCert(r) => r.stake_credential.as_ref(),
                C::UnregCert(r) => r.stake_credential.as_ref(),
                C::StakeDelegation(d) => d.stake_credential.as_ref(),
                C::VoteDelegCert(d) => d.stake_credential.as_ref(),
                C::StakeVoteDelegCert(d) => d.stake_credential.as_ref(),
                C::StakeRegDelegCert(d) => d.stake_credential.as_ref(),
                C::VoteRegDelegCert(d) => d.stake_credential.as_ref(),
                C::StakeVoteRegDelegCert(d) => d.stake_credential.as_ref(),
                C::RegDrepCert(d) => d.drep_credential.as_ref(),
                C::UnregDrepCert(d) => d.drep_credential.as_ref(),
                C::UpdateDrepCert(d) => d.drep_credential.as_ref(),
                other => panic!("no script credential in the certificate {other:?}"),
            };
            credential(s)
        }

        /// A credential as the view names it in a map key, its kind and its hex hash joined by a hyphen.
        fn credential_key(c: Option<&u5c::StakeCredential>) -> String {
            let c = credential(c);
            let (kind, hash) = c
                .as_object()
                .expect("a credential")
                .iter()
                .next()
                .expect("a hash");
            format!("{kind}-{}", hash.as_str().expect("a hex hash"))
        }

        fn action_id(id: Option<&u5c::GovernanceActionId>) -> Value {
            match id {
                Some(id) => json!({
                    "govActionIx": id.governance_action_index,
                    "txId": hex::encode(&id.transaction_id),
                }),
                None => Value::Null,
            }
        }

        fn ratio(r: &u5c::RationalNumber) -> Value {
            let n = u64::try_from(r.numerator).expect("a ratio below zero");
            ratio_parts(n, u64::from(r.denominator))
        }

        fn proposal(p: &u5c::GovernanceActionProposal) -> Value {
            use u5c::governance_action::GovernanceAction as G;
            let action = match p
                .gov_action
                .as_ref()
                .and_then(|a| a.governance_action.as_ref())
                .expect("a governance action")
            {
                G::ParameterChangeAction(a) => json!({
                    "contents": [
                        action_id(a.gov_action_id.as_ref()),
                        parameters(a.protocol_param_update.clone().unwrap_or_default()),
                        guardrail(&a.policy_hash),
                    ],
                    "tag": "ParameterChange",
                }),
                G::HardForkInitiationAction(a) => {
                    let v = a.protocol_version.as_ref().expect("a protocol version");
                    json!({
                        "contents": [
                            action_id(a.gov_action_id.as_ref()),
                            {"major": v.major, "minor": v.minor},
                        ],
                        "tag": "HardForkInitiation",
                    })
                }
                G::TreasuryWithdrawalsAction(a) => {
                    // The view lists the map in the ledger's order of reward accounts, network first and script credentials before key credentials.
                    let mut withdrawals = a.withdrawals.iter().collect::<Vec<_>>();
                    withdrawals.sort_by_key(|w| {
                        let (header, hash) = w.reward_account.split_first().expect("a reward account");
                        (header & 1, header & 0x10 == 0, hash)
                    });
                    json!({
                        "contents": [
                            withdrawals
                                .into_iter()
                                .map(|w| json!([account(&w.reward_account), natural(w.coin.as_ref())]))
                                .collect::<Vec<_>>(),
                            guardrail(&a.policy_hash),
                        ],
                        "tag": "TreasuryWithdrawals",
                    })
                }
                G::NoConfidenceAction(a) => json!({
                    "contents": action_id(a.gov_action_id.as_ref()),
                    "tag": "NoConfidence",
                }),
                G::UpdateCommitteeAction(a) => json!({
                    "contents": [
                        action_id(a.gov_action_id.as_ref()),
                        a.remove_committee_credentials
                            .iter()
                            .map(|c| credential(Some(c)))
                            .collect::<Vec<_>>(),
                        a.new_committee_credentials
                            .iter()
                            .map(|m| (
                                credential_key(m.committee_cold_credential.as_ref()),
                                json!(m.expires_epoch)
                            ))
                            .collect::<Map<_, _>>(),
                        ratio(a.new_committee_threshold.as_ref().expect("a threshold")),
                    ],
                    "tag": "UpdateCommittee",
                }),
                G::NewConstitutionAction(a) => {
                    let c = a.constitution.as_ref().expect("a constitution");
                    let mut constitution = json!({"anchor": anchor(c.anchor.as_ref())});
                    if !c.hash.is_empty() {
                        constitution["script"] = json!(hex::encode(&c.hash));
                    }
                    json!({
                        "contents": [action_id(a.gov_action_id.as_ref()), constitution],
                        "tag": "NewConstitution",
                    })
                }
                G::InfoAction(_) => json!({"tag": "InfoAction"}),
            };
            json!({
                "anchor": anchor(p.anchor.as_ref()),
                "deposit": natural(p.deposit.as_ref()),
                "governance action": action,
                "return address": account(&p.reward_account),
            })
        }

        /// Voting thresholds under the view names of their positions, panicking on a count other than the names'.
        fn thresholds(names: &[&str], t: u5c::VotingThresholds) -> Value {
            assert_eq!(
                t.thresholds.len(),
                names.len(),
                "the voting threshold count"
            );
            let named = names.iter().zip(&t.thresholds);
            Value::Object(named.map(|(n, r)| ((*n).to_owned(), ratio(r))).collect())
        }

        fn cost_models(c: u5c::CostModels) -> Value {
            let models = [
                ("PlutusV1", c.plutus_v1),
                ("PlutusV2", c.plutus_v2),
                ("PlutusV3", c.plutus_v3),
                ("PlutusV4", c.plutus_v4),
            ];
            let set = models
                .into_iter()
                .filter_map(|(n, m)| Some((n.to_owned(), json!(m?.values))));
            Value::Object(set.collect())
        }

        fn prices(p: u5c::ExPrices) -> Value {
            json!({
                "priceMemory": ratio(p.memory.as_ref().expect("a memory price")),
                "priceSteps": ratio(p.steps.as_ref().expect("a step price")),
            })
        }

        fn units(e: u5c::ExUnits) -> Value {
            json!({"memory": e.memory, "steps": e.steps})
        }

        /// A redeemer in the view's form, its purpose naming the u5c item its index points at.
        fn redeemer(c: &Common, r: &u5c::Redeemer) -> Value {
            let i = r.index as usize;
            let (kind, target) = match r.purpose {
                1 => (
                    "spending script witnessed input",
                    json!(input(at(&c.inputs, i))),
                ),
                2 => (
                    "minting currency with policy id",
                    json!(hex::encode(&at(&c.mint, i).policy_id)),
                ),
                3 => (
                    "validating certificate with script credentials",
                    certificate_credential(at(&c.certificates, i)),
                ),
                4 => (
                    "withdrawing reward from script address",
                    account(&at(&c.withdrawals, i).reward_account),
                ),
                6 => (
                    "submitting a proposal following proposal policy",
                    json!(natural(at(&c.proposals, i).deposit.as_ref())),
                ),
                other => panic!("no view form seen for the redeemer purpose {other}"),
            };
            let units = r.ex_units.clone().unwrap_or_default();
            let tokens = u5c_datum(r.payload.as_ref().expect("a redeemer payload"));
            let mut tokens = tokens.iter();
            json!({
                "purpose": {kind: target},
                "redeemer": {
                    "data": shown(&mut tokens),
                    "execution units": {"memory": units.memory, "steps": units.steps},
                },
            })
        }
    };
}

/// Defines the rendering parts that v1beta and the schemas after it share.
macro_rules! since_v1beta_renderer {
    () => {
        fn held_quantity(x: &u5c::Asset) -> u64 {
            natural(x.quantity.as_ref())
        }

        fn minted(x: &u5c::Asset) -> i64 {
            quantity(x.quantity.as_ref())
        }

        fn served_redeemers(c: &Common) -> Vec<&u5c::Redeemer> {
            c.witnesses.iter().flat_map(|w| &w.redeemers).collect()
        }

        fn votes(c: &Common) -> Value {
            Value::Object(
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
            )
        }

        fn voter(v: Option<&u5c::voter_votes::Voter>) -> String {
            use u5c::voter_votes::Voter as V;
            match v.expect("a voter") {
                V::ConstitutionalCommittee(c) => format!("committee-{}", credential_key(Some(c))),
                V::Drep(c) => format!("drep-{}", credential_key(Some(c))),
                V::Spo(h) => format!("stakepool-keyHash-{}", hex::encode(h)),
            }
        }
    };
}

/// Defines the rendering parts that the schemas before v1 share.
macro_rules! before_v1_renderer {
    () => {
        type Common = u5c::Tx;

        fn common(tx: &u5c::Tx) -> &u5c::Tx {
            tx
        }

        fn blank() -> u5c::Tx {
            u5c::Tx::default()
        }

        /// A validity bound, which these schemas hold as zero when the transaction sets none.
        fn bound(slot: u64) -> Option<u64> {
            (slot != 0).then_some(slot)
        }

        fn bls_key(_: &u5c::PoolRegistrationCert) -> Value {
            Value::Null
        }

        fn held_parameters(parameters: Map<String, Value>) -> Map<String, Value> {
            before_v1_parameters(parameters)
        }

        /// The parameters an update sets, under the names the view prints, with a scalar at its proto3 zero read as unset.
        fn parameters(p: u5c::PParams) -> Value {
            let u5c::PParams {
                coins_per_utxo_byte,
                max_tx_size,
                min_fee_coefficient,
                min_fee_constant,
                max_block_body_size,
                max_block_header_size,
                stake_key_deposit,
                pool_deposit,
                pool_retirement_epoch_bound,
                desired_number_of_pools,
                pool_influence,
                monetary_expansion,
                treasury_expansion,
                min_pool_cost,
                protocol_version,
                max_value_size,
                collateral_percentage,
                max_collateral_inputs,
                cost_models: models,
                prices: unit_prices,
                max_execution_units_per_transaction,
                max_execution_units_per_block,
                min_fee_script_ref_cost_per_byte,
                pool_voting_thresholds,
                drep_voting_thresholds,
                min_committee_size,
                committee_term_limit,
                governance_action_validity_period,
                governance_action_deposit,
                drep_deposit,
                drep_inactivity_period,
            } = p;
            if let Some(v) = protocol_version {
                panic!("no view form seen for the protocol version {v:?}");
            }
            let coin = |c: u5c::BigInt| json!(natural(Some(&c)));
            let fraction = |r: u5c::RationalNumber| ratio(&r);
            let number = |n: u64| (n != 0).then(|| json!(n));
            let mut out = Map::new();
            let mut set = |name: &str, value: Option<Value>| {
                if let Some(value) = value {
                    out.insert(name.into(), value);
                }
            };
            set("txFeePerByte", min_fee_coefficient.map(coin));
            set("txFeeFixed", min_fee_constant.map(coin));
            set("maxBlockBodySize", number(max_block_body_size));
            set("maxTxSize", number(max_tx_size));
            set("maxBlockHeaderSize", number(max_block_header_size));
            set("stakeAddressDeposit", stake_key_deposit.map(coin));
            set("stakePoolDeposit", pool_deposit.map(coin));
            set("poolRetireMaxEpoch", number(pool_retirement_epoch_bound));
            set("stakePoolTargetNum", number(desired_number_of_pools));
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
            set("maxValueSize", number(max_value_size));
            set("collateralPercentage", number(collateral_percentage));
            set("maxCollateralInputs", number(max_collateral_inputs));
            set(
                "poolVotingThresholds",
                pool_voting_thresholds.map(|t| thresholds(&POOL_THRESHOLDS, t)),
            );
            set(
                "dRepVotingThresholds",
                drep_voting_thresholds.map(|t| thresholds(&DREP_THRESHOLDS, t)),
            );
            set("committeeMinSize", number(min_committee_size.into()));
            set("committeeMaxTermLength", number(committee_term_limit));
            set(
                "govActionLifetime",
                number(governance_action_validity_period),
            );
            set("govActionDeposit", governance_action_deposit.map(coin));
            set("dRepDeposit", drep_deposit.map(coin));
            set("dRepActivity", number(drep_inactivity_period));
            set(
                "minFeeRefScriptCostPerByte",
                min_fee_script_ref_cost_per_byte.map(fraction),
            );
            Value::Object(out)
        }
    };
}

pub mod v1;
pub mod v1alpha;
pub mod v1beta;
