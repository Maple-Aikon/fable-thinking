//! Minimal JSON value type: parser + serializer.
//!
//! Deliberately dependency-free so the crate builds with a bare `rustc` and
//! offline. Only what the tool needs: objects keep insertion order, numbers
//! are f64, strings are unescaped on parse and re-escaped on serialize.
//!
//! # Two writers, one parser
//!
//! The **compact** writer (`to_json_string`) is what the rest of the tool
//! has always used and its bytes must not change -- `goot rank`, `goot report`
//! and the graph writers all emit compact JSON today.
//!
//! The **Python writer** (`to_python_string`, `to_python_pretty`) reproduces
//! the exact bytes of Python's `json.dumps`. The thought scorer needs that:
//! the scorer it replaces was a Python script, and that script's stdout IS
//! the contract. Python's `json.dumps` differs from the compact writer in
//! three ways: it escapes every non-ASCII character (`ensure_ascii=True`),
//! it prints floats with Python's `repr` rules (`1.0`, not `1`), and it can
//! pretty-print with `indent=2`.

use std::fmt;

#[derive(Debug, Clone, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    /// A JSON number.
    ///
    /// `raw` keeps the **exact source token** (`"1"`, `"1.0"`, `"1e16"`,
    /// `"12345678901234567890"`, `"NaN"`), so the int/float distinction and
    /// the exact digits of a big integer survive the parse. `value` is the
    /// numeric value for arithmetic.
    ///
    /// Numbers built by `Json::num(...)` have no source token, so the
    /// constructor synthesises one from the `f64` -- the same text the
    /// compact writer has always produced.
    Num { value: f64, raw: String },
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    pub fn obj(fields: Vec<(&str, Json)>) -> Json {
        Json::Obj(fields.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
    }

    pub fn string<S: Into<String>>(s: S) -> Json {
        Json::Str(s.into())
    }

    pub fn num(n: f64) -> Json {
        Json::Num {
            value: n,
            raw: format!("{}", n),
        }
    }

    /// A number that carries an exact source token.
    pub fn num_with_token(value: f64, raw: &str) -> Json {
        Json::Num {
            value,
            raw: raw.to_string(),
        }
    }

    pub fn arr(items: Vec<Json>) -> Json {
        Json::Arr(items)
    }

    /// Insert a key into an object, replacing an existing value. Other
    /// values are left alone: a shape report is added to a result, never
    /// spliced into it.
    pub fn insert(&mut self, key: &str, value: Json) {
        if let Json::Obj(fields) = self {
            for (k, v) in fields.iter_mut() {
                if k == key {
                    *v = value;
                    return;
                }
            }
            fields.push((key.to_string(), value));
        }
    }

    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(fields) => fields.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn idx(&self, i: usize) -> Option<&Json> {
        match self {
            Json::Arr(items) => items.get(i),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Json::Num { value, .. } => Some(*value),
            _ => None,
        }
    }

    /// The exact source token of a number, when it has one.
    pub fn num_raw(&self) -> Option<&str> {
        match self {
            Json::Num { raw, .. } => Some(raw.as_str()),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Json::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_arr(&self) -> Option<&[Json]> {
        match self {
            Json::Arr(items) => Some(items.as_slice()),
            _ => None,
        }
    }

    /// Look up a dotted path: `choices.0.message.content`.
    pub fn path(&self, dotted: &str) -> Option<&Json> {
        let mut cur = self;
        for part in dotted.split('.') {
            let next = match cur {
                Json::Obj(_) => cur.get(part),
                Json::Arr(_) => part.parse::<usize>().ok().and_then(|i| cur.idx(i)),
                _ => None,
            }?;
            cur = next;
        }
        Some(cur)
    }

    pub fn str_at(&self, dotted: &str) -> Option<&str> {
        self.path(dotted).and_then(|v| v.as_str())
    }

    pub fn parse(input: &str) -> Result<Json, String> {
        let mut p = Parser {
            chars: input.chars().collect(),
            pos: 0,
        };
        p.skip_ws();
        let value = p.parse_value()?;
        p.skip_ws();
        if p.pos < p.chars.len() {
            return Err(format!("trailing input at char {}", p.pos));
        }
        Ok(value)
    }

    pub fn to_json_string(&self) -> String {
        let mut out = String::new();
        self.write(&mut out);
        out
    }

    /// The bytes Python's `json.dumps(value)` writes -- compact, but with
    /// Python's escapes and Python's number lexemes.
    pub fn to_python_string(&self) -> String {
        let mut out = String::new();
        self.write_python(&mut out, None, 0);
        out
    }

    /// The bytes Python's `json.dumps(value, indent=2)` writes.
    ///
    /// Python's pretty layout: two spaces per level, one key per line,
    /// `": "` after every key, `,` between items, `{}` and `[]` for empty
    /// containers (never expanded), and a trailing newline.
    pub fn to_python_pretty(&self) -> String {
        let mut out = String::new();
        self.write_python(&mut out, Some(2), 0);
        out.push('\n');
        out
    }

    fn write(&self, out: &mut String) {
        match self {
            Json::Null => out.push_str("null"),
            Json::Bool(true) => out.push_str("true"),
            Json::Bool(false) => out.push_str("false"),
            Json::Num { value, .. } => {
                if value.is_finite() && value.fract() == 0.0 && value.abs() < 9.0e15 {
                    out.push_str(&format!("{}", *value as i64));
                } else if value.is_finite() {
                    out.push_str(&format!("{}", value));
                } else {
                    out.push_str("null");
                }
            }
            Json::Str(s) => write_string(s, out),
            Json::Arr(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    item.write(out);
                }
                out.push(']');
            }
            Json::Obj(fields) => {
                out.push('{');
                for (i, (k, v)) in fields.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    write_string(k, out);
                    out.push(':');
                    v.write(out);
                }
                out.push('}');
            }
        }
    }

    /// Write the way Python's `json.dumps` writes.
    ///
    /// `indent` is `None` for the compact form and `Some(n)` for the
    /// pretty form.
    fn write_python(&self, out: &mut String, indent: Option<usize>, level: usize) {
        match self {
            Json::Null => out.push_str("null"),
            Json::Bool(true) => out.push_str("true"),
            Json::Bool(false) => out.push_str("false"),
            Json::Num { value, raw } => out.push_str(&python_json_number(*value, raw)),
            Json::Str(s) => write_python_string(s, out),
            Json::Arr(items) => {
                if items.is_empty() {
                    out.push_str("[]");
                    return;
                }
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    newline_indent(out, indent, level + 1);
                    item.write_python(out, indent, level + 1);
                }
                newline_indent(out, indent, level);
                out.push(']');
            }
            Json::Obj(fields) => {
                if fields.is_empty() {
                    out.push_str("{}");
                    return;
                }
                out.push('{');
                for (i, (k, v)) in fields.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    newline_indent(out, indent, level + 1);
                    write_python_string(k, out);
                    out.push_str(": ");
                    v.write_python(out, indent, level + 1);
                }
                newline_indent(out, indent, level);
                out.push('}');
            }
        }
    }
}

