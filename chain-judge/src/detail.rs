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

/// One block as the base and the stack head read it.
#[derive(Debug, Serialize)]
pub struct Detail {
    pub index: usize,
    pub slot: u64,
    pub next_names: Option<String>,
    pub base: Side,
    pub head: Side,
    pub fields: Vec<Compared>,
    pub v1: Message,
}

/// What one revision of pallas made of the block, its hash marked against the hash the next block names or, until then, the other revision's hash.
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

/// Whether a revision's hash of the block is the hash the next block names.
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
    pub agreement: Agreement,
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
    let (base, base_fields) = side(base_read, head_hash);
    let (head, head_fields) = side(head_read, base_hash);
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
        fields: compare(&base_fields, &head_fields),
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
            let agreement = if base.is_some() && base == head {
                Agreement::Same
            } else {
                Agreement::Differs
            };
            let mark = |this: &Option<String>, other: &Option<String>| {
                this.as_deref()
                    .map(|t| marked(t, other.as_deref().unwrap_or("")))
            };
            Compared {
                name: f.name.clone(),
                base: mark(&base, &head),
                head: mark(&head, &base),
                agreement,
            }
        })
        .collect()
}

/// Defines `read`, the block hash and named fields one revision of pallas traverse reads, given that revision's crate, the name of its endorser block announcement accessor and its header fields beyond the base's.
macro_rules! read_with {
    ($traverse:ident, $announcement:ident, $extra:expr) => {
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
                format!("{:?}", header.block_body_contains_leios_cert()),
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
            for (i, tx) in txs.iter().enumerate() {
                put(format!("transaction {i}"), describe(tx));
                for (j, sub) in tx.sub_transactions().iter().enumerate() {
                    put(
                        format!("transaction {i} sub transaction {j}"),
                        describe(sub),
                    );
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
    read_with!(base_pallas_traverse, eb_announcement, |_| Vec::new());
}

/// The reading of pallas at the stack head.
mod head {
    read_with!(pallas_traverse, eb_references_announcement, |header| {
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
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::judge::{judge, tests::fixtures};
    use crate::marks::plain;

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
        assert_eq!(compared[0].agreement, Agreement::Same);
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
        assert!(compared.iter().all(|c| c.agreement == Agreement::Differs));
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
