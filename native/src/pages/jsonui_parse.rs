//! Reads Bedrock's loose JSON (comments, raw control characters, trailing commas) and evaluates its expressions.
use serde_json::{Map, Value};

pub struct Parser<'a> {
    text: &'a str,
    pub at: usize,
}

/// One entry of a file's outermost object, and where its value sits in the text.
pub struct Member {
    pub key: String,
    pub span: std::ops::Range<usize>,
}

impl<'a> Parser<'a> {
    pub fn new(text: &'a str) -> Self {
        Self { text, at: if text.starts_with('\u{feff}') { 3 } else { 0 } }
    }

    fn peek(&mut self) -> Option<u8> {
        let b = self.text.as_bytes();
        loop {
            match b.get(self.at)? {
                b' ' | b'\t' | b'\r' | b'\n' => self.at += 1,
                b'/' if b.get(self.at + 1) == Some(&b'/') => {
                    self.at += b[self.at..].iter().position(|c| *c == b'\n').unwrap_or(b.len() - self.at);
                }
                b'/' if b.get(self.at + 1) == Some(&b'*') => {
                    self.at = self.text[self.at + 2..].find("*/").map_or(b.len(), |i| self.at + i + 4);
                }
                c => return Some(*c),
            }
        }
    }

    fn string(&mut self) -> Option<String> {
        self.at += 1;
        let (b, mut out) = (self.text.as_bytes(), String::new());
        loop {
            let start = self.at;
            while !matches!(b.get(self.at)?, b'"' | b'\\') {
                self.at += 1;
            }
            out.push_str(&self.text[start..self.at]);
            self.at += 1;
            if b[self.at - 1] == b'"' {
                return Some(out);
            }
            let escape = *b.get(self.at)?;
            self.at += 1;
            out.push(match escape {
                b'n' => '\n',
                b't' => '\t',
                b'r' => '\r',
                b'b' => '\u{8}',
                b'f' => '\u{c}',
                b'u' => {
                    let mut unit = |at: usize| u32::from_str_radix(self.text.get(at..at + 4)?, 16).ok();
                    let (mut code, mut used) = (unit(self.at)?, 4);
                    if (0xd800..0xdc00).contains(&code) && self.text[self.at + 4..].starts_with("\\u") {
                        code = 0x10000 + ((code - 0xd800) << 10) + (unit(self.at + 6)?.wrapping_sub(0xdc00) & 0x3ff);
                        used = 10;
                    }
                    self.at += used;
                    char::from_u32(code).unwrap_or('\u{fffd}')
                }
                c if c.is_ascii() => c as char,
                _ => return None,
            });
        }
    }

    /// Calls `each` with every key while the parser stands on its value.
    fn object(&mut self, mut each: impl FnMut(&mut Self, String) -> Option<()>) -> Option<()> {
        self.at += 1;
        loop {
            match self.peek()? {
                b'}' => {
                    self.at += 1;
                    return Some(());
                }
                b',' => self.at += 1,
                b'"' => {
                    let key = self.string()?;
                    if self.peek()? != b':' {
                        return None;
                    }
                    self.at += 1;
                    self.peek()?;
                    each(self, key)?;
                }
                _ => return None,
            }
        }
    }

    pub fn value(&mut self) -> Option<Value> {
        match self.peek()? {
            b'{' => {
                let mut map = Map::new();
                self.object(|p, key| {
                    let v = p.value()?;
                    map.insert(key, v);
                    Some(())
                })?;
                Some(Value::Object(map))
            }
            b'[' => {
                self.at += 1;
                let mut list = vec![];
                loop {
                    match self.peek()? {
                        b']' => {
                            self.at += 1;
                            return Some(Value::Array(list));
                        }
                        b',' => self.at += 1,
                        _ => list.push(self.value()?),
                    }
                }
            }
            b'"' => self.string().map(Value::String),
            _ => {
                let rest = &self.text[self.at..];
                let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || "+-.".contains(c))).unwrap_or(rest.len());
                self.at += end;
                match &rest[..end] {
                    "true" => Some(true.into()),
                    "false" => Some(false.into()),
                    "null" => Some(Value::Null),
                    n => n.parse::<f64>().ok().map(Value::from),
                }
            }
        }
    }

    pub fn members(&mut self) -> Option<Vec<Member>> {
        let mut out = vec![];
        if self.peek()? != b'{' {
            return None;
        }
        self.object(|p, key| {
            let start = p.at;
            p.value()?;
            out.push(Member { key, span: start..p.at });
            Some(())
        })?;
        Some(out)
    }
}