fn newline_indent(out: &mut String, indent: Option<usize>, level: usize) {
    if let Some(width) = indent {
        out.push('\n');
        for _ in 0..(width * level) {
            out.push(' ');
        }
    }
}

impl fmt::Display for Json {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_json_string())
    }
}

fn write_string(s: &str, out: &mut String) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            // Control characters must be escaped: a raw newline inside a
            // JSON string is not valid JSON, and this writer's output is
            // sent verbatim as an HTTP request body.
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Write a string the way Python's `json.dumps(..., ensure_ascii=True)` does.
///
/// Every non-ASCII character becomes a `\uXXXX` escape, and an astral
/// character becomes a **surrogate pair** -- Python encodes the code point as
/// UTF-16 and escapes each half.
fn write_python_string(s: &str, out: &mut String) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            // Python's json.dumps escapes these three as backslash pairs:
            // json.dumps("x\ny") -> "x\ny" (backslash + n), not a raw byte.
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c if (c as u32) < 0x7f => out.push(c),
            c => {
                let code = c as u32;
                if code <= 0xffff {
                    out.push_str(&format!("\\u{:04x}", code));
                } else {
                    // Python encodes as UTF-16, so an astral character is
                    // written as a surrogate pair.
                    let adjusted = code - 0x10000;
                    let high = 0xd800 + (adjusted >> 10);
                    let low = 0xdc00 + (adjusted & 0x3ff);
                    out.push_str(&format!(
                        "\\u{:04x}\\u{:04x}",
                        high, low
                    ));
                }
            }
        }
    }
    out.push('"');
}

