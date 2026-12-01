//! The redeemer bytes, the body hashes and the sub transaction fields u5c serves for each fixture transaction compared with the bytes the node wrote in its block.
#![cfg(feature = "unstable")]

use std::collections::BTreeMap;
use std::path::PathBuf;

use pallas_codec::minicbor::Decoder;
use pallas_codec::minicbor::data::Type;
use pallas_crypto::hash::Hasher;
use pallas_traverse::MultiEraBlock;
use pallas_utxorpc::v1::spec::cardano as u5c;
use serde_json::Value;

pub mod common;

use common::block_bytes::{self, Length, Redeemer, Transaction, Written};
use common::tx_fields::{self, BODY_KEYS, WITNESS_KEYS};
use common::{common, fixtures, hex_fixture, mapper};

/// The mainnet blocks of the top level test data that hold a transaction with more than one redeemer.
const MAINNET: [&str; 2] = ["babbage9", "u5c1"];

/// The path of the top level test data block `name`.
fn mainnet_block(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../test_data")
        .join(format!("{name}.block"))
}

/// The raw `[era, block]` records of the Musashi blocks and then the mainnet blocks, by block file name.
fn raw_blocks() -> Vec<(String, Vec<u8>)> {
    fixtures("blocks")
        .into_iter()
        .chain(MAINNET.map(mainnet_block))
        .map(|path| {
            let name = path.file_stem().and_then(|s| s.to_str()).expect("a name");
            (name.to_owned(), hex_fixture(&path))
        })
        .collect()
}

/// The raw `[era, block]` records of the Musashi blocks and then the mainnet blocks with the u5c block mapped from each, by block file name.
fn blocks() -> Vec<(String, Vec<u8>, u5c::Block)> {
    raw_blocks()
        .into_iter()
        .map(|(name, raw)| {
            let block = MultiEraBlock::decode(&raw).expect("a block");
            let mapped = mapper().map_block(&block);
            (name, raw, mapped)
        })
        .collect()
}

/// One fixture transaction or sub transaction as the block writes it beside what u5c serves for it.
#[derive(Clone)]
struct Pair<'b> {
    id: String,
    sub: bool,
    written: Transaction<'b>,
    served: u5c::TxCommon,
    collateral: Vec<u5c::TxInput>,
}

/// The pair of a transaction or sub transaction the block writes as `written` and u5c serves as `served`, panicking unless the u5c id is the hash of the written body.
fn pair<'b>(
    written: Transaction<'b>,
    served: &u5c::TxCommon,
    collateral: Vec<u5c::TxInput>,
    sub: bool,
) -> Pair<'b> {
    let id = Hasher::<256>::hash(written.body);
    assert_eq!(
        &served.hash[..],
        &id[..],
        "u5c serves another transaction where the block writes {id}"
    );
    Pair {
        id: hex::encode(id),
        sub,
        written: Transaction {
            subs: Vec::new(),
            ..written
        },
        served: served.clone(),
        collateral,
    }
}

/// Every transaction and sub transaction of the fixture blocks beside what u5c serves for it, panicking when the counts differ.
fn pairs(blocks: &[(String, Vec<u8>, u5c::Block)]) -> Vec<Pair<'_>> {
    let mut out = Vec::new();
    for (name, raw, mapped) in blocks {
        let written = block_bytes::transactions(raw);
        let served = mapped.body.as_ref().map(|b| b.tx.as_slice()).unwrap_or(&[]);
        assert_eq!(
            written.len(),
            served.len(),
            "block {name} writes {} transactions and u5c serves {}",
            written.len(),
            served.len()
        );
        for (w, s) in written.into_iter().zip(served) {
            let subs = w.subs.clone();
            assert_eq!(
                subs.len(),
                s.sub_transactions.len(),
                "a transaction of block {name} writes {} sub transactions and u5c serves {}",
                subs.len(),
                s.sub_transactions.len()
            );
            let collateral = s
                .collateral
                .as_ref()
                .map(|c| c.collateral.clone())
                .unwrap_or_default();
            out.push(pair(w, common(s), collateral, false));
            for (ws, ss) in subs.into_iter().zip(&s.sub_transactions) {
                out.push(pair(ws, ss, Vec::new(), true));
            }
        }
    }
    out
}

/// The bytes u5c serves for a redeemer written as `written`, a list element as written and a map entry as a two element array of its key and value bytes.
fn served_form(written: Written) -> Vec<u8> {
    match written {
        Written::Listed(item) => item.to_vec(),
        Written::Mapped { key, value } => [&[0x82][..], key, value].concat(),
    }
}