pub fn parse(text: &str) -> Option<Value> {
    Parser::new(text).value()
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Value(Value),
    /// `$variable` or `#binding`.
    Name(String),
    Op(&'static str),
}

const OPS: &[&str] = &["(", ")", "+", "-", "*", "/", "=", "<", ">"];

fn tokens(text: &str) -> Option<Vec<Token>> {
    let mut out = vec![];
    let mut rest = text;
    loop {
        rest = rest.trim_start();
        let Some(c) = rest.chars().next() else { return Some(out) };
        if c == '\'' {
            let end = rest[1..].find('\'')? + 1;
            out.push(Token::Value(rest[1..end].into()));
            rest = &rest[end + 1..];
        } else if let Some(op) = OPS.iter().find(|o| rest.starts_with(**o)) {
            out.push(Token::Op(op));
            rest = &rest[1..];
        } else {
            let end = rest.find(|c: char| c.is_whitespace() || c == '\'' || "()+-*/=<>".contains(c)).unwrap_or(rest.len());
            let word = &rest[..end];
            out.push(match word {
                "and" => Token::Op("and"),
                "or" => Token::Op("or"),
                "not" => Token::Op("not"),
                "true" => Token::Value(true.into()),
                "false" => Token::Value(false.into()),
                _ if word.starts_with(['$', '#']) => Token::Name(word.into()),
                _ => Token::Value(word.parse::<f64>().map_or(word.into(), Value::from)),
            });
            rest = &rest[end..];
        }
    }
}

/// Every `$` and `#` name an expression reads outside its quoted strings.
pub fn names(text: &str) -> Vec<String> {
    let names = |t| if let Token::Name(n) = t { Some(n) } else { None };
    tokens(text).unwrap_or_default().into_iter().filter_map(names).collect()
}

/// Evaluates an expression, or gives None when it is malformed or reads a name `get` does not know.
pub fn evaluate(text: &str, get: &dyn Fn(&str) -> Option<Value>) -> Option<Value> {
    let mut list = tokens(text)?;
    for t in &mut list {
        if let Token::Name(n) = t {
            *t = Token::Value(get(n)?);
        }
    }
    let mut at = 0;
    let v = binary(&list, &mut at, 0)?;
    (at == list.len()).then_some(v)
}

pub fn truthy(v: &Value) -> bool {
    match v {
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => s == "true",
        _ => false,
    }
}

/// Text as a label or a joined string shows it.
pub fn text_of(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.as_f64().unwrap_or_default().to_string(),
        Value::Null => String::new(),
        v => v.to_string(),
    }
}

const LEVELS: &[&[&str]] = &[&["or"], &["and"], &["=", "<", ">"], &["+", "-"], &["*", "/"]];

fn binary(list: &[Token], at: &mut usize, level: usize) -> Option<Value> {
    let Some(ops) = LEVELS.get(level) else { return unary(list, at) };
    let mut left = binary(list, at, level + 1)?;
    while let Some(Token::Op(op)) = list.get(*at).filter(|t| matches!(t, Token::Op(o) if ops.contains(o))) {
        *at += 1;
        let right = binary(list, at, level + 1)?;
        left = apply(op, &left, &right)?;
    }
    Some(left)
}

fn unary(list: &[Token], at: &mut usize) -> Option<Value> {
    *at += 1;
    match list.get(*at - 1)? {
        Token::Op("(") => {
            let v = binary(list, at, 0)?;
            *at += 1;
            (list.get(*at - 1) == Some(&Token::Op(")"))).then_some(v)
        }
        // `not $a = 'b'` negates the comparison.
        Token::Op("not") => Some((!truthy(&binary(list, at, 2)?)).into()),
        Token::Op("-") => Some((-unary(list, at)?.as_f64()?).into()),
        Token::Value(v) => Some(v.clone()),
        _ => None,
    }
}

fn apply(op: &str, a: &Value, b: &Value) -> Option<Value> {
    let numbers = a.as_f64().zip(b.as_f64());
    Some(match op {
        "and" => (truthy(a) && truthy(b)).into(),
        "or" => (truthy(a) || truthy(b)).into(),
        "=" => match numbers {
            Some((x, y)) => x == y,
            // Unknown data equals whatever nothing looks like: empty text, zero or false.
            None if a.is_null() || b.is_null() => {
                let other = if a.is_null() { b } else { a };
                matches!(other, Value::Null | Value::Bool(false)) || other.as_f64() == Some(0.0) || other == ""
            }
            None => a == b,
        }.into(),
        "<" => numbers.is_some_and(|(x, y)| x < y).into(),
        ">" => numbers.is_some_and(|(x, y)| x > y).into(),
        "+" => numbers.map_or_else(|| (text_of(a) + &text_of(b)).into(), |(x, y)| (x + y).into()),
        "-" => numbers.map_or_else(|| text_of(a).replace(&text_of(b), "").into(), |(x, y)| (x - y).into()),
        "*" => match numbers {
            Some((x, y)) => (x * y).into(),
            // `'%.3s' * text` keeps the first three characters.
            None => {
                let count = a.as_str()?.strip_prefix("%.")?.strip_suffix('s')?.parse().ok()?;
                text_of(b).chars().take(count).collect::<String>().into()
            }
        },
        "/" => numbers.map(|(x, y)| if y == 0.0 { 0.0 } else { x / y })?.into(),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_loose_json() {
        let v = parse("\u{feff}{ // note\n \"a\": [1, -2.5,], /* x */ \"b\": \"tab\there \\u00a7 // kept\", }").unwrap();
        assert_eq!(v, json!({ "a": [1.0, -2.5], "b": "tab\there § // kept" }));
        assert!(parse("{ \"a\": ").is_none());
        let text = r#"{"x@a.b": {"y": 1}, "z": 2}"#;
        let m = Parser::new(text).members().unwrap();
        assert_eq!((m[0].key.as_str(), &text[m[0].span.clone()]), ("x@a.b", r#"{"y": 1}"#));
    }

    #[test]
    fn evaluates_expressions() {
        let run = |t: &str| evaluate(t, &|n| match n {
            "$t" => Some(true.into()),
            "$f" => Some(false.into()),
            "$s" => Some("a".into()),
            _ => None,
        });
        for (text, want) in [
            ("(not $s = 'a')", json!(false)),
            ("($t or $t and $f)", json!(true)),
            ("(1 + 2 * 3)", json!(7.0)),
            ("('x' + $s + 1)", json!("xa1")),
            ("('abc' - 'b')", json!("ac")),
            ("('%.2s' * 'abcdef')", json!("ab")),
            ("(not $f and $f)", json!(false)),
        ] {
            assert_eq!(run(text), Some(want), "{text}");
        }
        assert_eq!(run("($missing)"), None);
        assert_eq!(run("(2 <= 2)"), None);
        assert_eq!(names("(#a + '#b' + $c)"), ["#a", "$c"]);
    }
}