/// Does this token look like a Python **int** rather than a float?
///
/// Python's `json.loads` gives an `int` for a token with no `.`, `e` or `E`,
/// and a `float` for everything else. The distinction is a fact the port
/// must keep: `1` dumps as `1` and `1.0` dumps as `1.0`.
pub fn is_integer_token(raw: &str) -> bool {
    if raw.is_empty() || raw.contains('.') || raw.contains('e') || raw.contains('E') {
        return false;
    }
    // ⚠️ Python's three non-finite literals contain none of `.`, `e` or
    // `E`, so the test above would call them integers -- and `json.loads`
    // gives a **float** for each of them. `NaN` is the dangerous one:
    // a NaN id compared as an integer compares EQUAL to itself, so the
    // thought would not count as its own duplicate, while Python's
    // `nan != nan` is True and it does.
    !matches!(raw, "NaN" | "Infinity" | "-Infinity")
}

/// Write a number the way Python's `json.dumps` writes it.
///
/// Python prints an `int` verbatim -- so a big integer keeps every digit --
/// and a `float` with its `repr`: the shortest text that round-trips, in
/// exponent form when the exponent is `< -4` or `>= 16`. Non-finite values
/// become the bare tokens `NaN`, `Infinity` and `-Infinity`.
pub fn python_json_number(value: f64, raw: &str) -> String {
    if value.is_nan() {
        return "NaN".to_string();
    }
    if value.is_infinite() {
        return if value > 0.0 {
            "Infinity".to_string()
        } else {
            "-Infinity".to_string()
        };
    }
    if is_integer_token(raw) {
        // Python prints an int canonically, so `-0` dumps as `0` -- echoing
        // the raw token would print `-0`.
        if let Ok(int) = raw.parse::<i128>() {
            return int.to_string();
        }
        return raw.to_string();
    }
    python_repr_f64(value)
}

/// Render a float the way Python's `repr` does.
///
/// Python's `repr` is the shortest string that round-trips, printed in
/// exponent form when the exponent is `< -4` or `>= 16`: `1e-05`, `1e+16`.
/// Rust's `{}` prints `0.00001` and `10000000000000000` instead.
pub fn python_repr_f64(x: f64) -> String {
    if x.is_nan() {
        return "nan".to_string();
    }
    if x.is_infinite() {
        return if x > 0.0 {
            "inf".to_string()
        } else {
            "-inf".to_string()
        };
    }
    // Rust's `{:e}` gives the shortest round-tripping form in scientific
    // notation: `1e16`, `1.5e-7`. It uses the same shortest-repr machinery
    // `{}` uses, so it round-trips.
    let scientific = format!("{:e}", x);
    let (mantissa, exponent) = match scientific.split_once('e') {
        Some((m, e)) => (m.to_string(), e.parse::<i32>().unwrap_or(0)),
        None => (scientific.clone(), 0),
    };
    // Python switches to exponent form outside (-4, 16).
    if exponent < -4 || exponent >= 16 {
        let sign = if exponent < 0 { '-' } else { '+' };
        // Python prints the exponent with at least two digits: `1e-05`.
        let magnitude = exponent.abs();
        let magnitude = if magnitude < 10 {
            format!("0{}", magnitude)
        } else {
            format!("{}", magnitude)
        };
        format!("{}e{}{}", mantissa, sign, magnitude)
    } else {
        // In the plain range Python keeps a `.0` on a whole number
        // (`1.0`, not `1`).
        let plain = format!("{}", x);
        if plain.contains('.') || plain.contains('e') {
            plain
        } else {
            format!("{}.0", plain)
        }
    }
}

