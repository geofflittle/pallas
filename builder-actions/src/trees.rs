//! The two pallas trees under a commit of the fork.

use std::collections::HashSet;

/// A commit and its parents, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    pub id: String,
    pub parents: Vec<String>,
}

/// The commits the check builds against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trees {
    /// The merge of txpipe `main` into txpipe `dijkstra`.
    pub upstream: String,
    /// The upstream merge with every open pull request of the fork merged.
    pub with_open_pull_requests: String,
}

/// Reads the output of `git rev-list --parents`.
pub fn parse_commits(rev_list: &str) -> Vec<Commit> {
    rev_list
        .lines()
        .filter_map(|line| {
            let mut ids = line.split_whitespace().map(str::to_string);
            Some(Commit {
                id: ids.next()?,
                parents: ids.collect(),
            })
        })
        .collect()
}

/// Finds both trees on the first parent chain `chain`, newest commit first.
///
/// `main` and `dijkstra` hold every commit of the txpipe branches of those
/// names.
pub fn find(
    chain: &[Commit],
    main: &HashSet<String>,
    dijkstra: &HashSet<String>,
) -> Result<Trees, String> {
    let mut merges = chain.iter().filter(|commit| commit.parents.len() > 1);
    let with_open_pull_requests = merges
        .clone()
        .next()
        .ok_or("the first parent chain holds no merge")?;
    let upstream = merges
        .find(|merge| {
            matches!(&merge.parents[..], [first, second]
                if main.contains(second) && dijkstra.contains(first) && !main.contains(first))
        })
        .ok_or("the first parent chain holds no merge of main into dijkstra")?;

    Ok(Trees {
        upstream: upstream.id.clone(),
        with_open_pull_requests: with_open_pull_requests.id.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const REV_LIST: &str = "\
fork2 fork1
fork1 open2
open2 open1 pull2
open1 base pull1
base dijkstra2 main2
dijkstra2 dijkstra1
dijkstra1 main1
main1
";

    fn set(ids: &[&str]) -> HashSet<String> {
        ids.iter().map(|id| id.to_string()).collect()
    }

    fn main() -> HashSet<String> {
        set(&["main1", "main2"])
    }

    fn dijkstra() -> HashSet<String> {
        set(&["dijkstra2", "dijkstra1", "main1"])
    }

    #[test]
    fn both_trees_are_found_below_the_fork_commits() {
        assert_eq!(
            find(&parse_commits(REV_LIST), &main(), &dijkstra()),
            Ok(Trees {
                upstream: "base".into(),
                with_open_pull_requests: "open2".into(),
            })
        );
    }

    #[test]
    fn a_chain_with_no_merge_has_no_trees() {
        let chain = parse_commits("fork2 fork1\nfork1 main1\nmain1\n");

        assert!(find(&chain, &main(), &dijkstra()).is_err());
    }

    #[test]
    fn a_merge_whose_second_parent_is_not_on_main_is_not_the_upstream_tree() {
        assert!(find(&parse_commits(REV_LIST), &set(&["main1"]), &dijkstra()).is_err());
    }

    #[test]
    fn a_merge_whose_first_parent_is_not_on_dijkstra_is_not_the_upstream_tree() {
        assert!(find(&parse_commits(REV_LIST), &main(), &set(&["main1"])).is_err());
    }
}