/// The tag the Dijkstra CDDL `redeemer_tag` writes for the u5c purpose of the protobuf name `purpose`, which each schema spells alike.
fn purpose_tag(purpose: Option<&str>) -> u64 {
    match purpose {
        Some("REDEEMER_PURPOSE_SPEND") => 0,
        Some("REDEEMER_PURPOSE_MINT") => 1,
        Some("REDEEMER_PURPOSE_CERT") => 2,
        Some("REDEEMER_PURPOSE_REWARD") => 3,
        Some("REDEEMER_PURPOSE_VOTE") => 4,
        Some("REDEEMER_PURPOSE_PROPOSE") => 5,
        Some("REDEEMER_PURPOSE_GUARDING") => 6,
        _ => panic!("u5c serves a redeemer purpose {purpose:?} with no Dijkstra tag"),
    }
}

/// A redeemer served beside an input, a withdrawal, a certificate or a mint, with where it is served.
struct Attached {
    site: String,
    tag: u64,
    index: u64,
    bytes: Vec<u8>,
}

/// The served redeemer `r` of a v1 transaction at the site `site`.
fn attached_v1(site: String, r: u5c::Redeemer) -> Attached {
    let purpose = u5c::RedeemerPurpose::try_from(r.purpose).map(|p| p.as_str_name());
    Attached {
        site,
        tag: purpose_tag(purpose.ok()),
        index: r.index.into(),
        bytes: r.original_cbor.to_vec(),
    }
}

/// Each redeemer u5c serves beside an input, a withdrawal or a certificate, named by where it is served.
fn attached(p: &Pair) -> Vec<Attached> {
    let t = &p.served;
    let at = |site: &str, i: usize, r: &Option<u5c::Redeemer>| {
        r.clone().map(|r| attached_v1(format!("{site} {i}"), r))
    };
    let mut out = Vec::new();
    for (site, inputs) in [
        ("input", &t.inputs),
        ("reference input", &t.reference_inputs),
        ("collateral input", &p.collateral),
    ] {
        out.extend(
            inputs
                .iter()
                .enumerate()
                .filter_map(|(i, x)| at(site, i, &x.redeemer)),
        );
    }
    out.extend(
        t.withdrawals
            .iter()
            .enumerate()
            .filter_map(|(i, x)| at("withdrawal", i, &x.redeemer)),
    );
    out.extend(
        t.certificates
            .iter()
            .enumerate()
            .filter_map(|(i, x)| at("certificate", i, &x.redeemer)),
    );
    out
}

/// One line for each redeemer served for the transaction `id` whose bytes are not the bytes the block writes for it in `written`, or whose place in the witness set differs, judging the witness set only where the schema serves one.
fn redeemer_lines(
    id: &str,
    written: Option<&block_bytes::Redeemers>,
    witness_set: Option<Vec<Vec<u8>>>,
    attached: Vec<Attached>,
) -> Vec<String> {
    let mut out = Vec::new();
    let written: Vec<&Redeemer> = written.iter().flat_map(|r| &r.entries).collect();
    match witness_set {
        Some(served) if written.len() != served.len() => {
            out.push(format!("witness set redeemer count differs in {id}"));
        }
        Some(served) => {
            for (i, (w, s)) in written.iter().zip(&served).enumerate() {
                if *s != served_form(w.written) {
                    out.push(format!("witness set redeemer {i} differs in {id}"));
                }
            }
        }
        None => {}
    }
    for Attached {
        site,
        tag,
        index,
        bytes,
    } in attached
    {
        let at: Vec<_> = written
            .iter()
            .filter(|w| w.tag == tag && w.index == index)
            .collect();
        match at.as_slice() {
            [w] if bytes == served_form(w.written) => {}
            [_] => out.push(format!("{site} redeemer differs in {id}")),
            [] => out.push(format!("{site} redeemer is not in the witness set of {id}")),
            _ => panic!(
                "{id} writes the redeemer {tag} {index} more than once, which no check here covers"
            ),
        }
    }
    out
}

/// One line for each served redeemer whose bytes are not the bytes the block writes for it, or whose place in the witness set differs.
fn redeemer_differences(pairs: &[Pair]) -> Vec<String> {
    pairs
        .iter()
        .flat_map(|p| {
            let witness_set = p
                .served
                .witnesses
                .iter()
                .flat_map(|w| &w.redeemers)
                .map(|r| r.original_cbor.to_vec())
                .collect();
            redeemer_lines(
                &p.id,
                p.written.redeemers.as_ref(),
                Some(witness_set),
                attached(p),
            )
        })
        .collect()
}

/// What a schema before v1 serves of one transaction that the redeemer check judges.
struct ServedRedeemers {
    hash: Vec<u8>,
    witness_set: Option<Vec<Vec<u8>>>,
    attached: Vec<Attached>,
}