/// Extract the first balanced `{...}` block from a text blob (LLM answers
/// often wrap JSON in prose or code fences).
pub fn extract_json_object(text: &str) -> Option<String> {
    let bytes: Vec<char> = text.chars().collect();
    let start = bytes.iter().position(|c| *c == '{')?;
    let mut depth = 0i32;
    let mut in_string = false;
    let mut escaped = false;
    for (idx, ch) in bytes[start..].iter().enumerate() {
        if in_string {
            if escaped {
                escaped = false;
            } else if *ch == '\\' {
                escaped = true;
            } else if *ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(bytes[start..=start + idx].iter().collect());
                }
            }
            _ => {}
        }
    }
    None
}

struct Parser {
    chars: Vec<char>,
    pos: usize,
}

impl Parser {
    fn skip_ws(&mut self) {
        while self.pos < self.chars.len() && self.chars[self.pos].is_whitespace() {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek();
        if c.is_some() {
            self.pos += 1;
        }
        c
    }

    fn expect(&mut self, expected: char) -> Result<(), String> {
        match self.bump() {
            Some(c) if c == expected => Ok(()),
            Some(c) => Err(format!("expected '{}', got '{}' at {}", expected, c, self.pos)),
            None => Err(format!("expected '{}', got end of input", expected)),
        }
    }

    fn parse_value(&mut self) -> Result<Json, String> {
        self.skip_ws();
        match self.peek() {
            Some('{') => self.parse_object(),
            Some('[') => self.parse_array(),
            Some('"') => Ok(Json::Str(self.parse_string()?)),
            Some('t') => {
                self.parse_literal("true")?;
                Ok(Json::Bool(true))
            }
            Some('f') => {
                self.parse_literal("false")?;
                Ok(Json::Bool(false))
            }
            Some('n') => {
                self.parse_literal("null")?;
                Ok(Json::Null)
            }
            // Python's `json.loads` accepts these three non-finite tokens.
            Some('N') => {
                self.parse_literal("NaN")?;
                Ok(Json::Num {
                    value: f64::NAN,
                    raw: "NaN".to_string(),
                })
            }
            Some('I') => {
                self.parse_literal("Infinity")?;
                Ok(Json::Num {
                    value: f64::INFINITY,
                    raw: "Infinity".to_string(),
                })
            }
            Some('-') if self.chars.get(self.pos + 1) == Some(&'I') => {
                self.pos += 1;
                self.parse_literal("Infinity")?;
                Ok(Json::Num {
                    value: f64::NEG_INFINITY,
                    raw: "-Infinity".to_string(),
                })
            }
            Some(c) if c == '-' || c.is_ascii_digit() => self.parse_number(),
            Some(c) => Err(format!("unexpected character '{}' at {}", c, self.pos)),
            None => Err("unexpected end of input".to_string()),
        }
    }

    fn parse_literal(&mut self, word: &str) -> Result<(), String> {
        for expected in word.chars() {
            match self.bump() {
                Some(c) if c == expected => {}
                _ => return Err(format!("invalid literal, expected '{}'", word)),
            }
        }
        Ok(())
    }

    fn parse_object(&mut self) -> Result<Json, String> {
        self.expect('{')?;
        let mut fields: Vec<(String, Json)> = Vec::new();
        self.skip_ws();
        if self.peek() == Some('}') {
            self.pos += 1;
            return Ok(Json::Obj(fields));
        }
        loop {
            self.skip_ws();
            let key = self.parse_string()?;
            self.skip_ws();
            self.expect(':')?;
            let value = self.parse_value()?;
            // Python's `json.loads` keeps the LAST value for a duplicated
            // key, at the FIRST key's position. Overwrite in place.
            if let Some(slot) = fields.iter_mut().find(|(k, _)| *k == key) {
                slot.1 = value;
            } else {
                fields.push((key, value));
            }
            self.skip_ws();
            match self.bump() {
                Some(',') => continue,
                Some('}') => break,
                Some(c) => return Err(format!("unexpected '{}' in object at {}", c, self.pos)),
                None => return Err("unterminated object".to_string()),
            }
        }
        Ok(Json::Obj(fields))
    }

    fn parse_array(&mut self) -> Result<Json, String> {
        self.expect('[')?;
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(']') {
            self.pos += 1;
            return Ok(Json::Arr(items));
        }
        loop {
            let value = self.parse_value()?;
            items.push(value);
            self.skip_ws();
            match self.bump() {
                Some(',') => continue,
                Some(']') => break,
                Some(c) => return Err(format!("unexpected '{}' in array at {}", c, self.pos)),
                None => return Err("unterminated array".to_string()),
            }
        }
        Ok(Json::Arr(items))
    }

    fn parse_string(&mut self) -> Result<String, String> {
        self.expect('"')?;
        let mut out = String::new();
        loop {
            let ch = self.bump().ok_or("unterminated string")?;
            match ch {
                '"' => break,
                '\\' => {
                    let esc = self.bump().ok_or("unterminated escape")?;
                    match esc {
                        '"' => out.push('"'),
                        '\\' => out.push('\\'),
                        '/' => out.push('/'),
                        'b' => out.push('\u{08}'),
                        'f' => out.push('\u{0c}'),
                        'n' => out.push('\n'),
                        'r' => out.push('\r'),
                        't' => out.push('\t'),
                        'u' => {
                            let code = self.parse_hex4()?;
                            if (0xD800..0xDC00).contains(&code) {
                                // High surrogate: try to consume the low surrogate.
                                let save = self.pos;
                                if self.peek() == Some('\\') {
                                    self.pos += 1;
                                    if self.peek() == Some('u') {
                                        self.pos += 1;
                                        let low = self.parse_hex4()?;
                                        if (0xDC00..0xE000).contains(&low) {
                                            let combined =
                                                0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00);
                                            out.push(
                                                char::from_u32(combined).unwrap_or('\u{fffd}'),
                                            );
                                            continue;
                                        }
                                    }
                                }
                                self.pos = save;
                                out.push('\u{fffd}');
                            } else {
                                out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
                            }
                        }
                        c => return Err(format!("invalid escape '\\{}'", c)),
                    }
                }
                c => out.push(c),
            }
        }
        Ok(out)
    }

