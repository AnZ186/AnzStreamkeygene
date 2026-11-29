//! Python-compatible JSON support.
//!
//! Two different jobs live here:
//!
//! 1. **Writing** — `json.dump` with default arguments, reproduced byte for
//!    byte (insertion order, `": "` / `", "` separators, `ensure_ascii=True`,
//!    no trailing newline). `save_config` output is a parity unit.
//! 2. **Reading** — `json.load` accepts `NaN`/`Infinity`/`-Infinity`, keeps the
//!    last of duplicate keys, and Python semantics for truthiness are needed by
//!    `load_config`. `serde_json` rejects those tokens, so config documents are
//!    parsed into [`PyValue`] with a small lenient parser.

/// A JSON value with Python's semantics preserved.
#[derive(Debug, Clone, PartialEq)]
pub enum PyValue {
    Null,
    Bool(bool),
    Int(i128),
    Float(f64),
    Str(String),
    List(Vec<PyValue>),
    /// Insertion-ordered; a duplicate key keeps its first position and the
    /// last value, exactly like `dict`.
    Dict(Vec<(String, PyValue)>),
}

impl PyValue {
    /// Python truthiness for a JSON value.
    pub fn truthy(&self) -> bool {
        match self {
            PyValue::Null => false,
            PyValue::Bool(value) => *value,
            PyValue::Int(value) => *value != 0,
            // `bool(float("nan"))` is True; `nan != 0.0` is true.
            PyValue::Float(value) => *value != 0.0,
            PyValue::Str(value) => !value.is_empty(),
            PyValue::List(value) => !value.is_empty(),
            PyValue::Dict(value) => !value.is_empty(),
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            PyValue::Str(value) => Some(value),
            _ => None,
        }
    }

    /// `dict.get(key)` / `list[key]`-style lookup for object values.
    pub fn get(&self, key: &str) -> Option<&PyValue> {
        match self {
            PyValue::Dict(entries) => entries
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value),
            _ => None,
        }
    }
}

/// Failure while reading a JSON document.
#[derive(Debug)]
pub struct ParseError {
    pub message: String,
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ParseError {}

/// Parse a JSON document with CPython's `json.loads` extensions.
pub fn parse(text: &str) -> Result<PyValue, ParseError> {
    let mut parser = Parser {
        text,
        bytes: text.as_bytes(),
        pos: 0,
    };
    parser.skip_whitespace();
    let value = parser.value()?;
    parser.skip_whitespace();
    if parser.pos != parser.bytes.len() {
        return Err(parser.error("Extra data"));
    }
    Ok(value)
}

struct Parser<'a> {
    text: &'a str,
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn error(&self, message: &str) -> ParseError {
        let (line, column) = self.line_column();
        ParseError {
            message: format!("{message}: line {line} column {column}"),
        }
    }

    fn line_column(&self) -> (usize, usize) {
        let mut line = 1;
        let mut column = 1;
        for ch in self.text[..self.pos.min(self.text.len())].chars() {
            if ch == '\n' {
                line += 1;
                column = 1;
            } else {
                column += 1;
            }
        }
        (line, column)
    }

