#![cfg(feature = "axum")]

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::routing::{get, patch};
use http_body_util::BodyExt;
use httpprefer::{Applied, Handling, PreferLayer, Preferences, Return};
use tower::ServiceExt;

async fn update(prefs: Preferences, applied: Applied) -> (StatusCode, String) {
    if prefs.respond_async() {
        applied.apply("respond-async");
        return (StatusCode::ACCEPTED, String::new());
    }
    match prefs.return_kind() {
        Some(Return::Minimal) => {
            applied.apply(Return::Minimal);
            (StatusCode::NO_CONTENT, String::new())
        }
        Some(Return::Representation) => {
            applied.apply(Return::Representation);
            (StatusCode::OK, "{\"id\":1}".into())
        }
        None => (StatusCode::OK, "{\"id\":1}".into()),
    }
}

async fn describe(prefs: Preferences, applied: Option<Applied>) -> String {
    format!("{prefs} | layer={}", applied.is_some())
}

async fn needs_applied(applied: Applied) -> &'static str {
    applied.apply(Handling::Lenient);
    "ok"
}

fn app() -> Router {
    Router::new()
        .route("/items", patch(update))
        .route("/describe", get(describe))
        .layer(PreferLayer::new())
}

async fn send(
    router: Router,
    method: &str,
    uri: &str,
    prefer: Option<&str>,
) -> (StatusCode, http::HeaderMap, String) {
    let mut b = Request::builder().method(method).uri(uri);
    if let Some(p) = prefer {
        b = b.header("prefer", p);
    }
    let res = router
        .oneshot(b.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let body = res.into_body().collect().await.unwrap().to_bytes();
    (status, headers, String::from_utf8(body.to_vec()).unwrap())
}

#[tokio::test]
async fn return_minimal() {
    let (s, h, b) = send(app(), "PATCH", "/items", Some("return=minimal")).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert_eq!(b, "");
    assert_eq!(h["preference-applied"], "return=minimal");
    assert_eq!(h["vary"], "Prefer");
}

#[tokio::test]
async fn return_representation() {
    let (s, h, b) = send(app(), "PATCH", "/items", Some("return=representation")).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(b, "{\"id\":1}");
    assert_eq!(h["preference-applied"], "return=representation");
}

#[tokio::test]
async fn respond_async() {
    let (s, h, _) = send(app(), "PATCH", "/items", Some("respond-async, wait=5")).await;
    assert_eq!(s, StatusCode::ACCEPTED);
    assert_eq!(h["preference-applied"], "respond-async");
}

#[tokio::test]
async fn no_preferences() {
    let (s, h, _) = send(app(), "PATCH", "/items", None).await;
    assert_eq!(s, StatusCode::OK);
    assert!(h.get("preference-applied").is_none());
    assert!(h.get("vary").is_none());
}

#[tokio::test]
async fn preferences_extractor_without_layer() {
    let router = Router::new().route("/describe", get(describe));
    let (s, _, b) = send(router, "GET", "/describe", Some("Wait=3, foo=\"a b\"")).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(b, "wait=3, foo=\"a b\" | layer=false");
}

#[tokio::test]
async fn preferences_extractor_with_layer() {
    let (_, _, b) = send(app(), "GET", "/describe", Some("handling=strict")).await;
    assert_eq!(b, "handling=strict | layer=true");
}

#[tokio::test]
async fn applied_without_layer_is_500() {
    let router = Router::new().route("/x", get(needs_applied));
    let (s, _, b) = send(router, "GET", "/x", None).await;
    assert_eq!(s, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(b.contains("PreferLayer"));
}

#[tokio::test]
async fn applied_with_layer() {
    let router = Router::new()
        .route("/x", get(needs_applied))
        .layer(PreferLayer::new());
    let (s, h, _) = send(router, "GET", "/x", None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(h["preference-applied"], "handling=lenient");
}
