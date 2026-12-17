//! Numbered capability cards for merged Dijkstra work (11 cards) and "In review" (3 open PRs).

use serde::Serialize;

use crate::chain::Counts;
use crate::detail::Agreement;
use crate::generated::GENERATED;
use crate::ladder::{LADDER, Step};
use crate::leios::LeiosState;
use crate::node::{NodeState, QueryOutcome};
use crate::startup_checks::{MempoolRoundTripOutcome, StartupChecks};
use crate::txbuilder::TxBuilderComparison;
use crate::view::{BASE_REVISION, Cell, MERGED_REVISION};

/// One recorded full testnet chain block hash run over Dijkstra blocks that have a next block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FullChainHashRun {
    pub date: &'static str,
    pub revision: &'static str,
    pub base_revision: &'static str,
    pub run: &'static str,
    pub dijkstra_checked: usize,
    pub before_linked: usize,
    pub merged_linked: usize,
}

/// Full Musashi testnet chain result read at tip on 2026-12-17 at pallas 36bd77d15 against 1cc2fe8ba.
pub const FULL_CHAIN_HASH_RUN: FullChainHashRun = FullChainHashRun {
    date: "2026-12-17",
    revision: MERGED_REVISION,
    base_revision: BASE_REVISION,
    run: "Musashi testnet from origin to height 60,379 (slot 1,262,757), excluding tip block with no successor",
    dijkstra_checked: 50_652,
    before_linked: 0,
    merged_linked: 50_652,
};

/// Visual tone for one side of a capability card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CardTone {
    Pass,
    Fail,
    Wait,
    Muted,
}

/// One side (Before 12/10 or Now) of a capability card.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CardReading {
    pub value: String,
    pub note: Option<String>,
    pub tone: CardTone,
}

/// One pull request link on a capability card, optionally labelled by author.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct CardPr {
    pub number: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<&'static str>,
}

impl CardPr {
    /// A pull request from our work.
    pub const fn ours(number: u32) -> Self {
        Self { number, by: None }
    }

    /// A pull request authored by txpipe.
    pub const fn txpipe(number: u32) -> Self {
        Self::credited(number, "txpipe")
    }

    /// A pull request with an explicit author credit.
    pub const fn credited(number: u32, by: &'static str) -> Self {
        Self {
            number,
            by: Some(by),
        }
    }
}

/// One numbered capability card shown in "New since 12/10" or "In review".
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CapabilityCard {
    pub number: usize,
    pub capability: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before_label: Option<&'static str>,
    pub before: CardReading,
    pub now: CardReading,
    pub prs: Vec<CardPr>,
    pub provenance: String,
    pub section: Option<&'static str>,
    pub merged: bool,
}

