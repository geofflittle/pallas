//! One block as pallas at the base revision and at the stack head read it, side by side, with the UTxO RPC v1 message the stack head maps it to.

use serde::Serialize;

use crate::judge::{Judgement, mapped_v1};
use crate::marks::{Run, marked};

/// A named value pallas reads from a block.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Field {
    pub name: String,
    pub value: String,
}

/// Whether two readings of the same thing agree.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Agreement {
    Same,
    Differs,
}

/// Whether the base and the stack head read something alike, and why they differ when they do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Comparison {
    Same,
    Differs { cause: Cause },
}

/// Why the base and the stack head read something differently: a measured cause with the stack PR that changes the reading, or none known.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Cause {
    Known { sentence: &'static str, pr: u32 },
    Unexplained,
}

/// The name the block hash goes by among the causes.
const BLOCK_HASH: &str = "block hash";

/// The name the UTxO RPC v1 message goes by among the causes.
const V1: &str = "UTxO RPC v1";

/// The names of the transaction body fields the stack head reads and the base offers no accessor for.
const TRANSACTION_FIELDS: [&str; 8] = [
    "auxiliary data hash",
    "script data hash",
    "treasury value",
    "donation",
    "required top level guards",
    "direct deposits",
    "account balance intervals",
    "starting account balance intervals",
];

/// The measured cause of each difference between the base and the stack head, by the name of what differs.
const CAUSES: [(&str, Cause); 11] = [
    (
        BLOCK_HASH,
        Cause::Known {
            sentence: "The base hashes the whole header and #911, like the node, hashes body and signature.",
            pr: 911,
        },
    ),
    (
        "header version",
        Cause::Known {
            sentence: "The base decodes field 9 as protocol version but offers no accessor, which #914 adds.",
            pr: 914,
        },
    ),
    (
        V1,
        Cause::Known {
            sentence: "The base has no UTxO RPC v1 mapper, which #835 adds.",
            pr: 835,
        },
    ),
    transaction_field(TRANSACTION_FIELDS[0]),
    transaction_field(TRANSACTION_FIELDS[1]),
    transaction_field(TRANSACTION_FIELDS[2]),
    transaction_field(TRANSACTION_FIELDS[3]),
    transaction_field(TRANSACTION_FIELDS[4]),
    transaction_field(TRANSACTION_FIELDS[5]),
    transaction_field(TRANSACTION_FIELDS[6]),
    transaction_field(TRANSACTION_FIELDS[7]),
];

/// The cause of a transaction body field the base offers no accessor for.
const fn transaction_field(name: &'static str) -> (&'static str, Cause) {
    (
        name,
        Cause::Known {
            sentence: "The base has no accessor for this body key, which #915 adds.",
            pr: 915,
        },
    )
}

/// The cause of a difference in what `name` names, a transaction's field by the field's own name, or unexplained when no measured cause is known.
fn cause_of(name: &str) -> Cause {
    let field = name
        .strip_prefix("transaction ")
        .and_then(|rest| {
            TRANSACTION_FIELDS
                .iter()
                .find(|f| rest.ends_with(&format!(" {f}")))
        })
        .copied();
    CAUSES
        .iter()
        .find(|(n, _)| *n == name || Some(*n) == field)
        .map_or(Cause::Unexplained, |(_, cause)| *cause)
}

/// One block as the base and the stack head read it.
#[derive(Debug, Serialize)]
pub struct Detail {
    pub index: usize,
    pub slot: u64,
    pub next_names: Option<String>,
    pub base: Side,
    pub head: Side,
    pub hash_comparison: Comparison,
    pub fields: Vec<Compared>,
    pub v1: Message,
    pub v1_comparison: Comparison,
}

/// What one revision of pallas made of the block, its hash marked against the previous block hash in the next header or, until then, the other revision's hash.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Side {
    Read {
        hash: Vec<Run>,
        hash_check: HashCheck,
    },
    Refused {
        error: String,
    },
}

/// Whether a revision's hash of the block is the previous block hash in the next header.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HashCheck {
    Matches,
    Differs,
    Waiting,
}

