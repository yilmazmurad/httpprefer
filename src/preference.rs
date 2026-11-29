use std::convert::Infallible;
use std::fmt;
use std::str::FromStr;
use std::time::Duration;

use crate::syntax::{is_token, parse_list, write_word};

/// Error returned when a preference or parameter name is not a valid RFC 9110
/// `token`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidName(pub(crate) String);

impl fmt::Display for InvalidName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid preference name {:?}: not an HTTP token", self.0)
    }
}

impl std::error::Error for InvalidName {}

fn checked_name(name: &str) -> Result<String, InvalidName> {
    if is_token(name) {
        Ok(name.to_ascii_lowercase())
    } else {
        Err(InvalidName(name.to_owned()))
    }
}

/// A single preference from a `Prefer` header, e.g. `return=minimal` or
/// `respond-async`.
///
/// Names (of the preference and its parameters) are case-insensitive and are
/// stored lower-cased. Empty values are normalised to "no value", as RFC 7240
/// §2 requires.
///
/// ```
/// use httpprefer::Preference;
///
/// let p = Preference::new("Return").with_value("minimal").with_param("foo", Some("a b"));
/// assert_eq!(p.name(), "return");
/// assert_eq!(p.to_string(), r#"return=minimal; foo="a b""#);
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preference {
    pub(crate) name: String,
    pub(crate) value: Option<String>,
    pub(crate) params: Vec<(String, Option<String>)>,
}

impl Preference {
    pub(crate) fn new_unchecked(name: String) -> Self {
        Self {
            name,
            value: None,
            params: Vec::new(),
        }
    }

    /// Creates a preference without a value.
    ///
    /// # Panics
    ///
    /// Panics if `name` is not a valid HTTP token. Use [`Preference::try_new`]
    /// for untrusted input.
    #[track_caller]
    pub fn new(name: &str) -> Self {
        match Self::try_new(name) {
            Ok(p) => p,
            Err(e) => panic!("{e}"),
        }
    }

    /// Creates a preference without a value, validating the name.
    ///
    /// ```
    /// use httpprefer::Preference;
    /// assert!(Preference::try_new("respond-async").is_ok());
    /// assert!(Preference::try_new("not valid").is_err());
    /// ```
    pub fn try_new(name: &str) -> Result<Self, InvalidName> {
        Ok(Self::new_unchecked(checked_name(name)?))
    }

    /// Sets the value. An empty string means "no value".
    #[must_use]
    pub fn with_value(mut self, value: impl Into<String>) -> Self {
        let value = value.into();
        self.value = (!value.is_empty()).then_some(value);
        self
    }

    /// Appends a parameter (`; name[=value]`).
    ///
    /// # Panics
    ///
    /// Panics if `name` is not a valid HTTP token.
    #[must_use]
    #[track_caller]
    pub fn with_param(mut self, name: &str, value: Option<&str>) -> Self {
        let name = match checked_name(name) {
            Ok(n) => n,
            Err(e) => panic!("{e}"),
        };
        let value = value.filter(|v| !v.is_empty()).map(str::to_owned);
        self.params.push((name, value));
        self
    }

    /// The lower-cased preference name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The preference value, if any.
    pub fn value(&self) -> Option<&str> {
        self.value.as_deref()
    }

    /// All parameters in order of appearance.
    pub fn params(&self) -> &[(String, Option<String>)] {
        &self.params
    }

    /// Looks up a parameter (case-insensitively).
    ///
    /// Returns `None` if absent, `Some(None)` if present without a value.
    pub fn param(&self, name: &str) -> Option<Option<&str>> {
        self.params
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_deref())
    }

    /// Returns `true` if the value equals `value`, ignoring ASCII case.
    pub fn value_is(&self, value: &str) -> bool {
        self.value().is_some_and(|v| v.eq_ignore_ascii_case(value))
    }
}