/// One line for each redeemer a schema before v1 serves, as `served` reads it from the block, whose bytes or place differ from what the block writes, beside the number of served redeemers judged at each kind of site, panicking unless the schema serves the transactions the block writes in their order.
fn schema_redeemer_differences(
    served: impl Fn(&MultiEraBlock) -> Vec<ServedRedeemers>,
) -> (Vec<String>, BTreeMap<String, usize>) {
    let mut out = Vec::new();
    let mut judged = BTreeMap::new();
    for (name, raw) in raw_blocks() {
        let written = block_bytes::transactions(&raw);
        let served = served(&MultiEraBlock::decode(&raw).expect("a block"));
        assert_eq!(
            written.len(),
            served.len(),
            "block {name} writes {} transactions and u5c serves {}",
            written.len(),
            served.len()
        );
        for (w, s) in written.iter().zip(served) {
            let id = Hasher::<256>::hash(w.body);
            assert_eq!(
                &s.hash[..],
                &id[..],
                "u5c serves another transaction where the block writes {id}"
            );
            let mut add = |kind: &str, n: usize| {
                *judged.entry(kind.to_owned()).or_insert(0) += n;
            };
            add("witness set", s.witness_set.as_ref().map_or(0, Vec::len));
            for a in &s.attached {
                add(a.site.rsplit_once(' ').map_or("", |(kind, _)| kind), 1);
            }
            out.extend(redeemer_lines(
                &hex::encode(id),
                w.redeemers.as_ref(),
                s.witness_set,
                s.attached,
            ));
        }
    }
    (out, judged)
}

/// One line for each served body hash that is not the bytes the block writes at its body key.
fn hash_differences(pairs: &[Pair]) -> Vec<String> {
    let mut out = Vec::new();
    for p in pairs {
        let id = &p.id;
        if p.served.auxiliary_data_hash[..] != *p.written.auxiliary_data_hash.unwrap_or_default() {
            out.push(format!("auxiliary data hash differs in {id}"));
        }
        if p.served.script_data_hash[..] != *p.written.script_data_hash.unwrap_or_default() {
            out.push(format!("script data hash differs in {id}"));
        }
    }
    out
}

/// Each u5c field of the sub transaction `p` as its block writes it and as u5c serves it.
fn fields(p: &Pair) -> Vec<(&'static str, Value, Value)> {
    let written = tx_fields::written(&p.written).named();
    let served = tx_fields::served(&p.served).named();
    written
        .into_iter()
        .zip(served)
        .map(|((field, w), (_, s))| (field, w, s))
        .collect()
}

/// One line for each u5c field of a sub transaction whose served value is not the value its block writes.
fn field_differences(pairs: &[Pair]) -> Vec<String> {
    let mut out = Vec::new();
    for p in pairs.iter().filter(|p| p.sub) {
        for (field, w, s) in fields(p) {
            if w != s {
                out.push(format!("{field} differs in {}", p.id));
            }
        }
    }
    out
}

/// The classes the written fields of the sub transaction `p` fall in, beside the body and witness set keys it writes.
fn field_classes(p: &Pair, mut add: impl FnMut(&str)) {
    let w = &p.written;
    for k in BODY_KEYS {
        let with = w.body_entries.iter().any(|(key, _)| *key == k);
        add(&format!(
            "sub transactions {} body key {k}",
            if with { "with" } else { "without" }
        ));
    }
    for k in WITNESS_KEYS {
        let with = w.witness_entries.iter().any(|(key, _)| *key == k);
        add(&format!(
            "sub transactions {} witness set key {k}",
            if with { "with" } else { "without" }
        ));
    }
    let written = tx_fields::written(w);
    let each = |field: &Value| field.as_array().cloned().unwrap_or_default();
    for o in each(&written.outputs) {
        let cbor = hex::decode(o["cbor"].as_str().expect("output bytes")).expect("hex");
        let d = &mut Decoder::new(&cbor);
        let inline = match d.datatype().expect("an output") {
            Type::Map => {
                add("sub transaction outputs in the map form");
                let n = d.map().expect("a map").expect("a definite map");
                (0..n).any(|_| {
                    let key = d.u64().expect("an output key");
                    let datum = key == 2 && {
                        let mut kind = Decoder::new(&d.input()[d.position()..]);
                        kind.array().expect("a datum option");
                        kind.u64().expect("a datum option kind") == 1
                    };
                    d.skip().expect("an output value");
                    datum
                })
            }
            Type::Array => {
                add("sub transaction outputs in the array form");
                false
            }
            other => panic!("no class covers an output written as {other:?}"),
        };
        add(match (&o["datum"], &o["datum"]["payload"]) {
            (Value::Null, _) => "sub transaction outputs without a datum",
            _ if inline => "sub transaction outputs with an inline datum",
            (_, Value::Null) => "sub transaction outputs with a datum hash it does not witness",
            _ => "sub transaction outputs with a datum hash it witnesses",
        });
        if o["script"] != Value::Null {
            add("sub transaction outputs with a script reference");
        }
        if o["assets"] != Value::Array(Vec::new()) {
            add("sub transaction outputs with assets");
        }
    }
    for g in each(&written.guards) {
        add(if g[0] == Value::Bool(true) {
            "sub transaction script guards"
        } else {
            "sub transaction key guards"
        });
    }
    for g in each(&written.required_top_level_guards) {
        add(if g[1] == Value::Null {
            "required top level guards with a nil datum"
        } else {
            "required top level guards with a datum"
        });
    }
    for i in each(&written.account_balance_intervals) {
        let i = &i[1];
        add(match (&i["exact"], &i["lower"], &i["upper"]) {
            (Value::String(_), _, _) => "account balance intervals of one balance",
            (_, Value::Null, _) => "account balance intervals without a lower bound",
            (_, _, Value::Null) => "account balance intervals without an upper bound",
            _ => "account balance intervals with both bounds",
        });
    }
    for s in each(&written.scripts) {
        add(&format!("sub transaction witness scripts of kind {}", s[0]));
    }
    if let Some(a) = written.auxiliary.as_object() {
        if a["metadata"] != Value::Array(Vec::new()) {
            add("sub transaction auxiliary data with metadata");
        }
        if a["scripts"] != Value::Array(Vec::new()) {
            add("sub transaction auxiliary data with scripts");
        }
    }
}

