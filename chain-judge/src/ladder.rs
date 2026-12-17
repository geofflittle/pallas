//! What each PR of the stack adds: its head's counts beside the counts of the head below it, from one recorded run.

use std::sync::LazyLock;

use serde::Serialize;

use crate::view::Cell;

/// What one revision of the stack read in the recorded run over the chain and the generated values.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recorded {
    pub revision: String,
    pub pr: u32,
    pub date: String,
    pub blocks: usize,
    pub decoded: usize,
    pub linked: usize,
    pub dijkstra: usize,
    pub header_version: Option<usize>,
    pub transactions: usize,
    pub transaction_fields: Option<usize>,
    pub transactions_holding_fields: Option<usize>,
    pub mapped_v1: Option<usize>,
    pub generated_equal: usize,
    pub generated: usize,
}

/// One PR of the stack: what it adds, and each count at the head below it and at its own head.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Step {
    pub pr: u32,
    pub revision: String,
    pub below_revision: String,
    pub date: String,
    pub adds: &'static str,
    pub measures: Vec<Measure>,
}

/// One count at the head below a PR and at the PR's head, and whether the two differ.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Measure {
    pub name: &'static str,
    pub below: Cell,
    pub at: Cell,
    pub differs: bool,
}

/// What each PR adds, by PR, read from the difference between its head and the head below it.
const ADDS: [(u32, &str); 5] = [
    (
        914,
        "Reads the Dijkstra header version and more generated values as the ledger does.",
    ),
    (
        911,
        "Hashes each Dijkstra block to the previous block hash in the next header.",
    ),
    (
        875,
        "Reads the generated transaction bodies the heads below refuse.",
    ),
    (
        915,
        "Reads all 371,668 transactions holding a body field the heads below have no accessor for.",
    ),
    (
        835,
        "Maps each block to a UTxO RPC v1 message, which the heads below cannot.",
    ),
];

/// Reads the lines `ladder/run.sh` writes: revision, PR, date and the counts as key=value pairs.
pub fn parse(text: &str) -> Result<Vec<Recorded>, String> {
    text.lines()
        .enumerate()
        .map(|(number, line)| {
            let at = |what: &str| format!("line {}: {what}", number + 1);
            let [revision, pr, date, counts] = line.split('\t').collect::<Vec<_>>()[..] else {
                return Err(at("not a revision, PR, date and counts line"));
            };
            let pairs = counts
                .split(' ')
                .filter_map(|pair| pair.split_once('='))
                .collect::<Vec<_>>();
            let value = |key: &str| {
                pairs
                    .iter()
                    .find(|(k, _)| *k == key)
                    .map(|(_, v)| *v)
                    .ok_or_else(|| at(&format!("no {key}")))
            };
            let count = |key: &str| {
                value(key)?
                    .parse::<usize>()
                    .map_err(|e| at(&format!("{key}: {e}")))
            };
            let read = |key: &str| match value(key)? {
                "none" => Ok(None),
                _ => count(key).map(Some),
            };
            let generated_equal = count("generated_equal")?;
            Ok(Recorded {
                revision: revision.to_string(),
                pr: pr.parse().map_err(|e| at(&format!("PR: {e}")))?,
                date: date.to_string(),
                blocks: count("blocks")?,
                decoded: count("decoded")?,
                linked: count("linked")?,
                dijkstra: count("dijkstra")?,
                header_version: read("header_version")?,
                transactions: count("transactions")?,
                transaction_fields: read("transaction_fields")?,
                transactions_holding_fields: pairs
                    .iter()
                    .any(|(k, _)| *k == "transactions_holding_fields")
                    .then(|| count("transactions_holding_fields"))
                    .transpose()?,
                mapped_v1: read("mapped_v1")?,
                generated_equal,
                generated: generated_equal
                    + count("generated_differs")?
                    + count("generated_refused")?,
            })
        })
        .collect()
}

/// The counts of one revision in the order the ladder shows them, its transaction fields over the transactions holding one.
fn cells(r: &Recorded, holding_fields: usize) -> Vec<(&'static str, Cell)> {
    let recorded = |pass: usize, of: usize| Cell::Recorded {
        pass,
        of,
        run: format!("pallas {} on {}", r.revision, r.date),
    };
    let read = |pass: Option<usize>, of: usize, reason: &'static str| {
        pass.map_or(Cell::NotAvailable { reason }, |pass| recorded(pass, of))
    };
    vec![
        ("Decode", recorded(r.decoded, r.blocks)),
        ("Block hash", recorded(r.linked, r.blocks)),
        (
            "Header version",
            read(r.header_version, r.dijkstra, "no accessor at this revision"),
        ),
        (
            "Transaction fields",
            read(
                r.transaction_fields,
                holding_fields,
                "no accessors at this revision",
            ),
        ),
        (
            "UTxO RPC v1",
            read(r.mapped_v1, r.blocks, "no v1 mapper at this revision"),
        ),
        ("Generated values", recorded(r.generated_equal, r.generated)),
    ]
}

