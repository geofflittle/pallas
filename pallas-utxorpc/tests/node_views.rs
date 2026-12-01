//! The u5c fields of each fixture transaction compared with the view `cardano-cli` printed of it on the node.
#![cfg(feature = "unstable")]

use std::collections::BTreeMap;

use pallas_traverse::{Era, MultiEraBlock, MultiEraTx};
use pallas_utxorpc::v1::Mapper;
use pallas_utxorpc::v1::spec::cardano as u5c;
use pallas_utxorpc::{EraCbor, TxoRef, UtxoMap};
use serde_json::{Map, Value, json};
use u5c::governance_action::GovernanceAction as G;

pub mod common;

use common::transaction_view::v1::{compare, empty, parameter_changes, resolved};
use common::transaction_view::{COMPARED, Comparison};
use common::{HeldOutputs, common, fixtures, hex_fixture, mapper, schema};

const AUXILIARY: &str = "24142b446e6c06a121530bdd52d64ebef550af13fe022b8a9210032e925e9c48";
const MINT: &str = "e094d4e90423ec4695bbfe3d3e9a3eb4398105bcc4f13107590ba94ca47bed1d";
const PLAIN: &str = "92d226e58887a1324265d53313a902f8bdb6259c9a85c9bc2e9bf7409c576322";
const PROPOSAL: &str = "4c404fe5fc51fabda3e2dd0b17e7cf23b615a1e76f0f64c198a70337a70b077a";
const REFUNDS: &str = "f527628c1e06f9d77e2df0f85b567b9427e5b4b5cb2dfa6160cf364cefebc336";
const SPEND: &str = "79d792eaddf49c8dedd72025666bae09f7ea1708cb42e3361b1d4b65647ec734";
const VOTES: &str = "794037555a13af0b81102723df3923f41c08fd0c3647f8ab9c6b99acfb026400";
const WITHDRAWALS: &str = "d390d607d12ca6a69967679c21b3d2e84915be6926d1a5257477e7d1d95aea20";
const EVERY_FIELD: &str = "ed4ef2749cf65cbcae080bebce461a2c04edb55b23da3bb71a68cbe21370d0ce";
const NO_OPTIONAL_FIELD: &str = "d781151a92e4a752ab39aea66b9dc1ed95c8ac57e4d3029aa80b4c4bd9f9c396";
const EVERY_CONWAY_PARAMETER: &str =
    "10e45f3c47bee21ae2fdf1cd4de41b6a36090e18650134371656763186a1a13e";
const EVERY_DIJKSTRA_PARAMETER: &str =
    "14cc1b972f9b1dd83ff07e82e501afc07937c15290c81687e2eb303346ef8f0f";
const WIDE_INTEGERS: &str = "8dabeaf73732abb9c9cd3f7e458ddc7151fdee72f84e853e0caaff96ea9c1ed9";

/// Every transaction of the fixture blocks and of the fixture transaction files as one schema's mapper holds it, by the hex id `id` reads.
fn mapped<T>(
    block_txs: impl Fn(&MultiEraBlock) -> Vec<T>,
    map_tx: impl Fn(&MultiEraTx) -> T,
    id: impl Fn(&T) -> String,
) -> BTreeMap<String, T> {
    let mut out = BTreeMap::new();
    for path in fixtures("blocks") {
        let raw = hex_fixture(&path);
        let block = MultiEraBlock::decode(&raw).expect("a block");
        for tx in block_txs(&block) {
            out.insert(id(&tx), tx);
        }
    }
    for (dir, era) in [
        ("transactions", Era::Dijkstra),
        ("conway-transactions", Era::Conway),
    ] {
        for path in fixtures(dir) {
            let raw = hex_fixture(&path);
            let tx = MultiEraTx::decode_for_era(era, &raw)
                .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            let mapped = map_tx(&tx);
            out.insert(id(&mapped), mapped);
        }
    }
    out
}

/// Every transaction of the fixture blocks and of the fixture transaction files as u5c holds it, by its hex id.
fn mapped_txs() -> BTreeMap<String, u5c::Tx> {
    mapped(
        |b| {
            mapper()
                .map_block(b)
                .body
                .into_iter()
                .flat_map(|b| b.tx)
                .collect()
        },
        |tx| mapper().map_tx(tx),
        |tx| hex::encode(&common(tx).hash),
    )
}

/// Every node view beside the transaction id its file is named for.
fn views() -> Vec<(String, Value)> {
    fixtures("views")
        .into_iter()
        .map(|path| {
            let text = std::fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            let id = path
                .file_stem()
                .and_then(|s| s.to_str())
                .expect("a view named by its id");
            (
                id.to_owned(),
                serde_json::from_str(&text).expect("a JSON view"),
            )
        })
        .collect()
}

/// Each view compared by `compare` with the transaction it names, panicking on a view no fixture block holds.
fn comparisons<T>(
    txs: &BTreeMap<String, T>,
    compare: fn(&Value, &T) -> Vec<Comparison>,
) -> Vec<(String, Comparison)> {
    views()
        .into_iter()
        .flat_map(|(id, view)| {
            let tx = txs
                .get(&id)
                .unwrap_or_else(|| panic!("no fixture block holds the view transaction {id}"));
            compare(&view, tx).into_iter().map(move |c| (id.clone(), c))
        })
        .collect()
}

/// How the value a schema serves at one key of one view differs from the node's value there.
enum Served {
    /// The node's value with the JSON at each pointer, which the node shows as the second text, served as the third.
    Replaced(&'static [(&'static str, &'static str, &'static str)]),
    /// The node's list with its items served in the order of the node indices given.
    Reordered(&'static [usize]),
}

impl Served {
    /// The value served where the node shows `node`, panicking where `node` is not the value this difference names.
    fn value(&self, node: &Value) -> Value {
        let json = |text: &str| serde_json::from_str::<Value>(text).expect("a JSON text");
        match self {
            Served::Replaced(replacements) => {
                let mut served = node.clone();
                for (pointer, shown, value) in *replacements {
                    let at = served
                        .pointer_mut(pointer)
                        .unwrap_or_else(|| panic!("the node shows no {pointer} in {node}"));
                    assert_eq!(*at, json(shown), "the node's {pointer}");
                    *at = json(value);
                }
                served
            }
            Served::Reordered(order) => {
                let items = node.as_array().expect("the node shows a list");
                assert_eq!(items.len(), order.len(), "the node's items");
                Value::Array(order.iter().map(|i| items[*i].clone()).collect())
            }
        }
    }
}

