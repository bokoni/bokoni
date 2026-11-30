//! `Cli`: the script's options and arguments, read after a usage text that is also
//! its `--help` (in the manner of docopt).
//!
//! ```text
//! Usage: deploy [options] <target> [<files>...]
//!
//!   -f, --force        Overwrite what exists
//!   -p, --port <n>     Port [default: 8080]
//!   -t, --tag <t>...   Tags (repeatable)
//! ```
//!
//! gives `{force: false, port: 8080, tag: [], target: "prod", files: []}`.

use super::{Args, Caps, R, StdFn};
use crate::diagnostic::Error;
use crate::value::Value;
use crate::vm::Runtime;

pub(super) static FNS: &[StdFn] = &[StdFn {
    name: "Cli::parse",
    cap: Caps::NONE,
    named: &["args"],
    f: parse,
}];

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Str,
    Int,
    Float,
}

struct Opt {
    short: Option<char>,
    long: Option<String>,
    field: String,
    /// What it takes (`None`: a flag).
    value: Option<Kind>,
    /// Repeatable: a list of its values.
    many: bool,
    default: Value,
}

impl Opt {
    fn shown(&self) -> String {
        match (&self.long, self.short) {
            (Some(l), _) => format!("--{l}"),
            (None, Some(c)) => format!("-{c}"),
            _ => String::new(),
        }
    }
}

struct Pos {
    name: String,
    optional: bool,
    many: bool,
}

struct Spec {
    prog: String,
    usage: String,
    help: String,
    opts: Vec<Opt>,
    pos: Vec<Pos>,
}

/// The text without its common indentation and its blank lines around.
fn dedent(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.iter().position(|l| !l.trim().is_empty());
    let end = lines.iter().rposition(|l| !l.trim().is_empty());
    let (Some(start), Some(end)) = (start, end) else {
        return String::new();
    };
    let lines = &lines[start..=end];
    let indent = lines
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.len() - l.trim_start().len())
        .min()
        .unwrap_or(0);
    let mut out = String::new();
    for l in lines {
        out.push_str(l.get(indent..).unwrap_or("").trim_end());
        out.push('\n');
    }
    out
}

fn field_name(s: &str) -> String {
    s.replace('-', "_")
}

/// The value of `[default: …]` in a help text.
fn default_in(help: &str) -> Option<String> {
    let lower = help.to_ascii_lowercase();
    let i = lower.find("[default:")?;
    let rest = &help[i + "[default:".len()..];
    let end = rest.find(']')?;
    Some(rest[..end].trim().to_string())
}