impl fmt::Display for Preference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)?;
        if let Some(v) = &self.value {
            f.write_str("=")?;
            write_word(f, v)?;
        }
        for (n, v) in &self.params {
            write!(f, "; {n}")?;
            if let Some(v) = v {
                f.write_str("=")?;
                write_word(f, v)?;
            }
        }
        Ok(())
    }
}

/// The `return` preference (RFC 7240 §4.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Return {
    /// `return=minimal`: the client only needs a minimal response (e.g. `204`).
    Minimal,
    /// `return=representation`: the client wants the full resource
    /// representation in the response.
    Representation,
}

impl Return {
    /// The wire value (`minimal` / `representation`).
    pub fn as_str(self) -> &'static str {
        match self {
            Return::Minimal => "minimal",
            Return::Representation => "representation",
        }
    }
}

impl From<Return> for Preference {
    fn from(r: Return) -> Self {
        Preference::new_unchecked("return".into()).with_value(r.as_str())
    }
}

/// The `handling` preference (RFC 7240 §4.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Handling {
    /// `handling=strict`: reject the request if anything is invalid or unknown.
    Strict,
    /// `handling=lenient`: process the request as best you can.
    Lenient,
}

impl Handling {
    /// The wire value (`strict` / `lenient`).
    pub fn as_str(self) -> &'static str {
        match self {
            Handling::Strict => "strict",
            Handling::Lenient => "lenient",
        }
    }
}

impl From<Handling> for Preference {
    fn from(h: Handling) -> Self {
        Preference::new_unchecked("handling".into()).with_value(h.as_str())
    }
}

/// The parsed set of preferences sent by a client in one or more `Prefer`
/// header fields.
///
/// Parsing is lenient: malformed list elements are skipped, and if the same
/// preference appears more than once only the first occurrence is kept
/// (RFC 7240 §2).
///
/// ```
/// use std::time::Duration;
/// use httpprefer::{Handling, Preferences, Return};
///
/// let prefs = Preferences::parse("return=minimal, respond-async; wait=10, handling=strict, return=representation");
/// assert_eq!(prefs.return_kind(), Some(Return::Minimal)); // first one wins
/// assert!(prefs.respond_async());
/// assert_eq!(prefs.wait(), None); // `wait` here is a *parameter* of respond-async
/// assert_eq!(prefs.handling(), Some(Handling::Strict));
///
/// let prefs: Preferences = "wait=5".parse().unwrap();
/// assert_eq!(prefs.wait(), Some(Duration::from_secs(5)));
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Preferences {
    items: Vec<Preference>,
}

impl Preferences {
    /// An empty set.
    pub fn new() -> Self {
        Self::default()
    }

    /// Parses a single `Prefer` field value.
    pub fn parse(input: &str) -> Self {
        let mut p = Self::new();
        p.extend_from_str(input);
        p
    }