/// The number of fixture transactions and redeemers in each class the byte checks cover or name as uncovered.
fn classes(pairs: &[Pair]) -> BTreeMap<String, usize> {
    let mut out = BTreeMap::new();
    let mut add = |class: &str, n: usize| *out.entry(class.to_owned()).or_insert(0) += n;
    for w in pairs.windows(3) {
        if !w[0].sub && w[1].sub && w[2].sub {
            add("transactions with more than one sub transaction", 1);
        }
    }
    for p in pairs.iter().filter(|p| p.sub) {
        field_classes(p, |class| add(class, 1));
    }
    for p in pairs {
        let w = &p.written;
        add(
            if p.sub {
                "sub transactions"
            } else {
                "transactions"
            },
            1,
        );
        match (&w.auxiliary_data, w.auxiliary_data_hash) {
            (Some(_), Some(_)) => add("auxiliary data with its hash", 1),
            (None, None) => add("no auxiliary data and no hash", 1),
            (Some(_), None) => add("auxiliary data without a hash", 1),
            (None, Some(_)) => add("a hash without auxiliary data", 1),
        }
        if w.auxiliary_data.is_some() && p.sub {
            add("sub transaction auxiliary data", 1);
        }
        if w.script_data_hash.is_some() && p.sub {
            add("sub transaction script data hash", 1);
        }
        add(
            if w.script_data_hash.is_some() {
                "script data hash"
            } else {
                "no script data hash"
            },
            1,
        );
        let Some(r) = &w.redeemers else { continue };
        add(
            match (r.map, r.length) {
                (true, Length::Definite) => "redeemers in a definite map",
                (true, Length::Indefinite) => "redeemers in an indefinite map",
                (false, Length::Definite) => "redeemers in a definite list",
                (false, Length::Indefinite) => "redeemers in an indefinite list",
            },
            1,
        );
        for e in &r.entries {
            add("redeemers", 1);
            if p.sub {
                add("sub transaction redeemers", 1);
            }
            let indefinite = |b: &[u8]| {
                pallas_codec::minicbor::Decoder::new(b)
                    .datatype()
                    .expect("an item")
                    == pallas_codec::minicbor::data::Type::ArrayIndef
            };
            match e.written {
                Written::Mapped { key, value } => {
                    if indefinite(key) {
                        add("redeemer keys in an indefinite array", 1);
                    }
                    if indefinite(value) {
                        add("redeemer values in an indefinite array", 1);
                    }
                }
                Written::Listed(item) => {
                    if indefinite(item) {
                        add("listed redeemers in an indefinite array", 1);
                    }
                }
            }
        }
        if r.entries.len() > 1 {
            add("transactions with more than one redeemer", 1);
        }
        if r.entries
            .windows(2)
            .any(|w| (w[0].tag, w[0].index) == (w[1].tag, w[1].index))
        {
            add("repeated redeemer keys", 1);
        }
        for Attached { site, .. } in attached(p) {
            add(
                "redeemers served beside an input, withdrawal or certificate",
                1,
            );
            add(
                match site.rsplit_once(' ').map(|(kind, _)| kind) {
                    Some("input") => "redeemers served beside an input",
                    Some("reference input") => "redeemers served beside a reference input",
                    Some("collateral input") => "redeemers served beside a collateral input",
                    Some("withdrawal") => "redeemers served beside a withdrawal",
                    Some("certificate") => "redeemers served beside a certificate",
                    _ => panic!("no class names the redeemer site {site}"),
                },
                1,
            );
        }
    }
    out
}

/// The classes the fixtures must hold for the checks to judge them.
const HELD: [&str; 8] = [
    "transactions",
    "sub transactions",
    "auxiliary data with its hash",
    "no auxiliary data and no hash",
    "script data hash",
    "no script data hash",
    "redeemers in a definite map",
    "redeemers served beside an input, withdrawal or certificate",
];

