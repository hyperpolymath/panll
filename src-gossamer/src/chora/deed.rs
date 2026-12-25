// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2026 Jonathan D.A. Jewell (hyperpolymath) <j.d.a.jewell@open.ac.uk>

//! A reader for DEED documents.
//!
//! Follows the normative grammar `1-formats/deed/spec/abnf/deed.abnf`
//! (v2.0.0) in `metadatastician/standards`. It parses; it does not lint.
//! The checks the grammar itself makes are made here: the SPDX header, the
//! six doc-heads, the four string escapes, lowercase `#uuid` hex with
//! version 5 or 8 and variant 10, `#u8` bodies that carry a domain, no tabs
//! as separators, no line over 998 octets, exactly one `:schema-version`
//! string in the form, and nothing after the closing `)`.
//!
//! What a field *means* (identity fields, `#u5` refused there) is the
//! caller's concern: see [`super::ChoraId`].

use std::fmt;

/// The longest line the grammar allows, in octets, line-end excluded.
const MAX_LINE_OCTETS: usize = 998;

/// The six doc-heads of `deed.abnf` v2.0.0.
const DOC_HEADS: &[&str] = &[
    "estate-deed",
    "repo-deed",
    "estate-atlas-deed",
    "praxis-deed",
    "contractile-deed",
    "descriptile-deed",
];

/// A value in a field or list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    /// `"…"`, with its escapes decoded.
    Str(String),
    /// A bare symbol, e.g. `github` or `Type.Software.Library`.
    Sym(String),
    /// An integer, kept as written (leading zeros are not octal).
    Int(String),
    /// `#t` or `#f`.
    Bool(bool),
    /// `#u5"…"`: the body, a v5 preimage. Legal outside identity fields.
    U5(String),
    /// `#u8"domain:name"`: the body, an ADR-008 profile C preimage.
    U8(String),
    /// `#uuid"…"`: an opaque, already-minted id (lowercase).
    Uuid(String),
    /// `'sym` or `'(…)`.
    Quoted(Box<Value>),
    /// `(v v …)`.
    List(Vec<Value>),
}

impl Value {
    /// The text of a string value.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }

    /// The name of a symbol value.
    pub fn as_sym(&self) -> Option<&str> {
        match self {
            Value::Sym(s) => Some(s),
            _ => None,
        }
    }
}

/// A field or a nested clause.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    /// `:keyword value [!]`. The key is stored without its `:`.
    Field {
        key: String,
        value: Value,
        bang: bool,
    },
    /// `(symbol …)`.
    Clause(Clause),
}

/// A clause: `(head item …)`. The top-level form is a clause whose head is
/// the doc-head.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clause {
    pub head: String,
    pub items: Vec<Item>,
}

impl Clause {
    /// The value of the first field named `key` (without its `:`).
    pub fn field(&self, key: &str) -> Option<&Value> {
        self.items.iter().find_map(|item| match item {
            Item::Field { key: k, value, .. } if k == key => Some(value),
            _ => None,
        })
    }

    /// Every clause directly inside this one with the given head.
    pub fn clauses<'a>(&'a self, head: &'a str) -> impl Iterator<Item = &'a Clause> + 'a {
        self.items.iter().filter_map(move |item| match item {
            Item::Clause(c) if c.head == head => Some(c),
            _ => None,
        })
    }

    /// The first clause directly inside this one with the given head.
    pub fn clause<'a>(&'a self, head: &'a str) -> Option<&'a Clause> {
        self.clauses(head).next()
    }
}

/// A parsed deed: its SPDX header lines and its one form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deed {
    /// The header lines, each starting `;; SPDX-`.
    pub header: Vec<String>,
    /// The form. `form.head` is the doc-head.
    pub form: Clause,
}

/// A parse failure, with the 1-based line and column where it was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub line: usize,
    pub col: usize,
    pub message: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}: {}", self.line, self.col, self.message)
    }
}

impl std::error::Error for ParseError {}