    fn parse_hex4(&mut self) -> Result<u32, String> {
        let mut value = 0u32;
        for _ in 0..4 {
            let c = self.bump().ok_or("truncated \\u escape")?;
            let digit = c.to_digit(16).ok_or("invalid hex digit in \\u escape")?;
            value = value * 16 + digit;
        }
        Ok(value)
    }

    fn parse_number(&mut self) -> Result<Json, String> {
        let start = self.pos;
        if self.peek() == Some('-') {
            self.pos += 1;
        }
        while let Some(c) = self.peek() {
            if c.is_ascii_digit() || c == '.' || c == 'e' || c == 'E' || c == '+' || c == '-' {
                self.pos += 1;
            } else {
                break;
            }
        }
        let text: String = self.chars[start..self.pos].iter().collect();
        let value = text
            .parse::<f64>()
            .map_err(|_| format!("invalid number '{}'", text))?;
        // Keep the source token: the int/float distinction and the exact
        // digits of a big integer are facts Python preserves and a bare f64
        // destroys.
        Ok(Json::Num { value, raw: text })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_object() {
        let text = r#"{"a":1,"b":[true,null,"x"],"c":{"d":1.5}}"#;
        let parsed = Json::parse(text).expect("parses");
        assert_eq!(parsed.path("a").and_then(|v| v.as_f64()), Some(1.0));
        assert_eq!(parsed.path("b.2").and_then(|v| v.as_str()), Some("x"));
        assert_eq!(parsed.path("c.d").and_then(|v| v.as_f64()), Some(1.5));
    }

    #[test]
    fn escapes_survive_roundtrip() {
        let original = Json::obj(vec![
            ("text", Json::string("line1
line2 \"quoted\" \\ back")),
            ("n", Json::num(3.0)),
        ]);
        let text = original.to_json_string();
        let parsed = Json::parse(&text).expect("parses");
        assert_eq!(parsed, original);
    }

    #[test]
    fn extracts_embedded_object() {
        let blob = "Sure!
```json
{\"score\": 4, \"why\": \"because\"}
```
trailing";
        let block = extract_json_object(blob).expect("block found");
        let parsed = Json::parse(&block).expect("parses");
        assert_eq!(parsed.path("score").and_then(|v| v.as_f64()), Some(4.0));
    }

    #[test]
    fn rejects_garbage() {
        assert!(Json::parse("{not json}").is_err());
        assert!(extract_json_object("no braces here").is_none());
    }

    #[test]
    fn parses_unicode_escapes() {
        let parsed = Json::parse(r#"{"s":"tiếng Việt \u0041"}"#).expect("parses");
        assert_eq!(parsed.str_at("s"), Some("tiếng Việt A"));
    }

    // ---- The Python-compatible writer ---------------------------------

    #[test]
    fn python_escapes_non_ascii() {
        let value = Json::string("é");
        assert_eq!(value.to_python_string(), "\"\\u00e9\"");
    }

    #[test]
    fn python_writes_astral_as_surrogate_pair() {
        let value = Json::string("😀");
        assert_eq!(value.to_python_string(), "\"\\ud83d\\ude00\"");
    }

    #[test]
    fn python_number_lexemes() {
        assert_eq!(python_json_number(1.0, "1.0"), "1.0");
        assert_eq!(python_json_number(1e16, "1e16"), "1e+16");
        assert_eq!(python_json_number(1e-05, "1e-05"), "1e-05");
        assert_eq!(python_json_number(1e5, "1e5"), "100000.0");
        assert_eq!(python_json_number(0.0001, "0.0001"), "0.0001");
        assert_eq!(python_json_number(-0.0, "-0.0"), "-0.0");
        assert_eq!(
            python_json_number(1.0 / 3.0, "0.3333333333333333"),
            "0.3333333333333333"
        );
    }

    #[test]
    fn python_keeps_a_big_integer_verbatim() {
        assert_eq!(
            python_json_number(12345678901234567890.0, "12345678901234567890"),
            "12345678901234567890"
        );
    }

    #[test]
    fn python_non_finite_tokens() {
        assert_eq!(python_json_number(f64::NAN, "NaN"), "NaN");
        assert_eq!(python_json_number(f64::INFINITY, "Infinity"), "Infinity");
        assert_eq!(python_json_number(f64::NEG_INFINITY, "-Infinity"), "-Infinity");
    }

    #[test]
    fn pretty_layout_matches_python() {
        let value = Json::obj(vec![
            ("scores", Json::arr(vec![Json::obj(vec![("id", Json::string("A"))])])),
            ("selected", Json::arr(vec![Json::string("A")])),
            ("summary", Json::string("Selected 1/1 thoughts")),
        ]);
        let expected = r#"{
  "scores": [
    {
      "id": "A"
    }
  ],
  "selected": [
    "A"
  ],
  "summary": "Selected 1/1 thoughts"
}
"#;
        assert_eq!(value.to_python_pretty(), expected);
    }

    #[test]
    fn pretty_keeps_empty_containers_flat() {
        let value = Json::obj(vec![("scores", Json::arr(vec![]))]);
        assert_eq!(
            value.to_python_pretty(),
            r#"{
  "scores": []
}
"#
        );
    }

