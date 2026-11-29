#![cfg(feature = "tower")]

use std::convert::Infallible;

use http::header::VARY;
use http::{Request, Response, StatusCode};
use httpprefer::{Applied, PREFERENCE_APPLIED, PreferLayer, Preferences, Return};
use tower::{Layer, ServiceExt, service_fn};

async fn handler(req: Request<()>) -> Result<Response<String>, Infallible> {
    let prefs = req
        .extensions()
        .get::<Preferences>()
        .expect("prefs")
        .clone();
    let applied = req.extensions().get::<Applied>().expect("applied").clone();
    let mut res = Response::new(String::from("full"));
    if prefs.return_kind() == Some(Return::Minimal) {
        applied.apply(Return::Minimal);
        *res.status_mut() = StatusCode::NO_CONTENT;
        res.body_mut().clear();
    }
    if prefs.contains("x-manual") {
        res.headers_mut()
            .insert(PREFERENCE_APPLIED, "x-manual".parse().unwrap());
    }
    if prefs.contains("x-bad") {
        applied.apply(httpprefer::Preference::new("x-bad").with_value("a\u{7}b"));
    }
    Ok(res)
}

async fn call(layer: PreferLayer, prefer: &[&str], vary: Option<&str>) -> Response<String> {
    let svc = layer.layer(service_fn(move |req| {
        let vary = vary.map(str::to_owned);
        async move {
            let mut res = handler(req).await?;
            if let Some(v) = vary {
                res.headers_mut().insert(VARY, v.parse().unwrap());
            }
            Ok::<_, Infallible>(res)
        }
    }));
    let mut b = Request::builder();
    for p in prefer {
        b = b.header("prefer", *p);
    }
    svc.oneshot(b.body(()).unwrap()).await.unwrap()
}

#[tokio::test]
async fn applies_and_varies() {
    let res = call(PreferLayer::new(), &["return=minimal"], None).await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert_eq!(res.headers()[PREFERENCE_APPLIED], "return=minimal");
    assert_eq!(res.headers()[VARY], "Prefer");
}

#[tokio::test]
async fn nothing_applied_means_no_headers() {
    let res = call(PreferLayer::new(), &["return=representation, foo"], None).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert!(res.headers().get(PREFERENCE_APPLIED).is_none());
    assert!(res.headers().get(VARY).is_none());
}

#[tokio::test]
async fn no_prefer_header() {
    let res = call(PreferLayer::new(), &[], None).await;
    assert_eq!(res.body(), "full");
    assert!(res.headers().is_empty());
}

#[tokio::test]
async fn multiple_prefer_headers_first_wins() {
    let res = call(
        PreferLayer::new(),
        &["return=minimal", "return=representation"],
        None,
    )
    .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn vary_can_be_disabled() {
    let res = call(PreferLayer::new().vary(false), &["return=minimal"], None).await;
    assert_eq!(res.headers()[PREFERENCE_APPLIED], "return=minimal");
    assert!(res.headers().get(VARY).is_none());
}

#[tokio::test]
async fn existing_vary_is_extended_not_replaced() {
    let res = call(PreferLayer::new(), &["return=minimal"], Some("Accept")).await;
    let vary: Vec<_> = res.headers().get_all(VARY).iter().collect();
    assert_eq!(vary, ["Accept", "Prefer"]);

    let res = call(
        PreferLayer::new(),
        &["return=minimal"],
        Some("accept, prefer"),
    )
    .await;
    assert_eq!(res.headers().get_all(VARY).iter().count(), 1);
}

#[tokio::test]
async fn handler_set_header_is_kept_and_varied() {
    let res = call(PreferLayer::new(), &["return=minimal, x-manual"], None).await;
    assert_eq!(res.headers()[PREFERENCE_APPLIED], "x-manual");
    assert_eq!(res.headers()[VARY], "Prefer");
}

#[tokio::test]
async fn unencodable_value_is_dropped_not_fatal() {
    let res = call(PreferLayer::new(), &["x-bad"], None).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert!(res.headers().get(PREFERENCE_APPLIED).is_none());
}

#[tokio::test]
async fn errors_pass_through() {
    let svc = PreferLayer::new().layer(service_fn(|_req: Request<()>| async {
        Err::<Response<()>, _>("boom")
    }));
    let err = svc.oneshot(Request::new(())).await.unwrap_err();
    assert_eq!(err, "boom");
}
