//! The 15 txpipe/pallas pull requests merged or open for Dijkstra and Leios, with recorded 12/10 counts where they still apply.

use std::sync::LazyLock;

use serde::Serialize;

use crate::ladder::{LADDER, Measure};

/// Whether a pull request is merged on upstream `dijkstra` or still open.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PrState {
    Merged,
    Open,
}

/// Counts recorded on 2026-12-10 at one pull request's head beside the head below it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PrRecorded {
    pub revision: String,
    pub below_revision: String,
    pub date: String,
    pub measures: Vec<Measure>,
}

/// One pull request in the seven day summary.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PrItem {
    pub number: u32,
    pub state: PrState,
    pub title: &'static str,
    pub date: &'static str,
    pub detail: &'static str,
    pub summary: &'static str,
    pub section: Option<&'static str>,
    pub recorded: Option<PrRecorded>,
}

/// One pull request merged on upstream `dijkstra` by txpipe since 12/10.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct TxpipePr {
    pub number: u32,
    pub title: &'static str,
    pub date: &'static str,
    pub author: &'static str,
}

/// The five pull requests merged on upstream `dijkstra` by txpipe since 12/10.
pub const TXPIPE_PRS: &[TxpipePr] = &[
    TxpipePr {
        number: 921,
        title: "fix(network2): gate the Leios mini-protocols on N2N v16, with four-field v16 version data",
        date: "2026-12-15",
        author: "scarmuega",
    },
    TxpipePr {
        number: 926,
        title: "refactor(primitives): make EndorserBlock a newtype",
        date: "2026-12-16",
        author: "scarmuega",
    },
    TxpipePr {
        number: 927,
        title: "fix(traverse): find a top level datum from a Dijkstra sub transaction",
        date: "2026-12-16",
        author: "scarmuega",
    },
    TxpipePr {
        number: 928,
        title: "fix(traverse): write a Dijkstra transaction back in the form it was read in",
        date: "2026-12-16",
        author: "scarmuega",
    },
    TxpipePr {
        number: 933,
        title: "fix(network): use the codec's array helpers in the shared native script reader",
        date: "2026-12-16",
        author: "scarmuega",
    },
];

/// One pull request on `txpipe/pallas` `main` outside Dijkstra since 12/10.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct OutsidePr {
    pub numbers: &'static [u32],
    pub state: PrState,
    pub author: &'static str,
    pub summary: &'static str,
}

/// Pull requests merged or open on `txpipe/pallas` `main` since 12/10 outside Dijkstra.
pub const OUTSIDE_DIJKSTRA_PRS: &[OutsidePr] = &[
    OutsidePr {
        numbers: &[916],
        state: PrState::Merged,
        author: "SupernaviX",
        summary: "Upgrades ed25519-dalek from v2 to v3 past a known vulnerability.",
    },
    OutsidePr {
        numbers: &[929],
        state: PrState::Merged,
        author: "txpipe",
        summary: "Decodes definite and indefinite native scripts in pallas-network UTxO replies.",
    },
    OutsidePr {
        numbers: &[930],
        state: PrState::Merged,
        author: "txpipe",
        summary: "Adds optional BLS12-381 group and pairing operations to pallas-crypto.",
    },
    OutsidePr {
        numbers: &[931],
        state: PrState::Merged,
        author: "txpipe",
        summary: "Adds SHA, Keccak, RIPEMD digests and optional secp256k1 verification to pallas-crypto.",
    },
    OutsidePr {
        numbers: &[932, 934],
        state: PrState::Merged,
        author: "txpipe",
        summary: "Adds experimental pallas-plutus with UPLC syntax types, flat decoding and CBOR script decoding.",
    },
    OutsidePr {
        numbers: &[935],
        state: PrState::Open,
        author: "txpipe",
        summary: "Adds UPLC costing functions, memory size measures and cost models to pallas-plutus.",
    },
    OutsidePr {
        numbers: &[936],
        state: PrState::Open,
        author: "txpipe",
        summary: "Adds an iterative UPLC CEK evaluator and conformance harness to pallas-plutus.",
    },
];

/// The 15 pull requests, merged since 12/10 first and open after.
pub static PRS: LazyLock<Vec<PrItem>> = LazyLock::new(list);

