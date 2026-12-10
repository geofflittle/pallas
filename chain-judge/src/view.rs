//! What the page shows: the scoreboard of the base and the stack head, and the newest judgements.

use serde::Serialize;

use crate::chain::KEPT_BLOCKS;
use crate::follow::Followed;
use crate::generated::GENERATED;
use crate::judge::Judgement;
use crate::ladder::{LADDER, Step};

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
    pub ladder: &'static [Step],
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
            title: "Decode",
            explanation: "pallas decodes each block the relay sends.",
            pr: None,
            base: live(c.base_decoded, 0),
            head: live(c.decoded, 0),
        },
        Row {
            title: "Block hash",
            explanation: "pallas hashes each block to the previous block hash in the next header.",
            pr: Some(911),
            base: live(c.base_linked, c.waiting),
            head: live(c.linked, c.waiting),
        },
        Row {
            title: "UTxO RPC v1",
            explanation: "pallas maps each block onto a UTxO RPC v1 message.",
            pr: Some(835),
            base: Cell::NotAvailable {
                reason: "no v1 mapper at this revision",
            },
            head: live(c.mapped, 0),
        },
        Row {
            title: "Generated values",
            explanation: "pallas reads each Dijkstra value the ledger generates as the ledger does.",
            pr: None,
            base: Cell::Recorded {
                pass: GENERATED.base_agreeing(),
                of: GENERATED.values.len(),
                run: generated_run(BASE_REVISION),
            },
            head: Cell::Recorded {
                pass: GENERATED.agreeing(),
                of: GENERATED.values.len(),
                run: generated_run(PALLAS_REVISION),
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
        ladder: &LADDER,
        feed,
    }
}

/// The run the generated values counts come from at a revision.
fn generated_run(revision: &str) -> String {
    format!(
        "pallas {revision} with the generated values test added, against cardano-ledger {}",
        &GENERATED.ledger_commit[..9]
    )
}

