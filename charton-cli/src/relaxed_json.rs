//! A tolerant reader for the JSON a Windows shell hands a native command.
//!
//! Windows PowerShell 5.1 removes the embedded double quotes of an argument
//! before the executable receives it. The documented spelling
//!
//! ```text
//! --layer '{"mark":"point","y":"y2011"}'
//! ```
//!
//! therefore arrives as `{mark:point,y:y2011}` — the same document with every
//! quote gone. Strict JSON rejects it, and the layer parser used to fall back
//! to "this is a mark name", which produced `E_UNKNOWN_MARK` for the whole
//! object. This module reads that shape: bare keys and bare values are text,
//! numbers and `true`/`false`/`null` keep their JSON meaning, and quotes and
//! escapes, when a shell leaves them, are read as JSON.
//!
//! It is a fallback. Callers try `serde_json` first, so a valid document is
//! never reinterpreted. The relaxed form is not a second dialect: it is the
//! document's own JSON with its punctuation freed from shell quoting.

use serde_json::{Map, Value};

/// Read JSON, or the same text with its string quotes removed.
///
/// # Errors
///
/// Returns a message naming the first character that cannot be read.
pub(crate) fn parse(text: &str) -> Result<Value, String> {
    let mut parser = Parser::new(text);
    let value = parser.value()?;
    parser.skip_whitespace();
    match parser.peek() {
        None => Ok(value),
        Some(rest) => Err(format!("unexpected `{rest}` after the value")),
    }
}

struct Parser {
    chars: Vec<char>,
    pos: usize,
}

impl Parser {
    fn new(text: &str) -> Self {
        Self {
            chars: text.chars().collect(),
            pos: 0,
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let char = self.peek()?;
        self.pos += 1;
        Some(char)
    }

    fn skip_whitespace(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.pos += 1;
        }
    }

    fn expect(&mut self, expected: char) -> Result<(), String> {
        self.skip_whitespace();
        match self.peek() {
            Some(found) if found == expected => {
                self.pos += 1;
                Ok(())
            }
            Some(found) => Err(format!("expected `{expected}`, found `{found}`")),
            None => Err(format!("expected `{expected}`, found the end")),
        }
    }

    fn value(&mut self) -> Result<Value, String> {
        self.skip_whitespace();
        match self.peek() {
            Some('{') => self.object(),
            Some('[') => self.array(),
            Some('"') => self.quoted().map(Value::String),
            Some(_) => self.bare_value(),
            None => Err("expected a value, found the end".to_owned()),
        }
    }

    fn object(&mut self) -> Result<Value, String> {
        self.expect('{')?;
        let mut entries = Map::new();
        self.skip_whitespace();
        if self.peek() == Some('}') {
            self.pos += 1;
            return Ok(Value::Object(entries));
        }
        loop {
            let key = self.key()?;
            self.expect(':')?;
            let value = self.value()?;
            entries.insert(key, value);

            self.skip_whitespace();
            match self.bump() {
                Some('}') => break,
                Some(',') => {
                    self.skip_whitespace();
                    // A trailing comma is harmless here and common in text a
                    // person edited by hand.
                    if self.peek() == Some('}') {
                        self.pos += 1;
                        break;
                    }
                }
                Some(found) => {
                    return Err(format!(
                        "expected `,` or `}}` after a value, found `{found}`"
                    ));
                }
                None => return Err("unterminated object".to_owned()),
            }
        }
        Ok(Value::Object(entries))
    }

    fn array(&mut self) -> Result<Value, String> {
        self.expect('[')?;
        let mut items = Vec::new();
        self.skip_whitespace();
        if self.peek() == Some(']') {
            self.pos += 1;
            return Ok(Value::Array(items));
        }
        loop {
            items.push(self.value()?);
            self.skip_whitespace();
            match self.bump() {
                Some(']') => break,
                Some(',') => {
                    self.skip_whitespace();
                    if self.peek() == Some(']') {
                        self.pos += 1;
                        break;
                    }
                }
                Some(found) => {
                    return Err(format!(
                        "expected `,` or `]` after a value, found `{found}`"
                    ));
                }
                None => return Err("unterminated array".to_owned()),
            }
        }
        Ok(Value::Array(items))
    }

