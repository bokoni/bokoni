//! `Json`: text ↔ values. An object is read as a hash (its keys `str`), an array as a
//! list, a number as an `int` when it is written as one (and fits), a `float` otherwise.
//! Written: hashes, records and objects (their fields, in order) as objects, lists and
//! tuples as arrays, a variant as its value (an enum with values) or its name.

use super::{Args, Caps, R, StdFn};
use crate::intern::Interner;
use crate::value::{HashKey, HashMap, Value};
use crate::vm::Runtime;
use std::fmt::Write;

pub(super) static FNS: &[StdFn] = &[
    StdFn {
        name: "Json::parse",
        cap: Caps::NONE,
        named: &[],
        f: parse,
    },
    StdFn {
        name: "Json::parse?",
        cap: Caps::NONE,
        named: &[],
        f: parse_opt,
    },
    StdFn {
        name: "Json::write",
        cap: Caps::NONE,
        named: &["pretty"],
        f: write,
    },
];

/// Nesting allowed when reading (a deeper text is an error, not a stack overflow).
const MAX_DEPTH: usize = 512;

struct Reader<'a> {
    s: &'a [u8],
    pos: usize,
    depth: usize,
}

impl Reader<'_> {
    fn err<T>(&self, msg: &str) -> Result<T, String> {
        let line = self.s[..self.pos].iter().filter(|&&b| b == b'\n').count() + 1;
        let col = self.pos
            - self.s[..self.pos]
                .iter()
                .rposition(|&b| b == b'\n')
                .map_or(0, |p| p + 1)
            + 1;
        Err(format!("{msg} at line {line}, column {col}"))
    }

    fn ws(&mut self) {
        while let Some(b' ' | b'\t' | b'\n' | b'\r') = self.s.get(self.pos) {
            self.pos += 1;
        }
    }

    fn eat(&mut self, b: u8) -> bool {
        self.ws();
        if self.s.get(self.pos) == Some(&b) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn lit(&mut self, word: &str, v: Value) -> Result<Value, String> {
        if self.s[self.pos..].starts_with(word.as_bytes()) {
            self.pos += word.len();
            Ok(v)
        } else {
            self.err("invalid value")
        }
    }

    fn value(&mut self) -> Result<Value, String> {
        self.ws();
        match self.s.get(self.pos) {
            None => self.err("unexpected end"),
            Some(b'{') => self.nested(|r| r.object()),
            Some(b'[') => self.nested(|r| r.array()),
            Some(b'"') => Ok(Value::str(&self.string()?)),
            Some(b't') => self.lit("true", Value::Bool(true)),
            Some(b'f') => self.lit("false", Value::Bool(false)),
            Some(b'n') => self.lit("null", Value::Nil),
            Some(b'-' | b'0'..=b'9') => self.number(),
            Some(_) => self.err("invalid value"),
        }
    }

    fn nested(
        &mut self,
        f: impl FnOnce(&mut Self) -> Result<Value, String>,
    ) -> Result<Value, String> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return self.err("nested too deeply");
        }
        let v = f(self);
        self.depth -= 1;
        v
    }

    fn object(&mut self) -> Result<Value, String> {
        self.pos += 1;
        let mut h = HashMap::default();
        if !self.eat(b'}') {
            loop {
                self.ws();
                if self.s.get(self.pos) != Some(&b'"') {
                    return self.err("expected a key (a string)");
                }
                let k = self.string()?;
                if !self.eat(b':') {
                    return self.err("expected `:`");
                }
                let v = self.value()?;
                h.insert(HashKey::Str(k.as_str().into()), v);
                if self.eat(b'}') {
                    break;
                }
                if !self.eat(b',') {
                    return self.err("expected `,` or `}`");
                }
            }
        }
        let v = Value::Hash(std::rc::Rc::new(std::cell::RefCell::new(h)));
        crate::gc::track(&v);
        Ok(v)
    }

    fn array(&mut self) -> Result<Value, String> {
        self.pos += 1;
        let mut items = Vec::new();
        if !self.eat(b']') {
            loop {
                items.push(self.value()?);
                if self.eat(b']') {
                    break;
                }
                if !self.eat(b',') {
                    return self.err("expected `,` or `]`");
                }
            }
        }
        Ok(Value::list(items))
    }

    fn hex4(&mut self) -> Result<u32, String> {
        let h = self
            .s
            .get(self.pos..self.pos + 4)
            .and_then(|h| std::str::from_utf8(h).ok());
        let Some(n) = h.and_then(|h| u32::from_str_radix(h, 16).ok()) else {
            return self.err("invalid `\\u` escape");
        };
        self.pos += 4;
        Ok(n)
    }

    fn string(&mut self) -> Result<String, String> {
        self.pos += 1;
        let mut out = Vec::new();
        loop {
            match self.s.get(self.pos) {
                None => return self.err("unclosed string"),
                Some(b'"') => {
                    self.pos += 1;
                    return String::from_utf8(out).or_else(|_| self.err("invalid UTF-8"));
                }
                Some(b'\\') => {
                    self.pos += 1;
                    let c = match self.s.get(self.pos) {
                        Some(b'"') => '"',
                        Some(b'\\') => '\\',
                        Some(b'/') => '/',
                        Some(b'b') => '\u{8}',
                        Some(b'f') => '\u{c}',
                        Some(b'n') => '\n',
                        Some(b'r') => '\r',
                        Some(b't') => '\t',
                        Some(b'u') => {
                            self.pos += 1;
                            let mut n = self.hex4()?;
                            // A surrogate pair.
                            if (0xD800..0xDC00).contains(&n)
                                && self.s[self.pos..].starts_with(b"\\u")
                            {
                                self.pos += 2;
                                let lo = self.hex4()?;
                                n = 0x10000
                                    + ((n - 0xD800) << 10)
                                    + (lo.wrapping_sub(0xDC00) & 0x3FF);
                            }
                            let c = char::from_u32(n).unwrap_or('\u{FFFD}');
                            let mut b = [0; 4];
                            out.extend_from_slice(c.encode_utf8(&mut b).as_bytes());
                            continue;
                        }
                        _ => return self.err("invalid escape"),
                    };
                    self.pos += 1;
                    let mut b = [0; 4];
                    out.extend_from_slice(c.encode_utf8(&mut b).as_bytes());
                }
                Some(&b) if b < 0x20 => return self.err("control character in a string"),
                Some(&b) => {
                    out.push(b);
                    self.pos += 1;
                }
            }
        }
    }

    fn number(&mut self) -> Result<Value, String> {
        let start = self.pos;
        let mut float = false;
        while let Some(&b) = self.s.get(self.pos) {
            match b {
                b'0'..=b'9' | b'-' | b'+' => {}
                b'.' | b'e' | b'E' => float = true,
                _ => break,
            }
            self.pos += 1;
        }
        let text = std::str::from_utf8(&self.s[start..self.pos]).unwrap();
        if !float && let Ok(n) = text.parse::<i64>() {
            return Ok(Value::Int(n));
        }
        match text.parse::<f64>() {
            Ok(f) => Ok(Value::Float(f)),
            Err(_) => {
                self.pos = start;
                self.err("invalid number")
            }
        }
    }
}

