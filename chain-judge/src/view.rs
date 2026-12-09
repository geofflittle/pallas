//! What the page shows: the scoreboard of the base and the stack head, and the newest judgements.

use serde::Serialize;

use crate::chain::KEPT_BLOCKS;
use crate::follow::Followed;
use crate::generated::{GENERATED, GENERATED_PALLAS};
use crate::judge::Judgement;

/// The pallas revision every judgement on the page comes from, the rev the manifest pins.
pub const PALLAS_REVISION: &str = "bc0b2ed8b";

/// The pallas revision the base column and the detail view's base side come from.
pub const BASE_REVISION: &str = "1cc2fe8ba";

/// The state of the page at one moment.
#[derive(Debug, Serialize)]
pub struct View {
    pub pallas_revision: &'static str,
    pub base_revision: &'static str,
    pub latest_certifying: Option<usize>,
    pub relay: String,
    pub at_tip: bool,
    pub last_block_at_ms: Option<u64>,
    pub error: Option<String>,
    pub scoreboard: Vec<Row>,
    pub feed: Vec<FeedRow>,
}

/// One row of the scoreboard: what is counted and why it matters, the PR that moves it, and its count at the base and at the stack head.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Row {
    pub title: &'static str,
    pub explanation: &'static str,
    pub pr: Option<u32>,
    pub base: Cell,
    pub head: Cell,
}

/// A scoreboard count, live from the followed chain or recorded from a named run, or the reason there is none.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Cell {
    Live {
        pass: usize,
        of: usize,
        waiting: usize,
    },
    Recorded {
        pass: usize,
        of: usize,
        run: String,
    },
    NotAvailable {
        reason: &'static str,
    },
}

/// One judgement of the live feed with its position in the chain.
#[derive(Debug, Serialize)]
pub struct FeedRow {
    pub index: usize,
    #[serde(flatten)]
    pub judgement: Judgement,
}

/// The page's view of the followed chain.
pub fn view(followed: &Followed, relay: &str) -> View {
    let c = followed.chain.counts();
    let live = |pass: usize, waiting: usize| Cell::Live {
        pass,
        of: c.blocks,
        waiting,
    };
    let scoreboard = vec![
        Row {
            title: "Decode each block",
            explanation: "pallas reads each block the relay sends into its own types. \
                A block pallas cannot decode is a block that a wallet, indexer or explorer built on pallas cannot show.",
            pr: None,
            base: Cell::Recorded {
                pass: 27284,
                of: 27284,
                run: BASE_RUN.to_string(),
            },
            head: live(c.decoded, 0),
        },
        Row {
            title: "Compute each block's hash",
            explanation: "Each block names the hash of the block before it. \
                pallas must compute that same hash, or it cannot link blocks into a chain or look a block up by its hash. \
                At the base, pallas computes a different hash for every Dijkstra block, and #911 fixes it.",
            pr: Some(911),
            base: Cell::Recorded {
                pass: 9727,
                of: 27284,
                run: BASE_RUN.to_string(),
            },
            head: live(c.linked, c.waiting),
        },
        Row {
            title: "Turn each block into a UTxO RPC v1 message",
            explanation: "UTxO RPC is the interface Dolos serves to wallets and indexers. \
                pallas maps each block onto its v1 message, and a block that fails to map never reaches those clients. \
                The base has no v1 mapper, and #835 adds it.",
            pr: Some(835),
            base: Cell::NotAvailable {
                reason: "no v1 mapper at this revision",
            },
            head: live(c.mapped, 0),
        },
        Row {
            title: "Read every kind of Dijkstra value",
            explanation: "The chain holds only what its block producers chose to include, so many Dijkstra types never appear on it. \
                The cardano-ledger generator at 7e72138b makes values of every Dijkstra type, the ledger's own decoder keeps the ones it accepts, \
                and pallas must read each one with the same field values the ledger reads.",
            pr: None,
            base: Cell::NotAvailable {
                reason: "not run at this revision",
            },
            head: Cell::Recorded {
                pass: GENERATED.agreeing(),
                of: GENERATED.values.len(),
                run: format!(
                    "pallas {GENERATED_PALLAS} against the readings of cardano-ledger {} on 2026-12-09",
                    &GENERATED.ledger_commit[..9]
                ),
            },
        },
    ];
    let judgements = followed.chain.judgements();
    let feed = judgements
        .iter()
        .enumerate()
        .rev()
        .take(KEPT_BLOCKS)
        .map(|(index, j)| FeedRow {
            index,
            judgement: j.clone(),
        })
        .collect();
    View {
        pallas_revision: PALLAS_REVISION,
        base_revision: BASE_REVISION,
        latest_certifying: followed.chain.latest_certifying(),
        relay: relay.to_string(),
        at_tip: followed.at_tip,
        last_block_at_ms: followed.last_block_at_ms,
        error: followed.error.clone(),
        scoreboard,
        feed,
    }
}

