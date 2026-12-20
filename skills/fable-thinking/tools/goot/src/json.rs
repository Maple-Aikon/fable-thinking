//! Minimal JSON value type: parser + serializer.
//!
//! Deliberately dependency-free so the crate builds with a bare `rustc` and
//! offline. Only what the tool needs: objects keep insertion order, numbers
//! are f64, strings are unescaped on parse and re-escaped on serialize.

use std::fmt;

#[derive(Debug, Clone, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Num(f64),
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
        Json::Num(n)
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
            Json::Num(n) => Some(*n),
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

    fn write(&self, out: &mut String) {
        match self {
            Json::Null => out.push_str("null"),
            Json::Bool(true) => out.push_str("true"),
            Json::Bool(false) => out.push_str("false"),
            Json::Num(n) => {
                if n.is_finite() && n.fract() == 0.0 && n.abs() < 9.0e15 {
                    out.push_str(&format!("{}", *n as i64));
                } else if n.is_finite() {
                    out.push_str(&format!("{}", n));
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
            fields.push((key, value));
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
        text.parse::<f64>()
            .map(Json::Num)
            .map_err(|_| format!("invalid number '{}'", text))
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
            ("text", Json::string("line1\nline2 \"quoted\" \\ back")),
            ("n", Json::num(3.0)),
        ]);
        let text = original.to_json_string();
        let parsed = Json::parse(&text).expect("parses");
        assert_eq!(parsed, original);
    }

    #[test]
    fn extracts_embedded_object() {
        let blob = "Sure!\n```json\n{\"score\": 4, \"why\": \"because\"}\n```\ntrailing";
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
}