/// Formats an integer with ASCII comma thousands separators.
fn fmt_num(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Formats a `u64` with ASCII comma thousands separators.
fn fmt_u64(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Looks up a ladder step by PR number and extracts one recorded measure's `(below, at)` cells.
fn ladder_measure(pr: u32, name: &str) -> (&'static Step, &'static Cell, &'static Cell) {
    let step = LADDER
        .iter()
        .find(|s| s.pr == pr)
        .expect("committed ladder holds PR");
    let measure = step
        .measures
        .iter()
        .find(|m| m.name == name)
        .expect("committed ladder holds measure");
    (step, &measure.below, &measure.at)
}

/// Formats a recorded cell as `"<pass> of <of>"` or `"No accessors"`.
fn recorded_pair(cell: &Cell) -> String {
    match cell {
        Cell::Recorded { pass, of, .. } => format!("{} of {}", fmt_num(*pass), fmt_num(*of)),
        Cell::NotAvailable { .. } => "No accessors".to_string(),
        Cell::Live { pass, of, .. } => format!("{} of {}", fmt_num(*pass), fmt_num(*of)),
    }
}

/// Builds the eleven merged Dijkstra capability cards.
pub fn merged_cards(
    node: &NodeState,
    leios: &LeiosState,
    startup: &StartupChecks,
) -> Vec<CapabilityCard> {
    let card1 = {
        let r = FULL_CHAIN_HASH_RUN;
        CapabilityCard {
            number: 1,
            capability: "Compute the right hash of a Dijkstra block.",
            before_label: None,
            before: CardReading {
                value: format!(
                    "{} of {}",
                    fmt_num(r.before_linked),
                    fmt_num(r.dijkstra_checked)
                ),
                note: Some("all Dijkstra hashes wrong".to_string()),
                tone: if r.before_linked == r.dijkstra_checked {
                    CardTone::Pass
                } else {
                    CardTone::Fail
                },
            },
            now: CardReading {
                value: format!(
                    "{} of {}",
                    fmt_num(r.merged_linked),
                    fmt_num(r.dijkstra_checked)
                ),
                note: Some("all match next header".to_string()),
                tone: if r.merged_linked == r.dijkstra_checked {
                    CardTone::Pass
                } else {
                    CardTone::Fail
                },
            },
            prs: vec![CardPr::ours(911)],
            provenance: format!("full testnet chain, {}", r.date),
            section: Some("#scoreboard-section"),
            merged: true,
        }
    };

    let card2 = {
        let (step, hv_below, hv_at) = ladder_measure(914, "Header version");
        CapabilityCard {
            number: 2,
            capability: "Read Dijkstra header version info and new parameter update keys.",
            before_label: None,
            before: CardReading {
                value: match hv_below {
                    Cell::NotAvailable { .. } => "No header version".to_string(),
                    other => recorded_pair(other),
                },
                note: None,
                tone: CardTone::Fail,
            },
            now: CardReading {
                value: recorded_pair(hv_at),
                note: Some("Dijkstra headers".to_string()),
                tone: CardTone::Pass,
            },
            prs: vec![CardPr::ours(914)],
            provenance: format!("full testnet chain, {}", step.date),
            section: Some("#generated"),
            merged: true,
        }
    };

    let card3 = {
        let pr875_values: Vec<_> = GENERATED
            .values
            .iter()
            .filter(|v| v.base.as_ref().is_some_and(|b| b.pr == 875))
            .collect();
        let total = pr875_values.len();
        let now_pass = pr875_values
            .iter()
            .filter(|v| v.agreement == Agreement::Same)
            .count();
        CapabilityCard {
            number: 3,
            capability: "Read Dijkstra lists and byte strings written in pieces.",
            before_label: None,
            before: CardReading {
                value: format!("0 of {}", fmt_num(total)),
                note: Some("indefinite lists and chunked bytes".to_string()),
                tone: CardTone::Fail,
            },
            now: CardReading {
                value: format!("{} of {}", fmt_num(now_pass), fmt_num(total)),
                note: Some("all match cardano-ledger".to_string()),
                tone: if now_pass == total {
                    CardTone::Pass
                } else {
                    CardTone::Fail
                },
            },
            prs: vec![CardPr::ours(875)],
            provenance: "sample data".to_string(),
            section: Some("#generated"),
            merged: true,
        }
    };

    let card4 = {
        let (before, now, provenance) = match node {
            NodeState::Disconnected => (
                CardReading {
                    value: "No node".to_string(),
                    note: Some("connect local socket".to_string()),
                    tone: CardTone::Muted,
                },
                CardReading {
                    value: "No node".to_string(),
                    note: Some("connect local socket".to_string()),
                    tone: CardTone::Muted,
                },
                "live testnet, no socket".to_string(),
            ),
            NodeState::Connected(snap) => match &snap.pparams {
                None => (
                    CardReading {
                        value: "Querying".to_string(),
                        note: None,
                        tone: CardTone::Wait,
                    },
                    CardReading {
                        value: "Querying".to_string(),
                        note: None,
                        tone: CardTone::Wait,
                    },
                    "live testnet".to_string(),
                ),
                Some(pp) => {
                    let merged_total = match &pp.merged {
                        QueryOutcome::Ok { value } => value.fields_decoded,
                        QueryOutcome::Error { .. } => 54,
                    };
                    let before = match &pp.before {
                        QueryOutcome::Ok { value } => {
                            let v4_note = if value.unknown_cost_models > 0 {
                                "Plutus V4 unnamed".to_string()
                            } else {
                                format!("{} named cost models", value.named_cost_models)
                            };
                            CardReading {
                                value: format!("{} of {}", value.fields_decoded, merged_total),
                                note: Some(v4_note),
                                tone: if value.fields_decoded == merged_total
                                    && value.unknown_cost_models == 0
                                {
                                    CardTone::Pass
                                } else {
                                    CardTone::Fail
                                },
                            }
                        }
                        QueryOutcome::Error { message } => CardReading {
                            value: "Query error".to_string(),
                            note: Some(message.clone()),
                            tone: CardTone::Fail,
                        },
                    };
                    let now = match &pp.merged {
                        QueryOutcome::Ok { value } => {
                            let v4_note =
                                if value.cost_models.iter().any(|c| c.language == "Plutus V4") {
                                    "Plutus V4 named".to_string()
                                } else {
                                    format!("{} cost models", value.cost_models.len())
                                };
                            CardReading {
                                value: format!(
                                    "{} of {}",
                                    value.fields_decoded, value.fields_decoded
                                ),
                                note: Some(v4_note),
                                tone: CardTone::Pass,
                            }
                        }
                        QueryOutcome::Error { message } => CardReading {
                            value: "Query error".to_string(),
                            note: Some(message.clone()),
                            tone: CardTone::Fail,
                        },
                    };
                    (before, now, "live testnet".to_string())
                }
            },
        };
        CapabilityCard {
            number: 4,
            capability: "Read all Dijkstra protocol parameters from a node.",
            before_label: None,
            before,
            now,
            prs: vec![CardPr::ours(919), CardPr::ours(873)],
            provenance,
            section: Some("#node"),
            merged: true,
        }
    };

    let card5 = {
        let u = &startup.utxo_scripts;
        let total = u.cases.len();
        CapabilityCard {
            number: 5,
            capability: "Read node UTxOs with Plutus V4 or guard scripts.",
            before_label: None,
            before: CardReading {
                value: format!("{} of {}", u.before_decoded, total),
                note: Some(if u.before_decoded == 0 {
                    "V4 and guard refused".to_string()
                } else {
                    "decoded".to_string()
                }),
                tone: if u.before_decoded == total {
                    CardTone::Pass
                } else {
                    CardTone::Fail
                },
            },
            now: CardReading {
                value: format!("{} of {}", u.merged_decoded, total),
                note: Some("V4 and guard decoded".to_string()),
                tone: if u.merged_decoded == total {
                    CardTone::Pass
                } else {
                    CardTone::Fail
                },
            },
            prs: vec![CardPr::ours(920)],
            provenance: "sample data".to_string(),
            section: Some("#node"),
            merged: true,
        }
    };

    let card6 = {
        let before = match &leios.before_probe {
            None => CardReading {
                value: "Probing relay".to_string(),
                note: Some("offers version 15, Leios needs 16".to_string()),
                tone: CardTone::Wait,
            },
            Some(p) => CardReading {
                value: p.headline.clone(),
                note: if p.headline == "Fetched endorser block" {
                    p.negotiated_version
                        .map(|v| format!("negotiated version {v}"))
                } else {
                    Some("offers version 15, Leios needs 16".to_string())
                },
                tone: if p.headline == "Fetched endorser block" {
                    CardTone::Pass
                } else {
                    CardTone::Fail
                },
            },
        };
        let now = match &leios.latest {
            None => CardReading {
                value: "Waiting for EB".to_string(),
                note: leios.peer_version.map(|v| format!("version {v}")),
                tone: CardTone::Wait,
            },
            Some(eb) => match (eb.fetched_txs, eb.decoded_txs) {
                (Some(fetched), Some(decoded)) => CardReading {
                    value: format!("{} of {} txs", fmt_num(decoded), fmt_num(eb.listed_txs)),
                    note: Some(format!(
                        "version {}, slot {}",
                        leios.peer_version.unwrap_or(16),
                        fmt_u64(eb.slot)
                    )),
                    tone: if fetched == eb.listed_txs && decoded == eb.listed_txs {
                        CardTone::Pass
                    } else {
                        CardTone::Wait
                    },
                },
                _ => CardReading {
                    value: format!("{} txs listed", fmt_num(eb.listed_txs)),
                    note: Some("fetching transactions".to_string()),
                    tone: CardTone::Wait,
                },
            },
        };
        CapabilityCard {
            number: 6,
            capability: "Fetch Leios endorser blocks and their transactions.",
            before_label: None,
            before,
            now,
            prs: vec![
                CardPr::credited(921, "txpipe with Pascal Grange"),
                CardPr::ours(876),
                CardPr::ours(918),
            ],
            provenance: "live testnet".to_string(),
            section: Some("#leios"),
            merged: true,
        }
    };

    let card7 = {
        let (step, tf_below, tf_at) = ladder_measure(915, "Transaction fields");
        CapabilityCard {
            number: 7,
            capability: "Read Dijkstra transaction fields and top level datums from sub transactions.",
            before_label: None,
            before: CardReading {
                value: recorded_pair(tf_below),
                note: Some("fields and top datums missing".to_string()),
                tone: CardTone::Fail,
            },
            now: CardReading {
                value: recorded_pair(tf_at),
                note: Some("transactions read".to_string()),
                tone: CardTone::Pass,
            },
            prs: vec![CardPr::ours(915), CardPr::txpipe(927)],
            provenance: format!("full testnet chain, {}", step.date),
            section: Some("#merged-prs"),
            merged: true,
        }
    };

    let card8 = {
        let g = &startup.governance_map;
        let mapped_ok =
            g.gov_action.contains("HardForkInitiation") && g.param_update.contains("Plutus V4");
        CapabilityCard {
            number: 8,
            capability: "Map Dijkstra governance actions and shared parameter updates to UTxO RPC.",
            before_label: None,
            before: CardReading {
                value: "No Dijkstra method".to_string(),
                note: Some("Conway types only".to_string()),
                tone: CardTone::Fail,
            },
            now: CardReading {
                value: if mapped_ok {
                    "2 of 2 mapped".to_string()
                } else {
                    "Mapping failed".to_string()
                },
                note: Some("whole proposals need #938".to_string()),
                tone: if mapped_ok {
                    CardTone::Pass
                } else {
                    CardTone::Fail
                },
            },
            prs: vec![CardPr::ours(924)],
            provenance: "sample data".to_string(),
            section: Some("#merged-prs"),
            merged: true,
        }
    };

    let card9 = {
        let p = &startup.dijkstra_params;
        let params_ok = p.protocol_version == 12
            && p.dijkstra_tx_outcome == "UnsupportedEra"
            && p.conway_tx_outcome == "TxAndProtParamsDiffer";
        CapabilityCard {
            number: 9,
            capability: "Hold Dijkstra, Leios and Peras protocol parameters in pallas-validate.",
            before_label: None,
            before: CardReading {
                value: "Up to Conway".to_string(),
                note: Some("no Dijkstra parameters".to_string()),
                tone: CardTone::Fail,
            },
            now: CardReading {
                value: if params_ok {
                    "Dijkstra too".to_string()
                } else {
                    "Check failed".to_string()
                },
                note: Some(if params_ok {
                    "held, not yet validated".to_string()
                } else {
                    format!(
                        "protocol version {}, returns {}",
                        p.protocol_version, p.dijkstra_tx_outcome
                    )
                }),
                tone: if params_ok {
                    CardTone::Pass
                } else {
                    CardTone::Fail
                },
            },
            prs: vec![CardPr::ours(923)],
            provenance: "sample data".to_string(),
            section: Some("#merged-prs"),
            merged: true,
        }
    };

    let card10 = {
        let r = &startup.reward_order;
        CapabilityCard {
            number: 10,
            capability: "Order reward accounts as the ledger does, in any build.",
            before_label: None,
            before: CardReading {
                value: "Only with phase2".to_string(),
                note: Some("panics on other bytes".to_string()),
                tone: CardTone::Fail,
            },
            now: CardReading {
                value: format!("{} of {} in order", r.merged_matched, r.accounts_total),
                note: Some("no extra feature needed".to_string()),
                tone: if r.merged_matched == r.accounts_total {
                    CardTone::Pass
                } else {
                    CardTone::Fail
                },
            },
            prs: vec![CardPr::ours(922)],
            provenance: "sample data".to_string(),
            section: Some("#merged-prs"),
            merged: true,
        }
    };

    let card11 = {
        let m = &startup.mempool_roundtrip;
        let before = match &m.before {
            MempoolRoundTripOutcome::Encoded {
                added_validity_flag: true,
                ..
            } => CardReading {
                value: "Adds validity flag".to_string(),
                note: Some("4 elements, node refuses".to_string()),
                tone: CardTone::Fail,
            },
            MempoolRoundTripOutcome::Encoded {
                matches_input: true,
                ..
            } => CardReading {
                value: "Bytes unchanged".to_string(),
                note: Some("3 elements".to_string()),
                tone: CardTone::Pass,
            },
            MempoolRoundTripOutcome::Encoded { bytes_len, .. } => CardReading {
                value: format!("{} bytes", fmt_num(*bytes_len)),
                note: Some("bytes differ from input".to_string()),
                tone: CardTone::Fail,
            },
            MempoolRoundTripOutcome::Error { message } => CardReading {
                value: "Decode error".to_string(),
                note: Some(message.clone()),
                tone: CardTone::Fail,
            },
        };
        let now = match &m.merged {
            MempoolRoundTripOutcome::Encoded {
                matches_input: true,
                array_elements,
                ..
            } => CardReading {
                value: "Bytes unchanged".to_string(),
                note: Some(format!(
                    "{} elements, no flag added",
                    array_elements.unwrap_or(m.input_elements)
                )),
                tone: CardTone::Pass,
            },
            MempoolRoundTripOutcome::Encoded { bytes_len, .. } => CardReading {
                value: format!("{} bytes", fmt_num(*bytes_len)),
                note: Some("bytes differ from input".to_string()),
                tone: CardTone::Fail,
            },
            MempoolRoundTripOutcome::Error { message } => CardReading {
                value: "Decode error".to_string(),
                note: Some(message.clone()),
                tone: CardTone::Fail,
            },
        };
        CapabilityCard {
            number: 11,
            capability: "Keep a Dijkstra mempool transaction in mempool form when written back.",
            before_label: None,
            before,
            now,
            prs: vec![CardPr::credited(928, "txpipe with Pascal Grange")],
            provenance: "sample data".to_string(),
            section: Some("#merged-prs"),
            merged: true,
        }
    };

    vec![
        card1, card2, card3, card4, card5, card6, card7, card8, card9, card10, card11,
    ]
}

/// Builds the three open PR capability cards for "In review".
pub fn review_cards(
    counts: &Counts,
    txbuilder: &TxBuilderComparison,
    startup: &StartupChecks,
) -> Vec<CapabilityCard> {
    let card1 = CapabilityCard {
        number: 1,
        capability: "Map Dijkstra blocks, Leios certificates, guards and sub transactions onto UTxO RPC v1.",
        before_label: None,
        before: CardReading {
            value: "No v1 mapper".to_string(),
            note: Some("v1alpha and v1beta only".to_string()),
            tone: CardTone::Fail,
        },
        now: CardReading {
            value: format!(
                "{} of {} {}",
                fmt_num(counts.mapped),
                fmt_num(counts.blocks),
                if counts.blocks == 1 {
                    "block"
                } else {
                    "blocks"
                }
            ),
            note: Some("mapped onto v1".to_string()),
            tone: if counts.blocks > 0 && counts.mapped == counts.blocks {
                CardTone::Pass
            } else {
                CardTone::Wait
            },
        },
        prs: vec![CardPr::ours(835)],
        provenance: "not merged, live testnet".to_string(),
        section: Some("#in-review-v1"),
        merged: false,
    };

    let card2 = CapabilityCard {
        number: 2,
        capability: "Encode transaction redeemers as a CBOR map for protocol version 12.",
        before_label: None,
        before: CardReading {
            value: format!("{} only", txbuilder.list_form.encoding),
            note: Some("rejected in protocol version 12".to_string()),
            tone: CardTone::Fail,
        },
        now: CardReading {
            value: txbuilder.map_form.encoding.to_string(),
            note: Some("accepted, not submitted".to_string()),
            tone: CardTone::Pass,
        },
        prs: vec![CardPr::ours(937)],
        provenance: "not merged, sample data".to_string(),
        section: Some("#txbuilder"),
        merged: false,
    };

    let card3 = {
        let u = &startup.utxorpc_before_v1;
        let total = u.cases.len();
        let merged_note = if u.merged_panicked == total {
            format!("panics on all {total}")
        } else {
            format!("{} panicked", u.merged_panicked)
        };
        CapabilityCard {
            number: 3,
            capability: "Map Dijkstra proposals, guarding redeemers and parameters onto UTxO RPC v1alpha and v1beta.",
            before_label: Some("Merged"),
            before: CardReading {
                value: format!("{} of {} mapped", u.merged_mapped, total),
                note: Some(merged_note),
                tone: if u.merged_mapped == total {
                    CardTone::Pass
                } else {
                    CardTone::Fail
                },
            },
            now: CardReading {
                value: format!("{} of {} mapped", u.open_pr_mapped, total),
                note: Some("proposal, redeemer, parameters".to_string()),
                tone: if u.open_pr_mapped == total {
                    CardTone::Pass
                } else {
                    CardTone::Fail
                },
            },
            prs: vec![CardPr::ours(938)],
            provenance: "not merged, sample data".to_string(),
            section: Some("#in-review-v1alpha-v1beta"),
            merged: false,
        }
    };

    vec![card1, card2, card3]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chain::Chain;
    use crate::judge::tests::fixtures;
    use crate::leios::{BeforeLeiosProbe, EndorserBlockSummary};
    use crate::node::{
        BeforePParams, CostModelLength, MergedPParams, NodeSnapshot, PParamsComparison,
    };
    use crate::view::tests::short_sentence;

    fn sample_counts() -> Counts {
        let mut chain = Chain::default();
        for (block, _, _) in fixtures() {
            chain.forward(&block).unwrap();
        }
        chain.counts()
    }

    #[test]
    fn merged_cards_cover_all_eleven_capabilities_in_order() {
        let startup = crate::startup_checks::run();
        let cards = merged_cards(&NodeState::Disconnected, &LeiosState::default(), &startup);
        assert_eq!(cards.len(), 11);
        let nums: Vec<usize> = cards.iter().map(|c| c.number).collect();
        assert_eq!(nums, vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]);
        let prs: Vec<&[CardPr]> = cards.iter().map(|c| c.prs.as_slice()).collect();
        assert_eq!(
            prs,
            vec![
                &[CardPr::ours(911)][..],
                &[CardPr::ours(914)],
                &[CardPr::ours(875)],
                &[CardPr::ours(919), CardPr::ours(873)],
                &[CardPr::ours(920)],
                &[
                    CardPr::credited(921, "txpipe with Pascal Grange"),
                    CardPr::ours(876),
                    CardPr::ours(918),
                ],
                &[CardPr::ours(915), CardPr::txpipe(927)],
                &[CardPr::ours(924)],
                &[CardPr::ours(923)],
                &[CardPr::ours(922)],
                &[CardPr::credited(928, "txpipe with Pascal Grange")],
            ]
        );
        for card in &cards {
            assert!(card.merged);
            assert!(short_sentence(card.capability), "{}", card.capability);
            assert!(!card.provenance.is_empty());
            assert!(
                !card.provenance.contains("run at startup")
                    && !card.provenance.contains("recorded")
                    && card.provenance != "live",
                "card {} old provenance: {}",
                card.number,
                card.provenance
            );
            for note in [&card.before.note, &card.now.note].into_iter().flatten() {
                assert!(
                    !note.contains(crate::view::BASE_REVISION)
                        && !note.contains(crate::view::MERGED_REVISION),
                    "card {} note contains commit hash: {note}",
                    card.number
                );
            }
        }
        assert_eq!(cards[0].before.value, "0 of 50,652");
        assert_eq!(cards[0].now.value, "50,652 of 50,652");
        assert_eq!(cards[0].provenance, "full testnet chain, 2026-12-17");
        assert!(
            cards[0]
                .now
                .note
                .as_deref()
                .is_none_or(|n| !n.contains("waiting"))
        );
        assert!(
            cards[1]
                .before
                .note
                .as_deref()
                .is_none_or(|n| !n.contains("generated"))
        );
        assert!(
            cards[1]
                .now
                .note
                .as_deref()
                .is_none_or(|n| !n.contains("generated"))
        );
        assert_eq!(cards[1].provenance, "full testnet chain, 2026-12-10");
        assert_eq!(cards[2].before.value, "0 of 7");
        assert_eq!(cards[2].now.value, "7 of 7");
        assert_eq!(cards[2].provenance, "sample data");
        assert_eq!(cards[4].before.value, "0 of 2");
        assert_eq!(cards[4].now.value, "2 of 2");
        assert_eq!(cards[4].provenance, "sample data");
        assert!(
            !cards[6]
                .before
                .note
                .as_deref()
                .unwrap_or("")
                .contains("keys 7")
        );
        assert_eq!(cards[6].provenance, "full testnet chain, 2026-12-10");
        assert!(cards[7].capability.contains("shared parameter updates"));
        assert_eq!(cards[7].now.value, "2 of 2 mapped");
        assert!(cards[7].now.note.as_deref().unwrap_or("").contains("#938"));
        assert_eq!(cards[7].provenance, "sample data");
        assert_eq!(cards[8].before.value, "Up to Conway");
        assert_eq!(cards[8].now.value, "Dijkstra too");
        assert_eq!(cards[8].provenance, "sample data");
        assert_eq!(cards[9].now.value, "4 of 4 in order");
        assert_eq!(cards[9].provenance, "sample data");
        assert_eq!(cards[10].before.value, "Adds validity flag");
        assert_eq!(cards[10].now.value, "Bytes unchanged");
        assert_eq!(cards[10].provenance, "sample data");
    }

    #[test]
    fn live_node_and_leios_states_populate_cards_four_and_six() {
        let startup = crate::startup_checks::run();
        let node = NodeState::Connected(Box::new(NodeSnapshot {
            checked_at_ms: Some(1_000),
            era: Some(7),
            error: None,
            pparams: Some(PParamsComparison {
                merged: QueryOutcome::Ok {
                    value: MergedPParams {
                        protocol_version: "12.0".to_string(),
                        fields_decoded: 54,
                        values: Vec::new(),
                        cost_models: vec![CostModelLength {
                            language: "Plutus V4".to_string(),
                            length: 369,
                        }],
                    },
                },
                before: QueryOutcome::Ok {
                    value: BeforePParams {
                        protocol_version: Some("12.0".to_string()),
                        fields_decoded: 31,
                        named_cost_models: 3,
                        unknown_cost_models: 1,
                        cost_models: Vec::new(),
                        verbatim: String::new(),
                    },
                },
                before_summary: String::new(),
            }),
            utxo: None,
        }));
        let leios = LeiosState {
            peer_version: Some(16),
            latest: Some(EndorserBlockSummary {
                slot: 1_230_000,
                hash: "aa".repeat(32),
                body_bytes: 1_000,
                listed_txs: 42,
                fetched_txs: Some(42),
                decoded_txs: Some(42),
                fetched_at_ms: 1_000,
            }),
            error: None,
            before_probe: Some(BeforeLeiosProbe {
                headline: "No endorser block".to_string(),
                detail: "peer closed".to_string(),
                negotiated_version: Some(15),
            }),
            recent_txs: Default::default(),
        };
        let cards = merged_cards(&node, &leios, &startup);
        assert_eq!(cards[3].before.value, "31 of 54");
        assert_eq!(cards[3].before.note.as_deref(), Some("Plutus V4 unnamed"));
        assert_eq!(cards[3].now.value, "54 of 54");
        assert_eq!(cards[3].now.note.as_deref(), Some("Plutus V4 named"));
        assert_eq!(cards[3].provenance, "live testnet");
        assert_eq!(cards[5].before.value, "No endorser block");
        assert_eq!(
            cards[5].before.note.as_deref(),
            Some("offers version 15, Leios needs 16")
        );
        assert_eq!(cards[5].now.value, "42 of 42 txs");
        assert_eq!(cards[5].provenance, "live testnet");
    }

    #[test]
    fn review_cards_cover_all_three_open_prs_marked_not_merged() {
        let counts = sample_counts();
        let startup = crate::startup_checks::run();
        let txbuilder = crate::txbuilder::build_comparison();
        let cards = review_cards(&counts, &txbuilder, &startup);
        assert_eq!(cards.len(), 3);
        let prs: Vec<&[CardPr]> = cards.iter().map(|c| c.prs.as_slice()).collect();
        assert_eq!(
            prs,
            vec![
                &[CardPr::ours(835)][..],
                &[CardPr::ours(937)],
                &[CardPr::ours(938)],
            ]
        );
        for card in &cards {
            assert!(!card.merged);
            assert!(
                card.provenance.contains("not merged"),
                "{}",
                card.provenance
            );
            assert!(short_sentence(card.capability), "{}", card.capability);
            assert!(
                !card.provenance.contains("run at startup")
                    && card.provenance != "not merged, live",
                "review card {} old provenance: {}",
                card.number,
                card.provenance
            );
            for note in [&card.before.note, &card.now.note].into_iter().flatten() {
                assert!(
                    !note.contains(crate::view::BASE_REVISION)
                        && !note.contains(crate::view::MERGED_REVISION),
                    "review card {} note contains commit hash: {note}",
                    card.number
                );
            }
        }
        assert!(cards[0].capability.contains("UTxO RPC v1"));
        assert!(cards[2].capability.contains("UTxO RPC v1alpha and v1beta"));
        assert_eq!(cards[0].provenance, "not merged, live testnet");
        assert_eq!(cards[1].provenance, "not merged, sample data");
        assert_eq!(cards[2].provenance, "not merged, sample data");
        assert_eq!(cards[0].now.value, "3 of 3 blocks");
        assert_eq!(cards[1].before.value, "CBOR list only");
        assert_eq!(cards[1].now.value, "CBOR map");
        assert_eq!(cards[2].before_label, Some("Merged"));
        assert_eq!(cards[2].before.value, "0 of 3 mapped");
        assert_eq!(cards[2].now.value, "3 of 3 mapped");
    }

    #[test]
    fn every_card_section_link_targets_an_element_on_the_page() {
        let page = include_str!("../page/index.html");
        let counts = sample_counts();
        let startup = crate::startup_checks::run();
        let txbuilder = crate::txbuilder::build_comparison();
        let all = merged_cards(&NodeState::Disconnected, &LeiosState::default(), &startup)
            .into_iter()
            .chain(review_cards(&counts, &txbuilder, &startup));
        for card in all {
            if let Some(section) = card.section {
                let id = section.strip_prefix('#').expect("anchor starts with #");
                assert!(
                    page.contains(&format!("id=\"{id}\"")),
                    "missing id=\"{id}\" for card {}",
                    card.capability
                );
            }
        }
    }
}
