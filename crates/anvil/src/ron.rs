//! A small reader for the RON subset scene files use: structs, tuples, lists, enums, strings, numbers.

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Num(f32),
    Bool(bool),
    Str(String),
    List(Vec<Value>),
    /// `Name(..)`, `(..)` or a bare `Name`. Fields keep their key if they had one.
    Node(String, Vec<(Option<String>, Value)>),
}

impl Value {
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Node(_, f) => f.iter().find(|(k, _)| k.as_deref() == Some(key)).map(|(_, v)| v),
            _ => None,
        }
    }
    pub fn at(&self, i: usize) -> Option<&Value> {
        match self {
            Value::Node(_, f) => f.get(i).map(|(_, v)| v),
            Value::List(l) => l.get(i),
            _ => None,
        }
    }
    pub fn num(&self) -> Option<f32> {
        if let Value::Num(n) = self { Some(*n) } else { None }
    }
    pub fn str(&self) -> Option<&str> {
        if let Value::Str(s) = self { Some(s) } else { None }
    }
    pub fn name(&self) -> &str {
        if let Value::Node(n, _) = self { n } else { "" }
    }
}

pub fn parse(src: &str) -> Result<Value, String> {
    let mut p = Parser { s: src.as_bytes(), i: 0, depth: 0 };
    let v = p.value()?;
    p.space();
    if p.i < p.s.len() { Err(p.err("unexpected text after the end")) } else { Ok(v) }
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
    depth: usize,
}
/// Brackets inside brackets. Far more than a level needs, far less than the stack holds.
const DEEPEST: usize = 64;

impl Parser<'_> {
    fn err(&self, m: &str) -> String {
        let done = &self.s[..self.i.min(self.s.len())];
        format!("line {}: {m}", done.iter().filter(|c| **c == b'\n').count() + 1)
    }
    fn peek(&self) -> u8 {
        self.s.get(self.i).copied().unwrap_or(0)
    }
    fn space(&mut self) {
        loop {
            if self.peek().is_ascii_whitespace() {
                self.i += 1;
            } else if self.s[self.i..].starts_with(b"//") {
                while self.i < self.s.len() && self.peek() != b'\n' {
                    self.i += 1;
                }
            } else if self.s[self.i..].starts_with(b"/*") {
                while self.i < self.s.len() && !self.s[self.i..].starts_with(b"*/") {
                    self.i += 1;
                }
                self.i = (self.i + 2).min(self.s.len());
            } else {
                return;
            }
        }
    }
    fn ident(&mut self) -> String {
        let a = self.i;
        while self.peek().is_ascii_alphanumeric() || self.peek() == b'_' {
            self.i += 1;
        }
        String::from_utf8_lossy(&self.s[a..self.i]).into_owned()
    }
    fn value(&mut self) -> Result<Value, String> {
        self.depth += 1;
        if self.depth > DEEPEST {
            return Err(self.err("too many brackets inside each other"));
        }
        let v = self.one_value();
        self.depth -= 1;
        v
    }
    fn one_value(&mut self) -> Result<Value, String> {
        self.space();
        match self.peek() {
            b'"' => {
                self.i += 1;
                let mut out = Vec::new();
                loop {
                    match self.peek() {
                        0 => return Err(self.err("string never ends")),
                        b'"' => break,
                        b'\\' => {
                            self.i += 1;
                            out.push(if self.peek() == b'n' { b'\n' } else { self.peek() });
                        }
                        c => out.push(c),
                    }
                    self.i += 1;
                }
                self.i += 1;
                Ok(Value::Str(String::from_utf8_lossy(&out).into_owned()))
            }
            b'[' => {
                self.i += 1;
                let mut l = Vec::new();
                loop {
                    self.space();
                    if self.peek() == b']' {
                        self.i += 1;
                        return Ok(Value::List(l));
                    }
                    l.push(self.value()?);
                    self.comma(b']')?;
                }
            }
            b'(' => Ok(Value::Node(String::new(), self.fields()?)),
            c if c.is_ascii_digit() || c == b'-' || c == b'+' || c == b'.' => {
                let a = self.i;
                while matches!(self.peek(), b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E' | b'_') {
                    self.i += 1;
                }
                let t = String::from_utf8_lossy(&self.s[a..self.i]).replace('_', "");
                match t.parse::<f32>() {
                    Ok(n) if n.is_finite() => Ok(Value::Num(n)),
                    Ok(_) => Err(self.err(&format!("'{t}' is too big"))),
                    Err(_) => Err(self.err(&format!("'{t}' isn't a number"))),
                }
            }
            c if c.is_ascii_alphabetic() || c == b'_' => {
                let name = self.ident();
                self.space();
                let fields = if self.peek() == b'(' { self.fields()? } else { Vec::new() };
                Ok(match name.as_str() {
                    "true" => Value::Bool(true),
                    "false" => Value::Bool(false),
                    // `Some(x)` is just x: every optional field may be written either way.
                    "Some" if fields.len() == 1 => fields.into_iter().next().unwrap().1,
                    _ => Value::Node(name, fields),
                })
            }
            0 => Err(self.err("file ends too early")),
            c => Err(self.err(&format!("unexpected '{}'", c as char))),
        }
    }
    fn comma(&mut self, close: u8) -> Result<(), String> {
        self.space();
        match self.peek() {
            b',' => self.i += 1,
            c if c == close => {}
            _ => return Err(self.err("expected ',' or a closing bracket")),
        }
        Ok(())
    }
    fn fields(&mut self) -> Result<Vec<(Option<String>, Value)>, String> {
        self.i += 1;
        let mut out = Vec::new();
        loop {
            self.space();
            if self.peek() == b')' {
                self.i += 1;
                return Ok(out);
            }
            let start = self.i;
            let mut key = Some(self.ident()).filter(|k| !k.is_empty());
            self.space();
            if key.is_some() && self.peek() == b':' {
                self.i += 1;
            } else {
                key = None;
                self.i = start;
            }
            out.push((key, self.value()?));
            self.comma(b')')?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_scene_syntax() {
        let v = parse("// hi\n(a: Some(1.5), b: [Box((1, -2.0, 3)), Static], c: \"x\", d: Cyl(radius: 2, h: 3,),)").unwrap();
        assert_eq!(v.get("a").unwrap().num(), Some(1.5));
        let b = v.get("b").unwrap().at(0).unwrap();
        assert_eq!((b.name(), b.at(0).unwrap().at(1).unwrap().num()), ("Box", Some(-2.0)));
        assert_eq!(v.get("d").unwrap().get("h").unwrap().num(), Some(3.0));
        assert!(parse("(a: 1\n b: 2)").unwrap_err().starts_with("line 2"));
    }
}