    /// Parses several `Prefer` field values (multiple header lines), in order.
    ///
    /// ```
    /// use httpprefer::Preferences;
    /// let p = Preferences::parse_all(["respond-async", "wait=3"]);
    /// assert_eq!(p.len(), 2);
    /// ```
    pub fn parse_all<'a>(inputs: impl IntoIterator<Item = &'a str>) -> Self {
        let mut p = Self::new();
        for s in inputs {
            p.extend_from_str(s);
        }
        p
    }

    /// Parses another field value and merges it in (first occurrence wins).
    pub fn extend_from_str(&mut self, input: &str) {
        parse_list(input, |pref| {
            self.push(pref);
        });
    }

    /// Adds a preference unless one with the same name is already present.
    /// Returns `true` if it was added.
    pub fn push(&mut self, pref: impl Into<Preference>) -> bool {
        let pref = pref.into();
        if self.contains(&pref.name) {
            return false;
        }
        self.items.push(pref);
        true
    }

    /// Builder-style [`push`](Self::push).
    #[must_use]
    pub fn with(mut self, pref: impl Into<Preference>) -> Self {
        self.push(pref);
        self
    }

    /// Looks a preference up by name (case-insensitively).
    pub fn get(&self, name: &str) -> Option<&Preference> {
        self.items
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(name))
    }

    /// Returns `true` if a preference with this name is present.
    pub fn contains(&self, name: &str) -> bool {
        self.get(name).is_some()
    }

    /// Iterates over the preferences in order of appearance.
    pub fn iter(&self) -> std::slice::Iter<'_, Preference> {
        self.items.iter()
    }

    /// Number of distinct preferences.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// `true` if no preferences were sent.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// The `return` preference, if present with a recognised value.
    pub fn return_kind(&self) -> Option<Return> {
        let p = self.get("return")?;
        if p.value_is("minimal") {
            Some(Return::Minimal)
        } else if p.value_is("representation") {
            Some(Return::Representation)
        } else {
            None
        }
    }

    /// `true` if the client sent `respond-async` (RFC 7240 §4.1).
    pub fn respond_async(&self) -> bool {
        self.contains("respond-async")
    }

    /// The `wait` preference in seconds (RFC 7240 §4.3). Invalid values yield
    /// `None`.
    pub fn wait(&self) -> Option<Duration> {
        let v = self.get("wait")?.value()?;
        if !v.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        // delta-seconds may exceed u64; saturate like RFC 9111 suggests.
        Some(Duration::from_secs(v.parse().unwrap_or(u64::MAX)))
    }

    /// [`wait`](Self::wait) clamped to a server-side maximum.
    ///
    /// ```
    /// use std::time::Duration;
    /// use httpprefer::Preferences;
    /// let p = Preferences::parse("wait=3600");
    /// assert_eq!(p.wait_capped(Duration::from_secs(30)), Some(Duration::from_secs(30)));
    /// ```
    pub fn wait_capped(&self, max: Duration) -> Option<Duration> {
        self.wait().map(|w| w.min(max))
    }

    /// The `handling` preference, if present with a recognised value.
    pub fn handling(&self) -> Option<Handling> {
        let p = self.get("handling")?;
        if p.value_is("strict") {
            Some(Handling::Strict)
        } else if p.value_is("lenient") {
            Some(Handling::Lenient)
        } else {
            None
        }
    }
}

impl fmt::Display for Preferences {
    /// Formats as a `Prefer` field value (empty string if empty).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, p) in self.items.iter().enumerate() {
            if i > 0 {
                f.write_str(", ")?;
            }
            fmt::Display::fmt(p, f)?;
        }
        Ok(())
    }
}

impl FromStr for Preferences {
    type Err = Infallible;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(Self::parse(s))
    }
}

impl<'a> IntoIterator for &'a Preferences {
    type Item = &'a Preference;
    type IntoIter = std::slice::Iter<'a, Preference>;
    fn into_iter(self) -> Self::IntoIter {
        self.items.iter()
    }
}

impl IntoIterator for Preferences {
    type Item = Preference;
    type IntoIter = std::vec::IntoIter<Preference>;
    fn into_iter(self) -> Self::IntoIter {
        self.items.into_iter()
    }
}

impl<P: Into<Preference>> FromIterator<P> for Preferences {
    fn from_iter<I: IntoIterator<Item = P>>(iter: I) -> Self {
        let mut s = Self::new();
        for p in iter {
            s.push(p);
        }
        s
    }
}

