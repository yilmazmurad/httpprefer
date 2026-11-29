//! Integration with the [`http`] crate (feature `http`).

use http::header::{HeaderMap, HeaderName, HeaderValue, InvalidHeaderValue, VARY};

use crate::{PreferenceApplied, Preferences};

/// The `Prefer` request header name.
pub const PREFER: HeaderName = HeaderName::from_static("prefer");

/// The `Preference-Applied` response header name.
pub const PREFERENCE_APPLIED: HeaderName = HeaderName::from_static("preference-applied");

fn values<'a>(headers: &'a HeaderMap, name: &HeaderName) -> impl Iterator<Item = String> + 'a {
    headers
        .get_all(name)
        .iter()
        .map(|v| String::from_utf8_lossy(v.as_bytes()).into_owned())
}

impl Preferences {
    /// Parses every `Prefer` field in `headers` (in order, first occurrence of
    /// each preference wins).
    ///
    /// ```
    /// use http::HeaderMap;
    /// use httpprefer::{Preferences, Return, PREFER};
    ///
    /// let mut h = HeaderMap::new();
    /// h.append(PREFER, "return=minimal".parse().unwrap());
    /// h.append(PREFER, "respond-async, wait=5".parse().unwrap());
    /// let p = Preferences::from_headers(&h);
    /// assert_eq!(p.return_kind(), Some(Return::Minimal));
    /// assert!(p.respond_async());
    /// ```
    pub fn from_headers(headers: &HeaderMap) -> Self {
        let mut p = Self::new();
        for v in values(headers, &PREFER) {
            p.extend_from_str(&v);
        }
        p
    }

    /// Formats the set as a `Prefer` header value (for HTTP clients).
    ///
    /// ```
    /// use httpprefer::{Preferences, Return};
    /// let v = Preferences::new().with(Return::Minimal).to_header_value().unwrap();
    /// assert_eq!(v, "return=minimal");
    /// ```
    pub fn to_header_value(&self) -> Result<HeaderValue, InvalidHeaderValue> {
        HeaderValue::try_from(self.to_string())
    }
}

impl PreferenceApplied {
    /// Parses every `Preference-Applied` field in `headers` (for HTTP clients).
    pub fn from_headers(headers: &HeaderMap) -> Self {
        let mut a = Self::new();
        for v in values(headers, &PREFERENCE_APPLIED) {
            a.extend_from_str(&v);
        }
        a
    }

    /// Formats the set as a `Preference-Applied` header value.
    pub fn to_header_value(&self) -> Result<HeaderValue, InvalidHeaderValue> {
        HeaderValue::try_from(self.to_string())
    }

    /// Writes `Preference-Applied` into `headers` (replacing any existing
    /// value). Does nothing if the set is empty.
    ///
    /// ```
    /// use http::HeaderMap;
    /// use httpprefer::{PreferenceApplied, Return, PREFERENCE_APPLIED};
    /// let mut h = HeaderMap::new();
    /// PreferenceApplied::new().with(Return::Minimal).insert_into(&mut h).unwrap();
    /// assert_eq!(h[PREFERENCE_APPLIED], "return=minimal");
    /// ```
    pub fn insert_into(&self, headers: &mut HeaderMap) -> Result<(), InvalidHeaderValue> {
        if !self.is_empty() {
            headers.insert(PREFERENCE_APPLIED, self.to_header_value()?);
        }
        Ok(())
    }
}

/// Appends `Prefer` to the `Vary` header unless it (or `*`) is already
/// listed. RFC 7240 §2 asks servers to do this when a cacheable response
/// varies based on the client's preferences.
///
/// ```
/// use http::{HeaderMap, header::VARY};
/// let mut h = HeaderMap::new();
/// h.insert(VARY, "Accept-Encoding".parse().unwrap());
/// httpprefer::add_vary_prefer(&mut h);
/// httpprefer::add_vary_prefer(&mut h); // idempotent
/// let all: Vec<_> = h.get_all(VARY).iter().collect();
/// assert_eq!(all, ["Accept-Encoding", "Prefer"]);
/// ```
pub fn add_vary_prefer(headers: &mut HeaderMap) {
    let present = headers.get_all(VARY).iter().any(|v| {
        String::from_utf8_lossy(v.as_bytes())
            .split(',')
            .map(str::trim)
            .any(|t| t == "*" || t.eq_ignore_ascii_case("prefer"))
    });
    if !present {
        headers.append(VARY, HeaderValue::from_static("Prefer"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Preference, Return};

    #[test]
    fn from_headers_empty() {
        assert!(Preferences::from_headers(&HeaderMap::new()).is_empty());
        assert!(PreferenceApplied::from_headers(&HeaderMap::new()).is_empty());
    }

    #[test]
    fn non_utf8_header_is_tolerated() {
        let mut h = HeaderMap::new();
        h.insert(
            PREFER,
            HeaderValue::from_bytes(b"foo=\"\xff\", return=minimal").unwrap(),
        );
        let p = Preferences::from_headers(&h);
        assert_eq!(p.get("foo").unwrap().value(), Some("\u{fffd}"));
        assert_eq!(p.return_kind(), Some(Return::Minimal));
    }

    #[test]
    fn applied_from_headers() {
        let mut h = HeaderMap::new();
        h.append(PREFERENCE_APPLIED, "return=minimal".parse().unwrap());
        h.append(PREFERENCE_APPLIED, "respond-async".parse().unwrap());
        let a = PreferenceApplied::from_headers(&h);
        assert_eq!(a.len(), 2);
    }

    #[test]
    fn insert_into_empty_is_noop() {
        let mut h = HeaderMap::new();
        PreferenceApplied::new().insert_into(&mut h).unwrap();
        assert!(h.is_empty());
    }

    #[test]
    fn invalid_header_value_is_reported() {
        let a = PreferenceApplied::new().with(Preference::new("x").with_value("a\nb"));
        assert!(a.to_header_value().is_err());
        assert!(a.insert_into(&mut HeaderMap::new()).is_err());
    }

    #[test]
    fn vary_handling() {
        let mut h = HeaderMap::new();
        add_vary_prefer(&mut h);
        assert_eq!(h[VARY], "Prefer");

        let mut h = HeaderMap::new();
        h.insert(VARY, "accept, prefer".parse().unwrap());
        add_vary_prefer(&mut h);
        assert_eq!(h.get_all(VARY).iter().count(), 1);

        let mut h = HeaderMap::new();
        h.insert(VARY, "*".parse().unwrap());
        add_vary_prefer(&mut h);
        assert_eq!(h.get_all(VARY).iter().count(), 1);
    }

    #[test]
    fn header_names() {
        assert_eq!(PREFER.as_str(), "prefer");
        assert_eq!(PREFERENCE_APPLIED.as_str(), "preference-applied");
    }
}