    /// An object key: a quoted string, or the bare text before the `:`.
    fn key(&mut self) -> Result<String, String> {
        self.skip_whitespace();
        if self.peek() == Some('"') {
            return self.quoted();
        }
        let start = self.pos;
        while let Some(char) = self.peek() {
            if char == ':' {
                break;
            }
            self.pos += 1;
        }
        let key: String = self.chars[start..self.pos].iter().collect();
        let key = key.trim();
        if key.is_empty() {
            return Err("an object key cannot be empty".to_owned());
        }
        Ok(key.to_owned())
    }

    /// A quoted string, read with the JSON escape rules.
    fn quoted(&mut self) -> Result<String, String> {
        let start = self.pos;
        self.pos += 1;
        loop {
            match self.bump() {
                None => return Err("unterminated quoted string".to_owned()),
                // The escaped character is part of the slice; serde_json reads
                // the whole literal, including `\uXXXX`, with its own rules.
                Some('\\') => {
                    self.bump()
                        .ok_or_else(|| "a quoted string ends in a backslash".to_owned())?;
                }
                Some('"') => {
                    let raw: String = self.chars[start..self.pos].iter().collect();
                    return serde_json::from_str(&raw)
                        .map_err(|error| format!("invalid quoted string: {error}"));
                }
                Some(_) => {}
            }
        }
    }

    /// A bare value: text up to the next delimiter, or a JSON literal.
    fn bare_value(&mut self) -> Result<Value, String> {
        let start = self.pos;
        while let Some(char) = self.peek() {
            if matches!(char, ',' | '}' | ']') {
                break;
            }
            self.pos += 1;
        }
        let token: String = self.chars[start..self.pos].iter().collect();
        let token = token.trim();
        if token.is_empty() {
            return Err("expected a value".to_owned());
        }
        match token {
            "true" => Ok(Value::Bool(true)),
            "false" => Ok(Value::Bool(false)),
            "null" => Ok(Value::Null),
            _ => match serde_json::from_str::<Value>(token) {
                Ok(value @ Value::Number(_)) => Ok(value),
                _ => Ok(Value::String(token.to_owned())),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn a_layer_whose_quotes_a_shell_removed_is_read() {
        let value = parse("{mark:point,y:y2011}").expect("a record");
        assert_eq!(value["mark"], "point");
        assert_eq!(value["y"], "y2011");
    }

    #[test]
    fn nested_records_and_arrays_keep_their_shape() {
        let value = parse(
            "{charton:{mark:polygon},x:qx,y:qy,path_group:qpg,category-field:category,\
             transforms:[{op:quantile-box,value:score,category:category,as:[qx,qy,qpg]}]}",
        )
        .expect("a record");
        assert_eq!(value["charton"]["mark"], "polygon");
        assert_eq!(value["category-field"], "category");
        assert_eq!(value["transforms"][0]["op"], "quantile-box");
        assert_eq!(value["transforms"][0]["as"][2], "qpg");
    }

    #[test]
    fn literals_keep_their_json_types() {
        let value = parse("{n:4,size:2.5,on:true,off:false,none:null}").expect("a record");
        assert_eq!(value["n"], 4);
        assert_eq!(value["size"], 2.5);
        assert_eq!(value["on"], true);
        assert_eq!(value["off"], false);
        assert!(value["none"].is_null());
    }

    #[test]
    fn quoted_and_bare_parts_can_mix() {
        let value = parse(r#"{"mark":"point",y:y2011,label:"a, b"}"#).expect("a record");
        assert_eq!(value["mark"], "point");
        assert_eq!(value["y"], "y2011");
        assert_eq!(value["label"], "a, b");
    }

    #[test]
    fn a_bare_value_may_hold_spaces_and_a_colon() {
        let value = parse("{title:Average score,url:https://example.com/a}").expect("a record");
        assert_eq!(value["title"], "Average score");
        assert_eq!(value["url"], "https://example.com/a");
    }

    #[test]
    fn an_unterminated_object_is_an_error() {
        assert!(parse("{mark:point").is_err());
    }
}
