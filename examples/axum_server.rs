//! A tiny Axum API that honours RFC 7240 preferences.
//!
//! ```sh
//! cargo run --example axum_server --features axum
//! curl -i -X PATCH localhost:3000/items/7 -H 'Prefer: return=minimal'
//! curl -i -X PATCH localhost:3000/items/7 -H 'Prefer: return=representation'
//! curl -i -X PATCH localhost:3000/items/7 -H 'Prefer: respond-async, wait=0'
//! curl -i -X PATCH localhost:3000/items/7 -H 'Prefer: handling=strict' -d 'bogus'
//! ```

use axum::Router;
use axum::extract::Path;
use axum::http::StatusCode;
use axum::http::header::{CONTENT_TYPE, LOCATION};
use axum::response::{IntoResponse, Response};
use axum::routing::patch;
use httpprefer::{Applied, Handling, PreferLayer, Preferences, Return};

async fn update(
    Path(id): Path<u32>,
    prefs: Preferences,
    applied: Applied,
    body: String,
) -> Response {
    // handling=strict: refuse input we do not understand instead of ignoring it.
    if !body.is_empty() && !body.starts_with('{') {
        if prefs.handling() == Some(Handling::Strict) {
            applied.apply(Handling::Strict);
            return (StatusCode::BAD_REQUEST, "body must be a JSON object\n").into_response();
        }
        applied.apply(Handling::Lenient);
    }

    // respond-async: accept now, finish later.
    if prefs.respond_async() {
        applied.apply("respond-async");
        return (StatusCode::ACCEPTED, [(LOCATION, format!("/jobs/{id}"))]).into_response();
    }

    match prefs.return_kind() {
        Some(Return::Minimal) => {
            applied.apply(Return::Minimal);
            StatusCode::NO_CONTENT.into_response()
        }
        other => {
            if other == Some(Return::Representation) {
                applied.apply(Return::Representation);
            }
            let json = format!("{{\"id\":{id},\"name\":\"item {id}\",\"updated\":true}}\n");
            ([(CONTENT_TYPE, "application/json")], json).into_response()
        }
    }
}

#[tokio::main]
async fn main() {
    let app = Router::new()
        .route("/items/{id}", patch(update))
        .layer(PreferLayer::new());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:3000")
        .await
        .unwrap();
    println!("listening on http://{}", listener.local_addr().unwrap());
    axum::serve(listener, app).await.unwrap();
}