/// Builds the 15 pull requests with the 12/10 recorded counts for #914, #911, #875 and #915.
pub fn list() -> Vec<PrItem> {
    type PrRow = (
        u32,
        PrState,
        &'static str,
        &'static str,
        &'static str,
        &'static str,
        Option<&'static str>,
    );
    let entries: [PrRow; 15] = [
        (
            914,
            PrState::Merged,
            "feat(primitives): vendor the Dijkstra CDDL of cardano-ledger 7e72138b",
            "2026-12-10",
            "merged 2026-12-10",
            "Reads Dijkstra header version info, updated endorser announcements and parameter update keys 49 to 56.",
            Some("#live-feed"),
        ),
        (
            911,
            PrState::Merged,
            "fix(traverse): hash a Dijkstra header over its body bytes and signature",
            "2026-12-14",
            "merged 2026-12-14",
            "Hashes each Dijkstra header over body and signature bytes to match the next header.",
            Some("#scoreboard-section"),
        ),
        (
            873,
            PrState::Merged,
            "fix(configs,network,primitives): keep every cost model",
            "2026-12-15",
            "merged 2026-12-15",
            "Encodes unknown cost models and loads Plutus V3, V4 and unknown models from genesis.",
            Some("#node"),
        ),
        (
            875,
            PrState::Merged,
            "fix(primitives): decode Dijkstra blocks the ledger accepts",
            "2026-12-15",
            "merged 2026-12-15",
            "Decodes indefinite length Dijkstra certificates, transactions, governance actions and chunked datums or reference scripts.",
            Some("#generated"),
        ),
        (
            919,
            PrState::Merged,
            "feat(network): decode the Dijkstra pparams reply as unstable",
            "2026-12-15",
            "merged 2026-12-15",
            "Queries all 54 Dijkstra protocol parameters with a named Plutus V4 cost model field.",
            Some("#node"),
        ),
        (
            876,
            PrState::Merged,
            "feat(network2): write the LeiosFetch messages of current nodes as unstable",
            "2026-12-15",
            "merged 2026-12-15",
            "Writes the current LeiosFetch wire format for endorser blocks and transaction bitmaps.",
            Some("#leios"),
        ),
        (
            915,
            PrState::Merged,
            "feat(traverse): read Dijkstra transaction fields and sub transactions",
            "2026-12-15",
            "merged 2026-12-15",
            "Reads eight more Dijkstra transaction fields and top level datums for sub transactions.",
            Some("#live-feed"),
        ),
        (
            920,
            PrState::Merged,
            "feat(network): decode Dijkstra UTxO replies as unstable",
            "2026-12-16",
            "merged 2026-12-16",
            "Queries Dijkstra UTxOs from a node, including Plutus V4 and guard reference scripts.",
            Some("#node"),
        ),
        (
            924,
            PrState::Merged,
            "refactor(utxorpc): share the v1alpha and v1beta mapper bodies",
            "2026-12-16",
            "merged 2026-12-16",
            "Shares v1alpha and v1beta mappers and adds Dijkstra governance and shared parameter update methods.",
            None,
        ),
        (
            918,
            PrState::Merged,
            "fix(examples): fetch every transaction a Leios relay offers",
            "2026-12-16",
            "merged 2026-12-16",
            "Starts Leios examples at the relay tip and fetches every offered endorser block transaction.",
            Some("#leios"),
        ),
        (
            923,
            PrState::Merged,
            "feat(validate): add the Dijkstra protocol parameters as unstable",
            "2026-12-17",
            "merged 2026-12-17",
            "Holds Dijkstra, Leios and Peras protocol parameters in pallas-validate under the unstable feature.",
            Some("#merged-prs"),
        ),
        (
            922,
            PrState::Merged,
            "feat(traverse): order raw reward accounts as the ledger does",
            "2026-12-17",
            "merged 2026-12-17",
            "Orders raw reward accounts as cardano-ledger does for script withdrawal redeemer indexes.",
            Some("#merged-prs"),
        ),
        (
            835,
            PrState::Open,
            "feat(utxorpc): map Dijkstra blocks onto the v1 schema as unstable",
            "open, from October",
            "open, from October",
            "Maps Dijkstra blocks, Leios certificates, guards and sub transactions onto UTxO RPC v1.",
            Some("#in-review-v1"),
        ),
        (
            937,
            PrState::Open,
            "feat(txbuilder): add a build method that writes redeemers as a map",
            "open",
            "open",
            "Adds a transaction builder method that encodes redeemers as a CBOR map for PV 12.",
            Some("#txbuilder"),
        ),
        (
            938,
            PrState::Open,
            "feat(utxorpc): map Dijkstra proposals, redeemers and pparams as unstable",
            "2026-12-17",
            "open, 2026-12-17",
            "Maps Dijkstra proposals, guarding redeemers and protocol parameters onto UTxO RPC v1alpha and v1beta.",
            Some("#in-review-v1alpha-v1beta"),
        ),
    ];

    entries
        .into_iter()
        .map(|(number, state, title, date, detail, summary, section)| {
            let recorded = matches!(number, 914 | 911 | 875 | 915)
                .then(|| recorded_for(number))
                .flatten();
            PrItem {
                number,
                state,
                title,
                date,
                detail,
                summary,
                section,
                recorded,
            }
        })
        .collect()
}