/// One field as the base and the stack head read it, each marked against the other, absent on a side that has no such field or refused the block.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Compared {
    pub name: String,
    pub base: Option<Vec<Run>>,
    pub head: Option<Vec<Run>>,
    pub comparison: Comparison,
}

/// The UTxO RPC v1 message of the block, or why the stack head could not map it.
#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Message {
    Mapped { message: serde_json::Value },
    Failed { error: String },
}

/// Reads a block with both revisions, given its judgement at the stack head.
pub fn detail(index: usize, judgement: &Judgement, block: &[u8]) -> Detail {
    let next_names = judgement.node_hash();
    let base_read = base::read(block);
    let head_read = head::read(block);
    let hash_of = |read: &Result<(String, Vec<Field>), String>| {
        read.as_ref().ok().map(|(hash, _)| hash.clone())
    };
    let (base_hash, head_hash) = (hash_of(&base_read), hash_of(&head_read));
    let side = |read: Result<(String, Vec<Field>), String>, other: Option<String>| match read {
        Ok((hash, fields)) => {
            let hash_check = match &next_names {
                None => HashCheck::Waiting,
                Some(named) if *named == hash => HashCheck::Matches,
                Some(_) => HashCheck::Differs,
            };
            let against = next_names.clone().or(other).unwrap_or_else(|| hash.clone());
            let hash = marked(&hash, &against);
            (Side::Read { hash, hash_check }, fields)
        }
        Err(error) => (Side::Refused { error }, Vec::new()),
    };
    let (base, base_fields) = side(base_read, head_hash.clone());
    let (head, head_fields) = side(head_read, base_hash.clone());
    let hash_comparison = match (&base_hash, &head_hash, &head) {
        (Some(b), Some(h), _) if b == h => Comparison::Same,
        (Some(_), Some(_), Side::Read { hash_check, .. }) if *hash_check != HashCheck::Differs => {
            Comparison::Differs {
                cause: cause_of(BLOCK_HASH),
            }
        }
        _ => Comparison::Differs {
            cause: Cause::Unexplained,
        },
    };
    let v1 = match pallas_traverse::MultiEraBlock::decode(block) {
        Ok(decoded) => match mapped_v1(&decoded) {
            Ok(message) => Message::Mapped { message },
            Err(error) => Message::Failed { error },
        },
        Err(e) => Message::Failed {
            error: e.to_string(),
        },
    };
    Detail {
        index,
        slot: judgement.slot,
        next_names,
        base,
        head,
        hash_comparison,
        fields: compare(&base_fields, &head_fields),
        v1_comparison: match v1 {
            Message::Mapped { .. } => Comparison::Differs {
                cause: cause_of(V1),
            },
            Message::Failed { .. } => Comparison::Same,
        },
        v1,
    }
}

/// Pairs the fields of the two sides by name, in the stack head's order and then the base's.
pub fn compare(base: &[Field], head: &[Field]) -> Vec<Compared> {
    let value = |fields: &[Field], name: &str| {
        fields
            .iter()
            .find(|f| f.name == name)
            .map(|f| f.value.clone())
    };
    let base_only = base.iter().filter(|b| value(head, &b.name).is_none());
    head.iter()
        .chain(base_only)
        .map(|f| {
            let base = value(base, &f.name);
            let head = value(head, &f.name);
            let comparison = if base.is_some() && base == head {
                Comparison::Same
            } else {
                Comparison::Differs {
                    cause: cause_of(&f.name),
                }
            };
            let mark = |this: &Option<String>, other: &Option<String>| {
                this.as_deref()
                    .map(|t| marked(t, other.as_deref().unwrap_or("")))
            };
            Compared {
                name: f.name.clone(),
                base: mark(&base, &head),
                head: mark(&head, &base),
                comparison,
            }
        })
        .collect()
}

/// Spells an optional flag as yes, no or none.
fn flag_in_words(flag: Option<bool>) -> &'static str {
    match flag {
        Some(true) => "yes",
        Some(false) => "no",
        None => "none",
    }
}