/// Whether two cells hold the same count, or are both unavailable.
fn same_count(a: &Cell, b: &Cell) -> bool {
    let count = |c: &Cell| match c {
        Cell::Live { pass, of, .. } | Cell::Recorded { pass, of, .. } => Some((*pass, *of)),
        Cell::NotAvailable { .. } => None,
    };
    count(a) == count(b)
}

/// Each PR of the recorded run, bottom of the stack first, beside the revision below it.
pub fn steps(recorded: &[Recorded]) -> Result<Vec<Step>, String> {
    let holding_fields = recorded.iter().find_map(|r| r.transactions_holding_fields);
    if holding_fields.is_none() && recorded.iter().any(|r| r.transaction_fields.is_some()) {
        return Err("no count of the transactions holding a body field".to_string());
    }
    let holding_fields = holding_fields.unwrap_or_default();
    recorded
        .windows(2)
        .map(|pair| {
            let [below, at] = pair else {
                unreachable!("windows of two")
            };
            let adds = ADDS
                .iter()
                .find(|(pr, _)| *pr == at.pr)
                .map(|(_, adds)| *adds)
                .ok_or_else(|| format!("no sentence for #{}", at.pr))?;
            let measures = cells(below, holding_fields)
                .into_iter()
                .zip(cells(at, holding_fields))
                .map(|((name, below), (_, at))| Measure {
                    name,
                    differs: !same_count(&below, &at),
                    below,
                    at,
                })
                .collect();
            Ok(Step {
                pr: at.pr,
                revision: at.revision.clone(),
                below_revision: below.revision.clone(),
                date: at.date.clone(),
                adds,
                measures,
            })
        })
        .collect()
}

