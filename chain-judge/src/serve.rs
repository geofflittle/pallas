//! Serves the page, a JSON snapshot of its view and a stream of the view on every change.

use std::convert::Infallible;
use std::sync::Arc;

use axum::Router;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{Html, Json};
use axum::routing::get;
use tokio::sync::watch;
use tokio_stream::{Stream, StreamExt, wrappers::WatchStream};

use crate::chain::Chain;
use crate::detail::{Detail, detail};
use crate::follow::Shared;
use crate::generated::{GENERATED, Generated};
use crate::judge::Judgement;
use crate::leios::SharedLeios;
use crate::node::SharedNode;
use crate::startup_checks::StartupChecks;
use crate::txbuilder::TxBuilderComparison;
use crate::view::{View, view};

/// The page, one HTML file that reads the stream.
const PAGE: &str = include_str!("../page/index.html");

/// What every request reads: the followed chain, node queries, Leios state, txbuilder sample, change signal and relay address.
#[derive(Clone)]
pub struct Served {
    pub shared: Shared,
    pub node: SharedNode,
    pub leios: SharedLeios,
    pub startup: Arc<StartupChecks>,
    pub txbuilder: Arc<TxBuilderComparison>,
    pub changed: watch::Receiver<()>,
    pub relay: String,
}

/// The routes of the page, its snapshot and its stream.
pub fn router(served: Served) -> Router {
    Router::new()
        .route("/", get(|| async { Html(PAGE) }))
        .route("/state", get(state))
        .route("/events", get(events))
        .route("/block/{name}", get(block))
        .route("/generated", get(generated))
        .with_state(served)
}

/// The view of the followed chain now.
fn current(served: &Served) -> View {
    let followed = served.shared.lock().unwrap();
    let node = served.node.lock().unwrap().clone();
    let leios = served.leios.lock().unwrap().clone();
    view(
        &followed,
        node,
        leios,
        (*served.startup).clone(),
        (*served.txbuilder).clone(),
        &served.relay,
    )
}

async fn state(State(served): State<Served>) -> Json<View> {
    Json(current(&served))
}

/// The index, judgement and bytes of the block a path names, by its index or as `latest-certifying`, while its bytes are kept.
fn named_block(chain: &Chain, name: &str) -> Option<(usize, Judgement, Vec<u8>)> {
    let index = match name {
        "latest-certifying" => chain.latest_certifying()?,
        _ => name.parse().ok()?,
    };
    let (judgement, bytes) = chain.block(index)?;
    Some((index, judgement.clone(), bytes.to_vec()))
}

async fn block(
    State(served): State<Served>,
    Path(name): Path<String>,
) -> Result<Json<Detail>, (StatusCode, String)> {
    let named = named_block(&served.shared.lock().unwrap().chain, &name);
    let (index, judgement, bytes) = named.ok_or((
        StatusCode::NOT_FOUND,
        format!("block {name} is not among the blocks whose bytes the page keeps"),
    ))?;
    Ok(Json(detail(index, &judgement, &bytes)))
}

async fn generated() -> Json<&'static Generated> {
    Json(&GENERATED)
}

async fn events(
    State(served): State<Served>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let stream = WatchStream::new(served.changed.clone()).map(move |()| {
        Ok(Event::default()
            .json_data(current(&served))
            .unwrap_or_else(|e| Event::default().event("error").data(e.to_string())))
    });
    Sse::new(stream).keep_alive(KeepAlive::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::judge::tests::fixtures;

    fn followed(keep: usize) -> Chain {
        let mut chain = Chain::keeping(keep);
        for (block, _, _) in fixtures() {
            chain.forward(&block).unwrap();
        }
        chain
    }

    #[test]
    fn a_kept_index_names_its_block() {
        let (index, judgement, bytes) = named_block(&followed(3), "2").unwrap();
        assert_eq!(index, 2);
        assert_eq!(bytes, fixtures().remove(2).0);
        assert_eq!(judgement, judge_of(&bytes));
    }

    #[test]
    fn latest_certifying_names_the_certifying_block() {
        let (index, judgement, _) = named_block(&followed(1), "latest-certifying").unwrap();
        assert_eq!(index, 1);
        assert_eq!(judgement.leios_certificate, Some(true));
    }

    #[test]
    fn an_index_whose_bytes_are_gone_or_a_word_that_is_no_index_names_nothing() {
        assert!(named_block(&followed(1), "0").is_none());
        assert!(named_block(&followed(3), "newest").is_none());
        assert!(named_block(&Chain::default(), "latest-certifying").is_none());
    }

    fn judge_of(bytes: &[u8]) -> Judgement {
        crate::judge::judge(bytes, None).unwrap()
    }
}
