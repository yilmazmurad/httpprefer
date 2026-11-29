//! Tower middleware (feature `tower`).

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll, ready};

use http::{Request, Response};
use pin_project_lite::pin_project;
use tower_layer::Layer;
use tower_service::Service;

use crate::applied::AppliedPref;
use crate::http_ext::{PREFERENCE_APPLIED, add_vary_prefer};
use crate::{PreferenceApplied, Preferences};

/// A shared, cloneable handle that request handlers use to record which
/// preferences they honoured. [`PreferLayer`] inserts one into every
/// request's extensions and turns it into a `Preference-Applied` header on
/// the way out.
///
/// ```
/// use httpprefer::{Applied, Return};
/// let applied = Applied::new();
/// applied.apply(Return::Minimal);
/// assert!(applied.contains("return"));
/// assert_eq!(applied.snapshot().to_string(), "return=minimal");
/// ```
#[derive(Debug, Clone, Default)]
pub struct Applied {
    inner: Arc<Mutex<PreferenceApplied>>,
}

impl Applied {
    /// A fresh, empty handle.
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> MutexGuard<'_, PreferenceApplied> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Records that a preference was honoured (see [`PreferenceApplied::push`]).
    ///
    /// # Panics
    ///
    /// Panics if given a `&str` that is not a valid HTTP token.
    #[track_caller]
    pub fn apply(&self, pref: impl Into<AppliedPref>) {
        let pref = pref.into();
        self.lock().push(pref);
    }

    /// `true` if a preference with this name has been recorded.
    pub fn contains(&self, name: &str) -> bool {
        self.lock().contains(name)
    }

    /// `true` if nothing has been recorded yet.
    pub fn is_empty(&self) -> bool {
        self.lock().is_empty()
    }

    /// A copy of everything recorded so far.
    pub fn snapshot(&self) -> PreferenceApplied {
        self.lock().clone()
    }
}

/// Tower [`Layer`] implementing the server side of RFC 7240.
///
/// For every request it:
///
/// 1. parses all `Prefer` headers into a [`Preferences`] value and stores it
///    in the request extensions;
/// 2. stores a fresh [`Applied`] handle in the request extensions;
/// 3. after the inner service responds, writes `Preference-Applied` from the
///    handle (unless the handler already set that header itself) and, when
///    any preference was applied, adds `Prefer` to `Vary` (configurable).
///
/// The layer never changes status codes or bodies: *honouring* a preference
/// is the handler's job, reporting it is the layer's.
///
/// ```
/// use std::convert::Infallible;
/// use http::{Request, Response, StatusCode};
/// use httpprefer::{Applied, PreferLayer, Preferences, Return};
/// use tower::{Layer, ServiceExt, service_fn};
///
/// let svc = PreferLayer::new().layer(service_fn(|req: Request<()>| async move {
///     let prefs = req.extensions().get::<Preferences>().unwrap();
///     let applied = req.extensions().get::<Applied>().unwrap();
///     let res = if prefs.return_kind() == Some(Return::Minimal) {
///         applied.apply(Return::Minimal);
///         Response::builder().status(StatusCode::NO_CONTENT).body(String::new())
///     } else {
///         Response::builder().body("{\"id\":1}".to_owned())
///     };
///     Ok::<_, Infallible>(res.unwrap())
/// }));
///
/// let req = Request::builder().header("prefer", "return=minimal").body(()).unwrap();
/// let rt = tokio::runtime::Builder::new_current_thread().build().unwrap();
/// let res = rt.block_on(svc.oneshot(req)).unwrap();
/// assert_eq!(res.status(), StatusCode::NO_CONTENT);
/// assert_eq!(res.headers()["preference-applied"], "return=minimal");
/// assert_eq!(res.headers()["vary"], "Prefer");
/// ```
#[derive(Debug, Clone)]
pub struct PreferLayer {
    vary: bool,
}

impl Default for PreferLayer {
    fn default() -> Self {
        Self { vary: true }
    }
}

impl PreferLayer {
    /// A layer with `Vary: Prefer` enabled.
    pub fn new() -> Self {
        Self::default()
    }

    /// Enables or disables adding `Prefer` to `Vary` when preferences were
    /// applied (default: enabled). Disable it for non-cacheable APIs.
    #[must_use]
    pub fn vary(mut self, enabled: bool) -> Self {
        self.vary = enabled;
        self
    }
}

impl<S> Layer<S> for PreferLayer {
    type Service = PreferService<S>;
    fn layer(&self, inner: S) -> Self::Service {
        PreferService {
            inner,
            vary: self.vary,
        }
    }
}

/// The [`Service`] produced by [`PreferLayer`].
#[derive(Debug, Clone)]
pub struct PreferService<S> {
    inner: S,
    vary: bool,
}

impl<S, ReqBody, ResBody> Service<Request<ReqBody>> for PreferService<S>
where
    S: Service<Request<ReqBody>, Response = Response<ResBody>>,
{
    type Response = Response<ResBody>;
    type Error = S::Error;
    type Future = ResponseFuture<S::Future>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, mut req: Request<ReqBody>) -> Self::Future {
        let prefs = Preferences::from_headers(req.headers());
        let applied = Applied::new();
        req.extensions_mut().insert(prefs);
        req.extensions_mut().insert(applied.clone());
        ResponseFuture {
            inner: self.inner.call(req),
            applied,
            vary: self.vary,
        }
    }
}

pin_project! {
    /// Response future of [`PreferService`].
    pub struct ResponseFuture<F> {
        #[pin]
        inner: F,
        applied: Applied,
        vary: bool,
    }
}

impl<F, B, E> Future for ResponseFuture<F>
where
    F: Future<Output = Result<Response<B>, E>>,
{
    type Output = Result<Response<B>, E>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.project();
        let mut res = ready!(this.inner.poll(cx))?;
        let headers = res.headers_mut();
        if !headers.contains_key(PREFERENCE_APPLIED) {
            // A value that cannot be encoded (control characters) is dropped
            // rather than failing the whole response.
            let _ = this.applied.snapshot().insert_into(headers);
        }
        if *this.vary && headers.contains_key(PREFERENCE_APPLIED) {
            add_vary_prefer(headers);
        }
        Poll::Ready(Ok(res))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn applied_handle_is_shared() {
        let a = Applied::new();
        let b = a.clone();
        assert!(a.is_empty());
        b.apply("respond-async");
        assert!(a.contains("respond-async"));
        assert!(!a.is_empty());
    }

    #[test]
    fn poisoned_mutex_is_recovered() {
        let a = Applied::new();
        let b = a.clone();
        let _ = std::thread::spawn(move || {
            let _g = b.inner.lock().unwrap();
            panic!("poison");
        })
        .join();
        a.apply("x");
        assert!(a.contains("x"));
    }

    #[test]
    fn layer_builder() {
        assert!(PreferLayer::new().vary);
        assert!(!PreferLayer::new().vary(false).vary);
    }
}
