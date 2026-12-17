//! Follows the Musashi chain from IOG's relay, judges each block with pallas and serves the results on a local page.
//!
//! Usage: chain-judge [<relay host:port> [<network magic> [<listen address>]]] [--node-socket <path>]

use std::env;
use std::sync::{Arc, Mutex};

use chain_judge::follow::{Followed, follow};
use chain_judge::leios::{LeiosState, follow_leios};
use chain_judge::node::{NodeState, parse_args, poll_node};
use chain_judge::serve::{Served, router};
use chain_judge::startup_checks;
use chain_judge::txbuilder::build_comparison;
use tokio::sync::watch;

#[tokio::main]
async fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let config = parse_args(&args).unwrap_or_else(|e| {
        eprintln!("argument error: {e}");
        std::process::exit(2);
    });

    let startup = Arc::new(startup_checks::run());
    let txbuilder = Arc::new(build_comparison());
    let shared = Arc::new(Mutex::new(Followed::default()));
    let node_state = match &config.node_socket {
        Some(_) => NodeState::configured(),
        None => NodeState::Disconnected,
    };
    let node = Arc::new(Mutex::new(node_state));
    let leios = Arc::new(Mutex::new(LeiosState::default()));
    let (changed, receiver) = watch::channel(());
    tokio::spawn(follow(
        config.relay.clone(),
        config.magic,
        config.from_origin,
        shared.clone(),
        changed.clone(),
    ));
    tokio::spawn(follow_leios(
        config.relay.clone(),
        config.magic,
        leios.clone(),
        changed.clone(),
    ));
    if let Some(socket) = config.node_socket.clone() {
        tokio::spawn(poll_node(
            socket,
            config.magic,
            shared.clone(),
            leios.clone(),
            node.clone(),
            changed,
        ));
    }

    let listener = tokio::net::TcpListener::bind(&config.listen)
        .await
        .expect("bind the listen address");
    eprintln!(
        "SERVING http://{}/ following {}",
        config.listen, config.relay
    );
    axum::serve(
        listener,
        router(Served {
            shared,
            node,
            leios,
            startup,
            txbuilder,
            changed: receiver,
            relay: config.relay,
        }),
    )
    .await
    .expect("serve");
}