/// The ladder of the committed recorded run.
pub static LADDER: LazyLock<Vec<Step>> = LazyLock::new(|| {
    parse(include_str!("../data/ladder.tsv"))
        .and_then(|r| steps(&r))
        .expect("the committed ladder reads")
});

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::tests::short_sentence;

    const SAMPLE: &str = "1cc2fe8ba\t0\t2026-12-10\tblocks=10 decoded=10 linked=4 dijkstra=6 header_version=none transactions=3 transaction_fields=none mapped_v1=none generated_equal=324 generated_differs=19 generated_refused=17\n\
        4de00c6e9\t914\t2026-12-10\tblocks=10 decoded=10 linked=4 dijkstra=6 header_version=6 transactions=3 transaction_fields=none mapped_v1=none generated_equal=353 generated_differs=0 generated_refused=7\n\
        ed55eade6\t911\t2026-12-10\tblocks=10 decoded=10 linked=10 dijkstra=6 header_version=6 transactions=3 transaction_fields=none mapped_v1=none generated_equal=353 generated_differs=0 generated_refused=7\n";

    #[test]
    fn a_line_reads_its_revision_and_counts() {
        let r = parse(SAMPLE).unwrap();
        assert_eq!(r.len(), 3);
        assert_eq!(r[0].revision, "1cc2fe8ba");
        assert_eq!(r[0].pr, 0);
        assert_eq!(r[0].header_version, None);
        assert_eq!(r[1].header_version, Some(6));
        assert_eq!(r[2].linked, 10);
        assert_eq!(r[0].generated_equal, 324);
        assert_eq!(r[0].generated, 360);
    }

    #[test]
    fn a_line_missing_a_count_is_refused() {
        let text = SAMPLE.replace(" linked=4", "");
        assert!(parse(&text).is_err());
    }

    #[test]
    fn equal_counts_are_the_same_and_a_changed_count_differs() {
        let recorded = |pass: usize, revision: &str| Cell::Recorded {
            pass,
            of: 10,
            run: format!("pallas {revision}"),
        };
        assert!(same_count(&recorded(4, "a"), &recorded(4, "b")));
        assert!(!same_count(&recorded(4, "a"), &recorded(10, "b")));
        let none = || Cell::NotAvailable { reason: "none" };
        assert!(same_count(&none(), &none()));
        assert!(!same_count(&none(), &recorded(4, "b")));
    }

    #[test]
    fn each_pr_sits_beside_the_revision_below_it() {
        let s = steps(&parse(SAMPLE).unwrap()).unwrap();
        assert_eq!(s.len(), 2);
        assert_eq!((s[0].pr, s[0].below_revision.as_str()), (914, "1cc2fe8ba"));
        assert_eq!((s[1].pr, s[1].below_revision.as_str()), (911, "4de00c6e9"));
        let differing = |step: &Step| {
            step.measures
                .iter()
                .filter(|m| m.differs)
                .map(|m| m.name)
                .collect::<Vec<_>>()
        };
        assert_eq!(differing(&s[0]), ["Header version", "Generated values"]);
        assert_eq!(differing(&s[1]), ["Block hash"]);
    }

    #[test]
    fn the_committed_ladder_holds_every_pr_of_the_stack_in_order() {
        let prs = LADDER.iter().map(|s| s.pr).collect::<Vec<_>>();
        assert_eq!(prs, [914, 911, 875, 915, 835]);
    }

    #[test]
    fn each_pr_says_what_it_adds_in_one_short_sentence() {
        for step in LADDER.iter() {
            assert!(short_sentence(step.adds), "#{}: {}", step.pr, step.adds);
        }
    }

    const FIELDS_SAMPLE: &str = "1cc2fe8ba\t0\t2026-12-10\tblocks=10 decoded=10 linked=4 dijkstra=6 header_version=none transactions=5 transaction_fields=none mapped_v1=none generated_equal=324 generated_differs=19 generated_refused=17\n\
        0df2d10f7\t915\t2026-12-10\tblocks=10 decoded=10 linked=10 dijkstra=6 header_version=6 transactions=5 transaction_fields=3 mapped_v1=none generated_equal=360 generated_differs=0 generated_refused=0\n\
        bc0b2ed8b\t835\t2026-12-10\tblocks=10 decoded=10 linked=10 dijkstra=6 header_version=6 transactions=5 transaction_fields=3 transactions_holding_fields=3 mapped_v1=10 generated_equal=360 generated_differs=0 generated_refused=0\n";

    fn transaction_fields_at(step: &Step) -> &Cell {
        &step
            .measures
            .iter()
            .find(|m| m.name == "Transaction fields")
            .expect("a transaction fields count")
            .at
    }

    #[test]
    fn a_line_may_record_the_transactions_holding_a_body_field() {
        let r = parse(FIELDS_SAMPLE).unwrap();
        assert_eq!(r[1].transactions_holding_fields, None);
        assert_eq!(r[2].transactions_holding_fields, Some(3));
    }

    #[test]
    fn a_read_count_is_shown_over_the_transactions_holding_a_body_field() {
        let s = steps(&parse(FIELDS_SAMPLE).unwrap()).unwrap();
        for step in &s {
            let Cell::Recorded { pass, of, .. } = transaction_fields_at(step) else {
                panic!("#{} reads transaction fields", step.pr)
            };
            assert_eq!((*pass, *of), (3, 3), "#{}", step.pr);
        }
    }

    #[test]
    fn a_read_count_with_no_holding_count_is_refused() {
        let text = FIELDS_SAMPLE.replace(" transactions_holding_fields=3", "");
        assert!(steps(&parse(&text).unwrap()).is_err());
    }

    #[test]
    fn the_committed_ladder_reads_every_transaction_holding_a_body_field() {
        for step in LADDER.iter().filter(|s| [915, 835].contains(&s.pr)) {
            let Cell::Recorded { pass, of, .. } = transaction_fields_at(step) else {
                panic!("#{} reads transaction fields", step.pr)
            };
            assert_eq!((*pass, *of), (371668, 371668), "#{}", step.pr);
        }
    }

    #[test]
    fn the_transaction_fields_sentence_names_the_count_it_reads() {
        let grouped = |n: usize| {
            let digits = n.to_string();
            let mut out = String::new();
            for (i, c) in digits.chars().enumerate() {
                if i > 0 && (digits.len() - i).is_multiple_of(3) {
                    out.push(',');
                }
                out.push(c);
            }
            out
        };
        let step = LADDER.iter().find(|s| s.pr == 915).expect("#915");
        let fields = step
            .measures
            .iter()
            .find(|m| m.name == "Transaction fields")
            .expect("a transaction fields count");
        let Cell::Recorded { pass, .. } = fields.at else {
            panic!("#915 reads transaction fields: {:?}", fields.at)
        };
        let count = format!(" {} ", grouped(pass));
        assert!(step.adds.contains(&count), "{count} in {}", step.adds);
    }

    #[test]
    fn a_pr_says_no_difference_exactly_when_no_count_changes() {
        for step in LADDER.iter() {
            let changes = step.measures.iter().any(|m| m.differs);
            let says_none = step.adds.starts_with("No difference on these inputs");
            assert_eq!(says_none, !changes, "#{}: {}", step.pr, step.adds);
        }
    }
}