#[cfg(test)]
pub(crate) mod tests {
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
        let prs = v["ladder"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["pr"].clone())
            .collect::<Vec<_>>();
        assert_eq!(
            prs,
            json!([914, 911, 875, 915, 835]).as_array().unwrap()[..]
        );
    }

    #[test]
    fn the_snapshot_holds_live_recorded_and_unavailable_cells() {
        let v = serde_json::to_value(view(&followed(), "relay:3001")).unwrap();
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
                    { "kind": "live", "pass": 3, "of": 3, "waiting": 0 },
                    { "kind": "live", "pass": 3, "of": 3, "waiting": 0 }
                ]),
                json!([
                    911,
                    { "kind": "live", "pass": 0, "of": 3, "waiting": 1 },
                    { "kind": "live", "pass": 2, "of": 3, "waiting": 1 }
                ]),
                json!([
                    835,
                    { "kind": "not_available", "reason": "no v1 mapper at this revision" },
                    { "kind": "live", "pass": 3, "of": 3, "waiting": 0 }
                ]),
                json!([
                    null,
                    {
                        "kind": "recorded",
                        "pass": 324,
                        "of": 360,
                        "run": "pallas 1cc2fe8ba with the generated values test added, against cardano-ledger 7e72138b4"
                    },
                    {
                        "kind": "recorded",
                        "pass": 360,
                        "of": 360,
                        "run": "pallas bc0b2ed8b with the generated values test added, against cardano-ledger 7e72138b4"
                    }
                ]),
            ]
        );
    }

    #[test]
    fn every_row_has_a_short_title_and_one_short_sentence() {
        let v = serde_json::to_value(view(&followed(), "relay:3001")).unwrap();
        for row in v["scoreboard"].as_array().unwrap() {
            let title = row["title"].as_str().unwrap();
            assert!((1..=3).contains(&words(title)), "{title}");
            assert!(short_sentence(row["explanation"].as_str().unwrap()));
        }
    }

    #[test]
    fn every_paragraph_of_the_page_is_one_short_sentence() {
        let page = include_str!("../page/index.html");
        let paragraphs = page
            .split("<p")
            .skip(1)
            .filter_map(|p| p.split_once('>').map(|(_, rest)| rest))
            .filter_map(|p| p.split("</p>").next())
            .collect::<Vec<_>>();
        assert!(!paragraphs.is_empty());
        for p in paragraphs {
            assert!(short_sentence(&strip_tags(p)), "{p}");
        }
    }

    #[test]
    fn compared_values_share_one_box_and_break_at_any_character() {
        let page = include_str!("../page/index.html");
        let rule = page
            .split(".pair .v {")
            .nth(1)
            .and_then(|r| r.split('}').next())
            .unwrap_or("");
        for declaration in [
            "ui-monospace",
            "white-space: break-spaces",
            "word-break: break-all",
        ] {
            assert!(rule.contains(declaration), "{declaration}");
        }
        for column in [
            "<th>Base</th>",
            "<th>Stack head</th>",
            "<th>cardano-ledger reads</th>",
            "<th>pallas reads</th>",
        ] {
            assert!(!page.contains(column), "{column}");
        }
    }

    fn rule<'a>(page: &'a str, selector: &str) -> &'a str {
        page.split(&format!("{selector} {{"))
            .nth(1)
            .and_then(|r| r.split('}').next())
            .unwrap_or("")
    }

    #[test]
    fn on_a_narrow_screen_each_feed_row_stacks_its_cells_under_their_labels() {
        let page = include_str!("../page/index.html");
        let narrow = page
            .split("@media (max-width: 640px) {")
            .nth(1)
            .unwrap_or("");
        assert!(rule(narrow, ".feed thead").contains("display: none"));
        assert!(rule(narrow, ".feed tbody tr").contains("display: grid"));
        assert!(rule(narrow, ".feed td::before").contains("content: attr(data-label)"));
        assert!(page.contains("dataset.label"));
    }

    #[test]
    fn a_long_value_folds_behind_a_show_all_control() {
        let page = include_str!("../page/index.html");
        let folded = rule(page, ".pair.folded .v");
        assert!(folded.contains("max-height"), "{folded}");
        assert!(folded.contains("overflow: hidden"), "{folded}");
        assert!(page.contains("\"show all\""));
    }

    #[test]
    fn a_long_or_two_sentence_text_is_told_apart() {
        assert!(short_sentence("pallas decodes each block the relay sends."));
        assert!(!short_sentence(
            "pallas decodes each block. The relay sends it."
        ));
        assert!(!short_sentence(
            "one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen."
        ));
    }

    fn words(text: &str) -> usize {
        text.split_whitespace().count()
    }

    pub(crate) fn short_sentence(text: &str) -> bool {
        let text = text.trim();
        let inner = text.strip_suffix('.').unwrap_or(text);
        !text.is_empty() && words(text) <= 15 && !inner.contains(". ")
    }

    fn strip_tags(html: &str) -> String {
        let mut out = String::new();
        let mut inside = false;
        for c in html.chars() {
            match c {
                '<' => inside = true,
                '>' => inside = false,
                _ if !inside => out.push(c),
                _ => {}
            }
        }
        out
    }

    #[test]
    fn the_generated_run_names_the_stack_head_and_the_script_builds_on_it() {
        let script = include_str!("../data/run-box.sh");
        let base = script
            .lines()
            .find_map(|l| l.strip_prefix("base="))
            .unwrap();
        assert!(base.starts_with(PALLAS_REVISION));
        let v = serde_json::to_value(view(&followed(), "relay:3001")).unwrap();
        let run = v["scoreboard"][3]["head"]["run"].as_str().unwrap();
        assert!(run.starts_with(&format!(
            "pallas {PALLAS_REVISION} with the generated values test added"
        )));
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
