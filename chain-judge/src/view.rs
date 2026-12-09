//! What the page shows: the scoreboard of the base and the stack head, and the newest judgements.

use serde::Serialize;

use crate::follow::Followed;
use crate::judge::Judgement;

/// The pallas revision every judgement on the page comes from, the rev the manifest pins.
pub const PALLAS_REVISION: &str = "bc0b2ed8b";

/// Judgements the live feed shows, newest first.
pub const FEED_LENGTH: usize = 50;

/// The state of the page at one moment.
#[derive(Debug, Serialize)]
pub struct View {
    pub pallas_revision: &'static str,
    pub relay: String,
    pub at_tip: bool,
    pub last_block_at_ms: Option<u64>,
    pub error: Option<String>,
    pub scoreboard: Vec<Row>,
    pub feed: Vec<FeedRow>,
}

/// One row of the scoreboard: what is counted, the PR that moves it, and its count at the base and at the stack head.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Row {
    pub item: &'static str,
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
        run: &'static str,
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
            item: "Decode the block",
            pr: None,
            base: Cell::Recorded {
                pass: 27284,
                of: 27284,
                run: BASE_RUN,
            },
            head: live(c.decoded, 0),
        },
        Row {
            item: "Hash the header to the hash the next block names",
            pr: Some(911),
            base: Cell::Recorded {
                pass: 9727,
                of: 27284,
                run: BASE_RUN,
            },
            head: live(c.linked, c.waiting),
        },
        Row {
            item: "Map the block onto UTxO RPC v1",
            pr: Some(835),
            base: Cell::NotAvailable {
                reason: "no v1 mapper at this revision",
            },
            head: live(c.mapped, 0),
        },
        Row {
            item: "Read the generated values the ledger accepts",
            pr: None,
            base: Cell::NotAvailable {
                reason: NOT_MEASURED,
            },
            head: Cell::NotAvailable {
                reason: NOT_MEASURED,
            },
        },
    ];
    let judgements = followed.chain.judgements();
    let feed = judgements
        .iter()
        .enumerate()
        .rev()
        .take(FEED_LENGTH)
        .map(|(index, j)| FeedRow {
            index,
            judgement: j.clone(),
        })
        .collect();
    View {
        pallas_revision: PALLAS_REVISION,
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

/// The reason a cell this page does not yet measure has no count.
const NOT_MEASURED: &str = "not yet measured for this page";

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
        assert_eq!(
            v["scoreboard"],
            json!([
                {
                    "item": "Decode the block",
                    "pr": null,
                    "base": { "kind": "recorded", "pass": 27284, "of": 27284, "run": run },
                    "head": { "kind": "live", "pass": 3, "of": 3, "waiting": 0 }
                },
                {
                    "item": "Hash the header to the hash the next block names",
                    "pr": 911,
                    "base": { "kind": "recorded", "pass": 9727, "of": 27284, "run": run },
                    "head": { "kind": "live", "pass": 2, "of": 3, "waiting": 1 }
                },
                {
                    "item": "Map the block onto UTxO RPC v1",
                    "pr": 835,
                    "base": { "kind": "not_available", "reason": "no v1 mapper at this revision" },
                    "head": { "kind": "live", "pass": 3, "of": 3, "waiting": 0 }
                },
                {
                    "item": "Read the generated values the ledger accepts",
                    "pr": null,
                    "base": { "kind": "not_available", "reason": "not yet measured for this page" },
                    "head": { "kind": "not_available", "reason": "not yet measured for this page" }
                }
            ])
        );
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

    fn pallas_revisions(manifest: &str) -> Vec<&str> {
        manifest
            .lines()
            .filter(|l| l.starts_with("pallas-"))
            .filter_map(|l| l.split("rev = \"").nth(1))
            .filter_map(|r| r.split('"').next())
            .collect()
    }

    #[test]
    fn the_page_names_the_revision_every_pallas_dependency_builds() {
        let revisions = pallas_revisions(include_str!("../Cargo.toml"));
        assert!(!revisions.is_empty());
        assert!(revisions.iter().all(|r| r.starts_with(PALLAS_REVISION)));
    }

    #[test]
    fn a_pallas_dependency_at_another_revision_is_told_apart() {
        let manifest = "pallas-codec = { git = \"x\", rev = \"1cc2fe8ba0\" }\n";
        assert!(
            !pallas_revisions(manifest)
                .iter()
                .all(|r| r.starts_with(PALLAS_REVISION))
        );
    }
}
