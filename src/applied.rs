use std::convert::Infallible;
use std::fmt;
use std::str::FromStr;

use crate::syntax::{parse_list, write_word};
use crate::{Preference, Preferences};

/// The value of a `Preference-Applied` response header (RFC 7240 §3).
///
/// ```text
/// Preference-Applied = 1#applied-pref
/// applied-pref       = token [ BWS "=" BWS word ]
/// ```
///
/// Unlike `Prefer`, applied preferences carry no parameters; any parameters
/// on a [`Preference`] are dropped when it is added here.
///
/// Servers build one to tell the client which preferences were honoured;
/// clients parse one to find out.
///
/// ```
/// use httpprefer::{PreferenceApplied, Return};
///
/// let mut applied = PreferenceApplied::new();
/// applied.push(Return::Minimal);
/// applied.push("respond-async");
/// assert_eq!(applied.to_string(), "return=minimal, respond-async");
///
/// let parsed = PreferenceApplied::parse("return=minimal");
/// assert!(parsed.contains("return"));
/// assert_eq!(parsed.get("return"), Some(Some("minimal")));
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PreferenceApplied {
    items: Vec<(String, Option<String>)>,
}

impl PreferenceApplied {
    /// An empty set.
    pub fn new() -> Self {
        Self::default()
    }

    /// Parses a `Preference-Applied` field value (parameters are ignored).
    pub fn parse(input: &str) -> Self {
        let mut s = Self::new();
        s.extend_from_str(input);
        s
    }

    /// Parses another field value and merges it in.
    pub fn extend_from_str(&mut self, input: &str) {
        parse_list(input, |p| {
            self.push(p);
        });
    }

    /// Records an applied preference. Accepts anything convertible to a
    /// [`Preference`] (including `&str` names, [`Return`](crate::Return) and
    /// [`Handling`](crate::Handling)). If a preference with the same name was
    /// already recorded, it is replaced. Returns `true` if it was new.
    ///
    /// # Panics
    ///
    /// Panics if given a `&str` that is not a valid HTTP token.
    #[track_caller]
    pub fn push(&mut self, pref: impl Into<AppliedPref>) -> bool {
        let AppliedPref(p) = pref.into();
        match self.items.iter_mut().find(|(n, _)| *n == p.name) {
            Some(slot) => {
                slot.1 = p.value;
                false
            }
            None => {
                self.items.push((p.name, p.value));
                true
            }
        }
    }

    /// Builder-style [`push`](Self::push).
    #[must_use]
    #[track_caller]
    pub fn with(mut self, pref: impl Into<AppliedPref>) -> Self {
        self.push(pref);
        self
    }

    /// Looks up an applied preference. `None` if absent, `Some(None)` if
    /// applied without a value.
    pub fn get(&self, name: &str) -> Option<Option<&str>> {
        self.items
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_deref())
    }

    /// `true` if a preference with this name was applied.
    pub fn contains(&self, name: &str) -> bool {
        self.get(name).is_some()
    }

    /// Iterates over `(name, value)` pairs in order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, Option<&str>)> {
        self.items.iter().map(|(n, v)| (n.as_str(), v.as_deref()))
    }

    /// Number of applied preferences.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// `true` if nothing was applied (in which case the header should be
    /// omitted).
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Records every preference from `prefs` whose name satisfies `supported`.
    /// Handy for servers that honour a fixed set of preferences wholesale.
    ///
    /// ```
    /// use httpprefer::{PreferenceApplied, Preferences};
    /// let prefs = Preferences::parse("return=minimal, foo, handling=strict");
    /// let mut applied = PreferenceApplied::new();
    /// applied.apply_supported(&prefs, |name| matches!(name, "return" | "handling"));
    /// assert_eq!(applied.to_string(), "return=minimal, handling=strict");
    /// ```
    pub fn apply_supported(
        &mut self,
        prefs: &Preferences,
        mut supported: impl FnMut(&str) -> bool,
    ) {
        for p in prefs {
            if supported(p.name()) {
                self.push(p);
            }
        }
    }
}

impl fmt::Display for PreferenceApplied {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, (n, v)) in self.items.iter().enumerate() {
            if i > 0 {
                f.write_str(", ")?;
            }
            f.write_str(n)?;
            if let Some(v) = v {
                f.write_str("=")?;
                write_word(f, v)?;
            }
        }
        Ok(())
    }
}

impl FromStr for PreferenceApplied {
    type Err = Infallible;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(Self::parse(s))
    }
}

/// Conversion helper for [`PreferenceApplied::push`]; you normally never name
/// this type directly.
#[derive(Debug, Clone)]
pub struct AppliedPref(Preference);

impl From<Preference> for AppliedPref {
    fn from(p: Preference) -> Self {
        AppliedPref(p)
    }
}

impl From<&Preference> for AppliedPref {
    fn from(p: &Preference) -> Self {
        AppliedPref(Preference {
            name: p.name.clone(),
            value: p.value.clone(),
            params: Vec::new(),
        })
    }
}

impl From<&str> for AppliedPref {
    #[track_caller]
    fn from(name: &str) -> Self {
        AppliedPref(Preference::new(name))
    }
}

impl From<crate::Return> for AppliedPref {
    fn from(r: crate::Return) -> Self {
        AppliedPref(r.into())
    }
}

impl From<crate::Handling> for AppliedPref {
    fn from(h: crate::Handling) -> Self {
        AppliedPref(h.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Handling, Return};

    #[test]
    fn push_replaces_same_name() {
        let mut a = PreferenceApplied::new();
        assert!(a.push(Return::Representation));
        assert!(!a.push(Return::Minimal));
        assert_eq!(a.len(), 1);
        assert_eq!(a.to_string(), "return=minimal");
    }

    #[test]
    fn params_are_dropped() {
        let p = Preference::new("foo")
            .with_value("a b")
            .with_param("x", Some("1"));
        let a = PreferenceApplied::new().with(&p);
        assert_eq!(a.to_string(), r#"foo="a b""#);
        let a = PreferenceApplied::parse("foo=1; x=2, bar");
        assert_eq!(a.to_string(), "foo=1, bar");
    }

    #[test]
    fn parse_and_lookup() {
        let a: PreferenceApplied = "Return=minimal, respond-async, junk junk".parse().unwrap();
        assert_eq!(a.get("RETURN"), Some(Some("minimal")));
        assert_eq!(a.get("respond-async"), Some(None));
        assert_eq!(a.get("junk"), None);
        assert!(!a.is_empty());
        let v: Vec<_> = a.iter().collect();
        assert_eq!(v, [("return", Some("minimal")), ("respond-async", None)]);
    }

    #[test]
    fn handling_and_owned_preference() {
        let a = PreferenceApplied::new()
            .with(Handling::Lenient)
            .with(Preference::new("wait").with_value("5"));
        assert_eq!(a.to_string(), "handling=lenient, wait=5");
    }

    #[test]
    fn empty() {
        let a = PreferenceApplied::new();
        assert!(a.is_empty());
        assert_eq!(a.to_string(), "");
    }

    #[test]
    #[should_panic(expected = "invalid preference name")]
    fn str_must_be_token() {
        let _ = PreferenceApplied::new().with("no way");
    }
}
