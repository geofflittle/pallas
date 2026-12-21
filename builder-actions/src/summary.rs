//! The lines the check prints.

use crate::outcome::Outcome;

/// An action a transaction builder performs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Action {
    pub name: &'static str,
    pub package: &'static str,
}

pub const ACTIONS: [Action; 6] = [
    Action {
        name: "follow the chain",
        package: "follow-chain",
    },
    Action {
        name: "read blocks and transactions",
        package: "read-transactions",
    },
    Action {
        name: "query protocol parameters",
        package: "query-parameters",
    },
    Action {
        name: "query UTxO",
        package: "query-utxo",
    },
    Action {
        name: "build and submit a transaction",
        package: "submit-transaction",
    },
    Action {
        name: "cost a script",
        package: "cost-script",
    },
];

/// The outcomes of every action on one tree, in the order of [`ACTIONS`].
pub struct TreeOutcomes {
    pub tree: String,
    pub outcomes: [Outcome; ACTIONS.len()],
}

impl TreeOutcomes {
    /// The outcomes of a tree on which `reason` stopped every action.
    pub fn not_checked(tree: &str, reason: &str) -> Self {
        Self {
            tree: tree.to_string(),
            outcomes: std::array::from_fn(|_| Outcome::SetupFailure {
                reason: reason.to_string(),
            }),
        }
    }
}

/// One line per action per tree, then what is not checked, then the count of
/// actions with a result on both trees.
pub fn lines(trees: &[TreeOutcomes; 2]) -> Vec<String> {
    let mut lines = vec![];

    for tree in trees {
        for (action, outcome) in ACTIONS.iter().zip(&tree.outcomes) {
            let result = match outcome {
                Outcome::Pass { checked } => format!("PASS: {}", checked.join(", ")),
                Outcome::Gap { reason } => format!("FAIL: {reason}"),
                Outcome::SetupFailure { reason } => format!("NOT CHECKED: {reason}"),
            };
            let result = result.split_whitespace().collect::<Vec<_>>().join(" ");
            lines.push(format!("{}: {}: {result}", tree.tree, action.name));
        }
    }

    lines.push("not checked: the crossing from protocol 11 to 12".to_string());
    lines.push(format!(
        "day one actions: {} of {} checked on {} trees",
        checked(trees),
        ACTIONS.len(),
        trees.len()
    ));
    lines
}

/// Whether every action has a result on both trees.
pub fn complete(trees: &[TreeOutcomes; 2]) -> bool {
    checked(trees) == ACTIONS.len()
}

fn checked(trees: &[TreeOutcomes; 2]) -> usize {
    (0..ACTIONS.len())
        .filter(|&action| {
            trees
                .iter()
                .all(|tree| !matches!(tree.outcomes[action], Outcome::SetupFailure { .. }))
        })
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn passed(tree: &str) -> TreeOutcomes {
        TreeOutcomes {
            tree: tree.into(),
            outcomes: std::array::from_fn(|_| Outcome::Pass {
                checked: vec!["the tip".into()],
            }),
        }
    }

    fn last_line_counts(trees: &[TreeOutcomes; 2], count: usize) -> bool {
        let words = ["day", "one", "actions:", &count.to_string(), "of"].join(" ");

        lines(trees)
            .last()
            .is_some_and(|line| line.starts_with(&words))
    }

    #[test]
    fn a_gap_is_a_result() {
        let mut trees = [passed("a"), passed("b")];
        trees[0].outcomes[5] = Outcome::Gap {
            reason: "no answer".into(),
        };

        assert!(last_line_counts(&trees, 6));
        assert!(complete(&trees));
        assert!(lines(&trees).contains(&"a: cost a script: FAIL: no answer".to_string()));
    }

    #[test]
    fn an_action_not_checked_on_one_tree_is_not_counted() {
        let mut trees = [passed("a"), passed("b")];
        trees[1].outcomes[2] = Outcome::SetupFailure {
            reason: "the node stopped".into(),
        };

        assert!(last_line_counts(&trees, 5));
        assert!(!complete(&trees));
    }

    #[test]
    fn a_reason_of_several_lines_prints_on_one() {
        let trees = [
            TreeOutcomes::not_checked("a", "first\n  second"),
            passed("b"),
        ];

        assert!(lines(&trees).iter().all(|line| !line.contains('\n')));
        assert_eq!(lines(&trees).len(), 14);
    }
}
