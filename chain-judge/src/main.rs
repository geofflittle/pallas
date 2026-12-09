//! Follows the Musashi chain from IOG's relay, judges each block with pallas and serves the results on a local page.
//!
//! Usage: chain-judge [<relay host:port> [<network magic> [<listen address>]]]

use std::env;
use std::sync::{Arc, Mutex};

use chain_judge::follow::{Followed, follow};
use chain_judge::serve::{Served, router};
use tokio::sync::watch;

#[tokio::main]
async fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let relay = args
        .first()
        .cloned()
        .unwrap_or_else(|| "leios-node.play.dev.cardano.org:3001".to_string());
    let magic: u64 = args
        .get(1)
        .map(|m| m.parse().expect("network magic is a number"))
        .unwrap_or(164);
    let listen = args
        .get(2)
        .cloned()
        .unwrap_or_else(|| "127.0.0.1:8164".to_string());

    let shared = Arc::new(Mutex::new(Followed::default()));
    let (changed, receiver) = watch::channel(());
    tokio::spawn(follow(relay.clone(), magic, shared.clone(), changed));

    let listener = tokio::net::TcpListener::bind(&listen)
        .await
        .expect("bind the listen address");
    eprintln!("SERVING http://{listen}/ following {relay}");
    axum::serve(
        listener,
        router(Served {
            shared,
            changed: receiver,
            relay,
        }),
    )
    .await
    .expect("serve");
}
