//! `Csv`: comma (or other) separated values, RFC 4180 (quotes, `""` within them,
//! line breaks in a quoted field, `\n` or `\r\n` between rows).

use super::{Args, Caps, R, StdFn};
use crate::value::{HashKey, Value};
use crate::vm::Runtime;

pub(super) static FNS: &[StdFn] = &[
    StdFn {
        name: "Csv::parse",
        cap: Caps::NONE,
        named: &["header", "sep"],
        f: parse,
    },
    StdFn {
        name: "Csv::write",
        cap: Caps::NONE,
        named: &["header", "sep"],
        f: write,
    },
];

fn sep_arg(rt: &Runtime, a: &mut Args) -> R<char> {
    let s = a.named_str(rt, "sep")?.unwrap_or_else(|| ",".into());
    let mut cs = s.chars();
    match (cs.next(), cs.next()) {
        (Some(c), None) if c != '"' && c != '\n' && c != '\r' => Ok(c),
        _ => Err(a.err(format!(
            "`sep:` must be one character (not a quote or a line break), got {s:?}"
        ))),
    }
}

fn header_arg(rt: &Runtime, a: &mut Args) -> R<bool> {
    match a.named(rt, "header") {
        None => Ok(true),
        Some(Value::Bool(b)) => Ok(b),
        Some(v) => Err(a.err(format!("`header:` must be a bool, got {}", v.type_name()))),
    }
}

/// The rows of `text`, each with the line it starts on.
fn rows(text: &str, sep: char) -> Result<Vec<(usize, Vec<String>)>, String> {
    let mut out = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut line = 1;
    let mut start = 1;
    let mut it = text.chars().peekable();
    // Whether the row holds anything (a blank line is no row).
    let mut any = false;
    while let Some(c) = it.next() {
        match c {
            '"' if field.is_empty() => {
                any = true;
                let open = line;
                loop {
                    match it.next() {
                        Some('"') if it.peek() == Some(&'"') => {
                            it.next();
                            field.push('"');
                        }
                        Some('"') => break,
                        Some(c) => {
                            if c == '\n' {
                                line += 1;
                            }
                            field.push(c);
                        }
                        None => return Err(format!("line {open}: a quote is not closed")),
                    }
                }
                match it.peek() {
                    None | Some('\n' | '\r') => {}
                    Some(&c) if c == sep => {}
                    Some(_) => return Err(format!("line {line}: text after a closing quote")),
                }
            }
            c if c == sep => {
                any = true;
                row.push(std::mem::take(&mut field));
            }
            '\r' if it.peek() == Some(&'\n') => {}
            '\n' => {
                if any {
                    row.push(std::mem::take(&mut field));
                    out.push((start, std::mem::take(&mut row)));
                }
                any = false;
                line += 1;
                start = line;
            }
            c => {
                any = true;
                field.push(c);
            }
        }
    }
    if any {
        row.push(field);
        out.push((start, row));
    }
    Ok(out)
}

/// `Csv.parse(text)`: a hash per row, by the names of the first one; `header: false`:
/// a list of `str` per row. `sep: ";"`, `"\t"`: another separator. A row shorter than
/// the header gives `nil` for the fields it lacks; a longer one is an error.
fn parse(rt: &mut Runtime, a: &mut Args) -> R {
    a.at_most(1)?;
    let text = a.str(0)?;
    let sep = sep_arg(rt, a)?;
    let header = header_arg(rt, a)?;
    let rows = rows(&text, sep).map_err(|e| a.err(e))?;
    let strs = |r: Vec<String>| Value::list(r.iter().map(|s| Value::str(s)).collect());
    if !header {
        return Ok(Value::list(
            rows.into_iter().map(|(_, r)| strs(r)).collect(),
        ));
    }
    let mut it = rows.into_iter();
    let Some((_, names)) = it.next() else {
        return Ok(Value::list(Vec::new()));
    };
    let mut out = Vec::new();
    for (line, r) in it {
        if r.len() > names.len() {
            return Err(a.err(format!(
                "line {line}: {} fields, the header has {}",
                r.len(),
                names.len()
            )));
        }
        let mut vals = r.into_iter();
        out.push(super::hash(names.iter().map(|n| {
            (
                n.clone(),
                vals.next().map_or(Value::Nil, |v| Value::str(&v)),
            )
        })));
    }
    Ok(Value::list(out))
}