#[test]
fn the_fixtures_hold_each_class_the_checks_judge() {
    let blocks = blocks();
    let classes = classes(&pairs(&blocks));
    for (class, n) in &classes {
        eprintln!("{n} {class}");
    }
    let missing: Vec<_> = HELD.iter().filter(|c| !classes.contains_key(**c)).collect();
    assert!(
        missing.is_empty(),
        "no fixture transaction holds {missing:?}"
    );
}

#[test]
fn each_mainnet_block_holds_a_transaction_with_more_than_one_redeemer() {
    let blocks = blocks();
    for name in MAINNET {
        let block: Vec<_> = blocks.iter().filter(|b| b.0 == name).cloned().collect();
        let classes = classes(&pairs(&block));
        assert!(
            classes.contains_key("transactions with more than one redeemer"),
            "mainnet block {name} holds no transaction with more than one redeemer"
        );
    }
}

/// The witness set keys of the sub transactions the fixtures hold, the Plutus V1, V2 and V3 script keys absent since cardano-cli refuses those scripts in a sub transaction.
const WITNESS_KEYS_HELD: [u64; 5] = [0, 1, 4, 5, 8];

/// The classes of sub transaction fields beside their keys that the fixtures must hold for the field check to judge them.
const FIELD_CLASSES_HELD: [&str; 16] = [
    "transactions with more than one sub transaction",
    "sub transaction outputs in the array form",
    "sub transaction outputs in the map form",
    "sub transaction outputs without a datum",
    "sub transaction outputs with an inline datum",
    "sub transaction outputs with a datum hash it witnesses",
    "sub transaction outputs with a datum hash it does not witness",
    "sub transaction outputs with a script reference",
    "sub transaction outputs with assets",
    "sub transaction key guards",
    "sub transaction script guards",
    "required top level guards with a nil datum",
    "account balance intervals without an upper bound",
    "sub transaction witness scripts of kind 0",
    "sub transaction witness scripts of kind 4",
    "sub transaction auxiliary data with metadata",
];

#[test]
fn the_fixtures_hold_each_sub_transaction_field_class() {
    let blocks = blocks();
    let classes = classes(&pairs(&blocks));
    let mut held: Vec<String> = FIELD_CLASSES_HELD.map(str::to_owned).to_vec();
    held.extend(BODY_KEYS.map(|k| format!("sub transactions with body key {k}")));
    held.extend(
        BODY_KEYS[2..]
            .iter()
            .map(|k| format!("sub transactions without body key {k}")),
    );
    held.extend(WITNESS_KEYS_HELD.map(|k| format!("sub transactions with witness set key {k}")));
    held.extend(WITNESS_KEYS.map(|k| format!("sub transactions without witness set key {k}")));
    let missing: Vec<_> = held.iter().filter(|c| !classes.contains_key(*c)).collect();
    assert!(
        missing.is_empty(),
        "no fixture sub transaction holds {missing:?}"
    );
}

#[test]
fn u5c_serves_the_sub_transaction_fields_the_block_writes() {
    let blocks = blocks();
    let pairs = pairs(&blocks);
    for p in pairs.iter().filter(|p| p.sub) {
        for (field, w, s) in fields(p) {
            if w != s {
                eprintln!("{field} of {}\n  written {w}\n  served  {s}", p.id);
            }
        }
    }
    let differences = field_differences(&pairs);
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}

/// Whether the sub transaction `p` writes the body key `key`.
fn sub_writes(p: &Pair, key: u64) -> bool {
    p.sub && p.written.body_entries.iter().any(|(k, _)| *k == key)
}

/// The served integer `n`.
fn big(n: i64) -> Option<u5c::BigInt> {
    Some(u5c::BigInt {
        big_int: Some(u5c::big_int::BigInt::Int(n)),
    })
}

#[test]
fn a_dropped_direct_deposit_coin_is_named() {
    let (id, lines) = added(
        field_differences,
        |p| sub_writes(p, 25),
        |p| p.served.direct_deposits[0].coin = None,
    );
    assert_eq!(lines, vec![format!("direct_deposits differs in {id}")]);
}

#[test]
fn a_dropped_interval_bound_is_named() {
    let (id, lines) = added(
        field_differences,
        |p| sub_writes(p, 26),
        |p| {
            use u5c::account_balance_interval::Interval;
            match p.served.account_balance_intervals[0].interval.as_mut() {
                Some(Interval::Range(r)) => r.inclusive_lower_bound = None,
                other => panic!("the fixture interval is not a range: {other:?}"),
            }
        },
    );
    assert_eq!(
        lines,
        vec![format!("account_balance_intervals differs in {id}")]
    );
}

#[test]
fn a_changed_treasury_donation_is_named() {
    let (id, lines) = added(
        field_differences,
        |p| sub_writes(p, 22),
        |p| p.served.treasury_donation = big(1),
    );
    assert_eq!(lines, vec![format!("treasury_donation differs in {id}")]);
}