fn read(text: &str) -> Result<Value, String> {
    let mut r = Reader {
        s: text.as_bytes(),
        pos: 0,
        depth: 0,
    };
    let v = r.value()?;
    r.ws();
    if r.pos < r.s.len() {
        return r.err("text after the value");
    }
    Ok(v)
}

/// `Json.parse(text)`.
fn parse(_: &mut Runtime, a: &mut Args) -> R {
    a.at_most(1)?;
    let text = a.str(0)?;
    read(&text).map_err(|e| a.err(e))
}

/// `Json.parse?(text)`: `nil` if it is not JSON.
fn parse_opt(_: &mut Runtime, a: &mut Args) -> R {
    a.at_most(1)?;
    let text = a.str(0)?;
    Ok(read(&text).unwrap_or(Value::Nil))
}

fn quote(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

struct Writer<'a> {
    out: String,
    pretty: bool,
    interner: &'a Interner,
    /// The containers being written (a structure that contains itself is an error).
    path: Vec<usize>,
    indent: usize,
}

impl Writer<'_> {
    fn newline(&mut self) {
        if self.pretty {
            self.out.push('\n');
            for _ in 0..self.indent {
                self.out.push_str("  ");
            }
        }
    }

    fn seq<'v>(
        &mut self,
        open: char,
        close: char,
        items: impl Iterator<Item = (Option<String>, &'v Value)>,
    ) -> Result<(), String> {
        self.out.push(open);
        self.indent += 1;
        let mut any = false;
        for (k, v) in items {
            if any {
                self.out.push(',');
            }
            any = true;
            self.newline();
            if let Some(k) = k {
                quote(&mut self.out, &k);
                self.out.push(':');
                if self.pretty {
                    self.out.push(' ');
                }
            }
            self.value(v)?;
        }
        self.indent -= 1;
        if any {
            self.newline();
        }
        self.out.push(close);
        Ok(())
    }

    fn value(&mut self, v: &Value) -> Result<(), String> {
        let addr = crate::gc::addr_of_value(v);
        if let Some(a) = addr {
            if self.path.contains(&a) {
                return Err("a structure that contains itself".into());
            }
            self.path.push(a);
        }
        if self.indent >= MAX_DEPTH {
            return Err("nested too deeply".into());
        }
        let r = self.write(v);
        if addr.is_some() {
            self.path.pop();
        }
        r
    }

    fn write(&mut self, v: &Value) -> Result<(), String> {
        let name = |s| self.interner.resolve(s).to_string();
        match v {
            Value::Nil => self.out.push_str("null"),
            Value::Bool(b) => self.out.push_str(if *b { "true" } else { "false" }),
            Value::Int(n) => {
                let _ = write!(self.out, "{n}");
            }
            Value::Float(f) if f.is_finite() => {
                let _ = write!(self.out, "{f:?}");
            }
            Value::Float(f) => return Err(format!("{f} is not a JSON number")),
            Value::Str(s) => quote(&mut self.out, s),
            Value::List(l) => {
                let items = l.borrow().clone();
                self.seq('[', ']', items.iter().map(|v| (None, v)))?;
            }
            Value::Tuple(t) => {
                let items: Vec<Value> = t.iter().cloned().collect();
                self.seq('[', ']', items.iter().map(|v| (None, v)))?;
            }
            Value::Hash(h) => {
                let items: Vec<(String, Value)> = h
                    .borrow()
                    .iter()
                    .map(|(k, v)| {
                        let k = match k {
                            HashKey::Str(s) => s.to_string(),
                            HashKey::Int(n) => n.to_string(),
                            HashKey::Bool(b) => b.to_string(),
                            HashKey::Nil => "null".to_string(),
                        };
                        (k, v.clone())
                    })
                    .collect();
                self.seq('{', '}', items.iter().map(|(k, v)| (Some(k.clone()), v)))?;
            }
            Value::Record(r) => {
                let items: Vec<(String, Value)> = r
                    .borrow()
                    .fields
                    .iter()
                    .map(|(k, v)| (name(*k), v.clone()))
                    .collect();
                self.seq('{', '}', items.iter().map(|(k, v)| (Some(k.clone()), v)))?;
            }
            Value::Object(o) => {
                let o = o.borrow();
                let mut items = Vec::new();
                for (f, v) in o.info.fields.iter().zip(&o.fields) {
                    if matches!(v, Value::Uninit) {
                        return Err(format!(
                            "field `{}` of `{}` is not initialized",
                            name(f.name),
                            o.info.name
                        ));
                    }
                    items.push((name(f.name), v.clone()));
                }
                drop(o);
                self.seq('{', '}', items.iter().map(|(k, v)| (Some(k.clone()), v)))?;
            }
            Value::Variant(i, e) => {
                let (vname, val) = &e.variants[*i as usize];
                if e.valued {
                    let val = val.clone();
                    self.value(&val)?;
                } else {
                    quote(&mut self.out, &name(*vname));
                }
            }
            v => return Err(format!("a {} cannot be written as JSON", v.type_name())),
        }
        Ok(())
    }
}

/// `Json.write(value, pretty: false)`.
fn write(rt: &mut Runtime, a: &mut Args) -> R {
    a.at_most(1)?;
    let pretty = a.named_bool(rt, "pretty")?;
    let Some(v) = a.opt(0).cloned() else {
        return Err(a.err("missing argument 1"));
    };
    let mut w = Writer {
        out: String::new(),
        pretty,
        interner: &rt.interner,
        path: Vec::new(),
        indent: 0,
    };
    let r = stacker::maybe_grow(64 * 1024, 1024 * 1024, || w.value(&v));
    r.map_err(|e| a.err(e))?;
    Ok(Value::str(&w.out))
}