/// A view, a key, how the value served there differs from the node's, and the mapper defect that makes it differ.
struct Known {
    id: &'static str,
    key: &'static str,
    served: Served,
    cause: &'static str,
}

/// One line for each difference from the node that `known` does not name and for each entry of `known` that no longer shows.
fn differences(comparisons: &[(String, Comparison)], known: &[Known]) -> Vec<String> {
    let mut lines: Vec<String> = comparisons
        .iter()
        .filter_map(|(id, c)| {
            let entry = known.iter().find(|k| k.id == id && k.key == c.key);
            let expected = entry.map_or_else(|| c.node.clone(), |k| k.served.value(&c.node));
            if let Some(k) = entry.filter(|_| c.agrees()) {
                return Some(format!(
                    "{} in {id} agrees with the node although {}",
                    k.key, k.cause
                ));
            }
            (c.u5c != expected).then(|| {
                eprintln!("{id} {}\n  node {}\n  u5c  {}", c.key, c.node, c.u5c);
                format!("{} differs in {id}", c.key)
            })
        })
        .collect();
    for k in known {
        if !comparisons
            .iter()
            .any(|(id, c)| id == k.id && c.key == k.key)
        {
            lines.push(format!("no view compares {} in {}", k.key, k.id));
        }
    }
    lines
}

/// One line for each compared key that `change`, applied to the transaction `id`, alters to a value the node does not show.
fn added(id: &str, change: fn(&mut u5c::Tx)) -> Vec<String> {
    added_in(mapped_txs(), compare, id, change)
}

/// One line for each compared key that `change`, applied to the transaction `id` of `txs`, alters to a value the node does not show.
fn added_in<T>(
    mut txs: BTreeMap<String, T>,
    compare: fn(&Value, &T) -> Vec<Comparison>,
    id: &str,
    change: fn(&mut T),
) -> Vec<String> {
    let before = comparisons(&txs, compare);
    change(txs.get_mut(id).expect("the changed transaction"));
    let after = comparisons(&txs, compare);
    before
        .iter()
        .zip(&after)
        .filter(|((_, b), (_, a))| a.u5c != b.u5c && !a.agrees())
        .map(|(_, (id, a))| format!("{} differs in {id}", a.key))
        .collect()
}

/// The fields a transaction shares with its sub transactions.
fn shared(tx: &mut u5c::Tx) -> &mut u5c::TxCommon {
    tx.common.as_mut().expect("the shared fields")
}

/// The u5c integer `v`.
fn int(v: i64) -> Option<u5c::BigInt> {
    Some(u5c::BigInt {
        big_int: Some(u5c::big_int::BigInt::Int(v)),
    })
}

/// A compared key, the id of a fixture transaction and a change to that transaction's value at the key.
type Change = (&'static str, &'static str, fn(&mut u5c::Tx));

/// One change for each compared key.
const CHANGES: [Change; 16] = [
    ("inputs", PLAIN, |tx| shared(tx).inputs[0].output_index += 1),
    ("outputs", PLAIN, |tx| shared(tx).outputs[0].coin = int(1)),
    ("collateral inputs", SPEND, |tx| {
        tx.collateral.as_mut().expect("collateral").collateral[0].output_index += 1
    }),
    ("return collateral", PROPOSAL, |tx| {
        let c = tx.collateral.as_mut().expect("collateral");
        c.collateral_return.as_mut().expect("a return").coin = int(1)
    }),
    ("fee", PLAIN, |tx| tx.fee = int(1)),
    ("validity range", SPEND, |tx| {
        shared(tx).validity.as_mut().expect("a validity").start = Some(1)
    }),
    ("metadata", AUXILIARY, |tx| {
        shared(tx)
            .auxiliary
            .as_mut()
            .expect("auxiliary data")
            .metadata[0]
            .label += 1
    }),
    ("auxiliary scripts", AUXILIARY, |tx| {
        shared(tx)
            .auxiliary
            .as_mut()
            .expect("auxiliary data")
            .scripts
            .pop();
    }),
    ("withdrawals", WITHDRAWALS, |tx| {
        shared(tx).withdrawals[1].coin = int(1)
    }),
    ("mint", MINT, |tx| {
        shared(tx).mint[0].assets[0].quantity = int(8)
    }),
    ("certificates", REFUNDS, |tx| {
        shared(tx).certificates.swap(0, 2)
    }),
    ("governance actions", PROPOSAL, |tx| {
        shared(tx).proposals[0]
            .anchor
            .as_mut()
            .expect("an anchor")
            .url += "x"
    }),
    ("voters", VOTES, |tx| shared(tx).votes[0].votes[0].vote = 1),
    ("redeemers", MINT, |tx| {
        let w = shared(tx).witnesses.as_mut().expect("witnesses");
        w.redeemers[0].ex_units.as_mut().expect("units").steps += 1
    }),
    ("currentTreasuryValue", WITHDRAWALS, |tx| {
        shared(tx).treasury_value = int(1)
    }),
    ("treasuryDonation", PLAIN, |tx| {
        shared(tx).treasury_donation = int(5)
    }),
];

/// The action of kind `$kind` that proposal `$i` of the transaction `$tx` makes.
macro_rules! action {
    ($tx:expr, $i:expr, $kind:ident) => {
        match shared($tx).proposals[$i]
            .gov_action
            .as_mut()
            .and_then(|a| a.governance_action.as_mut())
        {
            Some(G::$kind(a)) => a,
            other => panic!("{other:?} is not a {}", stringify!($kind)),
        }
    };
}

/// The credential `c` with its hash read as the other kind.
fn flip(c: &mut u5c::StakeCredential) {
    use u5c::stake_credential::StakeCredential as C;
    c.stake_credential = match c.stake_credential.take().expect("a credential") {
        C::AddrKeyHash(h) => Some(C::ScriptHash(h)),
        C::ScriptHash(h) => Some(C::AddrKeyHash(h)),
    };
}