/// Parse a whole deed.
pub fn parse(text: &str) -> Result<Deed, ParseError> {
    check_line_lengths(text)?;
    let mut p = Parser {
        src: text.as_bytes(),
        pos: 0,
    };
    let header = p.header()?;
    p.opt_sep()?;
    let form = p.form()?;
    p.opt_sep()?;
    if p.pos != p.src.len() {
        return Err(p.error("content after the closing `)` of the form"));
    }
    let versions = form
        .items
        .iter()
        .filter(|i| matches!(i, Item::Field { key, .. } if key == "schema-version"))
        .count();
    if versions != 1 {
        return Err(ParseError {
            line: 1,
            col: 1,
            message: format!("the form must have exactly one :schema-version, found {versions}"),
        });
    }
    if !matches!(form.field("schema-version"), Some(Value::Str(_))) {
        return Err(ParseError {
            line: 1,
            col: 1,
            message: ":schema-version must be a string".into(),
        });
    }
    Ok(Deed { header, form })
}

fn check_line_lengths(text: &str) -> Result<(), ParseError> {
    for (n, line) in text.split('\n').enumerate() {
        let len = line.strip_suffix('\r').unwrap_or(line).len();
        if len > MAX_LINE_OCTETS {
            return Err(ParseError {
                line: n + 1,
                col: MAX_LINE_OCTETS + 1,
                message: format!("line is {len} octets; the limit is {MAX_LINE_OCTETS}"),
            });
        }
    }
    Ok(())
}