fn spec(text: &str) -> Result<Spec, String> {
    let help = dedent(text);
    let mut s = Spec {
        prog: "script".into(),
        usage: String::new(),
        help: help.clone(),
        opts: Vec::new(),
        pos: Vec::new(),
    };
    for line in help.lines() {
        let t = line.trim();
        if t.len() >= 6 && t[..6].eq_ignore_ascii_case("usage:") {
            s.usage = t.to_string();
            let mut words = t[6..].split_whitespace();
            if let Some(p) = words.next() {
                s.prog = p.to_string();
            }
            for w in words {
                if w.starts_with('-') || w.starts_with("[-") || w.eq_ignore_ascii_case("[options]")
                {
                    continue;
                }
                let optional = w.starts_with('[');
                let many = w.contains("...");
                let inner = w.trim_end_matches("...").trim_matches(['[', ']']);
                let inner = inner.trim_end_matches("...");
                let Some(name) = inner.strip_prefix('<').and_then(|n| n.strip_suffix('>')) else {
                    return Err(format!(
                        "in the usage: `{w}` (an argument is written `<name>`)"
                    ));
                };
                s.pos.push(Pos {
                    name: field_name(name),
                    optional,
                    many,
                });
            }
        } else if t.starts_with('-') {
            let (head, text) = match t.find("  ").or_else(|| t.find('\t')) {
                Some(i) => (&t[..i], t[i..].trim()),
                None => (t, ""),
            };
            let mut o = Opt {
                short: None,
                long: None,
                field: String::new(),
                value: None,
                many: false,
                default: Value::Bool(false),
            };
            for part in head.replace(',', " ").split_whitespace() {
                let (name, val) = match part.split_once('=') {
                    Some((n, v)) => (n, Some(v)),
                    None => (part, None),
                };
                if let Some(l) = name.strip_prefix("--") {
                    o.long = Some(l.to_string());
                } else if let Some(c) = name.strip_prefix('-') {
                    let mut cs = c.chars();
                    match (cs.next(), cs.next()) {
                        (Some(c), None) => o.short = Some(c),
                        _ => return Err(format!("in an option: `{part}` (`-x` or `--name`)")),
                    }
                } else {
                    o.value = Some(Kind::Str);
                    o.many |= name.ends_with("...");
                }
                if let Some(v) = val {
                    o.value = Some(Kind::Str);
                    o.many |= v.ends_with("...");
                }
            }
            o.field = match (&o.long, o.short) {
                (Some(l), _) => field_name(l),
                (None, Some(c)) => c.to_string(),
                _ => return Err(format!("in an option: `{t}`")),
            };
            if o.value.is_some() {
                let d = default_in(text);
                o.value = Some(match &d {
                    Some(d) if d.parse::<i64>().is_ok() => Kind::Int,
                    Some(d) if d.parse::<f64>().is_ok() => Kind::Float,
                    _ => Kind::Str,
                });
                o.default = match d {
                    _ if o.many => Value::list(Vec::new()),
                    Some(d) => convert(&o, &d)?,
                    None => Value::Nil,
                };
            }
            s.opts.push(o);
        }
    }
    let mut seen = std::collections::HashSet::new();
    for f in s
        .opts
        .iter()
        .map(|o| &o.field)
        .chain(s.pos.iter().map(|p| &p.name))
    {
        if !seen.insert(f.clone()) {
            return Err(format!("`{f}` is named twice"));
        }
    }
    Ok(s)
}

fn convert(o: &Opt, v: &str) -> Result<Value, String> {
    Ok(match o.value {
        Some(Kind::Int) => Value::Int(
            v.parse()
                .map_err(|_| format!("{} expects an integer, got '{v}'", o.shown()))?,
        ),
        Some(Kind::Float) => Value::Float(
            v.parse()
                .map_err(|_| format!("{} expects a number, got '{v}'", o.shown()))?,
        ),
        _ => Value::str(v),
    })
}

enum Outcome {
    Values(Vec<(String, Value)>),
    Help,
}