/// The reward account `a` with its credential read as the other kind.
fn flip_account<B: AsRef<[u8]> + From<Vec<u8>>>(a: &mut B) {
    let mut bytes = a.as_ref().to_vec();
    bytes[0] ^= 0x10;
    *a = bytes.into();
}

/// An action id that no fixture proposal names.
fn other_id() -> Option<u5c::GovernanceActionId> {
    Some(u5c::GovernanceActionId {
        transaction_id: vec![7; 32].into(),
        governance_action_index: 9,
    })
}

/// A field of a governance action, the id of a fixture transaction and a change to that field.
type GovernanceChange = (&'static str, &'static str, fn(&mut u5c::Tx));

/// One change for each governance action field the comparison renders.
const GOVERNANCE_CHANGES: [GovernanceChange; 23] = [
    ("proposal deposit", EVERY_FIELD, |tx| {
        shared(tx).proposals[0].deposit = int(1)
    }),
    ("proposal anchor", NO_OPTIONAL_FIELD, |tx| {
        shared(tx).proposals[0]
            .anchor
            .as_mut()
            .expect("an anchor")
            .content_hash = vec![0; 32].into()
    }),
    ("proposal return address", NO_OPTIONAL_FIELD, |tx| {
        flip_account(&mut shared(tx).proposals[0].reward_account)
    }),
    ("committee previous action", EVERY_FIELD, |tx| {
        let id = action!(tx, 0, UpdateCommitteeAction).gov_action_id.as_mut();
        id.expect("an id").governance_action_index += 1
    }),
    ("committee removed member", EVERY_FIELD, |tx| {
        flip(&mut action!(tx, 0, UpdateCommitteeAction).remove_committee_credentials[0])
    }),
    ("committee added member", EVERY_FIELD, |tx| {
        let member = &mut action!(tx, 0, UpdateCommitteeAction).new_committee_credentials[0];
        flip(member.committee_cold_credential.as_mut().expect("a member"))
    }),
    ("committee member expiry", EVERY_FIELD, |tx| {
        action!(tx, 0, UpdateCommitteeAction).new_committee_credentials[1].expires_epoch += 1
    }),
    ("committee fraction threshold", EVERY_FIELD, |tx| {
        let threshold = action!(tx, 0, UpdateCommitteeAction)
            .new_committee_threshold
            .as_mut();
        threshold.expect("a threshold").numerator = 1
    }),
    ("committee decimal threshold", NO_OPTIONAL_FIELD, |tx| {
        let threshold = action!(tx, 0, UpdateCommitteeAction)
            .new_committee_threshold
            .as_mut();
        threshold.expect("a threshold").denominator = 4
    }),
    ("constitution anchor", EVERY_FIELD, |tx| {
        let c = action!(tx, 1, NewConstitutionAction).constitution.as_mut();
        c.and_then(|c| c.anchor.as_mut()).expect("an anchor").url += "x"
    }),
    ("constitution guardrail script", EVERY_FIELD, |tx| {
        let c = action!(tx, 1, NewConstitutionAction).constitution.as_mut();
        c.expect("a constitution").hash = Default::default()
    }),
    ("hard fork protocol version", EVERY_FIELD, |tx| {
        let v = action!(tx, 2, HardForkInitiationAction)
            .protocol_version
            .as_mut();
        v.expect("a version").minor += 1
    }),
    ("hard fork previous action", NO_OPTIONAL_FIELD, |tx| {
        action!(tx, 2, HardForkInitiationAction).gov_action_id = other_id()
    }),
    ("info action kind", EVERY_FIELD, |tx| {
        action!(tx, 3, InfoAction);
        shared(tx).proposals[3].gov_action = Some(u5c::GovernanceAction {
            governance_action: Some(G::NoConfidenceAction(Default::default())),
        })
    }),
    ("no confidence previous action", EVERY_FIELD, |tx| {
        let id = action!(tx, 4, NoConfidenceAction).gov_action_id.as_mut();
        id.expect("an id").transaction_id = vec![7; 32].into()
    }),
    (
        "no confidence absent previous action",
        NO_OPTIONAL_FIELD,
        |tx| action!(tx, 3, NoConfidenceAction).gov_action_id = other_id(),
    ),
    ("parameter change previous action", EVERY_FIELD, |tx| {
        action!(tx, 5, ParameterChangeAction).gov_action_id = None
    }),
    ("parameter change parameters", NO_OPTIONAL_FIELD, |tx| {
        let update = action!(tx, 4, ParameterChangeAction)
            .protocol_param_update
            .as_mut();
        update.expect("an update").max_endorser_block_txs_size = Some(1)
    }),
    ("parameter change guardrail script", EVERY_FIELD, |tx| {
        action!(tx, 5, ParameterChangeAction).policy_hash = Default::default()
    }),
    ("treasury withdrawal amount", EVERY_FIELD, |tx| {
        action!(tx, 6, TreasuryWithdrawalsAction).withdrawals[1].coin = int(1)
    }),
    ("treasury withdrawal account", EVERY_FIELD, |tx| {
        flip_account(&mut action!(tx, 6, TreasuryWithdrawalsAction).withdrawals[0].reward_account)
    }),
    (
        "treasury withdrawal guardrail script",
        NO_OPTIONAL_FIELD,
        |tx| action!(tx, 5, TreasuryWithdrawalsAction).policy_hash = vec![1; 28].into(),
    ),
    ("treasury withdrawal count", NO_OPTIONAL_FIELD, |tx| {
        action!(tx, 5, TreasuryWithdrawalsAction)
            .withdrawals
            .clear()
    }),
];

#[test]
fn each_governance_field_differs_for_a_changed_value() {
    for (field, id, change) in GOVERNANCE_CHANGES {
        assert_eq!(
            added(id, change),
            vec![format!("governance actions differs in {id}")],
            "{field}"
        );
    }
}

#[test]
fn each_compared_key_differs_for_a_changed_value() {
    let keys: Vec<&str> = CHANGES.iter().map(|(key, _, _)| *key).collect();
    assert_eq!(keys, COMPARED);
    for (key, id, change) in CHANGES {
        assert_eq!(added(id, change), vec![format!("{key} differs in {id}")]);
    }
}