fn quote_field(out: &mut String, s: &str, sep: char) {
    if s.contains([sep, '"', '\n', '\r']) {
        out.push('"');
        out.push_str(&s.replace('"', "\"\""));
        out.push('"');
    } else {
        out.push_str(s);
    }
}

fn cell(a: &Args, v: &Value) -> R<String> {
    Ok(match v {
        Value::Str(s) => s.to_string(),
        Value::Nil => String::new(),
        Value::Int(n) => n.to_string(),
        Value::Float(f) => f.to_string(),
        Value::Bool(b) => b.to_string(),
        v => return Err(a.err(format!("a {} cannot be a CSV field", v.type_name()))),
    })
}

/// `Csv.write(rows)`: the text of the rows (lists of fields), or of hashes / records
/// (a header first, from the first one's keys; `header: false` without it). Fields: `str`,
/// numbers, bools, `nil` (empty).
fn write(rt: &mut Runtime, a: &mut Args) -> R {
    a.at_most(1)?;
    let sep = sep_arg(rt, a)?;
    let header = header_arg(rt, a)?;
    let rows: Vec<Value> = match a.opt(0) {
        Some(Value::List(l)) => l.borrow().clone(),
        Some(v) => return Err(a.err(format!("argument 1 must be a list, got {}", v.type_name()))),
        None => return Err(a.err("missing argument 1")),
    };
    let mut table: Vec<Vec<String>> = Vec::new();
    let mut keys: Option<Vec<String>> = None;
    for r in &rows {
        let fields: Vec<(Option<String>, Value)> = match r {
            Value::List(l) => l.borrow().iter().map(|v| (None, v.clone())).collect(),
            Value::Tuple(t) => t.iter().map(|v| (None, v.clone())).collect(),
            Value::Hash(h) => {
                let mut v = Vec::new();
                for (k, x) in h.borrow().iter() {
                    let k = match k {
                        HashKey::Str(s) => s.to_string(),
                        HashKey::Int(n) => n.to_string(),
                        HashKey::Bool(b) => b.to_string(),
                        HashKey::Nil => String::new(),
                    };
                    v.push((Some(k), x.clone()));
                }
                v
            }
            Value::Record(rc) => rc
                .borrow()
                .fields
                .iter()
                .map(|(k, x)| (Some(rt.interner.resolve(*k).to_string()), x.clone()))
                .collect(),
            v => {
                return Err(a.err(format!(
                    "a row must be a list, hash or record, got a {}",
                    v.type_name()
                )));
            }
        };
        let keyed = fields.first().is_some_and(|(k, _)| k.is_some());
        if keyed {
            let ks = keys.get_or_insert_with(|| {
                let ks: Vec<String> = fields.iter().map(|(k, _)| k.clone().unwrap()).collect();
                if header {
                    table.push(ks.clone());
                }
                ks
            });
            let mut line = Vec::new();
            for k in ks.iter() {
                let v = fields
                    .iter()
                    .find(|(n, _)| n.as_deref() == Some(k.as_str()));
                line.push(cell(a, v.map_or(&Value::Nil, |(_, v)| v))?);
            }
            if let Some((Some(k), _)) = fields
                .iter()
                .find(|(n, _)| !ks.contains(n.as_ref().unwrap()))
            {
                return Err(a.err(format!("`{k}` is not a column (the first row's keys)")));
            }
            table.push(line);
        } else {
            table.push(fields.iter().map(|(_, v)| cell(a, v)).collect::<R<_>>()?);
        }
    }
    let mut out = String::new();
    for r in table {
        for (i, f) in r.iter().enumerate() {
            if i > 0 {
                out.push(sep);
            }
            quote_field(&mut out, f, sep);
        }
        out.push('\n');
    }
    Ok(Value::str(&out))
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_quotes_and_line_breaks() {
        let r = super::rows("a,\"b,\"\"c\"\"\"\r\n\n\"x\ny\",\n", ',').unwrap();
        assert_eq!(
            r,
            vec![
                (1, vec!["a".to_string(), "b,\"c\"".to_string()]),
                (3, vec!["x\ny".to_string(), String::new()]),
            ]
        );
        assert!(super::rows("\"a", ',').is_err());
        assert!(super::rows("\"a\"b", ',').is_err());
    }
}
