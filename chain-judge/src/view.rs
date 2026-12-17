//! What the page shows: the scoreboard across Before 12/10 and Merged, the live UTxO RPC v1 count and the newest judgements.

use serde::Serialize;

use crate::cards::{CapabilityCard, merged_cards, review_cards};
use crate::chain::KEPT_BLOCKS;
use crate::follow::Followed;
use crate::judge::Judgement;
use crate::leios::LeiosState;
use crate::node::NodeState;
use crate::prs::{OUTSIDE_DIJKSTRA_PRS, OutsidePr, PRS, PrItem, TXPIPE_PRS, TxpipePr};
use crate::startup_checks::StartupChecks;
use crate::txbuilder::TxBuilderComparison;

/// The merged upstream pallas revision the manifest pins.
pub const MERGED_REVISION: &str = "36bd77d15";

/// The pallas revision before 12/10 that the base column and detail view compare against.
pub const BASE_REVISION: &str = "1cc2fe8ba";

/// The open PR #835 revision that the UTxO RPC v1 mapper builds from.
pub const PR835_REVISION: &str = "3428bbdbf";

/// The revision and date of the recorded generated values run in `data/generated.tsv`.
pub const GENERATED_RECORDED_REVISION: &str = "bc0b2ed8b";

/// The date the recorded generated values run was taken.
pub const GENERATED_RECORDED_DATE: &str = "2026-12-10";

/// The state of the page at one moment.
#[derive(Debug, Serialize)]
pub struct View {
    pub merged_revision: &'static str,
    pub base_revision: &'static str,
    pub pr835_revision: &'static str,
    pub latest_certifying: Option<usize>,
    pub relay: String,
    pub at_tip: bool,
    pub checked_blocks: usize,
    pub tip_height: Option<u64>,
    pub last_block_at_ms: Option<u64>,
    pub error: Option<String>,
    pub new_cards: Vec<CapabilityCard>,
    pub review_cards: Vec<CapabilityCard>,
    pub scoreboard: Vec<Row>,
    pub utxorpc_v1: Cell,
    pub prs: &'static [PrItem],
    pub txpipe_prs: &'static [TxpipePr],
    pub outside_dijkstra_prs: &'static [OutsidePr],
    pub node: NodeState,
    pub leios: LeiosState,
    pub startup: StartupChecks,
    pub txbuilder: TxBuilderComparison,
    pub feed: Vec<FeedRow>,
}

/// One row of the scoreboard: what is counted and why it matters, the PR that moves it, and its cells.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Row {
    pub title: &'static str,
    pub explanation: &'static str,
    pub pr: Option<u32>,
    pub before: Cell,
    pub merged: Cell,
}

