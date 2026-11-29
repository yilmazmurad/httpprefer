English | [Türkçe](README.tr.md)

# httpprefer

[![CI](https://github.com/yilmazmurad/httpprefer/actions/workflows/ci.yml/badge.svg)](https://github.com/yilmazmurad/httpprefer/actions/workflows/ci.yml)
![MSRV](https://img.shields.io/badge/MSRV-1.85-blue)
![License: MIT](https://img.shields.io/badge/license-MIT-green)

**[RFC 7240](https://www.rfc-editor.org/rfc/rfc7240) `Prefer` / `Preference-Applied` HTTP headers for Rust** — a zero-dependency parser plus optional `http`, Tower and Axum integration.

```http
PATCH /items/7 HTTP/1.1
Prefer: return=minimal

HTTP/1.1 204 No Content
Preference-Applied: return=minimal
Vary: Prefer
```

## Why? (the gap it fills)

`Prefer` is used by OData, PostgREST/Supabase, Microsoft Graph, FHIR servers, Azure and many REST APIs to let clients say *"don't send the body back"*, *"answer 202 and process it async"*, *"I'll wait at most 10 s"* or *"be strict about invalid input"*.

Yet the Rust ecosystem has **no crate for it**: the `headers` crate has no `Prefer` type, and a crates.io search for `prefer`, `rfc7240`, `preference-applied`, `respond-async` and `return=minimal` (2026-11-29) only turns up unrelated crates (config loaders, a DNS parser) or full API clients that hard-code `Prefer: return=minimal` as a string. Every server ends up hand-splitting the header on `,` — which breaks on quoted strings, parameters, duplicates and multiple header lines.

`httpprefer` implements the grammar properly and adds the server-side plumbing (`Preference-Applied`, `Vary: Prefer`) as a tiny Tower layer.

## Features

- **Spec-accurate, lenient parser** for `Prefer` (RFC 7240 §2): tokens, quoted strings with escapes, parameters (`respond-async; wait=10`), `BWS` around `=`, empty list elements, multiple header lines.
  - case-insensitive names, empty values = no value, **first occurrence wins**, malformed elements are skipped (never an error).
- **Typed accessors** for all RFC 7240 preferences: `return_kind()` → `Return::{Minimal, Representation}`, `respond_async()`, `wait()` → `Duration` (+ `wait_capped`), `handling()` → `Handling::{Strict, Lenient}`; plus `get("any-custom-pref")`.
- **`PreferenceApplied`** builder *and* parser (servers emit it, clients read it); correct quoting when formatting.
- Feature **`http`**: `Preferences::from_headers`, `to_header_value`, `PREFER` / `PREFERENCE_APPLIED` constants, `add_vary_prefer` (idempotent, respects `Vary: *`).
- Feature **`tower`**: `PreferLayer` — parses once per request, stores `Preferences` + an `Applied` handle in extensions, writes `Preference-Applied` and `Vary: Prefer` only when something was actually applied. Never touches status/body.
- Feature **`axum`**: `Preferences`, `Applied` and `Option<Applied>` extractors.
- Core has **zero dependencies**; `#![forbid(unsafe_code)]`; Rust 2024, MSRV 1.85.

| Feature   | Adds dependencies                                         |
|-----------|-----------------------------------------------------------|
| (default) | none                                                      |
| `http`    | `http`                                                    |
| `tower`   | `http`, `tower-layer`, `tower-service`, `pin-project-lite` |
| `axum`    | the above + `axum-core`                                   |

## Installation

Not published on crates.io; install from Git:

```sh
cargo add --git https://github.com/yilmazmurad/httpprefer
# with Axum support:
cargo add --git https://github.com/yilmazmurad/httpprefer --features axum
```

## Usage

### Parsing (no dependencies)

```rust
use std::time::Duration;
use httpprefer::{Handling, Preferences, Return};

let prefs = Preferences::parse(r#"return=minimal, wait=10, handling=strict, foo="a, b""#);
assert_eq!(prefs.return_kind(), Some(Return::Minimal));
assert_eq!(prefs.wait(), Some(Duration::from_secs(10)));
assert_eq!(prefs.handling(), Some(Handling::Strict));
assert_eq!(prefs.get("foo").and_then(|p| p.value()), Some("a, b"));

// Multiple header lines; the first occurrence of a preference wins.
let prefs = Preferences::parse_all(["return=representation", "return=minimal, respond-async"]);
assert_eq!(prefs.return_kind(), Some(Return::Representation));
assert!(prefs.respond_async());
```

### Building headers

```rust
use httpprefer::{PreferenceApplied, Preferences, Return, Handling};

// Client side: Prefer
let prefer = Preferences::new().with(Return::Minimal).with(Handling::Lenient);
assert_eq!(prefer.to_string(), "return=minimal, handling=lenient");

// Server side: Preference-Applied
let applied = PreferenceApplied::new().with(Return::Minimal).with("respond-async");
assert_eq!(applied.to_string(), "return=minimal, respond-async");
```

### Axum (feature `axum`)

```rust
use axum::{Router, http::StatusCode, response::{IntoResponse, Response}, routing::patch};
use httpprefer::{Applied, PreferLayer, Preferences, Return};

async fn update(prefs: Preferences, applied: Applied) -> Response {
    if prefs.respond_async() {
        applied.apply("respond-async");
        return StatusCode::ACCEPTED.into_response();
    }
    if prefs.return_kind() == Some(Return::Minimal) {
        applied.apply(Return::Minimal);
        return StatusCode::NO_CONTENT.into_response();
    }
    r#"{"id":7,"updated":true}"#.into_response()
}

let app: Router = Router::new()
    .route("/items/{id}", patch(update))
    .layer(PreferLayer::new()); // .vary(false) to skip `Vary: Prefer`
```

The layer adds `Preference-Applied: …` and `Vary: Prefer` only for the preferences your handler marked as applied. A runnable server lives in [`examples/axum_server.rs`](examples/axum_server.rs):

```sh
cargo run --example axum_server --features axum
curl -i -X PATCH localhost:3000/items/7 -H 'Prefer: return=minimal'
curl -i -X PATCH localhost:3000/items/7 -H 'Prefer: respond-async, wait=0'
curl -i -X PATCH localhost:3000/items/7 -H 'Prefer: handling=strict' -d bogus
```

### Plain Tower / hyper (feature `tower`)

Without Axum, read `Preferences` and `Applied` from `request.extensions()`; see the `PreferLayer` docs.

## Testing

```sh
cargo test --all-features          # unit + integration (Tower, Axum) + doc tests
cargo test --no-default-features   # zero-dependency core
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
```

CI runs fmt, clippy for every feature combination, tests on stable and the 1.85 MSRV, and `cargo doc` with warnings denied.

## License

[MIT](LICENSE) © 2026 Murat Yılmaz
