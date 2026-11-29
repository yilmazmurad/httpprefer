//! Low-level RFC 7240 / RFC 9110 syntax helpers: tokens, quoted strings and
//! the `Prefer` list grammar.
//!
//! ```text
//! Prefer     = 1#preference
//! preference = token [ BWS "=" BWS word ] *( OWS ";" [ OWS parameter ] )
//! parameter  = token [ BWS "=" BWS word ]
//! word       = token / quoted-string
//! ```

use std::fmt;

use crate::Preference;

/// Returns `true` if `b` is an RFC 9110 `tchar`.
pub(crate) fn is_tchar(b: u8) -> bool {
    matches!(
        b,
        b'!' | b'#'
            | b'$'
            | b'%'
            | b'&'
            | b'\''
            | b'*'
            | b'+'
            | b'-'
            | b'.'
            | b'^'
            | b'_'
            | b'`'
            | b'|'
            | b'~'
    ) || b.is_ascii_alphanumeric()
}

/// Returns `true` if `s` is a non-empty RFC 9110 `token`.
pub(crate) fn is_token(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(is_tchar)
}

/// Writes `value` as an RFC 9110 `word`: bare if it is a token, otherwise as a
/// quoted-string with `"` and `\` escaped.
pub(crate) fn write_word(f: &mut impl fmt::Write, value: &str) -> fmt::Result {
    if is_token(value) {
        return f.write_str(value);
    }
    f.write_char('"')?;
    for ch in value.chars() {
        if ch == '"' || ch == '\\' {
            f.write_char('\\')?;
        }
        f.write_char(ch)?;
    }
    f.write_char('"')
}

struct Cursor<'a> {
    src: &'a str,
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn peek(&self) -> Option<u8> {
        self.src.as_bytes().get(self.pos).copied()
    }

    fn bump(&mut self) {
        self.pos += 1;
    }

    fn eat(&mut self, b: u8) -> bool {
        if self.peek() == Some(b) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t')) {
            self.bump();
        }
    }

    fn token(&mut self) -> &'a str {
        let start = self.pos;
        while self.peek().is_some_and(is_tchar) {
            self.bump();
        }
        &self.src[start..self.pos]
    }

    /// Parses a `word`. An empty token yields `Some("")`; an unterminated
    /// quoted-string yields `None`.
    fn word(&mut self) -> Option<String> {
        if !self.eat(b'"') {
            return Some(self.token().to_owned());
        }
        let mut out = Vec::new();
        loop {
            match self.peek()? {
                b'"' => {
                    self.bump();
                    break;
                }
                b'\\' => {
                    self.bump();
                    out.push(self.peek()?);
                    self.bump();
                }
                b => {
                    out.push(b);
                    self.bump();
                }
            }
        }
        Some(
            String::from_utf8(out)
                .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()),
        )
    }

    /// Skips to the next top-level `,` (or the end), honouring quoted strings.
    fn recover(&mut self) {
        let mut in_quotes = false;
        while let Some(b) = self.peek() {
            match b {
                b'\\' if in_quotes => self.bump(),
                b'"' => in_quotes = !in_quotes,
                b',' if !in_quotes => return,
                _ => {}
            }
            self.bump();
        }
    }

    fn element(&mut self) -> Option<Preference> {
        let name = self.token();
        if name.is_empty() {
            return None;
        }
        let mut pref = Preference::new_unchecked(name.to_ascii_lowercase());
        self.skip_ws();
        if self.eat(b'=') {
            self.skip_ws();
            pref.value = non_empty(self.word()?);
        }
        loop {
            self.skip_ws();
            match self.peek() {
                None | Some(b',') => return Some(pref),
                Some(b';') => {
                    self.bump();
                    self.skip_ws();
                    if matches!(self.peek(), None | Some(b',' | b';')) {
                        continue;
                    }
                    let pname = self.token();
                    if pname.is_empty() {
                        return None;
                    }
                    let pname = pname.to_ascii_lowercase();
                    self.skip_ws();
                    let pvalue = if self.eat(b'=') {
                        self.skip_ws();
                        non_empty(self.word()?)
                    } else {
                        None
                    };
                    pref.params.push((pname, pvalue));
                }
                Some(_) => return None,
            }
        }
    }
}

fn non_empty(s: String) -> Option<String> {
    if s.is_empty() { None } else { Some(s) }
}

