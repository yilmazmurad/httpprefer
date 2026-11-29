//! # httpprefer
//!
//! [RFC 7240] `Prefer` / `Preference-Applied` HTTP headers for Rust.
//!
//! Clients use `Prefer` to ask a server for optional behaviour:
//!
//! | Preference                | Meaning                                                    |
//! |---------------------------|------------------------------------------------------------|
//! | `return=minimal`          | don't send the resource back, a `204` / short body is fine |
//! | `return=representation`   | send the full, updated resource back                       |
//! | `respond-async`           | answer `202 Accepted` now, process in the background       |
//! | `wait=<seconds>`          | how long the client is willing to wait synchronously       |
//! | `handling=strict/lenient` | reject vs. tolerate invalid / unknown input                |
//!
//! The server reports what it honoured with `Preference-Applied` and should
//! add `Prefer` to `Vary`. This crate gives you:
//!
//! * a **zero-dependency**, lenient, spec-accurate parser ([`Preferences`])
//!   with typed accessors for every RFC 7240 preference, plus custom ones;
//! * a builder/parser for `Preference-Applied` ([`PreferenceApplied`]);
//! * feature **`http`**: [`HeaderMap`](http::HeaderMap) helpers, header-name
//!   constants and [`add_vary_prefer`];
//! * feature **`tower`**: [`PreferLayer`] middleware and the [`Applied`]
//!   handle that handlers use to record honoured preferences;
//! * feature **`axum`**: extractors for [`Preferences`] and [`Applied`].
//!
//! ## Parsing
//!
//! ```
//! use std::time::Duration;
//! use httpprefer::{Preferences, Return};
//!
//! let prefs = Preferences::parse(r#"return=minimal, wait=10, foo="bar; baz""#);
//! assert_eq!(prefs.return_kind(), Some(Return::Minimal));
//! assert_eq!(prefs.wait(), Some(Duration::from_secs(10)));
//! assert_eq!(prefs.get("foo").and_then(|p| p.value()), Some("bar; baz"));
//! ```
//!
//! ## Tower / Axum
//!
//! Wrap your service in [`PreferLayer`] (feature `tower`); handlers read
//! [`Preferences`] and record what they honoured on the [`Applied`] handle,
//! and the layer emits `Preference-Applied` and `Vary: Prefer`. With the
//! `axum` feature both are extractors:
//!
//! ```ignore
//! async fn update(prefs: Preferences, applied: Applied) -> Response {
//!     if prefs.return_kind() == Some(Return::Minimal) {
//!         applied.apply(Return::Minimal);
//!         return StatusCode::NO_CONTENT.into_response();
//!     }
//!     /* full representation */
//! }
//! let app = Router::new().route("/items/{id}", patch(update)).layer(PreferLayer::new());
//! ```
//!
//! See `examples/axum_server.rs` for a runnable server.
//!
//! [RFC 7240]: https://www.rfc-editor.org/rfc/rfc7240
#![cfg_attr(docsrs, feature(doc_cfg))]
#![deny(missing_docs)]
#![forbid(unsafe_code)]

mod applied;
mod preference;
mod syntax;

#[cfg(feature = "axum")]
mod extract;
#[cfg(feature = "http")]
mod http_ext;
#[cfg(feature = "tower")]
mod layer;

pub use applied::{AppliedPref, PreferenceApplied};
pub use preference::{Handling, InvalidName, Preference, Preferences, Return};

#[cfg(feature = "axum")]
pub use extract::MissingPreferLayer;
#[cfg(feature = "http")]
pub use http_ext::{PREFER, PREFERENCE_APPLIED, add_vary_prefer};
#[cfg(feature = "tower")]
pub use layer::{Applied, PreferLayer, PreferService, ResponseFuture};