/// The differing counts recorded on 2026-12-10 for one PR of the original ladder.
fn recorded_for(pr: u32) -> Option<PrRecorded> {
    let step = LADDER.iter().find(|s| s.pr == pr)?;
    let measures: Vec<Measure> = step
        .measures
        .iter()
        .filter(|m| m.differs)
        .cloned()
        .collect();
    Some(PrRecorded {
        revision: step.revision.clone(),
        below_revision: step.below_revision.clone(),
        date: step.date.clone(),
        measures,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::view::tests::short_sentence;

    #[test]
    fn lists_all_fifteen_prs_with_expected_states() {
        let items = list();
        assert_eq!(items.len(), 15);
        let merged: BTreeSet<u32> = items
            .iter()
            .filter(|p| p.state == PrState::Merged)
            .map(|p| p.number)
            .collect();
        let open: BTreeSet<u32> = items
            .iter()
            .filter(|p| p.state == PrState::Open)
            .map(|p| p.number)
            .collect();
        assert_eq!(
            merged,
            BTreeSet::from([873, 875, 876, 911, 914, 915, 918, 919, 920, 922, 923, 924])
        );
        assert_eq!(open, BTreeSet::from([835, 937, 938]));
        for num in [922, 923] {
            let item = items.iter().find(|p| p.number == num).unwrap();
            assert_eq!(item.date, "2026-12-17");
            assert_eq!(item.detail, "merged 2026-12-17");
        }
        let pr938 = items.iter().find(|p| p.number == 938).unwrap();
        assert_eq!(pr938.date, "2026-12-17");
        assert_eq!(pr938.detail, "open, 2026-12-17");
    }

    #[test]
    fn every_pr_summary_is_one_short_sentence() {
        let items = list();
        assert_eq!(items.len(), 15);
        for item in &items {
            assert!(
                short_sentence(item.summary),
                "#{}: {}",
                item.number,
                item.summary
            );
        }
    }

    #[test]
    fn keeps_recorded_counts_for_the_four_ladder_prs_only() {
        let items = list();
        let recorded: BTreeSet<u32> = items
            .iter()
            .filter(|p| p.recorded.is_some())
            .map(|p| p.number)
            .collect();
        assert_eq!(recorded, BTreeSet::from([914, 911, 875, 915]));
        for item in items.iter().filter(|p| p.recorded.is_some()) {
            let rec = item.recorded.as_ref().unwrap();
            assert_eq!(rec.date, "2026-12-10");
            assert!(!rec.measures.is_empty());
            assert!(rec.measures.iter().all(|m| m.differs));
        }
    }

    #[test]
    fn lists_all_five_txpipe_merged_prs_with_author_and_dates() {
        let nums: Vec<u32> = TXPIPE_PRS.iter().map(|p| p.number).collect();
        assert_eq!(nums, vec![921, 926, 927, 928, 933]);
        assert!(TXPIPE_PRS.iter().all(|p| p.author == "scarmuega"));
        assert!(TXPIPE_PRS.iter().all(|p| !p.title.is_empty()));
        assert!(TXPIPE_PRS.iter().all(|p| p.date.starts_with("2026-12-")));
    }

    #[test]
    fn lists_all_outside_dijkstra_main_prs_with_short_summaries() {
        let nums: Vec<u32> = OUTSIDE_DIJKSTRA_PRS
            .iter()
            .flat_map(|p| p.numbers.iter().copied())
            .collect();
        assert_eq!(nums, vec![916, 929, 930, 931, 932, 934, 935, 936]);
        let merged: Vec<u32> = OUTSIDE_DIJKSTRA_PRS
            .iter()
            .filter(|p| p.state == PrState::Merged)
            .flat_map(|p| p.numbers.iter().copied())
            .collect();
        let open: Vec<u32> = OUTSIDE_DIJKSTRA_PRS
            .iter()
            .filter(|p| p.state == PrState::Open)
            .flat_map(|p| p.numbers.iter().copied())
            .collect();
        assert_eq!(merged, vec![916, 929, 930, 931, 932, 934]);
        assert_eq!(open, vec![935, 936]);
        assert_eq!(OUTSIDE_DIJKSTRA_PRS[0].author, "SupernaviX");
        assert!(
            OUTSIDE_DIJKSTRA_PRS[1..]
                .iter()
                .all(|p| p.author == "txpipe")
        );
        for item in OUTSIDE_DIJKSTRA_PRS {
            assert!(
                short_sentence(item.summary),
                "{:?}: {}",
                item.numbers,
                item.summary
            );
        }
    }

    #[test]
    fn every_pr_section_link_targets_an_element_on_the_page() {
        let page = include_str!("../page/index.html");
        let items = list();
        assert!(items.iter().any(|p| p.section.is_some()));
        for item in &items {
            if let Some(section) = item.section {
                let id = section.strip_prefix('#').expect("anchor starts with #");
                assert!(
                    page.contains(&format!("id=\"{id}\"")),
                    "missing id=\"{id}\" for #{}",
                    item.number
                );
            }
        }
    }
}