#[test]
fn a_served_validity_start_the_block_lacks_is_named() {
    let (id, lines) = added(
        field_differences,
        |p| p.sub && !sub_writes(p, 8),
        |p| p.served.validity.get_or_insert_default().start = Some(1),
    );
    assert_eq!(lines, vec![format!("validity differs in {id}")]);
}

/// The datum payload u5c serves for the output `o`.
fn payload(o: &u5c::TxOutput) -> Option<&u5c::PlutusData> {
    o.datum.as_ref().and_then(|d| d.payload.as_ref())
}

#[test]
fn a_changed_datum_payload_is_named() {
    let (id, lines) = added(
        field_differences,
        |p| p.sub && p.served.outputs.iter().any(|o| payload(o).is_some()),
        |p| {
            let o = p.served.outputs.iter_mut().find(|o| payload(o).is_some());
            let d = o.and_then(|o| o.datum.as_mut()).expect("a datum");
            d.payload = Some(u5c::PlutusData {
                plutus_data: Some(u5c::plutus_data::PlutusData::BoundedBytes(vec![0].into())),
            });
        },
    );
    assert_eq!(lines, vec![format!("outputs differs in {id}")]);
}

#[test]
fn a_dropped_guard_is_named() {
    let (id, lines) = added(
        field_differences,
        |p| sub_writes(p, 14),
        |p| {
            p.served.guards.pop();
        },
    );
    assert_eq!(lines, vec![format!("guards differs in {id}")]);
}

#[test]
fn a_changed_metadatum_is_named() {
    let (id, lines) = added(
        field_differences,
        |p| p.sub && p.written.auxiliary_data.is_some(),
        |p| {
            let a = p.served.auxiliary.as_mut().expect("auxiliary data");
            a.metadata[0].label += 1;
        },
    );
    assert_eq!(lines, vec![format!("auxiliary differs in {id}")]);
}

#[test]
fn reordered_outputs_are_named() {
    let (id, lines) = added(
        field_differences,
        |p| p.sub && p.served.outputs.len() > 1,
        |p| p.served.outputs.reverse(),
    );
    assert_eq!(lines, vec![format!("outputs differs in {id}")]);
}

/// The number of items in the longest field of `p` whose order the CDDL leaves open.
fn longest_set(p: &Pair) -> usize {
    let t = &p.served;
    let w = t.witnesses.clone().unwrap_or_default();
    [
        t.withdrawals.len(),
        t.mint.len(),
        t.reference_inputs.len(),
        t.guards.len(),
        t.direct_deposits.len(),
        w.vkeywitness.len(),
        w.script.len(),
        w.plutus_datums.len(),
    ]
    .into_iter()
    .max()
    .unwrap_or(0)
}

#[test]
fn reordered_set_fields_are_not_named() {
    let (_, lines) = added(
        field_differences,
        |p| p.sub && longest_set(p) > 1,
        |p| {
            let t = &mut p.served;
            t.withdrawals.reverse();
            t.mint.reverse();
            t.reference_inputs.reverse();
            t.guards.reverse();
            t.direct_deposits.reverse();
            let w = t.witnesses.as_mut().expect("witnesses");
            w.vkeywitness.reverse();
            w.script.reverse();
            w.plutus_datums.reverse();
        },
    );
    assert_eq!(lines, Vec::<String>::new());
}

#[test]
fn each_hash_the_block_writes_is_the_hash_of_its_auxiliary_data() {
    let blocks = blocks();
    for p in pairs(&blocks) {
        let hashed = p
            .written
            .auxiliary_data
            .map(|a| Hasher::<256>::hash(a).to_vec());
        assert_eq!(
            p.written.auxiliary_data_hash.map(<[u8]>::to_vec),
            hashed,
            "body key 7 of {} is not the hash of the auxiliary data the block writes",
            p.id
        );
    }
}

#[test]
fn u5c_serves_the_redeemer_bytes_the_block_writes() {
    let blocks = blocks();
    let differences = redeemer_differences(&pairs(&blocks));
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}

#[test]
fn u5c_serves_the_body_hashes_the_block_writes() {
    let blocks = blocks();
    let differences = hash_differences(&pairs(&blocks));
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}

/// The pair `p` with every value the byte checks judge set to the bytes its block writes.
fn repaired(mut p: Pair) -> Pair {
    let written: Vec<Redeemer> = p
        .written
        .redeemers
        .iter()
        .flat_map(|r| r.entries.clone())
        .collect();
    let fix = |r: &mut u5c::Redeemer| {
        let Attached { tag, index, .. } = attached_v1(String::new(), r.clone());
        if let Some(w) = written.iter().find(|w| w.tag == tag && w.index == index) {
            r.original_cbor = served_form(w.written).into();
        }
    };
    let t = &mut p.served;
    if let Some(w) = t.witnesses.as_mut() {
        for (s, w) in w.redeemers.iter_mut().zip(&written) {
            s.original_cbor = served_form(w.written).into();
        }
    }
    t.inputs
        .iter_mut()
        .chain(t.reference_inputs.iter_mut())
        .chain(p.collateral.iter_mut())
        .filter_map(|i| i.redeemer.as_mut())
        .for_each(fix);
    t.withdrawals
        .iter_mut()
        .filter_map(|w| w.redeemer.as_mut())
        .for_each(fix);
    t.certificates
        .iter_mut()
        .filter_map(|c| c.redeemer.as_mut())
        .for_each(fix);
    t.auxiliary_data_hash = p
        .written
        .auxiliary_data_hash
        .unwrap_or_default()
        .to_vec()
        .into();
    t.script_data_hash = p
        .written
        .script_data_hash
        .unwrap_or_default()
        .to_vec()
        .into();
    p
}