/// The run the base column's counts come from.
const BASE_RUN: &str = "pallas 1cc2fe8ba over the 27284 blocks of the chain on 2026-12-09";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chain::Chain;
    use crate::judge::tests::fixtures;
    use serde_json::json;

    fn followed() -> Followed {
        let mut chain = Chain::default();
        for (block, _, _) in fixtures() {
            chain.forward(&block).unwrap();
        }
        Followed {
            chain,
            at_tip: true,
            last_block_at_ms: Some(1_765_300_000_000),
            error: None,
        }
    }

    #[test]
    fn the_snapshot_holds_the_followed_state() {
        let v = serde_json::to_value(view(&followed(), "relay:3001")).unwrap();
        assert_eq!(v["pallas_revision"], json!("bc0b2ed8b"));
        assert_eq!(v["relay"], json!("relay:3001"));
        assert_eq!(v["at_tip"], json!(true));
        assert_eq!(v["last_block_at_ms"], json!(1_765_300_000_000u64));
        assert_eq!(v["error"], json!(null));
    }

    #[test]
    fn the_snapshot_holds_live_recorded_and_unavailable_cells() {
        let v = serde_json::to_value(view(&followed(), "relay:3001")).unwrap();
        let run = "pallas 1cc2fe8ba over the 27284 blocks of the chain on 2026-12-09";
        let cells = v["scoreboard"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| json!([r["pr"], r["base"], r["head"]]))
            .collect::<Vec<_>>();
        assert_eq!(
            cells,
            vec![
                json!([
                    null,
                    { "kind": "recorded", "pass": 27284, "of": 27284, "run": run },
                    { "kind": "live", "pass": 3, "of": 3, "waiting": 0 }
                ]),
                json!([
                    911,
                    { "kind": "recorded", "pass": 9727, "of": 27284, "run": run },
                    { "kind": "live", "pass": 2, "of": 3, "waiting": 1 }
                ]),
                json!([
                    835,
                    { "kind": "not_available", "reason": "no v1 mapper at this revision" },
                    { "kind": "live", "pass": 3, "of": 3, "waiting": 0 }
                ]),
                json!([
                    null,
                    { "kind": "not_available", "reason": "not run at this revision" },
                    {
                        "kind": "recorded",
                        "pass": 360,
                        "of": 360,
                        "run": "pallas fdeb2c2bd against the readings of cardano-ledger 7e72138b4 on 2026-12-09"
                    }
                ]),
            ]
        );
    }

    #[test]
    fn every_row_has_a_title_and_an_explanation() {
        let v = serde_json::to_value(view(&followed(), "relay:3001")).unwrap();
        for row in v["scoreboard"].as_array().unwrap() {
            assert!(!row["title"].as_str().unwrap().is_empty());
            assert!(row["explanation"].as_str().unwrap().len() > 80);
        }
    }

    #[test]
    fn the_snapshot_names_the_newest_certifying_block() {
        let v = serde_json::to_value(view(&followed(), "relay:3001")).unwrap();
        assert_eq!(v["latest_certifying"], json!(1));
    }

    #[test]
    fn the_feed_lists_the_newest_judgement_first() {
        let v = serde_json::to_value(view(&followed(), "relay:3001")).unwrap();
        let indexes: Vec<u64> = v["feed"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["index"].as_u64().unwrap())
            .collect();
        assert_eq!(indexes, vec![2, 1, 0]);
        assert_eq!(v["feed"][0]["link"], json!({ "kind": "waiting" }));
        assert_eq!(v["feed"][1]["leios_certificate"], json!(true));
        assert_eq!(v["feed"][1]["reading"]["kind"], json!("decoded"));
    }

    fn revisions<'a>(manifest: &'a str, key: &str) -> Vec<&'a str> {
        manifest
            .lines()
            .filter(|l| l.starts_with(key))
            .filter_map(|l| l.split("rev = \"").nth(1))
            .filter_map(|r| r.split('"').next())
            .collect()
    }

    #[test]
    fn the_page_names_the_revision_every_pallas_dependency_builds() {
        let manifest = include_str!("../Cargo.toml");
        let head = revisions(manifest, "pallas-");
        let base = revisions(manifest, "base-pallas-");
        assert!(!head.is_empty() && !base.is_empty());
        assert!(head.iter().all(|r| r.starts_with(PALLAS_REVISION)));
        assert!(base.iter().all(|r| r.starts_with(BASE_REVISION)));
    }

    #[test]
    fn a_pallas_dependency_at_another_revision_is_told_apart() {
        let manifest = "pallas-codec = { git = \"x\", rev = \"1cc2fe8ba0\" }\n";
        assert!(
            !revisions(manifest, "pallas-")
                .iter()
                .all(|r| r.starts_with(PALLAS_REVISION))
        );
    }
}