impl<P: Into<Preference>> Extend<P> for Preferences {
    fn extend<I: IntoIterator<Item = P>>(&mut self, iter: I) {
        for p in iter {
            self.push(p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_occurrence_wins() {
        let p = Preferences::parse("wait=1, WAIT=2");
        assert_eq!(p.len(), 1);
        assert_eq!(p.wait(), Some(Duration::from_secs(1)));
        let p = Preferences::parse_all(["return=representation", "return=minimal"]);
        assert_eq!(p.return_kind(), Some(Return::Representation));
    }

    #[test]
    fn return_values() {
        assert_eq!(
            Preferences::parse("return=MINIMAL").return_kind(),
            Some(Return::Minimal)
        );
        assert_eq!(Preferences::parse("return=bogus").return_kind(), None);
        assert_eq!(Preferences::parse("return").return_kind(), None);
        assert_eq!(Preferences::new().return_kind(), None);
    }

    #[test]
    fn handling_values() {
        assert_eq!(
            Preferences::parse("handling=lenient").handling(),
            Some(Handling::Lenient)
        );
        assert_eq!(
            Preferences::parse("handling=Strict").handling(),
            Some(Handling::Strict)
        );
        assert_eq!(Preferences::parse("handling=maybe").handling(), None);
    }

    #[test]
    fn wait_values() {
        assert_eq!(Preferences::parse("wait=0").wait(), Some(Duration::ZERO));
        assert_eq!(
            Preferences::parse(r#"wait="7""#).wait(),
            Some(Duration::from_secs(7))
        );
        assert_eq!(Preferences::parse("wait=-1").wait(), None);
        assert_eq!(Preferences::parse("wait=1.5").wait(), None);
        assert_eq!(Preferences::parse("wait").wait(), None);
        assert_eq!(
            Preferences::parse("wait=99999999999999999999999").wait(),
            Some(Duration::from_secs(u64::MAX))
        );
    }

    #[test]
    fn respond_async_flag() {
        assert!(Preferences::parse("RESPOND-ASYNC").respond_async());
        assert!(!Preferences::parse("respond-asyncx").respond_async());
    }

    #[test]
    fn display_roundtrip() {
        let src = r#"return=minimal, respond-async; wait=10, foo="a b"; x; y="q\"q""#;
        let p = Preferences::parse(src);
        let out = p.to_string();
        assert_eq!(out, src);
        assert_eq!(Preferences::parse(&out), p);
    }

    #[test]
    fn builders_and_collections() {
        let p: Preferences = [
            Return::Minimal.into(),
            Preference::new("respond-async"),
            Preference::new("return"),
        ]
        .into_iter()
        .collect();
        assert_eq!(p.len(), 2);
        assert_eq!(p.to_string(), "return=minimal, respond-async");
        let p2 = Preferences::new()
            .with(Handling::Strict)
            .with(Return::Representation);
        assert_eq!(p2.to_string(), "handling=strict, return=representation");
        let mut p3 = Preferences::new();
        p3.extend([Handling::Lenient]);
        assert!(!p3.push(Handling::Strict));
        assert_eq!(p3.handling(), Some(Handling::Lenient));
        let names: Vec<_> = (&p).into_iter().map(Preference::name).collect();
        assert_eq!(names, ["return", "respond-async"]);
        assert_eq!(p.into_iter().count(), 2);
    }

    #[test]
    fn preference_builder() {
        let p = Preference::new("Foo")
            .with_value("")
            .with_param("Bar", Some(""))
            .with_param("baz", Some("1"));
        assert_eq!(p.value(), None);
        assert_eq!(p.param("BAR"), Some(None));
        assert_eq!(p.to_string(), "foo; bar; baz=1");
        assert!(p.clone().with_value("X").value_is("x"));
    }

    #[test]
    #[should_panic(expected = "invalid preference name")]
    fn new_panics_on_invalid() {
        let _ = Preference::new("a b");
    }

    #[test]
    #[should_panic(expected = "invalid preference name")]
    fn with_param_panics_on_invalid() {
        let _ = Preference::new("a").with_param("", None);
    }

    #[test]
    fn invalid_name_error_display() {
        let e = Preference::try_new("x y").unwrap_err();
        assert_eq!(
            e.to_string(),
            r#"invalid preference name "x y": not an HTTP token"#
        );
    }

    #[test]
    fn from_str() {
        let p: Preferences = "respond-async".parse().unwrap();
        assert!(p.respond_async());
        assert!(!p.is_empty());
        assert!(Preferences::parse("").is_empty());
        assert_eq!(Preferences::new().to_string(), "");
    }
}
