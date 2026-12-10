//! The Dijkstra values the cardano-ledger generator made and its decoder read, with pallas's reading of each beside the ledger's, from `data/generated.tsv`.

use std::sync::LazyLock;

use serde::Serialize;

use crate::detail::Agreement;
use crate::marks::{Run, marked};

/// Every generated value's verdict, and the leaves of the chosen values side by side.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Generated {
    pub ledger_commit: String,
    pub values: Vec<GeneratedValue>,
    pub leaves: Vec<Leaf>,
}

/// One generated value, the number of paths each side reads in it, and whether the two readings agree.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct GeneratedValue {
    pub name: String,
    pub kind: String,
    pub ledger_paths: usize,
    pub pallas_paths: usize,
    pub agreement: Agreement,
}

/// One path of a chosen value with what the ledger and pallas read there, each marked against the other.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Leaf {
    pub value: String,
    pub path: String,
    pub ledger: Vec<Run>,
    pub pallas: Vec<Run>,
    pub agreement: Agreement,
}

impl Generated {
    /// The number of values whose two readings agree.
    pub fn agreeing(&self) -> usize {
        self.values
            .iter()
            .filter(|v| v.agreement == Agreement::Same)
            .count()
    }
}

/// Reads the lines `write_generated_detail` writes: the ledger commit, a line per value and a line per leaf of a chosen value.
pub fn parse(text: &str) -> Result<Generated, String> {
    let mut ledger_commit = None;
    let mut values = Vec::new();
    let mut leaves = Vec::new();
    for (number, line) in text.lines().enumerate() {
        let at = |what: &str| format!("line {}: {what}", number + 1);
        let cells = line.split('\t').collect::<Vec<_>>();
        match cells.as_slice() {
            ["ledger_commit", commit] => ledger_commit = Some(commit.to_string()),
            ["value", name, kind, ledger_paths, pallas_paths, verdict] => {
                let count = |cell: &str| cell.parse::<usize>().map_err(|e| at(&e.to_string()));
                values.push(GeneratedValue {
                    name: name.to_string(),
                    kind: kind.to_string(),
                    ledger_paths: count(ledger_paths)?,
                    pallas_paths: count(pallas_paths)?,
                    agreement: match *verdict {
                        "equal" => Agreement::Same,
                        "differs" => Agreement::Differs,
                        other => return Err(at(&format!("unknown verdict {other}"))),
                    },
                });
            }
            ["leaf", value, path, ledger, pallas] => leaves.push(Leaf {
                value: value.to_string(),
                path: path.to_string(),
                ledger: marked(ledger, pallas),
                pallas: marked(pallas, ledger),
                agreement: if ledger == pallas {
                    Agreement::Same
                } else {
                    Agreement::Differs
                },
            }),
            _ => return Err(at("not a commit, value or leaf line")),
        }
    }
    Ok(Generated {
        ledger_commit: ledger_commit.ok_or("no ledger commit line")?,
        values,
        leaves,
    })
}

/// The committed generated values detail.
pub static GENERATED: LazyLock<Generated> = LazyLock::new(|| {
    parse(include_str!("../data/generated.tsv"))
        .expect("the committed generated values detail reads")
});

#[cfg(test)]
mod tests {
    use super::*;
    use crate::marks::plain;

    const SAMPLE: &str = "ledger_commit\t7e72138b\n\
        value\tblock-cddl-11\tblock\t24\t24\tequal\n\
        value\tppu-cddl-3\tppu\t7\t6\tdiffers\n\
        leaf\tblock-cddl-11\t$.header.leios_cert\ttrue\ttrue\n\
        leaf\tblock-cddl-11\t$.header.slot\t1204\t1294\n";

    #[test]
    fn a_detail_reads_its_commit_values_and_leaves() {
        let g = parse(SAMPLE).unwrap();
        assert_eq!(g.ledger_commit, "7e72138b");
        assert_eq!(
            g.values[1],
            GeneratedValue {
                name: "ppu-cddl-3".to_string(),
                kind: "ppu".to_string(),
                ledger_paths: 7,
                pallas_paths: 6,
                agreement: Agreement::Differs,
            }
        );
        assert_eq!(g.agreeing(), 1);
        assert_eq!(g.leaves[0].path, "$.header.leios_cert");
        assert_eq!(g.leaves[0].agreement, Agreement::Same);
        assert_eq!(g.leaves[0].ledger, marked("true", "true"));
        assert_eq!(g.leaves[1].agreement, Agreement::Differs);
        assert_eq!(plain(&g.leaves[1].ledger), "1204");
        assert_eq!(g.leaves[1].pallas, marked("1294", "1204"));
        assert!(g.leaves[1].pallas.iter().any(|r| r.differs));
    }

    #[test]
    fn a_verdict_of_no_known_word_is_refused() {
        let text = SAMPLE.replace("differs", "maybe");
        assert!(parse(&text).is_err());
    }

    #[test]
    fn the_committed_detail_holds_a_value_with_a_leios_certificate() {
        let g = &*GENERATED;
        assert_eq!(g.values.len(), 360);
        assert!(
            g.leaves
                .iter()
                .any(|l| l.path == "$.header.leios_cert" && plain(&l.ledger) == "true")
        );
        assert!(g.leaves.iter().any(|l| l.path == "$.leios_cert.signers"));
    }
}