/// The compared keys for which every view holds the value a transaction holding no field renders.
fn unshown(comparisons: &[(String, Comparison)], empty: &[Comparison]) -> Vec<&'static str> {
    empty
        .iter()
        .filter(|e| {
            !comparisons
                .iter()
                .any(|(_, c)| c.key == e.key && c.node != e.u5c)
        })
        .map(|e| e.key)
        .collect()
}

#[test]
fn u5c_holds_what_the_node_shows_of_each_transaction() {
    let comparisons = comparisons(&mapped_txs(), compare);
    let differences = differences(&comparisons, &[]);
    assert!(differences.is_empty(), "{}", differences.join("\n"));
    let empty = empty();
    assert_eq!(empty.len(), COMPARED.len());
    let unheld = unshown(&comparisons, &empty);
    assert!(
        unheld.is_empty(),
        "no node view holds a value for {unheld:?}"
    );
}

#[test]
fn a_known_difference_no_view_compares_fails() {
    let known = [Known {
        id: PLAIN,
        key: "fee",
        served: Served::Reordered(&[]),
        cause: "a test",
    }];
    assert_eq!(
        differences(&[], &known),
        vec![format!("no view compares fee in {PLAIN}")]
    );
}

#[test]
#[should_panic(expected = "the node's /0")]
fn a_known_difference_the_node_does_not_show_fails() {
    let c = Comparison {
        key: "fee",
        node: json!([1]),
        u5c: json!([2]),
    };
    let known = [Known {
        id: PLAIN,
        key: "fee",
        served: Served::Replaced(&[("/0", "3", "2")]),
        cause: "a test",
    }];
    differences(&[(PLAIN.to_owned(), c)], &known);
}

/// The parameters of each parameter change a view prints beside those a schema renders for the same proposal.
type ParameterChanges<T> = fn(&Value, &T) -> Vec<(Map<String, Value>, Map<String, Value>)>;

/// One line for each parameter of a parameter change whose u5c value differs from the node's, by the name the view prints.
fn parameter_differences(txs: &BTreeMap<String, u5c::Tx>) -> Vec<String> {
    parameter_differences_in(txs, parameter_changes)
}

