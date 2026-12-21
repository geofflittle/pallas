//! Checks the actions of a transaction builder on both pallas trees under the
//! checked out commit.
//!
//! Arguments: the directory of the cardano-node programs and an empty work
//! directory.

use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use builder_actions::build;
use builder_actions::chain::Chain;
use builder_actions::outcome::{Blame, Outcome, Stop};
use builder_actions::summary::{self, ACTIONS, Action, TreeOutcomes};
use builder_actions::trees::{self, Trees};

const UPSTREAM_URL: &str = "https://github.com/txpipe/pallas.git";
const TREE_NAMES: [&str; 2] = ["upstream", "upstream with open pull requests"];

const START_LIMIT: Duration = Duration::from_secs(300);
const ACTION_LIMIT: Duration = Duration::from_secs(600);
const STOP_LIMIT: Duration = Duration::from_secs(30);

fn main() -> ExitCode {
    let arguments: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let [programs, work] = &arguments[..] else {
        eprintln!("expected the directory of the cardano-node programs and a work directory");
        return ExitCode::FAILURE;
    };

    let (mut lines, outcomes) = match find_trees() {
        Ok(Trees {
            upstream,
            with_open_pull_requests,
        }) => {
            let commits = [upstream, with_open_pull_requests];
            let lines =
                [0, 1].map(|tree| format!("{}: commit {}", TREE_NAMES[tree], commits[tree]));
            let outcomes = [0, 1].map(|tree| {
                check_tree(TREE_NAMES[tree], &commits[tree], programs, work)
                    .unwrap_or_else(|error| TreeOutcomes::not_checked(TREE_NAMES[tree], &error))
            });
            (lines.to_vec(), outcomes)
        }
        Err(error) => (
            vec![],
            TREE_NAMES.map(|name| {
                TreeOutcomes::not_checked(name, &format!("finding the trees failed: {error}"))
            }),
        ),
    };
    lines.extend(summary::lines(&outcomes));

    let printed = print(&lines);
    if let Err(error) = &printed {
        eprintln!("writing the summary failed: {error}");
    }

    if printed.is_ok() && summary::complete(&outcomes) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Prints the lines to the log and to the summary of the GitHub job.
fn print(lines: &[String]) -> io::Result<()> {
    for line in lines {
        println!("{line}");
    }

    if let Some(path) = std::env::var_os("GITHUB_STEP_SUMMARY") {
        let mut file = OpenOptions::new().create(true).append(true).open(path)?;
        for line in lines {
            writeln!(file, "- {line}")?;
        }
    }

    Ok(())
}

fn find_trees() -> Result<Trees, String> {
    run(Command::new("git").args([
        "fetch",
        "--no-tags",
        UPSTREAM_URL,
        "+refs/heads/main:refs/remotes/upstream/main",
        "+refs/heads/dijkstra:refs/remotes/upstream/dijkstra",
    ]))?;

    let commits = |arguments: &[&str]| {
        run(Command::new("git").arg("rev-list").args(arguments))
            .map(|output| trees::parse_commits(&output))
    };
    let ids = |branch: &str| -> Result<HashSet<String>, String> {
        let commits = commits(&[branch])?;
        Ok(commits.into_iter().map(|commit| commit.id).collect())
    };

    trees::find(
        &commits(&["--first-parent", "--parents", "HEAD"])?,
        &ids("refs/remotes/upstream/main")?,
        &ids("refs/remotes/upstream/dijkstra")?,
    )
}

/// Builds the action programs against `commit` and runs them on a new chain.
fn check_tree(
    name: &str,
    commit: &str,
    programs: &Path,
    work: &Path,
) -> Result<TreeOutcomes, String> {
    let directory = work.join(commit);
    fs::create_dir_all(&directory).map_err(|error| format!("creating a directory: {error}"))?;
    let tree = directory.join("pallas");
    let head = run(Command::new("git").args(["rev-parse", "HEAD"]))?;

    run(Command::new("git")
        .args(["worktree", "add", "--detach"])
        .arg(&tree)
        .arg(commit))?;
    run(Command::new("git").arg("-C").arg(&tree).args([
        "checkout",
        head.trim(),
        "--",
        "builder-actions",
    ]))?;

    let source = tree.join("builder-actions");
    let builds = ACTIONS.map(|action| build_action(&action, &source));
    let chain = LocalChain::start(programs, &directory)?;

    Ok(TreeOutcomes {
        tree: name.to_string(),
        outcomes: std::array::from_fn(|index| {
            let outcome = match &builds[index] {
                Ok(program) => run_action(&ACTIONS[index], program, &chain, &directory),
                Err(stop) => Err(stop.clone()),
            };
            outcome.unwrap_or_else(|stop| Outcome::from(Err(stop)))
        }),
    })
}

fn build_action(action: &Action, source: &Path) -> Result<PathBuf, Stop> {
    let output = Command::new("cargo")
        .args(["build", "--message-format=json-render-diagnostics"])
        .args(["--package", action.package])
        .current_dir(source)
        .stderr(Stdio::inherit())
        .output()
        .or_setup("starting cargo")?;

    build::program(action.package, &String::from_utf8_lossy(&output.stdout))
}

fn run_action(
    action: &Action,
    program: &Path,
    chain: &LocalChain,
    directory: &Path,
) -> Result<Outcome, Stop> {
    let outcome_file = directory.join(format!("{}.json", action.package));
    let mut child = Command::new(program)
        .arg(&chain.directory)
        .arg(&chain.cli)
        .arg(&outcome_file)
        .spawn()
        .or_setup("starting the action")?;

    if !ended_within(&mut child, ACTION_LIMIT) {
        let stopped = child.kill().and_then(|()| child.wait());
        return Err(Stop::Setup(format!(
            "the action ran for {} s and was stopped: {stopped:?}",
            ACTION_LIMIT.as_secs()
        )));
    }

    let outcome = fs::read(&outcome_file).or_setup("reading the outcome of the action")?;
    serde_json::from_slice(&outcome).or_setup("parsing the outcome of the action")
}

/// A chain of cardano-testnet, which stops when this value is dropped.
struct LocalChain {
    testnet: Child,
    directory: PathBuf,
    cli: PathBuf,
}

impl LocalChain {
    fn start(programs: &Path, directory: &Path) -> Result<Self, String> {
        let log = directory.join("cardano-testnet.log");
        let output = File::create(&log).map_err(|error| format!("creating a log: {error}"))?;
        let errors = output
            .try_clone()
            .map_err(|error| format!("creating a log: {error}"))?;
        let cli = programs.join("cardano-cli");
        let chain = directory.join("chain");

        let testnet = Command::new(programs.join("cardano-testnet"))
            .args(["cardano", "--output-dir"])
            .arg(&chain)
            .env("CARDANO_CLI", &cli)
            .env("CARDANO_NODE", programs.join("cardano-node"))
            .stdin(Stdio::null())
            .stdout(output)
            .stderr(errors)
            .spawn()
            .map_err(|error| format!("starting cardano-testnet failed: {error}"))?;
        let mut local = Self {
            testnet,
            directory: chain,
            cli,
        };

        let start = Instant::now();
        loop {
            let state = Chain::open(&local.directory, &local.cli, &directory.join("start.files"))
                .and_then(|chain| chain.check_protocol_12());

            match state {
                Ok(()) => return Ok(local),
                Err(stop) if start.elapsed() > START_LIMIT => {
                    return Err(format!("the local chain did not start: {stop:?}"));
                }
                Err(_) => {}
            }
            if let Ok(Some(status)) = local.testnet.try_wait() {
                let log = fs::read_to_string(&log).unwrap_or_default();
                return Err(format!("cardano-testnet ended with {status}: {log}"));
            }

            sleep(Duration::from_secs(1));
        }
    }
}

impl Drop for LocalChain {
    fn drop(&mut self) {
        let interrupted = Command::new("kill")
            .args(["-INT", &self.testnet.id().to_string()])
            .status();

        if !(interrupted.is_ok_and(|status| status.success())
            && ended_within(&mut self.testnet, STOP_LIMIT))
        {
            let stopped = self.testnet.kill().and_then(|()| self.testnet.wait());
            eprintln!("cardano-testnet did not stop on an interrupt: {stopped:?}");
        }
    }
}

fn ended_within(child: &mut Child, limit: Duration) -> bool {
    let start = Instant::now();

    while start.elapsed() < limit {
        if matches!(child.try_wait(), Ok(Some(_))) {
            return true;
        }
        sleep(Duration::from_millis(200));
    }

    false
}

/// Runs a command and returns what it printed.
fn run(command: &mut Command) -> Result<String, String> {
    let output = command
        .output()
        .map_err(|error| format!("starting {command:?} failed: {error}"))?;

    if output.status.success() {
        String::from_utf8(output.stdout).map_err(|error| format!("{command:?}: {error}"))
    } else {
        Err(format!(
            "{command:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ))
    }
}
