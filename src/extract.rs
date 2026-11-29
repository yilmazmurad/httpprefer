//! Axum extractors (feature `axum`).

use std::convert::Infallible;
use std::fmt;

use axum_core::extract::{FromRequestParts, OptionalFromRequestParts};
use axum_core::response::{IntoResponse, Response};
use http::StatusCode;
use http::request::Parts;

use crate::{Applied, Preferences};

/// Extracts the client's preferences. Works with or without [`PreferLayer`]
/// (without it, the `Prefer` headers are parsed on the spot).
///
/// [`PreferLayer`]: crate::PreferLayer
impl<S: Send + Sync> FromRequestParts<S> for Preferences {
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        Ok(match parts.extensions.get::<Preferences>() {
            Some(p) => p.clone(),
            None => Preferences::from_headers(&parts.headers),
        })
    }
}

/// Extracts the [`Applied`] handle installed by [`PreferLayer`]. Rejects with
/// `500 Internal Server Error` if the layer is missing; use `Option<Applied>`
/// to make it optional.
///
/// [`PreferLayer`]: crate::PreferLayer
impl<S: Send + Sync> FromRequestParts<S> for Applied {
    type Rejection = MissingPreferLayer;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        parts
            .extensions
            .get::<Applied>()
            .cloned()
            .ok_or(MissingPreferLayer)
    }
}

impl<S: Send + Sync> OptionalFromRequestParts<S> for Applied {
    type Rejection = Infallible;

    async fn from_request_parts(
        parts: &mut Parts,
        _state: &S,
    ) -> Result<Option<Self>, Self::Rejection> {
        Ok(parts.extensions.get::<Applied>().cloned())
    }
}

/// Rejection returned when extracting [`Applied`] without [`PreferLayer`].
///
/// [`PreferLayer`]: crate::PreferLayer
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MissingPreferLayer;

impl fmt::Display for MissingPreferLayer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("httpprefer::Applied extractor used without PreferLayer")
    }
}

impl std::error::Error for MissingPreferLayer {}

impl IntoResponse for MissingPreferLayer {
    fn into_response(self) -> Response {
        (StatusCode::INTERNAL_SERVER_ERROR, self.to_string()).into_response()
    }
}