/// The lines `check` names when `change` alters the first fixture pair `pick` selects after it is repaired, beside that pair's id.
fn added(
    check: fn(&[Pair]) -> Vec<String>,
    pick: fn(&Pair) -> bool,
    change: fn(&mut Pair),
) -> (String, Vec<String>) {
    let blocks = blocks();
    let p = pairs(&blocks)
        .into_iter()
        .find(pick)
        .expect("a fixture pair the change applies to");
    let mut p = repaired(p);
    let before = check(std::slice::from_ref(&p));
    assert!(before.is_empty(), "the repaired pair is named: {before:?}");
    change(&mut p);
    (p.id.clone(), check(&[p]))
}

/// Whether the pair `p` serves a witness set redeemer.
fn serves_redeemers(p: &Pair) -> bool {
    p.served.witnesses.iter().any(|w| !w.redeemers.is_empty())
}

/// The first redeemer served beside an input of `p`.
fn input_redeemer<'p>(p: &'p mut Pair<'_>) -> Option<&'p mut u5c::Redeemer> {
    p.served.inputs.iter_mut().find_map(|i| i.redeemer.as_mut())
}

#[test]
fn a_changed_witness_set_redeemer_byte_is_named() {
    let (id, lines) = added(redeemer_differences, serves_redeemers, |p| {
        let w = p.served.witnesses.as_mut().expect("witnesses");
        let mut bytes = w.redeemers[0].original_cbor.to_vec();
        *bytes.last_mut().expect("a byte") ^= 1;
        w.redeemers[0].original_cbor = bytes.into();
    });
    assert_eq!(
        lines,
        vec![format!("witness set redeemer 0 differs in {id}")]
    );
}

#[test]
fn a_dropped_witness_set_redeemer_is_named() {
    let (id, lines) = added(redeemer_differences, serves_redeemers, |p| {
        p.served
            .witnesses
            .as_mut()
            .expect("witnesses")
            .redeemers
            .pop();
    });
    assert_eq!(
        lines,
        vec![format!("witness set redeemer count differs in {id}")]
    );
}

#[test]
fn a_changed_input_redeemer_byte_is_named() {
    let (id, lines) = added(
        redeemer_differences,
        |p| p.served.inputs.iter().any(|i| i.redeemer.is_some()),
        |p| {
            let r = input_redeemer(p).expect("an input redeemer");
            r.original_cbor = [&r.original_cbor[..], &[0]].concat().into();
        },
    );
    let position = |line: &String| line.starts_with("input ");
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(position(&lines[0]) && lines[0].ends_with(&format!("redeemer differs in {id}")));
}

#[test]
fn an_input_redeemer_at_an_index_the_block_lacks_is_named() {
    let (id, lines) = added(
        redeemer_differences,
        |p| p.served.inputs.iter().any(|i| i.redeemer.is_some()),
        |p| input_redeemer(p).expect("an input redeemer").index += 1000,
    );
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].ends_with(&format!("redeemer is not in the witness set of {id}")));
}

#[test]
fn a_changed_auxiliary_data_hash_is_named() {
    let (id, lines) = added(
        hash_differences,
        |p| p.written.auxiliary_data_hash.is_some(),
        |p| p.served.auxiliary_data_hash = vec![0; 32].into(),
    );
    assert_eq!(lines, vec![format!("auxiliary data hash differs in {id}")]);
}

#[test]
fn a_missing_script_data_hash_is_named() {
    let (id, lines) = added(
        hash_differences,
        |p| p.written.script_data_hash.is_some(),
        |p| p.served.script_data_hash = Vec::new().into(),
    );
    assert_eq!(lines, vec![format!("script data hash differs in {id}")]);
}

#[test]
fn a_hash_served_where_the_block_writes_none_is_named() {
    let (id, lines) = added(
        hash_differences,
        |p| p.written.script_data_hash.is_none(),
        |p| p.served.script_data_hash = vec![0; 32].into(),
    );
    assert_eq!(lines, vec![format!("script data hash differs in {id}")]);
}

#[test]
#[should_panic(expected = "u5c serves another transaction where the block writes")]
fn a_served_transaction_the_block_does_not_write_there_fails() {
    let blocks = blocks();
    let mut pairs = pairs(&blocks);
    let p = pairs.remove(0);
    let mut served = p.served.clone();
    served.hash = vec![0; 32].into();
    pair(p.written, &served, Vec::new(), false);
}