/// Parses one `Prefer` field value, calling `sink` for every syntactically
/// valid preference in order. Invalid list elements are skipped, as RFC 7240
/// asks servers to ignore what they do not understand.
pub(crate) fn parse_list(input: &str, mut sink: impl FnMut(Preference)) {
    let mut cur = Cursor { src: input, pos: 0 };
    loop {
        while matches!(cur.peek(), Some(b' ' | b'\t' | b',')) {
            cur.bump();
        }
        if cur.peek().is_none() {
            return;
        }
        match cur.element() {
            Some(p) => sink(p),
            None => cur.recover(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(s: &str) -> Vec<Preference> {
        let mut v = Vec::new();
        parse_list(s, |p| v.push(p));
        v
    }

    #[test]
    fn tokens() {
        assert!(is_token("respond-async"));
        assert!(is_token("a!#$%&'*+-.^_`|~9"));
        assert!(!is_token(""));
        assert!(!is_token("a b"));
        assert!(!is_token("a=b"));
        assert!(!is_token("ü"));
    }

    #[test]
    fn write_word_quotes_when_needed() {
        let mut s = String::new();
        write_word(&mut s, "minimal").unwrap();
        assert_eq!(s, "minimal");
        s.clear();
        write_word(&mut s, "a \"b\" \\c").unwrap();
        assert_eq!(s, r#""a \"b\" \\c""#);
        s.clear();
        write_word(&mut s, "").unwrap();
        assert_eq!(s, r#""""#);
    }

    #[test]
    fn simple_list() {
        let v = parse("respond-async, wait=100");
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].name(), "respond-async");
        assert_eq!(v[0].value(), None);
        assert_eq!(v[1].name(), "wait");
        assert_eq!(v[1].value(), Some("100"));
    }

    #[test]
    fn names_are_lowercased_values_kept() {
        let v = parse("Return=Minimal");
        assert_eq!(v[0].name(), "return");
        assert_eq!(v[0].value(), Some("Minimal"));
    }

    #[test]
    fn bws_around_equals() {
        let v = parse("wait \t= 10 ;  Foo = bar");
        assert_eq!(v[0].value(), Some("10"));
        assert_eq!(v[0].param("foo"), Some(Some("bar")));
    }

    #[test]
    fn quoted_values_with_separators() {
        let v = parse(r#"foo="a, b; c", bar="x\"y\\z""#);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].value(), Some("a, b; c"));
        assert_eq!(v[1].value(), Some(r#"x"y\z"#));
    }

    #[test]
    fn empty_values_are_no_value() {
        let v = parse(r#"a="", b=, c; p="""#);
        assert_eq!(v[0].value(), None);
        assert_eq!(v[1].value(), None);
        assert_eq!(v[2].param("p"), Some(None));
    }

    #[test]
    fn params_and_empty_params() {
        let v = parse("foo; ; bar=1;baz ;, x");
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].params().len(), 2);
        assert_eq!(v[0].param("bar"), Some(Some("1")));
        assert_eq!(v[0].param("baz"), Some(None));
        assert_eq!(v[0].param("nope"), None);
        assert_eq!(v[1].name(), "x");
    }

    #[test]
    fn empty_elements_and_whitespace() {
        assert!(parse("").is_empty());
        assert!(parse(" , ,, \t").is_empty());
        assert_eq!(parse(",,a,,b,").len(), 2);
    }

    #[test]
    fn invalid_elements_are_skipped() {
        let v = parse(r#"a b, =x, "q", ok, foo=bar baz, c;=1, d"#);
        let names: Vec<_> = v.iter().map(|p| p.name()).collect();
        assert_eq!(names, ["ok", "d"]);
    }

    #[test]
    fn invalid_quoted_with_comma_recovers_after_quote() {
        let v = parse(r#""x,y" junk, good"#);
        let names: Vec<_> = v.iter().map(|p| p.name()).collect();
        assert_eq!(names, ["good"]);
    }

    #[test]
    fn unterminated_quote_drops_rest() {
        let v = parse(r#"ok, bad="abc, more"#);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].name(), "ok");
    }

    #[test]
    fn utf8_in_quoted_string() {
        let v = parse(r#"note="çay ☕""#);
        assert_eq!(v[0].value(), Some("çay ☕"));
    }

    #[test]
    fn trailing_backslash_in_quote() {
        assert!(parse("a=\"abc\\").is_empty());
    }
}