fn read(s: &Spec, argv: &[String]) -> Result<Outcome, String> {
    let mut vals: Vec<Option<Value>> = s.opts.iter().map(|_| None).collect();
    let mut posv: Vec<String> = Vec::new();
    let has_long = |n: &str| s.opts.iter().any(|o| o.long.as_deref() == Some(n));
    let has_short = |c: char| s.opts.iter().any(|o| o.short == Some(c));
    let set = |vals: &mut Vec<Option<Value>>, k: usize, raw: Option<&str>| -> Result<(), String> {
        let o = &s.opts[k];
        let v = match raw {
            Some(r) => convert(o, r)?,
            None => Value::Bool(true),
        };
        if o.many {
            let mut l = match &vals[k] {
                Some(Value::List(l)) => l.borrow().clone(),
                _ => Vec::new(),
            };
            l.push(v);
            vals[k] = Some(Value::list(l));
        } else {
            vals[k] = Some(v);
        }
        Ok(())
    };
    let mut only_pos = false;
    let mut i = 0;
    while i < argv.len() {
        let a = &argv[i];
        i += 1;
        let numeric = a.len() > 1 && a[1..].parse::<f64>().is_ok();
        if only_pos
            || a == "-"
            || !a.starts_with('-')
            || (numeric && !has_short(a.chars().nth(1).unwrap()))
        {
            posv.push(a.clone());
        } else if a == "--" {
            only_pos = true;
        } else if let Some(body) = a.strip_prefix("--") {
            let (name, inline) = match body.split_once('=') {
                Some((n, v)) => (n, Some(v)),
                None => (body, None),
            };
            if name == "help" && !has_long("help") {
                return Ok(Outcome::Help);
            }
            let Some(k) = s.opts.iter().position(|o| o.long.as_deref() == Some(name)) else {
                return Err(format!("unknown option --{name}"));
            };
            if s.opts[k].value.is_some() {
                let v = match inline {
                    Some(v) => v.to_string(),
                    None if i < argv.len() => {
                        i += 1;
                        argv[i - 1].clone()
                    }
                    None => return Err(format!("--{name} expects a value")),
                };
                set(&mut vals, k, Some(&v))?;
            } else if inline.is_some() {
                return Err(format!("--{name} takes no value"));
            } else {
                set(&mut vals, k, None)?;
            }
        } else {
            let body = &a[1..];
            for (j, c) in body.char_indices() {
                if c == 'h' && !has_short('h') {
                    return Ok(Outcome::Help);
                }
                let Some(k) = s.opts.iter().position(|o| o.short == Some(c)) else {
                    return Err(format!("unknown option -{c}"));
                };
                if s.opts[k].value.is_some() {
                    let rest = &body[j + c.len_utf8()..];
                    let v = if !rest.is_empty() {
                        rest.to_string()
                    } else if i < argv.len() {
                        i += 1;
                        argv[i - 1].clone()
                    } else {
                        return Err(format!("-{c} expects a value"));
                    };
                    set(&mut vals, k, Some(&v))?;
                    break;
                }
                set(&mut vals, k, None)?;
            }
        }
    }
    let mut out: Vec<(String, Value)> = s
        .opts
        .iter()
        .zip(vals)
        .map(|(o, v)| (o.field.clone(), v.unwrap_or_else(|| o.default.clone())))
        .collect();
    let mut idx = 0;
    for (k, p) in s.pos.iter().enumerate() {
        let remaining = posv.len() - idx;
        let need_after = s.pos[k + 1..].iter().filter(|p| !p.optional).count();
        let free = remaining.saturating_sub(need_after);
        let v = if p.many {
            if free == 0 && !p.optional {
                return Err(format!("missing <{}>", p.name));
            }
            let l = posv[idx..idx + free]
                .iter()
                .map(|s| Value::str(s))
                .collect();
            idx += free;
            Value::list(l)
        } else if free > 0 {
            idx += 1;
            Value::str(&posv[idx - 1])
        } else if p.optional {
            Value::Nil
        } else {
            return Err(format!("missing <{}>", p.name));
        };
        out.push((p.name.clone(), v));
    }
    if idx < posv.len() {
        return Err(format!("unexpected argument '{}'", posv[idx]));
    }
    Ok(Outcome::Values(out))
}

/// `Cli.parse(usage, args: list)`: the script's arguments (`Sys.args()`, or `args:`)
/// read after `usage`, in a record. `-h` / `--help` prints the usage and ends the
/// script; a wrong argument prints the error and the usage line on the error output,
/// and ends it with code 2.
fn parse(rt: &mut Runtime, a: &mut Args) -> R {
    a.at_most(1)?;
    let text = a.str(0)?;
    let argv: Vec<String> = match &a.named(rt, "args") {
        None => rt.script_args.clone(),
        Some(Value::List(l)) => {
            let mut v = Vec::new();
            for x in l.borrow().iter() {
                match x {
                    Value::Str(s) => v.push(s.to_string()),
                    x => {
                        return Err(
                            a.err(format!("`args:` must hold strs, got a {}", x.type_name()))
                        );
                    }
                }
            }
            v
        }
        Some(v) => return Err(a.err(format!("`args:` must be a list, got {}", v.type_name()))),
    };
    let s = spec(&text).map_err(|e| a.err(e))?;
    match read(&s, &argv) {
        Ok(Outcome::Values(fields)) => {
            let fields = fields
                .iter()
                .map(|(n, v)| (n.as_str(), v.clone()))
                .collect();
            Ok(super::record(rt, fields))
        }
        Ok(Outcome::Help) => {
            (rt.output)(&s.help);
            Err(Error::exit(0, a.span))
        }
        Err(msg) => {
            let mut m = format!("{}: {msg}\n", s.prog);
            if !s.usage.is_empty() {
                m.push_str(&s.usage);
                m.push('\n');
            }
            m.push_str(&format!("Try '{} --help' for more information.\n", s.prog));
            (rt.err_output)(&m);
            Err(Error::exit(2, a.span))
        }
    }
}