/// Defines the reading of the redeemers served beside an input, a withdrawal or a certificate, over the schema before v1 the caller names `u5c`.
macro_rules! before_v1_attached {
    () => {
        /// The served redeemer `r` at the site `site`.
        fn attached_at(site: &str, i: usize, r: &Option<u5c::Redeemer>) -> Option<Attached> {
            let r = r.as_ref()?;
            let purpose = u5c::RedeemerPurpose::try_from(r.purpose).map(|p| p.as_str_name());
            Some(Attached {
                site: format!("{site} {i}"),
                tag: purpose_tag(purpose.ok()),
                index: r.index.into(),
                bytes: r.original_cbor.to_vec(),
            })
        }

        /// Each redeemer `t` serves beside an input, a withdrawal or a certificate, named by where it is served.
        fn attached(t: &u5c::Tx) -> Vec<Attached> {
            let collateral = t.collateral.clone().unwrap_or_default().collateral;
            let mut out = Vec::new();
            for (site, inputs) in [
                ("input", &t.inputs),
                ("reference input", &t.reference_inputs),
                ("collateral input", &collateral),
            ] {
                out.extend(
                    inputs
                        .iter()
                        .enumerate()
                        .filter_map(|(i, x)| attached_at(site, i, &x.redeemer)),
                );
            }
            out.extend(
                t.withdrawals
                    .iter()
                    .enumerate()
                    .filter_map(|(i, x)| attached_at("withdrawal", i, &x.redeemer)),
            );
            out.extend(
                t.certificates
                    .iter()
                    .enumerate()
                    .filter_map(|(i, x)| attached_at("certificate", i, &x.redeemer)),
            );
            out
        }
    };
}

/// The redeemer bytes the v1beta mapper serves compared with the bytes the node wrote, the body hashes and sub transactions unjudged since v1beta holds neither.
mod v1beta {
    use pallas_utxorpc::v1beta::Mapper;
    use pallas_utxorpc::v1beta::spec::cardano as u5c;

    use super::*;
    use crate::common::NoLedger;

    before_v1_attached!();

    /// What v1beta serves of each transaction of `block` that the redeemer check judges.
    fn served(block: &MultiEraBlock) -> Vec<ServedRedeemers> {
        let mapped = Mapper::new(NoLedger).map_block(block);
        mapped
            .body
            .into_iter()
            .flat_map(|b| b.tx)
            .map(|t| ServedRedeemers {
                hash: t.hash.to_vec(),
                witness_set: Some(
                    t.witnesses
                        .iter()
                        .flat_map(|w| &w.redeemers)
                        .map(|r| r.original_cbor.to_vec())
                        .collect(),
                ),
                attached: attached(&t),
            })
            .collect()
    }

    #[test]
    fn u5c_serves_the_redeemer_bytes_the_block_writes() {
        let (differences, judged) = schema_redeemer_differences(served);
        eprintln!("{judged:?}");
        assert!(differences.is_empty(), "{}", differences.join("\n"));
        let kinds: Vec<&str> = judged
            .iter()
            .filter(|(_, n)| **n > 0)
            .map(|(kind, _)| kind.as_str())
            .collect();
        assert_eq!(kinds, ["certificate", "input", "withdrawal", "witness set"]);
    }
}

/// The redeemer bytes the v1alpha mapper serves compared with the bytes the node wrote, the witness set unjudged since v1alpha holds no redeemers there.
mod v1alpha {
    use pallas_utxorpc::v1alpha::Mapper;
    use pallas_utxorpc::v1alpha::spec::cardano as u5c;

    use super::*;
    use crate::common::NoLedger;

    before_v1_attached!();

    /// What v1alpha serves of each transaction of `block` that the redeemer check judges.
    fn served(block: &MultiEraBlock) -> Vec<ServedRedeemers> {
        let mapped = Mapper::new(NoLedger).map_block(block);
        mapped
            .body
            .into_iter()
            .flat_map(|b| b.tx)
            .map(|t| {
                let mut attached = attached(&t);
                attached.extend(
                    t.mint
                        .iter()
                        .enumerate()
                        .filter_map(|(i, x)| attached_at("mint", i, &x.redeemer)),
                );
                ServedRedeemers {
                    hash: t.hash.to_vec(),
                    witness_set: None,
                    attached,
                }
            })
            .collect()
    }

    #[test]
    fn u5c_serves_the_redeemer_bytes_the_block_writes() {
        let (differences, judged) = schema_redeemer_differences(served);
        eprintln!("{judged:?}");
        assert!(differences.is_empty(), "{}", differences.join("\n"));
        let kinds: Vec<&str> = judged
            .iter()
            .filter(|(_, n)| **n > 0)
            .map(|(kind, _)| kind.as_str())
            .collect();
        assert_eq!(kinds, ["certificate", "input", "mint", "withdrawal"]);
    }
}
