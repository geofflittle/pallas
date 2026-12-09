//! Serves the page, a JSON snapshot of its view and a stream of the view on every change.

use std::convert::Infallible;

use axum::Router;
use axum::extract::State;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{Html, Json};
use axum::routing::get;
use tokio::sync::watch;
use tokio_stream::{Stream, StreamExt, wrappers::WatchStream};

use crate::follow::Shared;
use crate::view::{View, view};

/// The page, one HTML file that reads the stream.
const PAGE: &str = include_str!("../page/index.html");

/// What every request reads: the followed chain, its change signal and the relay it follows.
#[derive(Clone)]
pub struct Served {
    pub shared: Shared,
    pub changed: watch::Receiver<()>,
    pub relay: String,
}

/// The routes of the page, its snapshot and its stream.
pub fn router(served: Served) -> Router {
    Router::new()
        .route("/", get(|| async { Html(PAGE) }))
        .route("/state", get(state))
        .route("/events", get(events))
        .with_state(served)
}

/// The view of the followed chain now.
fn current(served: &Served) -> View {
    view(&served.shared.lock().unwrap(), &served.relay)
}

async fn state(State(served): State<Served>) -> Json<View> {
    Json(current(&served))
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