struct Parser<'a> {
    src: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn error(&self, message: impl Into<String>) -> ParseError {
        let before = &self.src[..self.pos.min(self.src.len())];
        let line = before.iter().filter(|&&b| b == b'\n').count() + 1;
        let line_start = before
            .iter()
            .rposition(|&b| b == b'\n')
            .map(|i| i + 1)
            .unwrap_or(0);
        let col = String::from_utf8_lossy(&before[line_start..])
            .chars()
            .count()
            + 1;
        ParseError {
            line,
            col,
            message: message.into(),
        }
    }

    fn peek(&self) -> Option<u8> {
        self.src.get(self.pos).copied()
    }

    fn starts_with(&self, s: &str) -> bool {
        self.src[self.pos..].starts_with(s.as_bytes())
    }

    /// `line-end = CRLF / LF`. Returns false if none is here.
    fn line_end(&mut self) -> bool {
        if self.starts_with("\r\n") {
            self.pos += 2;
            true
        } else if self.peek() == Some(b'\n') {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    /// The rest of a comment or header line: `*text-char line-end`.
    /// `text-char` is printable UTF-8 or SP; no DEL, no C0 control.
    fn rest_of_line(&mut self) -> Result<String, ParseError> {
        let start = self.pos;
        loop {
            match self.peek() {
                None => return Err(self.error("a comment or header line must end in a line-end")),
                Some(b'\n') | Some(b'\r') => break,
                Some(b) if b < 0x20 || b == 0x7f => {
                    return Err(self.error(format!(
                        "control character 0x{b:02x} in a comment or header line"
                    )))
                }
                Some(_) => self.pos += 1,
            }
        }
        let text = std::str::from_utf8(&self.src[start..self.pos])
            .map_err(|_| self.error("invalid UTF-8"))?
            .to_string();
        if !self.line_end() {
            return Err(self.error("a bare CR is not a line-end"));
        }
        Ok(text)
    }

    /// `header = 1*spdx-line`, `spdx-line = ";;" SP "SPDX-" 1*text-char line-end`.
    fn header(&mut self) -> Result<Vec<String>, ParseError> {
        let mut lines = Vec::new();
        while self.starts_with(";; SPDX-") {
            let start = self.pos;
            let rest = self.rest_of_line()?;
            if rest.len() <= ";; SPDX-".len() {
                self.pos = start;
                return Err(self.error("an SPDX header line needs text after `SPDX-`"));
            }
            lines.push(rest);
        }
        if lines.is_empty() {
            return Err(self.error("a deed starts with at least one `;; SPDX-` header line"));
        }
        Ok(lines)
    }

    /// `token-sep = 1*(SP / line-end / comment)`. Returns whether any was read.
    fn opt_sep(&mut self) -> Result<bool, ParseError> {
        let start = self.pos;
        loop {
            match self.peek() {
                Some(b' ') => self.pos += 1,
                Some(b'\t') => return Err(self.error("a tab is not a separator; use spaces")),
                Some(b';') => {
                    self.rest_of_line()?;
                }
                Some(b'\n') | Some(b'\r') => {
                    if !self.line_end() {
                        return Err(self.error("a bare CR is not a line-end"));
                    }
                }
                _ => break,
            }
        }
        Ok(self.pos > start)
    }

    fn eat(&mut self, byte: u8) -> Result<(), ParseError> {
        if self.peek() == Some(byte) {
            self.pos += 1;
            Ok(())
        } else {
            Err(self.error(format!("expected `{}`", byte as char)))
        }
    }

    /// `form = "(" doc-head 1*(token-sep (field / clause)) [token-sep] ")"`.
    fn form(&mut self) -> Result<Clause, ParseError> {
        self.eat(b'(')?;
        let at = self.pos;
        let head = self.symbol()?;
        if !DOC_HEADS.contains(&head.as_str()) {
            self.pos = at;
            return Err(self.error(format!("`{head}` is not a doc-head")));
        }
        let items = self.items()?;
        if items.is_empty() {
            return Err(self.error("a form needs at least one field or clause"));
        }
        Ok(Clause { head, items })
    }

    /// The `*(token-sep (field / clause)) [token-sep] ")"` tail of a form or
    /// clause, including the closing paren.
    fn items(&mut self) -> Result<Vec<Item>, ParseError> {
        let mut items = Vec::new();
        loop {
            let had_sep = self.opt_sep()?;
            match self.peek() {
                Some(b')') => {
                    self.pos += 1;
                    return Ok(items);
                }
                None => return Err(self.error("unclosed `(`")),
                Some(_) if !had_sep => return Err(self.error("expected a separator")),
                Some(b':') => items.push(self.field()?),
                Some(b'(') => items.push(Item::Clause(self.clause()?)),
                Some(_) => return Err(self.error("expected a field (`:key value`) or a clause")),
            }
        }
    }

    /// `field = keyword token-sep value [token-sep bang]`.
    fn field(&mut self) -> Result<Item, ParseError> {
        self.eat(b':')?;
        let key = self.symbol()?;
        if !self.opt_sep()? {
            return Err(self.error(format!("expected a separator after :{key}")));
        }
        let value = self.value()?;
        // The bang is "!" standing alone after a separator.
        let save = self.pos;
        let mut bang = false;
        if self.opt_sep()? && self.peek() == Some(b'!') {
            let after = self.src.get(self.pos + 1).copied();
            if matches!(after, None | Some(b' ' | b'\n' | b'\r' | b')' | b';')) {
                self.pos += 1;
                bang = true;
            }
        }
        if !bang {
            self.pos = save;
        }
        Ok(Item::Field { key, value, bang })
    }

    /// `clause = "(" symbol *(token-sep (field / clause)) [token-sep] ")"`.
    fn clause(&mut self) -> Result<Clause, ParseError> {
        self.eat(b'(')?;
        let head = self.symbol()?;
        let items = self.items()?;
        Ok(Clause { head, items })
    }

    /// `symbol = ALPHA *(ALPHA / DIGIT / "." / "*" / "/" / "<" / ">" / "=" / "!" / "?" / "+" / "-" / "_")`.
    fn symbol(&mut self) -> Result<String, ParseError> {
        let start = self.pos;
        match self.peek() {
            Some(b) if b.is_ascii_alphabetic() => self.pos += 1,
            _ => return Err(self.error("expected a symbol")),
        }
        while let Some(b) = self.peek() {
            if b.is_ascii_alphanumeric() || b".*/<>=!?+-_".contains(&b) {
                self.pos += 1;
            } else {
                break;
            }
        }
        Ok(String::from_utf8_lossy(&self.src[start..self.pos]).into_owned())
    }

    fn value(&mut self) -> Result<Value, ParseError> {
        match self.peek() {
            Some(b'"') => Ok(Value::Str(self.string()?)),
            Some(b'(') => self.list(),
            Some(b'\'') => {
                self.pos += 1;
                match self.peek() {
                    Some(b'(') => Ok(Value::Quoted(Box::new(self.list()?))),
                    Some(b) if b.is_ascii_alphabetic() => {
                        Ok(Value::Quoted(Box::new(Value::Sym(self.symbol()?))))
                    }
                    _ => Err(self.error(
                        "only a symbol or a list may be quoted, with nothing between `'` and it",
                    )),
                }
            }
            Some(b'#') => self.hash_value(),
            Some(b'-') | Some(b'0'..=b'9') => {
                let start = self.pos;
                if self.peek() == Some(b'-') {
                    self.pos += 1;
                }
                let digits = self.pos;
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
                if self.pos == digits {
                    return Err(self.error("expected digits"));
                }
                Ok(Value::Int(
                    String::from_utf8_lossy(&self.src[start..self.pos]).into_owned(),
                ))
            }
            Some(b) if b.is_ascii_alphabetic() => Ok(Value::Sym(self.symbol()?)),
            _ => Err(self.error("expected a value")),
        }
    }

    /// `#t`, `#f`, `#u5"…"`, `#u8"…"`, `#uuid"…"`.
    fn hash_value(&mut self) -> Result<Value, ParseError> {
        let at = self.pos;
        let value = if self.starts_with("#uuid\"") {
            self.pos += "#uuid".len();
            let body = self.string()?;
            if !is_uuid_hex(&body) {
                self.pos = at;
                return Err(self.error(format!(
                    "#uuid\"{body}\" is not lowercase 8-4-4-4-12 hex with version 5 or 8 and variant 10"
                )));
            }
            Value::Uuid(body)
        } else if self.starts_with("#u8\"") {
            self.pos += "#u8".len();
            let body = self.string()?;
            if u8_domain(&body).is_none() {
                self.pos = at;
                return Err(self.error(format!(
                    "#u8\"{body}\" needs a body `domain:name` with a non-empty printable ASCII domain"
                )));
            }
            Value::U8(body)
        } else if self.starts_with("#u5\"") {
            self.pos += "#u5".len();
            Value::U5(self.string()?)
        } else if self.starts_with("#t") {
            self.pos += 2;
            Value::Bool(true)
        } else if self.starts_with("#f") {
            self.pos += 2;
            Value::Bool(false)
        } else {
            return Err(self.error("expected #t, #f, #u5\"…\", #u8\"…\" or #uuid\"…\""));
        };
        // `#t` must not run into a symbol (`#true` is not a boolean).
        if let Some(b) = self.peek() {
            if b.is_ascii_alphanumeric() {
                self.pos = at;
                return Err(self.error("unexpected text after a # literal"));
            }
        }
        Ok(value)
    }

    /// `list = "(" [token-sep] [value *(token-sep value)] [token-sep] ")"`.
    fn list(&mut self) -> Result<Value, ParseError> {
        self.eat(b'(')?;
        let mut values = Vec::new();
        loop {
            let had_sep = self.opt_sep()?;
            match self.peek() {
                Some(b')') => {
                    self.pos += 1;
                    return Ok(Value::List(values));
                }
                None => return Err(self.error("unclosed list")),
                Some(_) if !values.is_empty() && !had_sep => {
                    return Err(self.error("expected a separator between list values"))
                }
                Some(_) => values.push(self.value()?),
            }
        }
    }

    /// `string = DQUOTE *(str-char / escape) DQUOTE`, escapes `\" \\ \n \t`.
    fn string(&mut self) -> Result<String, ParseError> {
        self.eat(b'"')?;
        let mut out: Vec<u8> = Vec::new();
        loop {
            match self.peek() {
                None => return Err(self.error("unterminated string")),
                Some(b'"') => {
                    self.pos += 1;
                    break;
                }
                Some(b'\\') => {
                    let esc = self.src.get(self.pos + 1).copied();
                    let decoded = match esc {
                        Some(b'"') => b'"',
                        Some(b'\\') => b'\\',
                        Some(b'n') => b'\n',
                        Some(b't') => b'\t',
                        _ => {
                            return Err(self
                                .error("invalid escape: only \\\" \\\\ \\n and \\t are allowed"))
                        }
                    };
                    out.push(decoded);
                    self.pos += 2;
                }
                Some(b) if b < 0x20 || b == 0x7f => {
                    return Err(self.error(format!("control character 0x{b:02x} in a string")))
                }
                Some(b) => {
                    out.push(b);
                    self.pos += 1;
                }
            }
        }
        String::from_utf8(out).map_err(|_| self.error("invalid UTF-8 in a string"))
    }
}

/// `uuid-hex`: lowercase 8-4-4-4-12, version digit 5 or 8, variant 8/9/a/b.
pub fn is_uuid_hex(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 36 {
        return false;
    }
    for (i, &c) in b.iter().enumerate() {
        let ok = match i {
            8 | 13 | 18 | 23 => c == b'-',
            _ => c.is_ascii_digit() || (b'a'..=b'f').contains(&c),
        };
        if !ok {
            return false;
        }
    }
    matches!(b[14], b'5' | b'8') && matches!(b[19], b'8' | b'9' | b'a' | b'b')
}

/// The domain of a `#u8` body: the text before the first `:`, if it is
/// non-empty printable ASCII (`%x21-7E`).
pub fn u8_domain(body: &str) -> Option<&str> {
    let (domain, _) = body.split_once(':')?;
    if domain.is_empty() || !domain.bytes().all(|b| (0x21..=0x7e).contains(&b)) {
        return None;
    }
    Some(domain)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = ";; SPDX-License-Identifier: MPL-2.0\n";

    fn deed(body: &str) -> Result<Deed, ParseError> {
        parse(&format!("{HEAD}{body}"))
    }

    #[test]
    fn parses_fields_clauses_and_every_value_kind() {
        let d = deed(concat!(
            "; a comment\n",
            "(repo-deed\n",
            "  :schema-version \"1.0.0\"\n",
            "  :canonical-name \"panll\"\n",
            "  :repo-uuid #uuid\"7c88fa4f-896d-8d24-8389-196be4697013\"\n",
            "  :legacy #u5\"estate/chora\"\n",
            "  :preimage #u8\"gv-clade-index:github.com/hyperpolymath/panll\"\n",
            "  :count 007 :neg -3 :on #t :off #f\n",
            "  :tags (a b \"c\") :quoted 'sym :qlist '(x y)\n",
            "  :empty ()\n",
            "  :multi (\n    one\n    two)\n",
            "  (identity :owner \"hyperpolymath\" :primary-forge github)\n",
            "  (clade (placement :scheme clade-12 :category nl)))\n",
        ))
        .expect("parses");
        let f = &d.form;
        assert_eq!(f.head, "repo-deed");
        assert_eq!(f.field("canonical-name"), Some(&Value::Str("panll".into())));
        assert_eq!(
            f.field("repo-uuid"),
            Some(&Value::Uuid("7c88fa4f-896d-8d24-8389-196be4697013".into()))
        );
        assert_eq!(f.field("legacy"), Some(&Value::U5("estate/chora".into())));
        assert!(matches!(f.field("preimage"), Some(Value::U8(_))));
        assert_eq!(f.field("count"), Some(&Value::Int("007".into())));
        assert_eq!(f.field("neg"), Some(&Value::Int("-3".into())));
        assert_eq!(f.field("on"), Some(&Value::Bool(true)));
        assert_eq!(f.field("off"), Some(&Value::Bool(false)));
        assert_eq!(
            f.field("tags"),
            Some(&Value::List(vec![
                Value::Sym("a".into()),
                Value::Sym("b".into()),
                Value::Str("c".into())
            ]))
        );
        assert_eq!(
            f.field("quoted"),
            Some(&Value::Quoted(Box::new(Value::Sym("sym".into()))))
        );
        assert_eq!(f.field("empty"), Some(&Value::List(vec![])));
        assert!(matches!(f.field("multi"), Some(Value::List(v)) if v.len() == 2));
        let identity = f.clause("identity").expect("identity clause");
        assert_eq!(
            identity.field("owner").and_then(Value::as_str),
            Some("hyperpolymath")
        );
        assert_eq!(
            identity.field("primary-forge").and_then(Value::as_sym),
            Some("github")
        );
        let placement = f.clause("clade").and_then(|c| c.clause("placement"));
        assert_eq!(
            placement
                .and_then(|p| p.field("category"))
                .and_then(Value::as_sym),
            Some("nl")
        );
    }

    #[test]
    fn decodes_the_four_escapes_only() {
        let d = deed("(praxis-deed :schema-version \"1\" :s \"a\\\"b\\\\c\\nd\\te\")\n").unwrap();
        assert_eq!(
            d.form.field("s").and_then(Value::as_str),
            Some("a\"b\\c\nd\te")
        );
        let err = deed("(praxis-deed :schema-version \"1\" :s \"\\r\")\n").unwrap_err();
        assert!(err.message.contains("invalid escape"), "{err}");
    }

    #[test]
    fn refuses_what_the_grammar_refuses() {
        // A valid id with the version nibble set to 4, which no id may carry.
        const VALID: &str = "7c88fa4f-896d-8d24-8389-196be4697013";
        let v4 = VALID.replacen("-8d24-", "-4d24-", 1);
        let v4_case = format!("(repo-deed :schema-version \"1\" :id #uuid\"{v4}\")");
        let cases: &[(&str, &str)] = &[
            ("(repo-deed :schema-version \"1\")", ""), // ok baseline, checked below
            ("(not-a-head :schema-version \"1\")", "not a doc-head"),
            ("(repo-deed :canonical-name \"x\")", "exactly one :schema-version"),
            (
                "(repo-deed :schema-version \"1\" :schema-version \"2\")",
                "exactly one :schema-version",
            ),
            ("(repo-deed :schema-version 1)", "must be a string"),
            ("(repo-deed\t:schema-version \"1\")", "tab"),
            ("(repo-deed :schema-version \"1\") trailing", "after the closing"),
            ("(repo-deed :schema-version \"1\"", "unclosed"),
            ("(repo-deed :schema-version \"1\" :x key = value)", "expected a field"),
            (
                "(repo-deed :schema-version \"1\" :id #uuid\"7C88FA4F-896D-8D24-8389-196BE4697013\")",
                "lowercase",
            ),
            (
                &v4_case,
                "version 5 or 8",
            ),
            ("(repo-deed :schema-version \"1\" :id #u8\"no-colon\")", "domain:name"),
            ("(repo-deed :schema-version \"1\" :id #u8\":name\")", "domain:name"),
            ("(repo-deed :schema-version \"1\" :b #true)", "after a # literal"),
            ("(repo-deed :schema-version \"1\" :q '\"str\")", "quoted"),
            ("(repo-deed :schema-version \"1\" :q ' sym)", "quoted"),
            ("(repo-deed :schema-version \"1\":x 1)", "separator"),
        ];
        for (body, want) in cases {
            let result = deed(&format!("{body}\n"));
            if want.is_empty() {
                assert!(result.is_ok(), "{body}: {result:?}");
            } else {
                let err = result.expect_err(body);
                assert!(
                    err.message.contains(want),
                    "{body}: got `{err}`, wanted `{want}`"
                );
            }
        }
    }

    #[test]
    fn requires_an_spdx_header() {
        let err = parse("(repo-deed :schema-version \"1\")\n").unwrap_err();
        assert!(err.message.contains("SPDX"), "{err}");
        let err = parse(";; not spdx\n(repo-deed :schema-version \"1\")\n").unwrap_err();
        assert!(err.message.contains("SPDX"), "{err}");
    }

    #[test]
    fn enforces_the_line_limit() {
        let long = "x".repeat(999);
        let err = deed(&format!(
            "(repo-deed :schema-version \"1\" :s \"{long}\")\n"
        ))
        .unwrap_err();
        assert!(err.message.contains("998"), "{err}");
        assert_eq!(err.line, 2);
    }

    #[test]
    fn reads_a_bang_only_standing_alone() {
        let d = deed("(contractile-deed :schema-version \"1\" (rule :id r1 !))\n").unwrap();
        let rule = d.form.clause("rule").unwrap();
        assert!(matches!(&rule.items[0], Item::Field { bang: true, .. }));
        let d = deed("(contractile-deed :schema-version \"1\" (rule :id r1!))\n").unwrap();
        let rule = d.form.clause("rule").unwrap();
        assert!(
            matches!(&rule.items[0], Item::Field { bang: false, value: Value::Sym(s), .. } if s == "r1!")
        );
    }

    #[test]
    fn reports_line_and_column() {
        let err = deed("(repo-deed :schema-version \"1\"\n  :bad #x)\n").unwrap_err();
        assert_eq!((err.line, err.col), (3, 8), "{err}");
    }
}