    // ---- The parser changes -------------------------------------------

    #[test]
    fn keeps_the_raw_number_token() {
        let parsed = Json::parse(r#"{"n": 1.0, "big": 12345678901234567890}"#).expect("parses");
        assert_eq!(parsed.get("n").and_then(|v| v.num_raw()), Some("1.0"));
        assert_eq!(
            parsed.get("big").and_then(|v| v.num_raw()),
            Some("12345678901234567890")
        );
    }

    #[test]
    fn parses_non_finite_numbers() {
        let parsed = Json::parse(r#"{"a": NaN, "b": Infinity, "c": -Infinity}"#).expect("parses");
        assert!(parsed.get("a").and_then(|v| v.as_f64()).unwrap().is_nan());
        assert_eq!(parsed.get("b").and_then(|v| v.as_f64()), Some(f64::INFINITY));
        assert_eq!(
            parsed.get("c").and_then(|v| v.as_f64()),
            Some(f64::NEG_INFINITY)
        );
    }

    #[test]
    fn duplicate_keys_keep_the_last_value_at_the_first_position() {
        let parsed = Json::parse(r#"{"a": 1, "b": 2, "a": 3}"#).expect("parses");
        assert_eq!(parsed.get("a").and_then(|v| v.as_f64()), Some(3.0));
        match &parsed {
            Json::Obj(fields) => {
                assert_eq!(fields.len(), 2);
                assert_eq!(fields[0].0, "a");
                assert_eq!(fields[1].0, "b");
            }
            other => panic!("expected an object, got {:?}", other),
        }
    }

    #[test]
    fn the_compact_writer_is_unchanged() {
        let value = Json::obj(vec![
            ("a", Json::num(1.0)),
            ("b", Json::string("é")),
            ("c", Json::arr(vec![Json::num(2.0)])),
        ]);
        assert_eq!(value.to_json_string(), "{\"a\":1,\"b\":\"é\",\"c\":[2]}");
    }

    #[test]
    fn the_compact_writer_escapes_control_characters() {
        // A raw newline inside a JSON string is not valid JSON. The compact
        // writer's bytes are sent verbatim as an HTTP request body, so an
        // unescaped control character makes the server reject the request.
        let value = Json::obj(vec![("s", Json::string("a\nb\tc\rd\u{08}e\u{0c}f\u{01}g"))]);
        let out = value.to_json_string();
        assert_eq!(out, "{\"s\":\"a\\nb\\tc\\rd\\be\\ff\\u0001g\"}");
        // The bytes must parse back to the same string.
        let parsed = Json::parse(&out).expect("compact output must be valid JSON");
        assert_eq!(
            parsed.get("s").and_then(|v| v.as_str()),
            Some("a\nb\tc\rd\u{08}e\u{0c}f\u{01}g")
        );
    }

    /// Every control character, not just the three JSON "specials", must be
    /// escaped -- and the round trip must return the original string.
    #[test]
    fn the_compact_writer_escapes_every_control_character() {
        for code in 0u32..0x20 {
            let ch = char::from_u32(code).expect("control characters are valid scalars");
            let original = format!("a{ch}b");
            let value = Json::obj(vec![("s", Json::string(&original))]);
            let out = value.to_json_string();
            assert!(
                !out.chars().any(|c| (c as u32) < 0x20),
                "raw control character U+{code:04X} leaked into {:?}",
                out
            );
            let parsed =
                Json::parse(&out).expect("compact output with a control character must parse");
            assert_eq!(
                parsed.get("s").and_then(|v| v.as_str()),
                Some(original.as_str())
            );
        }
    }

    /// The writer must survive quotes, backslashes and non-ASCII text --
    /// including astral characters, which JSON encodes as a surrogate pair.
    #[test]
    fn the_compact_writer_survives_quotes_slashes_and_unicode() {
        for original in [
            "say \"hi\"",
            "C:\\path\\to\\file",
            "mixed \"a\\b\" and \\n literal",
            "h\u{e9}llo w\u{f6}rld",
            "emoji \u{1F680} and astral \u{1D11E}",
            "combining e\u{0301} and CJK \u{4E2D}\u{6587}",
        ] {
            let value = Json::obj(vec![("s", Json::string(original))]);
            let out = value.to_json_string();
            let parsed = Json::parse(&out).expect("compact output must parse");
            assert_eq!(parsed.get("s").and_then(|v| v.as_str()), Some(original));
        }
    }

    #[test]
    fn the_compact_writer_does_not_emit_a_raw_control_character() {
        let value = Json::obj(vec![("s", Json::string("line1\nline2"))]);
        let out = value.to_json_string();
        for ch in out.chars() {
            assert!(
                (ch as u32) >= 0x20,
                "compact JSON must not contain a raw control character: {:?}",
                out
            );
        }
    }
}