/// A scoreboard count, live from the followed chain or recorded from a named run, or the reason there is none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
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
pub fn view(
    followed: &Followed,
    node: NodeState,
    leios: LeiosState,
    startup: StartupChecks,
    txbuilder: TxBuilderComparison,
    relay: &str,
) -> View {
    let c = followed.chain.counts();
    let new_cards = merged_cards(&node, &leios, &startup);
    let review_cards = review_cards(&c, &txbuilder, &startup);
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
            before: live(c.base_decoded, 0),
            merged: live(c.decoded, 0),
        },
        Row {
            title: "Block hash",
            explanation: "pallas hashes each block to the previous block hash in the next header.",
            pr: Some(911),
            before: live(c.base_linked, c.waiting),
            merged: live(c.linked, c.waiting),
        },
    ];
    let utxorpc_v1 = live(c.mapped, 0);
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
        merged_revision: MERGED_REVISION,
        base_revision: BASE_REVISION,
        pr835_revision: PR835_REVISION,
        latest_certifying: followed.chain.latest_certifying(),
        relay: relay.to_string(),
        at_tip: followed.at_tip,
        checked_blocks: c.blocks,
        tip_height: followed.tip_height,
        last_block_at_ms: followed.last_block_at_ms,
        error: followed.error.clone(),
        new_cards,
        review_cards,
        scoreboard,
        utxorpc_v1,
        prs: &PRS,
        txpipe_prs: TXPIPE_PRS,
        outside_dijkstra_prs: OUTSIDE_DIJKSTRA_PRS,
        node,
        leios,
        startup,
        txbuilder,
        feed,
    }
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
            tip_height: Some(58_739),
            last_block_at_ms: Some(1_765_300_000_000),
            error: None,
        }
    }

    fn snapshot() -> serde_json::Value {
        serde_json::to_value(view(
            &followed(),
            NodeState::Disconnected,
            LeiosState::default(),
            crate::startup_checks::run(),
            crate::txbuilder::build_comparison(),
            "relay:3001",
        ))
        .unwrap()
    }

    #[test]
    fn the_snapshot_holds_the_followed_state() {
        let v = snapshot();
        assert_eq!(v["merged_revision"], json!("36bd77d15"));
        assert_eq!(v["base_revision"], json!("1cc2fe8ba"));
        assert_eq!(v["pr835_revision"], json!("3428bbdbf"));
        assert_eq!(v["relay"], json!("relay:3001"));
        assert_eq!(v["at_tip"], json!(true));
        assert_eq!(v["checked_blocks"], json!(3));
        assert_eq!(v["tip_height"], json!(58_739));
        assert_eq!(v["last_block_at_ms"], json!(1_765_300_000_000u64));
        assert_eq!(v["error"], json!(null));
        assert_eq!(v["node"]["kind"], json!("disconnected"));
        assert_eq!(v["prs"].as_array().unwrap().len(), 15);
        assert_eq!(v["review_cards"].as_array().unwrap().len(), 3);
        assert_eq!(v["startup"]["utxorpc_before_v1"]["merged_mapped"], json!(0));
        assert_eq!(
            v["startup"]["utxorpc_before_v1"]["open_pr_mapped"],
            json!(3)
        );
        let txpipe_nums: Vec<u64> = v["txpipe_prs"]
            .as_array()
            .expect("txpipe_prs array in /state")
            .iter()
            .map(|p| p["number"].as_u64().unwrap())
            .collect();
        assert_eq!(txpipe_nums, vec![921, 926, 927, 928, 933]);
        let outside = v["outside_dijkstra_prs"]
            .as_array()
            .expect("outside_dijkstra_prs array in /state");
        let outside_nums: Vec<u64> = outside
            .iter()
            .map(|p| p["number"].as_u64().unwrap())
            .collect();
        assert_eq!(outside_nums, vec![916]);
        assert!(outside[0].get("state").is_none());
        assert!(outside[0].get("numbers").is_none());
        assert!(v["startup"]["reward_order"].get("before_matched").is_none());
        assert!(v["startup"]["reward_order"].get("before_order").is_none());
        assert_eq!(
            v["startup"]["dijkstra_params"]["type_name"],
            json!("MultiEraProtocolParameters::Dijkstra(DijkstraProtParams)")
        );
    }

    #[test]
    fn the_snapshot_holds_before_and_merged_cells_and_v1_mapping() {
        let v = snapshot();
        let cells = v["scoreboard"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| {
                assert!(r.get("open_pr").is_none(), "{r}");
                json!([r["title"], r["pr"], r["before"], r["merged"]])
            })
            .collect::<Vec<_>>();
        assert_eq!(
            cells,
            vec![
                json!([
                    "Decode",
                    null,
                    { "kind": "live", "pass": 3, "of": 3, "waiting": 0 },
                    { "kind": "live", "pass": 3, "of": 3, "waiting": 0 }
                ]),
                json!([
                    "Block hash",
                    911,
                    { "kind": "live", "pass": 0, "of": 3, "waiting": 1 },
                    { "kind": "live", "pass": 2, "of": 3, "waiting": 1 }
                ]),
            ]
        );
        assert_eq!(
            v["utxorpc_v1"],
            json!({ "kind": "live", "pass": 3, "of": 3, "waiting": 0 })
        );
    }

    #[test]
    fn the_page_separates_merged_upstream_work_from_in_review_in_order() {
        let page = include_str!("../page/index.html");
        let h1 = page
            .split("<h1>")
            .nth(1)
            .and_then(|s| s.split("</h1>").next())
            .unwrap();
        assert!(!h1.to_lowercase().contains("build"), "{h1}");
        assert!(h1.contains("Dijkstra"), "{h1}");
        assert!(h1.contains("12/10"), "{h1}");

        let expected = [
            "Merged for Dijkstra",
            "In review",
            "Also new in pallas, outside Dijkstra",
            "Scoreboard",
            "Live node queries",
            "Leios endorser blocks",
            "Live feed",
            "Merged since 12/10",
            "In review details",
            "Generated Dijkstra values",
            "Run it yourself",
        ];
        let mut cursor = 0;
        for heading in expected {
            let needle = format!(">{heading}</h2>");
            let found = page[cursor..].find(&needle).unwrap_or_else(|| {
                panic!("missing heading {heading} after byte {cursor}");
            });
            cursor += found + needle.len();
        }
        assert!(
            page.contains("id=\"new-cards\""),
            "missing new cards container"
        );
        assert!(
            page.contains("id=\"review-cards\""),
            "missing review cards container"
        );
        assert!(
            page.contains("id=\"outside-dijkstra-prs\""),
            "missing outside Dijkstra PR list container"
        );
        let outside_fn = page
            .split("function outsidePrRow(p)")
            .nth(1)
            .and_then(|s| s.split("function prCompactRow").next())
            .expect("outsidePrRow exists");
        assert!(outside_fn.contains("p.number"), "{outside_fn}");
        assert!(!outside_fn.contains("p.numbers"), "{outside_fn}");
        assert!(!outside_fn.contains("p.state"), "{outside_fn}");
        assert!(
            rule(page, ".card-grid").contains("repeat(3, minmax(0, 1fr))"),
            "desktop card grid fits three cards to a row"
        );
        assert!(
            page.contains("@media (prefers-color-scheme: dark)"),
            "page supports dark color scheme"
        );
        let narrow = page
            .split("@media (max-width: 640px) {")
            .nth(1)
            .unwrap_or("");
        assert!(
            rule(narrow, ".cap-compare").contains("grid-template-columns: 1fr"),
            "capability cards stack Before and Now on a phone"
        );
        assert!(!page.contains("<th>Open PR"), "Open PR column removed");
        let feed_head = page
            .split("<table class=\"feed\">")
            .nth(1)
            .and_then(|s| s.split("</thead>").next())
            .unwrap();
        assert!(!feed_head.contains("UTxO RPC v1"), "{feed_head}");
        assert!(
            page.contains("<h3>Also merged on this branch by txpipe</h3>"),
            "missing txpipe merged PRs heading"
        );
        assert!(
            page.contains("id=\"txpipe-prs\""),
            "missing txpipe PR list container"
        );
        let milestone = page
            .split("<p class=\"milestone\">")
            .nth(1)
            .and_then(|s| s.split("</p>").next())
            .unwrap();
        let milestone_text = strip_tags(milestone);
        assert!(short_sentence(&milestone_text), "{milestone_text}");
        assert!(milestone_text.contains("dijkstra"), "{milestone_text}");
        assert!(milestone_text.contains("unstable"), "{milestone_text}");
        assert!(milestone_text.contains("release"), "{milestone_text}");
        assert!(
            !milestone_text.to_lowercase().contains("our"),
            "source line must not claim whole branch is our work: {milestone_text}"
        );
        let status_fn = page
            .split("function status()")
            .nth(1)
            .and_then(|s| s.split("function renderNode").next())
            .unwrap();
        assert!(
            !status_fn.contains("merged_revision"),
            "status line must stop repeating the commit: {status_fn}"
        );
        let in_review_details = page
            .split("<section id=\"in-review-details\">")
            .nth(1)
            .and_then(|s| s.split("</section>").next())
            .expect("in-review-details section exists lower on page");
        for detail_id in [
            "id=\"in-review-v1\"",
            "id=\"txbuilder\"",
            "id=\"in-review-v1alpha-v1beta\"",
        ] {
            assert!(
                in_review_details.contains(detail_id),
                "missing {detail_id} in #in-review-details"
            );
        }
        assert!(!page.contains("before_matched"));
        assert!(!page.contains("before_order"));
        assert!(page.contains("Phase 1 validation returns "));
        assert!(page.contains("dp.type_name"));
        assert!(page.contains("ro.before_status"));
        assert!(page.contains("ro.sorted_set_note"));
        assert!(page.contains("v.startup.mempool_roundtrip"));
        assert!(page.contains("v.startup.utxorpc_before_v1"));
    }

    #[test]
    fn every_row_has_a_short_title_and_one_short_sentence() {
        let v = snapshot();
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
    fn the_generated_run_names_its_recorded_revision_and_not_merged() {
        let script = include_str!("../data/run-box.sh");
        let base = script
            .lines()
            .find_map(|l| l.strip_prefix("base="))
            .unwrap();
        assert!(base.starts_with(GENERATED_RECORDED_REVISION));
        let page = include_str!("../page/index.html");
        let section = page
            .split("<section id=\"generated\">")
            .nth(1)
            .and_then(|s| s.split("</section>").next())
            .unwrap();
        let details = section
            .split("<details id=\"generated-details\">")
            .nth(1)
            .expect("generated section wrapped in one closed details element");
        let summary = details
            .split("<summary id=\"generated-toggle\">")
            .nth(1)
            .and_then(|s| s.split("</summary>").next())
            .expect("generated details has a summary");
        assert!(summary.contains("Generated Dijkstra values"), "{summary}");
        assert!(summary.contains(GENERATED_RECORDED_DATE), "{summary}");
        assert!(summary.contains(GENERATED_RECORDED_REVISION), "{summary}");
        assert!(!summary.contains(MERGED_REVISION), "{summary}");
        for inner_id in [
            "id=\"generated-summary\"",
            "id=\"generated-leaves\"",
            "id=\"generated-base\"",
            "id=\"generated-values\"",
        ] {
            assert!(details.contains(inner_id), "missing {inner_id} in details");
        }
    }

    #[test]
    fn the_snapshot_names_the_newest_certifying_block() {
        let v = snapshot();
        assert_eq!(v["latest_certifying"], json!(1));
    }

    #[test]
    fn the_feed_lists_the_newest_judgement_first() {
        let v = snapshot();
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
        let merged = revisions(manifest, "pallas-");
        let base = revisions(manifest, "base-pallas-");
        let pr835 = revisions(manifest, "pr835-pallas-");
        let pr937 = revisions(manifest, "pr937-pallas-");
        let pr938 = revisions(manifest, "pr938-pallas-");
        assert!(
            !merged.is_empty()
                && !base.is_empty()
                && !pr835.is_empty()
                && !pr937.is_empty()
                && !pr938.is_empty()
        );
        assert!(merged.iter().all(|r| r.starts_with(MERGED_REVISION)));
        assert!(base.iter().all(|r| r.starts_with(BASE_REVISION)));
        assert!(pr835.iter().all(|r| r.starts_with(PR835_REVISION)));
        assert!(
            pr937
                .iter()
                .all(|r| r.starts_with(crate::txbuilder::PR937_REVISION))
        );
        assert!(
            pr938
                .iter()
                .all(|r| r.starts_with(crate::startup_checks::PR938_REVISION))
        );
    }

    #[test]
    fn a_pallas_dependency_at_another_revision_is_told_apart() {
        let manifest = "pallas-codec = { git = \"x\", rev = \"1cc2fe8ba0\" }\n";
        assert!(
            !revisions(manifest, "pallas-")
                .iter()
                .all(|r| r.starts_with(MERGED_REVISION))
        );
    }
}