    fn skip_whitespace(&mut self) {
        while let Some(byte) = self.bytes.get(self.pos) {
            if matches!(byte, b' ' | b'\t' | b'\n' | b'\r') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn value(&mut self) -> Result<PyValue, ParseError> {
        self.skip_whitespace();
        let byte = *self
            .bytes
            .get(self.pos)
            .ok_or_else(|| self.error("Expecting value"))?;
        match byte {
            b'{' => self.object(),
            b'[' => self.list(),
            b'"' => Ok(PyValue::Str(self.string()?)),
            b't' => {
                self.expect_word("true")?;
                Ok(PyValue::Bool(true))
            }
            b'f' => {
                self.expect_word("false")?;
                Ok(PyValue::Bool(false))
            }
            b'n' => {
                self.expect_word("null")?;
                Ok(PyValue::Null)
            }
            b'N' => {
                self.expect_word("NaN")?;
                Ok(PyValue::Float(f64::NAN))
            }
            b'I' => {
                self.expect_word("Infinity")?;
                Ok(PyValue::Float(f64::INFINITY))
            }
            b'-' if self.bytes[self.pos..].starts_with(b"-Infinity") => {
                self.pos += "-Infinity".len();
                Ok(PyValue::Float(f64::NEG_INFINITY))
            }
            _ => self.number(),
        }
    }

    fn expect_word(&mut self, word: &str) -> Result<(), ParseError> {
        if self.bytes[self.pos..].starts_with(word.as_bytes()) {
            self.pos += word.len();
            Ok(())
        } else {
            Err(self.error("Expecting value"))
        }
    }

    fn number(&mut self) -> Result<PyValue, ParseError> {
        let start = self.pos;
        if self.bytes.get(self.pos) == Some(&b'-') {
            self.pos += 1;
        }
        match self.bytes.get(self.pos) {
            Some(b'0') => self.pos += 1,
            Some(b'1'..=b'9') => {
                while matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err(self.error("Expecting value")),
        }
        let mut is_float = false;
        if self.bytes.get(self.pos) == Some(&b'.') {
            is_float = true;
            self.pos += 1;
            if !matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                return Err(self.error("Expecting value"));
            }
            while matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.bytes.get(self.pos), Some(b'e' | b'E')) {
            is_float = true;
            self.pos += 1;
            if matches!(self.bytes.get(self.pos), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                return Err(self.error("Expecting value"));
            }
            while matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        let literal = &self.text[start..self.pos];
        if !is_float {
            if let Ok(value) = literal.parse::<i128>() {
                return Ok(PyValue::Int(value));
            }
        }
        literal
            .parse::<f64>()
            .map(PyValue::Float)
            .map_err(|_| self.error("Expecting value"))
    }

    fn string(&mut self) -> Result<String, ParseError> {
        self.pos += 1; // opening quote
        let mut out = String::new();
        loop {
            let byte = *self
                .bytes
                .get(self.pos)
                .ok_or_else(|| self.error("Unterminated string starting at"))?;
            match byte {
                b'"' => {
                    self.pos += 1;
                    return Ok(out);
                }
                b'\\' => {
                    self.pos += 1;
                    self.escape(&mut out)?;
                }
                0x00..=0x1f => return Err(self.error("Invalid control character at")),
                _ => {
                    let start = self.pos;
                    while let Some(byte) = self.bytes.get(self.pos) {
                        if matches!(byte, b'"' | b'\\') || *byte < 0x20 {
                            break;
                        }
                        self.pos += 1;
                    }
                    out.push_str(&self.text[start..self.pos]);
                }
            }
        }
    }

    fn escape(&mut self, out: &mut String) -> Result<(), ParseError> {
        let byte = *self
            .bytes
            .get(self.pos)
            .ok_or_else(|| self.error("Unterminated string starting at"))?;
        self.pos += 1;
        match byte {
            b'"' => out.push('"'),
            b'\\' => out.push('\\'),
            b'/' => out.push('/'),
            b'b' => out.push('\u{08}'),
            b'f' => out.push('\u{0c}'),
            b'n' => out.push('\n'),
            b'r' => out.push('\r'),
            b't' => out.push('\t'),
            b'u' => self.unicode_escape(out)?,
            _ => return Err(self.error("Invalid \\escape")),
        }
        Ok(())
    }

    fn unicode_escape(&mut self, out: &mut String) -> Result<(), ParseError> {
        let high = self.hex4()?;
        let code_point = if (0xD800..=0xDBFF).contains(&high) {
            if self.bytes[self.pos..].starts_with(b"\\u") {
                let saved = self.pos;
                self.pos += 2;
                let low = self.hex4()?;
                if (0xDC00..=0xDFFF).contains(&low) {
                    0x10000 + ((u32::from(high) - 0xD800) << 10) + (u32::from(low) - 0xDC00)
                } else {
                    self.pos = saved;
                    0xFFFD
                }
            } else {
                0xFFFD
            }
        } else if (0xDC00..=0xDFFF).contains(&high) {
            0xFFFD
        } else {
            u32::from(high)
        };
        out.push(char::from_u32(code_point).unwrap_or('\u{FFFD}'));
        Ok(())
    }

    fn hex4(&mut self) -> Result<u16, ParseError> {
        let slice = self
            .bytes
            .get(self.pos..self.pos + 4)
            .ok_or_else(|| self.error("Invalid \\uXXXX escape"))?;
        let text = std::str::from_utf8(slice).map_err(|_| self.error("Invalid \\uXXXX escape"))?;
        let value =
            u16::from_str_radix(text, 16).map_err(|_| self.error("Invalid \\uXXXX escape"))?;
        self.pos += 4;
        Ok(value)
    }

    fn list(&mut self) -> Result<PyValue, ParseError> {
        self.pos += 1; // '['
        let mut items = Vec::new();
        self.skip_whitespace();
        if self.bytes.get(self.pos) == Some(&b']') {
            self.pos += 1;
            return Ok(PyValue::List(items));
        }
        loop {
            items.push(self.value()?);
            self.skip_whitespace();
            match self.bytes.get(self.pos) {
                Some(b',') => {
                    self.pos += 1;
                    self.skip_whitespace();
                    if self.bytes.get(self.pos) == Some(&b']') {
                        return Err(self.error("Expecting value"));
                    }
                }
                Some(b']') => {
                    self.pos += 1;
                    return Ok(PyValue::List(items));
                }
                _ => return Err(self.error("Expecting ',' delimiter")),
            }
        }
    }

    fn object(&mut self) -> Result<PyValue, ParseError> {
        self.pos += 1; // '{'
        let mut entries: Vec<(String, PyValue)> = Vec::new();
        self.skip_whitespace();
        if self.bytes.get(self.pos) == Some(&b'}') {
            self.pos += 1;
            return Ok(PyValue::Dict(entries));
        }
        loop {
            self.skip_whitespace();
            if self.bytes.get(self.pos) != Some(&b'"') {
                return Err(self.error("Expecting property name enclosed in double quotes"));
            }
            let key = self.string()?;
            self.skip_whitespace();
            if self.bytes.get(self.pos) != Some(&b':') {
                return Err(self.error("Expecting ':' delimiter"));
            }
            self.pos += 1;
            let value = self.value()?;
            if let Some(existing) = entries.iter_mut().find(|(name, _)| *name == key) {
                existing.1 = value;
            } else {
                entries.push((key, value));
            }
            self.skip_whitespace();
            match self.bytes.get(self.pos) {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(PyValue::Dict(entries));
                }
                _ => return Err(self.error("Expecting ',' delimiter")),
            }
        }
    }
}

/// Escape a string the way `json.dump(..., ensure_ascii=True)` does.
pub fn escape_json_string(value: &str, out: &mut String) {
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if (ch as u32) < 0x20 || (ch as u32) >= 0x7f => {
                let code_point = ch as u32;
                if code_point <= 0xFFFF {
                    out.push_str(&format!("\\u{code_point:04x}"));
                } else {
                    let value = code_point - 0x10000;
                    let high = 0xD800 + (value >> 10);
                    let low = 0xDC00 + (value & 0x3FF);
                    out.push_str(&format!("\\u{high:04x}\\u{low:04x}"));
                }
            }
            ch => out.push(ch),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn escaped(value: &str) -> String {
        let mut out = String::new();
        escape_json_string(value, &mut out);
        out
    }

    #[test]
    fn escapes_like_python() {
        assert_eq!(escaped("plain"), "plain");
        assert_eq!(escaped("a\"b"), "a\\\"b");
        assert_eq!(escaped("a\\b"), "a\\\\b");
        assert_eq!(escaped("a\nb"), "a\\nb");
        assert_eq!(escaped("\u{7f}"), "\\u007f");
        assert_eq!(escaped("é"), "\\u00e9");
        assert_eq!(escaped("😀"), "\\ud83d\\ude00");
        assert_eq!(escaped("/"), "/");
    }

    #[test]
    fn parses_python_extensions() {
        let value = parse(r#"{"a": NaN, "b": Infinity, "c": -Infinity}"#).unwrap();
        assert!(value.truthy());
        assert!(value.get("a").unwrap().truthy());
    }

    #[test]
    fn last_duplicate_key_wins_and_keeps_position() {
        let value = parse(r#"{"a": 1, "b": 2, "a": 3}"#).unwrap();
        let PyValue::Dict(entries) = value else {
            panic!("expected object");
        };
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].0, "a");
        assert_eq!(entries[0].1, PyValue::Int(3));
    }

    #[test]
    fn rejects_trailing_data() {
        assert!(parse("{} {}").is_err());
        assert!(parse("").is_err());
    }

    #[test]
    fn decodes_surrogate_pairs() {
        let value = parse(r#""\ud83d\ude00""#).unwrap();
        assert_eq!(value, PyValue::Str("😀".to_string()));
    }

    #[test]
    fn truthiness_matches_python() {
        assert!(!PyValue::Null.truthy());
        assert!(!PyValue::Int(0).truthy());
        assert!(!PyValue::Float(0.0).truthy());
        assert!(PyValue::Float(f64::NAN).truthy());
        assert!(!PyValue::Str(String::new()).truthy());
        assert!(!PyValue::List(Vec::new()).truthy());
        assert!(!PyValue::Dict(Vec::new()).truthy());
    }
}