/// One line for each parameter of a parameter change whose value in `txs` differs from the node's, by the name the view prints.
fn parameter_differences_in<T>(
    txs: &BTreeMap<String, T>,
    parameter_changes: ParameterChanges<T>,
) -> Vec<String> {
    views()
        .into_iter()
        .flat_map(|(id, view)| {
            let tx = txs
                .get(&id)
                .unwrap_or_else(|| panic!("no fixture holds the view transaction {id}"));
            parameter_changes(&view, tx)
                .into_iter()
                .flat_map(|(node, u5c)| {
                    let names: std::collections::BTreeSet<&String> =
                        node.keys().chain(u5c.keys()).collect();
                    names
                        .into_iter()
                        .filter(|name| node.get(*name) != u5c.get(*name))
                        .map(|name| {
                            eprintln!(
                                "{id} {name}\n  node {:?}\n  u5c  {:?}",
                                node.get(name),
                                u5c.get(name)
                            );
                            format!("{name} differs in {id}")
                        })
                        .collect::<Vec<_>>()
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

#[test]
fn u5c_holds_each_parameter_the_node_shows() {
    let differences = parameter_differences(&mapped_txs());
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}

#[test]
fn two_swapped_u5c_parameters_each_differ_from_the_node() {
    for id in [EVERY_CONWAY_PARAMETER, EVERY_DIJKSTRA_PARAMETER] {
        let mut txs = mapped_txs();
        let tx = txs.get_mut(id).expect("the changed transaction");
        let update = action!(tx, 0, ParameterChangeAction)
            .protocol_param_update
            .as_mut()
            .expect("an update");
        std::mem::swap(&mut update.max_block_body_size, &mut update.max_tx_size);
        assert_eq!(
            parameter_differences(&txs),
            vec![
                format!("maxBlockBodySize differs in {id}"),
                format!("maxTxSize differs in {id}"),
            ]
        );
    }
}

/// The number of keys the `protocol_param_update` rule of the CDDL in `pallas-primitives/src/<era>` names.
fn cddl_parameter_keys(era: &str) -> usize {
    let path = format!(
        "{}/../pallas-primitives/src/{era}/defs.cddl",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    schema::keys(&text, "protocol_param_update").len()
}

#[test]
fn the_cddl_parameter_key_count_equals_the_most_keys_a_view_and_u5c_set_in_each_era() {
    let txs = mapped_txs();
    let views = views();
    let counts: Vec<(&str, usize, usize, usize)> = [("Conway", "conway"), ("Dijkstra", "dijkstra")]
        .into_iter()
        .map(|(era, dir)| {
            let changes: Vec<_> = views
                .iter()
                .filter(|(_, view)| view["era"] == era)
                .flat_map(|(id, view)| parameter_changes(view, &txs[id]))
                .collect();
            let shown = changes.iter().map(|(node, _)| node.len()).max();
            let held = changes.iter().map(|(_, u5c)| u5c.len()).max();
            let cddl = cddl_parameter_keys(dir);
            eprintln!("{era}: CDDL {cddl}, view {shown:?}, u5c {held:?}");
            (era, cddl, shown.unwrap_or(0), held.unwrap_or(0))
        })
        .collect();
    let expected: Vec<_> = counts
        .iter()
        .map(|&(era, n, _, _)| (era, n, n, n))
        .collect();
    assert_eq!(counts, expected);
}

/// Every proposal the node views print.
fn view_proposals() -> Vec<Value> {
    views()
        .into_iter()
        .flat_map(|(_, view)| {
            view["governance actions"]
                .as_array()
                .expect("the view governance actions are a list")
                .clone()
        })
        .collect()
}

/// The contents of proposal `p` when its action has the tag `tag`.
fn contents<'a>(p: &'a Value, tag: &str) -> Option<&'a Value> {
    let action = &p["governance action"];
    (action["tag"] == tag).then(|| &action["contents"])
}

/// Item `i` of the contents of proposal `p` when its action has the tag `tag` and its contents are a list that long.
fn item<'a>(p: &'a Value, tag: &str, i: usize) -> Option<&'a Value> {
    contents(p, tag)
        .and_then(Value::as_array)
        .and_then(|c| c.get(i))
}

/// The credential kinds the list or map `v` names, as `keyHash` or `scriptHash`.
fn credential_kinds(v: &Value) -> Vec<String> {
    let names: Vec<String> = match v {
        Value::Array(items) => items
            .iter()
            .flat_map(|c| c.as_object().into_iter().flat_map(|o| o.keys().cloned()))
            .collect(),
        Value::Object(map) => map.keys().cloned().collect(),
        _ => Vec::new(),
    };
    let mut kinds: Vec<String> = names
        .iter()
        .map(|n| n.split('-').next().expect("a kind").to_owned())
        .collect();
    kinds.sort();
    kinds.dedup();
    kinds
}

/// A governance action class and a test on a proposal the node view prints.
type Class = (&'static str, fn(&Value) -> bool);

/// The governance action classes some node view must hold.
const GOVERNANCE_CLASSES: [Class; 29] = [
    ("ParameterChange with a previous action", |p| {
        item(p, "ParameterChange", 0).is_some_and(Value::is_object)
    }),
    ("ParameterChange without a previous action", |p| {
        item(p, "ParameterChange", 0).is_some_and(Value::is_null)
    }),
    ("ParameterChange with a guardrail script", |p| {
        item(p, "ParameterChange", 2).is_some_and(Value::is_string)
    }),
    ("ParameterChange without a guardrail script", |p| {
        item(p, "ParameterChange", 2).is_some_and(Value::is_null)
    }),
    ("HardForkInitiation with a previous action", |p| {
        item(p, "HardForkInitiation", 0).is_some_and(Value::is_object)
    }),
    ("HardForkInitiation without a previous action", |p| {
        item(p, "HardForkInitiation", 0).is_some_and(Value::is_null)
    }),
    ("TreasuryWithdrawals with several withdrawals", |p| {
        item(p, "TreasuryWithdrawals", 0)
            .and_then(Value::as_array)
            .is_some_and(|w| w.len() > 1)
    }),
    ("TreasuryWithdrawals with one withdrawal", |p| {
        item(p, "TreasuryWithdrawals", 0)
            .and_then(Value::as_array)
            .is_some_and(|w| w.len() == 1)
    }),
    ("TreasuryWithdrawals to key and script credentials", |p| {
        item(p, "TreasuryWithdrawals", 0)
            .and_then(Value::as_array)
            .is_some_and(|w| {
                let accounts: Vec<Value> = w.iter().map(|w| w[0]["credential"].clone()).collect();
                credential_kinds(&Value::Array(accounts)) == ["keyHash", "scriptHash"]
            })
    }),
    ("TreasuryWithdrawals with a guardrail script", |p| {
        item(p, "TreasuryWithdrawals", 1).is_some_and(Value::is_string)
    }),
    ("TreasuryWithdrawals without a guardrail script", |p| {
        item(p, "TreasuryWithdrawals", 1).is_some_and(Value::is_null)
    }),
    ("NoConfidence with a previous action", |p| {
        contents(p, "NoConfidence").is_some_and(Value::is_object)
    }),
    ("NoConfidence without a previous action", |p| {
        contents(p, "NoConfidence").is_some_and(Value::is_null)
    }),
    ("UpdateCommittee with a previous action", |p| {
        item(p, "UpdateCommittee", 0).is_some_and(Value::is_object)
    }),
    ("UpdateCommittee without a previous action", |p| {
        item(p, "UpdateCommittee", 0).is_some_and(Value::is_null)
    }),
    ("UpdateCommittee removing key and script members", |p| {
        item(p, "UpdateCommittee", 1)
            .is_some_and(|r| credential_kinds(r) == ["keyHash", "scriptHash"])
    }),
    ("UpdateCommittee removing no member", |p| {
        item(p, "UpdateCommittee", 1).is_some_and(|r| r.as_array().is_some_and(Vec::is_empty))
    }),
    ("UpdateCommittee adding key and script members", |p| {
        item(p, "UpdateCommittee", 2)
            .is_some_and(|a| credential_kinds(a) == ["keyHash", "scriptHash"])
    }),
    ("UpdateCommittee adding no member", |p| {
        item(p, "UpdateCommittee", 2).is_some_and(|a| a.as_object().is_some_and(Map::is_empty))
    }),
    (
        "UpdateCommittee with a threshold printed as a decimal",
        |p| item(p, "UpdateCommittee", 3).is_some_and(Value::is_number),
    ),
    (
        "UpdateCommittee with a threshold printed as a fraction",
        |p| item(p, "UpdateCommittee", 3).is_some_and(Value::is_object),
    ),
    ("NewConstitution with a previous action", |p| {
        item(p, "NewConstitution", 0).is_some_and(Value::is_object)
    }),
    ("NewConstitution without a previous action", |p| {
        item(p, "NewConstitution", 0).is_some_and(Value::is_null)
    }),
    ("NewConstitution with a guardrail script", |p| {
        item(p, "NewConstitution", 1).is_some_and(|c| c.get("script").is_some())
    }),
    ("NewConstitution without a guardrail script", |p| {
        item(p, "NewConstitution", 1).is_some_and(|c| c.is_object() && c.get("script").is_none())
    }),
    ("InfoAction", |p| {
        contents(p, "InfoAction").is_some_and(Value::is_null)
    }),
    (
        "a proposal returning its deposit to a key credential",
        |p| p["return address"]["credential"].get("keyHash").is_some(),
    ),
    (
        "a proposal returning its deposit to a script credential",
        |p| {
            p["return address"]["credential"]
                .get("scriptHash")
                .is_some()
        },
    ),
    ("a proposal whose anchor has a URL and a data hash", |p| {
        p["anchor"]["url"].is_string() && p["anchor"]["dataHash"].is_string()
    }),
];

/// The names of the governance action classes no proposal in `proposals` holds.
fn unheld_classes(proposals: &[Value]) -> Vec<&'static str> {
    GOVERNANCE_CLASSES
        .iter()
        .filter(|(_, held)| !proposals.iter().any(held))
        .map(|(name, _)| *name)
        .collect()
}

#[test]
fn the_node_views_hold_every_governance_action_class() {
    assert_eq!(unheld_classes(&view_proposals()), Vec::<&str>::new());
}

#[test]
fn a_governance_action_class_no_view_holds_is_named() {
    let without_info: Vec<Value> = view_proposals()
        .into_iter()
        .filter(|p| p["governance action"]["tag"] != "InfoAction")
        .collect();
    assert_eq!(unheld_classes(&without_info), vec!["InfoAction"]);
}

#[test]
#[should_panic(expected = "the view key extra is in neither the compared nor the unjudged list")]
fn a_view_key_neither_list_names_fails() {
    let txs = mapped_txs();
    let (id, mut view) = views().remove(0);
    view["extra"] = Value::Null;
    compare(&view, &txs[&id]);
}

#[test]
#[should_panic(expected = "the view lacks the key fee")]
fn a_view_without_a_compared_key_fails() {
    let txs = mapped_txs();
    let (id, mut view) = views().remove(0);
    view.as_object_mut().expect("an object").remove("fee");
    compare(&view, &txs[&id]);
}

/// The outputs of a transaction, each by the reference that spends it, beside the transaction's hex id.
fn outputs_of(tx: &MultiEraTx) -> (String, Vec<(TxoRef, EraCbor)>) {
    let hash = tx.hash();
    let outputs = tx
        .outputs()
        .iter()
        .enumerate()
        .map(|(i, o)| ((hash, i as u32), (o.era(), o.encode())))
        .collect();
    (hex::encode(hash), outputs)
}

/// Every output of the fixture transactions, by the reference that spends it.
fn fixture_outputs() -> UtxoMap {
    mapped(
        |b| b.txs().iter().map(outputs_of).collect(),
        outputs_of,
        |(id, _)| id.clone(),
    )
    .into_values()
    .flat_map(|(_, outputs)| outputs)
    .collect()
}

/// Every fixture transaction as u5c holds it with its inputs resolved against the outputs of the fixture transactions, by its hex id.
fn resolved_txs() -> BTreeMap<String, u5c::Tx> {
    let mapper = Mapper::new(HeldOutputs(fixture_outputs()));
    mapped(
        |b| {
            mapper
                .map_block(b)
                .body
                .into_iter()
                .flat_map(|b| b.tx)
                .collect()
        },
        |tx| mapper.map_tx(tx),
        |tx| hex::encode(&common(tx).hash),
    )
}

/// Each input a view names whose producing transaction has a view, beside one line for each of them whose u5c output differs from the one the producing view prints.
fn resolved_differences(txs: &BTreeMap<String, u5c::Tx>) -> (Vec<String>, Vec<String>) {
    let views: BTreeMap<String, Value> = views().into_iter().collect();
    let mut compared = Vec::new();
    let mut lines = Vec::new();
    for (id, view) in &views {
        let tx = txs
            .get(id)
            .unwrap_or_else(|| panic!("no fixture holds the view transaction {id}"));
        let collateral = tx.collateral.as_ref().map_or(&[][..], |c| &c.collateral);
        for (key, served) in [
            ("inputs", &common(tx).inputs[..]),
            ("collateral inputs", collateral),
            ("reference inputs", &common(tx).reference_inputs[..]),
        ] {
            let named = view[key]
                .as_array()
                .unwrap_or_else(|| panic!("the view {key} of {id} are a list"));
            for name in named {
                let name = name.as_str().expect("an input named by text");
                let (hash, index) = name.split_once('#').expect("a hash and an index");
                let Some(producer) = views.get(hash) else {
                    continue;
                };
                let line = format!("{key} {name} of {id}");
                let index: usize = index.parse().expect("an output index");
                let node = producer["outputs"]
                    .get(index)
                    .unwrap_or_else(|| panic!("the view of {hash} has no output {index}"));
                let output = served
                    .iter()
                    .find(|i| format!("{}#{}", hex::encode(&i.tx_hash), i.output_index) == name)
                    .and_then(|i| i.as_output.as_ref());
                let c = resolved(node, output);
                if !c.agrees() {
                    eprintln!("{line}\n  node {}\n  u5c  {}", c.node, c.u5c);
                    lines.push(format!("{line} differs from the producing view"));
                }
                compared.push(line);
            }
        }
    }
    (compared, lines)
}

/// The inputs a view names whose producing transaction has a view, each by its view key, its reference and the spending transaction.
const RESOLVED: [&str; 6] = [
    "inputs b7ec11b82781208b9c5e72f77720df3f6e8012e65e5a20d77850791e54d35413#0 of 92d226e58887a1324265d53313a902f8bdb6259c9a85c9bc2e9bf7409c576322",
    "inputs f527628c1e06f9d77e2df0f85b567b9427e5b4b5cb2dfa6160cf364cefebc336#0 of 9bfad6d0ff711e1943efdd5c283076ea805a6697c465522e4672fdef4e131b91",
    "inputs 9bfad6d0ff711e1943efdd5c283076ea805a6697c465522e4672fdef4e131b91#0 of b7ec11b82781208b9c5e72f77720df3f6e8012e65e5a20d77850791e54d35413",
    "inputs dfbeca532c2de9a8d914df1f641647b26bb61f8ce213f212aefb653bd1424ffa#0 of d390d607d12ca6a69967679c21b3d2e84915be6926d1a5257477e7d1d95aea20",
    "inputs 24142b446e6c06a121530bdd52d64ebef550af13fe022b8a9210032e925e9c48#1 of e094d4e90423ec4695bbfe3d3e9a3eb4398105bcc4f13107590ba94ca47bed1d",
    "inputs d390d607d12ca6a69967679c21b3d2e84915be6926d1a5257477e7d1d95aea20#1 of f527628c1e06f9d77e2df0f85b567b9427e5b4b5cb2dfa6160cf364cefebc336",
];

#[test]
fn u5c_resolves_each_input_to_the_output_the_producing_view_shows() {
    let (compared, differences) = resolved_differences(&resolved_txs());
    assert_eq!(compared, RESOLVED);
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}

#[test]
fn a_changed_resolved_output_differs_from_the_producing_view() {
    let mut txs = resolved_txs();
    let tx = txs.get_mut(PLAIN).expect("the changed transaction");
    let output = shared(tx).inputs[0].as_output.as_mut();
    output.expect("a resolved output").coin = int(1);
    let (_, differences) = resolved_differences(&txs);
    assert_eq!(
        differences,
        vec![format!("{} differs from the producing view", RESOLVED[0])]
    );
}

#[test]
fn an_input_resolved_to_no_output_differs_from_the_producing_view() {
    let (compared, differences) = resolved_differences(&mapped_txs());
    let lines: Vec<String> = RESOLVED
        .iter()
        .map(|line| format!("{line} differs from the producing view"))
        .collect();
    assert_eq!(
        (compared, differences),
        (RESOLVED.map(String::from).to_vec(), lines)
    );
}

/// Defines the view tests of a schema before v1 over the `u5c`, `Mapper`, renderer and `CHANGES` the caller names.
macro_rules! before_v1_view_tests {
    () => {
        use u5c::governance_action::GovernanceAction as G;

        /// The mapper the tests check.
        fn mapper() -> Mapper<NoLedger> {
            Mapper::new(NoLedger)
        }

        /// Every fixture transaction as the mapper holds it, by its hex id.
        fn mapped_txs() -> BTreeMap<String, u5c::Tx> {
            mapped(
                |b| {
                    mapper()
                        .map_block(b)
                        .body
                        .into_iter()
                        .flat_map(|b| b.tx)
                        .collect()
                },
                |tx| mapper().map_tx(tx),
                |tx| hex::encode(&tx.hash),
            )
        }

        /// The integer `v`.
        fn int(v: i64) -> Option<u5c::BigInt> {
            Some(u5c::BigInt {
                big_int: Some(u5c::big_int::BigInt::Int(v)),
            })
        }

        /// A compared key, the id of a fixture transaction and a change to that transaction's value at the key.
        type Change = (&'static str, &'static str, fn(&mut u5c::Tx));

        #[test]
        fn each_unheld_key_is_a_compared_key() {
            for (key, _) in UNHELD {
                assert!(COMPARED.contains(&key), "{key}");
            }
        }

        #[test]
        fn each_compared_key_differs_for_a_changed_value() {
            let keys: Vec<&str> = CHANGES.iter().map(|(key, _, _)| *key).collect();
            let held: Vec<&str> = empty().iter().map(|e| e.key).collect();
            assert_eq!(keys, held);
            for (key, id, change) in CHANGES {
                assert_eq!(
                    added_in(mapped_txs(), compare, id, change),
                    vec![format!("{key} differs in {id}")]
                );
            }
        }

        #[test]
        fn u5c_holds_what_the_node_shows_of_each_transaction() {
            let comparisons = comparisons(&mapped_txs(), compare);
            let differences = differences(&comparisons, &BEFORE_V1_KNOWN);
            assert!(differences.is_empty(), "{}", differences.join("\n"));
            let unheld = unshown(&comparisons, &empty());
            assert!(
                unheld.is_empty(),
                "no node view holds a value for {unheld:?}"
            );
        }

        #[test]
        fn a_further_value_under_a_known_difference_differs() {
            let mut comparisons = comparisons(&mapped_txs(), compare);
            for (id, c) in &mut comparisons {
                if BEFORE_V1_KNOWN.iter().any(|k| k.id == id && k.key == c.key) {
                    c.u5c.as_array_mut().expect("a list").push(Value::Null);
                }
            }
            let lines: Vec<String> = BEFORE_V1_KNOWN
                .iter()
                .map(|k| format!("{} differs in {}", k.key, k.id))
                .collect();
            assert_eq!(differences(&comparisons, &BEFORE_V1_KNOWN), lines);
        }

        #[test]
        fn a_known_difference_that_no_longer_shows_fails() {
            let mut comparisons = comparisons(&mapped_txs(), compare);
            for (_, c) in &mut comparisons {
                c.u5c = c.node.clone();
            }
            let lines: Vec<String> = BEFORE_V1_KNOWN
                .iter()
                .map(|k| {
                    let (key, id, cause) = (k.key, k.id, k.cause);
                    format!("{key} in {id} agrees with the node although {cause}")
                })
                .collect();
            assert_eq!(differences(&comparisons, &BEFORE_V1_KNOWN), lines);
        }

        #[test]
        fn u5c_holds_each_parameter_the_node_shows() {
            let differences = parameter_differences_in(&mapped_txs(), parameter_changes);
            assert!(differences.is_empty(), "{}", differences.join("\n"));
        }

        #[test]
        fn two_swapped_u5c_parameters_each_differ_from_the_node() {
            for id in [EVERY_CONWAY_PARAMETER, EVERY_DIJKSTRA_PARAMETER] {
                let mut txs = mapped_txs();
                let tx = txs.get_mut(id).expect("the changed transaction");
                let action = tx.proposals[0]
                    .gov_action
                    .as_mut()
                    .and_then(|a| a.governance_action.as_mut());
                let Some(G::ParameterChangeAction(a)) = action else {
                    panic!("{action:?} is not a parameter change");
                };
                let update = a.protocol_param_update.as_mut().expect("an update");
                std::mem::swap(&mut update.max_block_body_size, &mut update.max_tx_size);
                assert_eq!(
                    parameter_differences_in(&txs, parameter_changes),
                    vec![
                        format!("maxBlockBodySize differs in {id}"),
                        format!("maxTxSize differs in {id}"),
                    ]
                );
            }
        }
    };
}

/// The values where a schema before v1 differs from the node.
const BEFORE_V1_KNOWN: [Known; 4] = [
    Known {
        id: WIDE_INTEGERS,
        key: "outputs",
        served: Served::Replaced(&[
            (
                "/0/datum/list/2/int",
                "9223372036854775808",
                "-9223372036854775808",
            ),
            ("/0/datum/list/3/int", "18446744073709551615", "-1"),
            (
                "/0/datum/list/6/int",
                "-9223372036854775809",
                "9223372036854775807",
            ),
            ("/0/datum/list/7/int", "-18446744073709551616", "0"),
        ]),
        cause: "the mapper cuts a Plutus integer to 64 bits",
    },
    Known {
        id: WIDE_INTEGERS,
        key: "redeemers",
        served: Served::Replaced(&[(
            "/0/redeemer/data",
            r#""List [I 0,I 9223372036854775807,I 9223372036854775808,I 18446744073709551615,I (-1),I (-9223372036854775808),I (-9223372036854775809),I (-18446744073709551616),I 664613997892457936451903530140172289]""#,
            r#""List [I 0,I 9223372036854775807,I (-9223372036854775808),I (-1),I (-1),I (-9223372036854775808),I 9223372036854775807,I 0,I 664613997892457936451903530140172289]""#,
        )]),
        cause: "the mapper cuts a Plutus integer to 64 bits",
    },
    Known {
        id: WITHDRAWALS,
        key: "withdrawals",
        served: Served::Reordered(&[1, 2, 0]),
        cause: "the mapper orders withdrawals by their bytes",
    },
    Known {
        id: WITHDRAWALS,
        key: "redeemers",
        served: Served::Replaced(&[(
            "/0/purpose/withdrawing reward from script address/credential",
            r#"{"scriptHash":"186e32faa80a26810392fda6d559c7ed4721a65ce1c9d4ef3e1c87b4"}"#,
            r#"{"keyHash":"2677345d50bdf8e8a8d526f34bace938c51b8bdff2dbd8b420a26227"}"#,
        )]),
        cause: "the mapper indexes reward redeemers by the byte order of the withdrawals",
    },
];

/// The views compared with what the v1beta mapper holds of each transaction.
mod v1beta {
    use pallas_utxorpc::v1beta::Mapper;
    use pallas_utxorpc::v1beta::spec::cardano as u5c;

    use super::*;
    use crate::common::NoLedger;
    use crate::common::transaction_view::v1beta::{UNHELD, compare, empty, parameter_changes};

    before_v1_view_tests!();

    /// One change for each compared key v1beta holds.
    const CHANGES: [Change; 14] = [
        ("inputs", PLAIN, |tx| tx.inputs[0].output_index += 1),
        ("outputs", PLAIN, |tx| tx.outputs[0].coin = int(1)),
        ("collateral inputs", SPEND, |tx| {
            tx.collateral.as_mut().expect("collateral").collateral[0].output_index += 1
        }),
        ("return collateral", PROPOSAL, |tx| {
            let c = tx.collateral.as_mut().expect("collateral");
            c.collateral_return.as_mut().expect("a return").coin = int(1)
        }),
        ("fee", PLAIN, |tx| tx.fee = int(1)),
        ("validity range", SPEND, |tx| {
            tx.validity.as_mut().expect("a validity").start = 1
        }),
        ("metadata", AUXILIARY, |tx| {
            tx.auxiliary.as_mut().expect("auxiliary data").metadata[0].label += 1
        }),
        ("auxiliary scripts", AUXILIARY, |tx| {
            tx.auxiliary.as_mut().expect("auxiliary data").scripts.pop();
        }),
        ("withdrawals", WITHDRAWALS, |tx| {
            tx.withdrawals[1].coin = int(1)
        }),
        ("mint", MINT, |tx| tx.mint[0].assets[0].quantity = int(8)),
        ("certificates", REFUNDS, |tx| tx.certificates.swap(0, 2)),
        ("governance actions", PROPOSAL, |tx| {
            tx.proposals[0].anchor.as_mut().expect("an anchor").url += "x"
        }),
        ("voters", VOTES, |tx| tx.votes[0].votes[0].vote = 1),
        ("redeemers", MINT, |tx| {
            let w = tx.witnesses.as_mut().expect("witnesses");
            w.redeemers[0].ex_units.as_mut().expect("units").steps += 1
        }),
    ];
}

/// The views compared with what the v1alpha mapper holds of each transaction.
mod v1alpha {
    use pallas_utxorpc::v1alpha::Mapper;
    use pallas_utxorpc::v1alpha::spec::cardano as u5c;

    use super::*;
    use crate::common::NoLedger;
    use crate::common::transaction_view::v1alpha::{UNHELD, compare, empty, parameter_changes};

    before_v1_view_tests!();

    /// The minted quantity `v`.
    fn minted(v: i64) -> Option<u5c::asset::Quantity> {
        int(v).map(u5c::asset::Quantity::MintCoin)
    }

    /// One change for each compared key v1alpha holds.
    const CHANGES: [Change; 13] = [
        ("inputs", PLAIN, |tx| tx.inputs[0].output_index += 1),
        ("outputs", PLAIN, |tx| tx.outputs[0].coin = int(1)),
        ("collateral inputs", SPEND, |tx| {
            tx.collateral.as_mut().expect("collateral").collateral[0].output_index += 1
        }),
        ("return collateral", PROPOSAL, |tx| {
            let c = tx.collateral.as_mut().expect("collateral");
            c.collateral_return.as_mut().expect("a return").coin = int(1)
        }),
        ("fee", PLAIN, |tx| tx.fee = int(1)),
        ("validity range", SPEND, |tx| {
            tx.validity.as_mut().expect("a validity").start = 1
        }),
        ("metadata", AUXILIARY, |tx| {
            tx.auxiliary.as_mut().expect("auxiliary data").metadata[0].label += 1
        }),
        ("auxiliary scripts", AUXILIARY, |tx| {
            tx.auxiliary.as_mut().expect("auxiliary data").scripts.pop();
        }),
        ("withdrawals", WITHDRAWALS, |tx| {
            tx.withdrawals[1].coin = int(1)
        }),
        ("mint", MINT, |tx| tx.mint[0].assets[0].quantity = minted(8)),
        ("certificates", REFUNDS, |tx| tx.certificates.swap(0, 2)),
        ("governance actions", PROPOSAL, |tx| {
            tx.proposals[0].anchor.as_mut().expect("an anchor").url += "x"
        }),
        ("redeemers", MINT, |tx| {
            let r = tx.mint[0].redeemer.as_mut().expect("a mint redeemer");
            r.ex_units.as_mut().expect("units").steps += 1
        }),
    ];
}
