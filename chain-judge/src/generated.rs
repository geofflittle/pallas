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
    pub base: Option<BaseReading>,
}

/// How the base reads a generated value it does not read as the ledger does, and the first PR of the stack whose head does.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct BaseReading {
    pub verdict: BaseVerdict,
    pub pr: u32,
    pub sentence: String,
    pub message: String,
}

/// Whether the base refuses a generated value or reads it differently from the ledger.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BaseVerdict {
    Refused,
    Differs,
}

impl BaseVerdict {
    /// The sentence naming what the base does with a value and the PR whose head reads it as the ledger does.
    pub fn sentence(self, pr: u32) -> String {
        match self {
            BaseVerdict::Refused => {
                format!("The base refuses this value and #{pr} reads it as the ledger does.")
            }
            BaseVerdict::Differs => format!(
                "The base reads this value differently and #{pr} reads it as the ledger does."
            ),
        }
    }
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

    /// The number of values the base reads as the ledger does.
    pub fn base_agreeing(&self) -> usize {
        self.values.iter().filter(|v| v.base.is_none()).count()
    }
}

/// Adds the lines `ladder/run.sh` writes for each value the base does not read as the ledger does: name, verdict, PR and message.
pub fn with_base(mut generated: Generated, text: &str) -> Result<Generated, String> {
    for (number, line) in text.lines().enumerate() {
        let at = |what: &str| format!("base line {}: {what}", number + 1);
        let [name, verdict, pr, message] = line.split('\t').collect::<Vec<_>>()[..] else {
            return Err(at("not a name, verdict, PR and message line"));
        };
        let verdict = match verdict {
            "refused" => BaseVerdict::Refused,
            "differs" => BaseVerdict::Differs,
            other => return Err(at(&format!("unknown verdict {other}"))),
        };
        let pr = pr.parse().map_err(|e| at(&format!("PR: {e}")))?;
        let value = generated
            .values
            .iter_mut()
            .find(|v| v.name == name)
            .ok_or_else(|| at(&format!("no value {name}")))?;
        value.base = Some(BaseReading {
            verdict,
            pr,
            sentence: verdict.sentence(pr),
            message: message.to_string(),
        });
    }
    Ok(generated)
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
                    base: None,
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

/// The committed generated values detail, with the base's reading of each value it does not read as the ledger does.
pub static GENERATED: LazyLock<Generated> = LazyLock::new(|| {
    parse(include_str!("../data/generated.tsv"))
        .and_then(|g| with_base(g, include_str!("../data/generated-base.tsv")))
        .expect("the committed generated values detail reads")
});

#[cfg(test)]
mod tests {
    use super::*;
    use crate::marks::plain;
    use crate::view::tests::short_sentence;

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
                base: None,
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

    const BASE: &str = "ppu-cddl-3\trefused\t875\tdecode error at position 4\n";

    #[test]
    fn a_value_the_base_refuses_names_the_pr_that_reads_it() {
        let g = with_base(parse(SAMPLE).unwrap(), BASE).unwrap();
        assert_eq!(g.values[0].base, None);
        let base = g.values[1].base.as_ref().unwrap();
        assert_eq!(base.verdict, BaseVerdict::Refused);
        assert_eq!(base.pr, 875);
        assert_eq!(base.message, "decode error at position 4");
        assert_eq!(g.base_agreeing(), 1);
    }

    #[test]
    fn a_base_line_naming_no_value_of_the_detail_is_refused() {
        let base = BASE.replace("ppu-cddl-3", "ppu-cddl-4");
        assert!(with_base(parse(SAMPLE).unwrap(), &base).is_err());
    }

    #[test]
    fn each_base_sentence_is_short_and_names_its_pr() {
        for verdict in [BaseVerdict::Refused, BaseVerdict::Differs] {
            let sentence = verdict.sentence(914);
            assert!(short_sentence(&sentence), "{sentence}");
            assert_eq!(sentence.matches("#914").count(), 1, "{sentence}");
        }
    }

    #[test]
    fn the_committed_base_count_is_the_ladder_s_base_count() {
        let base = crate::ladder::parse(include_str!("../data/ladder.tsv")).unwrap();
        assert_eq!(GENERATED.base_agreeing(), base[0].generated_equal);
        assert_eq!(GENERATED.values.len(), base[0].generated);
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