/// Defines `read`, the block hash and named fields one revision of pallas traverse reads, given its crate, its endorser block announcement accessor and its fields beyond the base's.
macro_rules! read_with {
    ($traverse:ident, $announcement:ident, $extra:expr, $transaction_extra:expr) => {
        use super::Field;
        use $traverse::{MultiEraBlock, MultiEraHeader, MultiEraTx};

        /// The block hash and the named fields this revision reads from a block.
        pub fn read(block: &[u8]) -> Result<(String, Vec<Field>), String> {
            let block = MultiEraBlock::decode(block).map_err(|e| e.to_string())?;
            let header = block.header();
            let mut fields = Vec::new();
            let mut put = |name: String, value: String| fields.push(Field { name, value });
            put("era".into(), format!("{:?}", block.era()));
            put("block number".into(), header.number().to_string());
            put("slot".into(), header.slot().to_string());
            put(
                "previous hash".into(),
                header
                    .previous_hash()
                    .map_or("none".into(), |h| h.to_string()),
            );
            put(
                "issuer key".into(),
                header.issuer_vkey().map_or("none".into(), hex::encode),
            );
            put(
                "VRF key".into(),
                header.vrf_vkey().map_or("none".into(), hex::encode),
            );
            put(
                "body has a Leios certificate".into(),
                super::flag_in_words(header.block_body_contains_leios_cert()).into(),
            );
            put(
                "endorser block announced".into(),
                header.$announcement().map_or("none".into(), |a| {
                    format!("{} of {} bytes", a.eb_hash, a.eb_size)
                }),
            );
            let extra: fn(&MultiEraHeader) -> Vec<(String, String)> = $extra;
            for (name, value) in extra(&header) {
                put(name, value);
            }
            let txs = block.txs();
            put("transactions".into(), txs.len().to_string());
            let transaction_extra: fn(&MultiEraTx) -> Vec<(&'static str, String)> =
                $transaction_extra;
            for (i, tx) in txs.iter().enumerate() {
                put(format!("transaction {i}"), describe(tx));
                for (name, value) in transaction_extra(tx) {
                    put(format!("transaction {i} {name}"), value);
                }
                for (j, sub) in tx.sub_transactions().iter().enumerate() {
                    put(
                        format!("transaction {i} sub transaction {j}"),
                        describe(sub),
                    );
                    for (name, value) in transaction_extra(sub) {
                        put(format!("transaction {i} sub transaction {j} {name}"), value);
                    }
                }
            }
            put(
                "Leios certificate".into(),
                block.leios_certificate().map_or("none".into(), |c| {
                    format!(
                        "signers {} signature {}",
                        hex::encode(&c.signers[..]),
                        hex::encode(&c.signature[..])
                    )
                }),
            );
            put(
                "Peras certificate".into(),
                block
                    .peras_certificate()
                    .map_or("none".into(), |_| "present".into()),
            );
            put(
                "protocol parameter update".into(),
                block.update().map_or("none".into(), |_| "proposed".into()),
            );
            put(
                "governance proposals".into(),
                txs.iter()
                    .map(|tx| tx.gov_proposals().len())
                    .sum::<usize>()
                    .to_string(),
            );
            Ok((block.hash().to_string(), fields))
        }

        /// One line naming a transaction and what it spends, creates, certifies and proposes.
        fn describe(tx: &MultiEraTx) -> String {
            format!(
                "{} fee {} inputs {} outputs {} certificates {} proposals {}",
                tx.hash(),
                tx.fee().map_or("none".into(), |f| f.to_string()),
                tx.inputs().len(),
                tx.outputs().len(),
                tx.certs().len(),
                tx.gov_proposals().len()
            )
        }
    };
}

/// The reading of pallas `dijkstra` at the base revision.
mod base {
    read_with!(
        base_pallas_traverse,
        eb_announcement,
        |_| Vec::new(),
        |_| Vec::new()
    );
}

/// The reading of pallas at the stack head.
mod head {
    read_with!(
        pallas_traverse,
        eb_references_announcement,
        |header| {
            header
                .header_version_info()
                .map(|v| {
                    vec![(
                        "header version".to_string(),
                        format!(
                            "major {} software tag {}",
                            v.highest_supported_major_version, v.self_reported_software_tag
                        ),
                    )]
                })
                .unwrap_or_default()
        },
        |tx| {
            let [
                aux,
                script,
                treasury,
                donation,
                guards,
                deposits,
                intervals,
                starting,
            ] = super::TRANSACTION_FIELDS;
            let accounts = |n: usize| format!("{n} accounts");
            [
                (aux, tx.auxiliary_data_hash().map(hex::encode)),
                (script, tx.script_data_hash().map(|h| h.to_string())),
                (
                    treasury,
                    tx.treasury_value().map(|v| format!("{v} lovelace")),
                ),
                (donation, tx.donation().map(|v| format!("{v} lovelace"))),
                (
                    guards,
                    tx.required_top_level_guards()
                        .map(|g| format!("{} credentials", g.len())),
                ),
                (deposits, tx.direct_deposits().map(|d| accounts(d.len()))),
                (
                    intervals,
                    tx.account_balance_intervals().map(|i| accounts(i.len())),
                ),
                (
                    starting,
                    tx.starting_account_balance_intervals()
                        .map(|i| accounts(i.len())),
                ),
            ]
            .into_iter()
            .filter_map(|(name, value)| value.map(|v| (name, v)))
            .collect()
        }
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::judge::{judge, tests::fixtures};
    use crate::marks::plain;
    use crate::view::tests::short_sentence;

    fn field(name: &str, value: &str) -> Field {
        Field {
            name: name.to_string(),
            value: value.to_string(),
        }
    }

    fn spelled(runs: &Option<Vec<Run>>) -> Option<String> {
        runs.as_deref().map(plain)
    }

    fn any_marked(runs: &[Run]) -> bool {
        runs.iter().any(|r| r.differs)
    }

    #[test]
    fn fields_both_sides_read_alike_agree() {
        let compared = compare(&[field("slot", "7")], &[field("slot", "7")]);
        assert_eq!(compared[0].comparison, Comparison::Same);
        assert!(!any_marked(compared[0].base.as_ref().unwrap()));
        assert!(!any_marked(compared[0].head.as_ref().unwrap()));
    }

    #[test]
    fn fields_read_differently_mark_the_characters_that_differ() {
        let compared = compare(&[field("slot", "1234")], &[field("slot", "1284")]);
        let marked_text = |runs: &Option<Vec<Run>>| {
            runs.as_ref()
                .unwrap()
                .iter()
                .filter(|r| r.differs)
                .map(|r| r.text.clone())
                .collect::<String>()
        };
        assert_eq!(marked_text(&compared[0].base), "3");
        assert_eq!(marked_text(&compared[0].head), "8");
    }

    #[test]
    fn a_field_only_one_side_reads_differs() {
        let compared = compare(
            &[field("slot", "7"), field("announcement", "a")],
            &[field("slot", "8"), field("version", "v")],
        );
        let names = compared.iter().map(|c| c.name.as_str()).collect::<Vec<_>>();
        assert_eq!(names, vec!["slot", "version", "announcement"]);
        assert!(
            compared
                .iter()
                .all(|c| matches!(c.comparison, Comparison::Differs { .. }))
        );
        assert_eq!(compared[1].base, None);
        assert_eq!(compared[2].head, None);
        assert_eq!(spelled(&compared[1].head).as_deref(), Some("v"));
        assert!(compared[1].head.as_ref().unwrap().iter().all(|r| r.differs));
    }

    #[test]
    fn the_base_hashes_a_dijkstra_block_to_another_hash_than_the_next_block_names() {
        let (block, _, node_hash) = fixtures().remove(1);
        let mut judgement = judge(&block, None).unwrap();
        judgement.link_to(Some(&hex::decode(&node_hash).unwrap()));
        let d = detail(1, &judgement, &block);
        assert_eq!(d.next_names.as_deref(), Some(node_hash.as_str()));
        assert_eq!(
            d.head,
            Side::Read {
                hash: marked(&node_hash, &node_hash),
                hash_check: HashCheck::Matches
            }
        );
        assert!(!any_marked(&marked(&node_hash, &node_hash)));
        match &d.base {
            Side::Read { hash, hash_check } => {
                assert_ne!(plain(hash), node_hash);
                assert_eq!(*hash, marked(&plain(hash), &node_hash));
                assert!(any_marked(hash));
                assert_eq!(*hash_check, HashCheck::Differs);
            }
            other => panic!("the base refused the block: {other:?}"),
        }
        assert!(matches!(d.v1, Message::Mapped { .. }));
    }

    #[test]
    fn a_block_with_no_successor_waits_on_both_sides_and_marks_each_hash_against_the_other() {
        let (block, _, _) = fixtures().remove(1);
        let judgement = judge(&block, None).unwrap();
        let d = detail(1, &judgement, &block);
        assert_eq!(d.next_names, None);
        let (
            Side::Read {
                hash: base,
                hash_check: base_check,
            },
            Side::Read {
                hash: head,
                hash_check: head_check,
            },
        ) = (&d.base, &d.head)
        else {
            panic!("a side refused the block");
        };
        assert_eq!(*base_check, HashCheck::Waiting);
        assert_eq!(*head_check, HashCheck::Waiting);
        assert_eq!(*base, marked(&plain(base), &plain(head)));
        assert_eq!(*head, marked(&plain(head), &plain(base)));
        assert!(any_marked(base) && any_marked(head));
    }

    #[test]
    fn the_certifying_block_shows_its_certificate_on_both_sides() {
        let (block, _, _) = fixtures().remove(1);
        let d = detail(1, &judge(&block, None).unwrap(), &block);
        let certificate = d
            .fields
            .iter()
            .find(|c| c.name == "Leios certificate")
            .unwrap();
        assert_ne!(spelled(&certificate.head).as_deref(), Some("none"));
        assert!(certificate.base.is_some());
    }

    fn linked_details() -> Vec<Detail> {
        fixtures()
            .into_iter()
            .enumerate()
            .map(|(k, (block, _, node_hash))| {
                let judgement = judge(&block, Some(&hex::decode(&node_hash).unwrap())).unwrap();
                detail(k, &judgement, &block)
            })
            .collect()
    }

    fn differing(d: &Detail) -> Vec<(String, Option<u32>)> {
        let pr = |comparison: Comparison| match comparison {
            Comparison::Same => None,
            Comparison::Differs {
                cause: Cause::Known { pr, .. },
            } => Some(Some(pr)),
            Comparison::Differs {
                cause: Cause::Unexplained,
            } => Some(None),
        };
        let hash = pr(d.hash_comparison).map(|pr| (BLOCK_HASH.to_string(), pr));
        let fields = d
            .fields
            .iter()
            .filter_map(|c| pr(c.comparison).map(|pr| (c.name.clone(), pr)));
        hash.into_iter().chain(fields).collect()
    }

    #[test]
    fn a_difference_no_measured_cause_explains_is_unexplained() {
        let compared = compare(&[field("slot", "7")], &[field("slot", "8")]);
        assert_eq!(
            compared[0].comparison,
            Comparison::Differs {
                cause: Cause::Unexplained
            }
        );
    }

    #[test]
    fn a_transaction_field_only_the_stack_head_reads_names_915() {
        let compared = compare(
            &[field("transaction 0", "t")],
            &[
                field("transaction 0", "t"),
                field("transaction 0 script data hash", "ab"),
                field("transaction 0 sub transaction 1 donation", "5"),
            ],
        );
        assert_eq!(compared[0].comparison, Comparison::Same);
        for c in &compared[1..] {
            assert!(
                matches!(
                    c.comparison,
                    Comparison::Differs {
                        cause: Cause::Known { pr: 915, .. }
                    }
                ),
                "{}",
                c.name
            );
            assert_eq!(c.base, None);
        }
    }

    #[test]
    fn a_block_the_stack_head_maps_differs_from_the_base_by_835() {
        let (block, _, _) = fixtures().remove(1);
        let d = detail(1, &judge(&block, None).unwrap(), &block);
        assert!(matches!(
            d.v1_comparison,
            Comparison::Differs {
                cause: Cause::Known { pr: 835, .. }
            }
        ));
        let cut = &block[..block.len() - 1];
        let d = detail(1, &judge(cut, None).unwrap(), cut);
        assert_eq!(d.v1_comparison, Comparison::Same);
    }

    #[test]
    fn a_hash_the_stack_head_also_gets_wrong_is_unexplained() {
        let (block, _, _) = fixtures().remove(1);
        let d = detail(1, &judge(&block, Some(&[0u8; 32])).unwrap(), &block);
        assert_eq!(
            d.hash_comparison,
            Comparison::Differs {
                cause: Cause::Unexplained
            }
        );
    }

    #[test]
    fn every_difference_on_the_fixtures_names_the_pr_that_changes_it() {
        for d in linked_details() {
            let found = differing(&d);
            assert_eq!(
                found[..2],
                [
                    (BLOCK_HASH.to_string(), Some(911)),
                    ("header version".to_string(), Some(914))
                ],
                "block {}",
                d.index
            );
            for (name, pr) in &found[2..] {
                assert!(name.starts_with("transaction "), "{name}");
                assert_eq!(*pr, Some(915), "{name}");
            }
        }
    }

    #[test]
    fn every_cause_is_one_short_sentence_naming_its_pr() {
        assert!(!CAUSES.is_empty());
        for (name, cause) in CAUSES {
            let Cause::Known { sentence, pr } = cause else {
                panic!("{name} has no sentence");
            };
            assert!(short_sentence(sentence), "{sentence}");
            assert_eq!(sentence.matches(&format!("#{pr}")).count(), 1, "{sentence}");
        }
    }

    #[test]
    fn every_cause_names_the_hash_or_a_field_the_stack_head_reads() {
        let (block, _, _) = fixtures().remove(1);
        let d = detail(1, &judge(&block, None).unwrap(), &block);
        for (name, _) in CAUSES {
            assert!(
                name == BLOCK_HASH
                    || name == V1
                    || TRANSACTION_FIELDS.contains(&name)
                    || d.fields.iter().any(|c| c.name == name),
                "{name}"
            );
        }
    }

    #[test]
    fn no_value_either_revision_reads_prints_rust_debug_syntax() {
        for d in linked_details() {
            for c in &d.fields {
                for value in [&c.base, &c.head].into_iter().filter_map(spelled) {
                    for debug in ["Some(", "None", "Ok(", "Err("] {
                        assert!(!value.contains(debug), "{}: {value}", c.name);
                    }
                }
            }
        }
    }

    #[test]
    fn the_certificate_flag_reads_yes_on_the_certifying_block_and_no_on_the_others() {
        let flags = linked_details()
            .iter()
            .map(|d| {
                let c = d
                    .fields
                    .iter()
                    .find(|c| c.name == "body has a Leios certificate")
                    .unwrap();
                (spelled(&c.base).unwrap(), spelled(&c.head).unwrap())
            })
            .collect::<Vec<_>>();
        let pair = |w: &str| (w.to_string(), w.to_string());
        assert_eq!(flags, vec![pair("no"), pair("yes"), pair("no")]);
        assert_eq!(flag_in_words(None), "none");
    }

    #[test]
    fn a_cut_block_is_refused_by_both_sides() {
        let (block, _, _) = fixtures().remove(0);
        let cut = &block[..block.len() - 1];
        let d = detail(0, &judge(cut, None).unwrap(), cut);
        assert!(matches!(d.head, Side::Refused { .. }));
        assert!(matches!(d.base, Side::Refused { .. }));
        assert!(d.fields.is_empty());
        assert!(matches!(d.v1, Message::Failed { .. }));
    }
}
