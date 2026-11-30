//! `Cli`: the script's options and arguments, declared; the help is made from them.
//!
//! ```ruby
//! let o = Cli.parse(
//!   name: "deploy", about: "Deploys the app.",
//!   options: [
//!     Cli.flag("force", short: "f", help: "Overwrite what exists"),
//!     Cli.option("port", short: "p", default: 8080, help: "Port"),
//!   ],
//!   args: [Cli.arg("target"), Cli.arg("files", many: true, optional: true)],
//! )
//! ```
//!
//! gives `{force: false, port: 8080, target: "prod", files: []}`. `Cli.flag`,
//! `Cli.option`, `Cli.arg` and `Cli.command` return records that describe them.

use super::{Args, Caps, R, StdFn};
use crate::diagnostic::Error;
use crate::value::Value;
use crate::vm::Runtime;

pub(super) static FNS: &[StdFn] = &[
    StdFn {
        name: "Cli::flag",
        cap: Caps::NONE,
        named: &["short", "help", "env"],
        f: flag,
    },
    StdFn {
        name: "Cli::option",
        cap: Caps::NONE,
        named: &[
            "short", "help", "default", "kind", "many", "choices", "env", "required", "value",
        ],
        f: option,
    },
    StdFn {
        name: "Cli::arg",
        cap: Caps::NONE,
        named: &["help", "optional", "many", "default"],
        f: arg,
    },
    StdFn {
        name: "Cli::command",
        cap: Caps::NONE,
        named: &["about", "options", "args", "commands"],
        f: command,
    },
    StdFn {
        name: "Cli::parse",
        cap: Caps::NONE,
        named: &[
            "name", "about", "version", "options", "args", "commands", "argv",
        ],
        f: parse,
    },
];

// ---------------------------------------------------------------------------
// Declarations: records built by `Cli.flag` & co.

/// A valid name: letters, digits, `-`, `_`, not starting with `-`.
fn check_name(a: &Args, n: &str) -> R<()> {
    if n.is_empty()
        || n.starts_with('-')
        || !n
            .chars()
            .all(|c| c.is_alphanumeric() || c == '-' || c == '_')
    {
        return Err(a.err(format!(
            "invalid name {n:?} (letters, digits, `-`, `_`; without the leading `--`)"
        )));
    }
    Ok(())
}

fn short_arg(rt: &Runtime, a: &mut Args) -> R<Value> {
    match a.named_str(rt, "short")? {
        None => Ok(Value::Nil),
        Some(s) => {
            let mut cs = s.chars();
            match (cs.next(), cs.next()) {
                (Some('h'), None) => Err(a.err("`-h` is the help")),
                (Some(c), None) if c.is_alphanumeric() => Ok(Value::str(&s)),
                _ => Err(a.err(format!("`short:` must be one letter, got {s:?}"))),
            }
        }
    }
}

fn opt_bool(rt: &Runtime, a: &mut Args, name: &str) -> R<Value> {
    Ok(Value::Bool(a.named_bool(rt, name)?))
}

fn opt_str(rt: &Runtime, a: &mut Args, name: &str) -> R<Value> {
    Ok(a.named_str(rt, name)?
        .map_or(Value::Nil, |s| Value::str(&s)))
}

/// `Cli.flag("force", short: "f", help: "…", env: "FORCE")`: `true` when given.
fn flag(rt: &mut Runtime, a: &mut Args) -> R {
    a.at_most(1)?;
    let name = a.str(0)?;
    check_name(a, &name)?;
    let short = short_arg(rt, a)?;
    let help = opt_str(rt, a, "help")?;
    let env = opt_str(rt, a, "env")?;
    Ok(super::record(
        rt,
        vec![
            ("decl", Value::str("flag")),
            ("name", Value::str(&name)),
            ("short", short),
            ("help", help),
            ("env", env),
        ],
    ))
}

/// `Cli.option("port", short: "p", default: 8080, help: "…")`: takes a value, of the
/// type of its default (or `kind: "int"`, `"float"`, `"str"`); `many: true` repeatable
/// (a list), `choices: […]`, `env: "PORT"` read when it is not given, `required: true`,
/// `value: "n"` its name in the help.
fn option(rt: &mut Runtime, a: &mut Args) -> R {
    a.at_most(1)?;
    let name = a.str(0)?;
    check_name(a, &name)?;
    let short = short_arg(rt, a)?;
    let help = opt_str(rt, a, "help")?;
    let default = a.named(rt, "default").unwrap_or(Value::Nil);
    let ty = match a.named_str(rt, "kind")?.as_deref() {
        Some(t @ ("int" | "float" | "str")) => t.to_string(),
        Some(t) => return Err(a.err(format!("unknown type {t:?} (int, float, str)"))),
        None => match &default {
            Value::Int(_) => "int".into(),
            Value::Float(_) => "float".into(),
            Value::Str(_) | Value::Nil => "str".into(),
            v => {
                return Err(a.err(format!(
                    "`default:` must be an int, a float or a str, got {}",
                    v.type_name()
                )));
            }
        },
    };
    let ok = matches!(
        (&default, ty.as_str()),
        (Value::Nil, _)
            | (Value::Int(_), "int" | "float")
            | (Value::Float(_), "float")
            | (Value::Str(_), "str")
    );
    if !ok {
        let article = if ty == "int" { "an" } else { "a" };
        return Err(a.err(format!("`default:` is not {article} {ty}")));
    }
    let many = a.named_bool(rt, "many")?;
    if many && !matches!(default, Value::Nil) {
        return Err(a.err("a `many:` option has no default (it is `[]`)"));
    }
    let choices = match a.named(rt, "choices") {
        None | Some(Value::Nil) => Value::Nil,
        Some(v @ Value::List(_)) => {
            let bad = match &v {
                Value::List(l) => l.borrow().iter().any(|x| !matches!(x, Value::Str(_))),
                _ => false,
            };
            if bad {
                return Err(a.err("`choices:` must be a list of strs"));
            }
            v
        }
        Some(v) => {
            return Err(a.err(format!("`choices:` must be a list, got {}", v.type_name())));
        }
    };
    let env = opt_str(rt, a, "env")?;
    let required = opt_bool(rt, a, "required")?;
    let value = opt_str(rt, a, "value")?;
    Ok(super::record(
        rt,
        vec![
            ("decl", Value::str("option")),
            ("name", Value::str(&name)),
            ("short", short),
            ("help", help),
            ("default", default),
            ("kind", Value::str(&ty)),
            ("many", Value::Bool(many)),
            ("choices", choices),
            ("env", env),
            ("required", required),
            ("value", value),
        ],
    ))
}

/// `Cli.arg("files", many: true, optional: true)`: a positional argument (`many:` the
/// rest, a list; `optional:` `nil`, or `default:`, when missing).
fn arg(rt: &mut Runtime, a: &mut Args) -> R {
    a.at_most(1)?;
    let name = a.str(0)?;
    check_name(a, &name)?;
    let help = opt_str(rt, a, "help")?;
    let optional = a.named_bool(rt, "optional")?;
    let many = opt_bool(rt, a, "many")?;
    let default = opt_str(rt, a, "default")?;
    let optional = optional || matches!(default, Value::Str(_));
    Ok(super::record(
        rt,
        vec![
            ("decl", Value::str("arg")),
            ("name", Value::str(&name)),
            ("help", help),
            ("optional", Value::Bool(optional)),
            ("many", many),
            ("default", default),
        ],
    ))
}

fn list_arg(rt: &Runtime, a: &mut Args, n: &str) -> R<Value> {
    match a.named(rt, n) {
        None | Some(Value::Nil) => Ok(Value::list(Vec::new())),
        Some(v @ Value::List(_)) => Ok(v),
        Some(v) => Err(a.err(format!("`{n}:` must be a list, got {}", v.type_name()))),
    }
}

/// `Cli.command("build", about: "…", options: […], args: […])`: a sub-command
/// (`deploy build --release`); its values join the result, its name in `command`.
fn command(rt: &mut Runtime, a: &mut Args) -> R {
    a.at_most(1)?;
    let name = a.str(0)?;
    check_name(a, &name)?;
    let about = opt_str(rt, a, "about")?;
    let options = list_arg(rt, a, "options")?;
    let args = list_arg(rt, a, "args")?;
    let commands = list_arg(rt, a, "commands")?;
    Ok(super::record(
        rt,
        vec![
            ("decl", Value::str("command")),
            ("name", Value::str(&name)),
            ("about", about),
            ("options", options),
            ("args", args),
            ("commands", commands),
        ],
    ))
}

// ---------------------------------------------------------------------------
// The declarations read back.

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Str,
    Int,
    Float,
}

struct Opt {
    name: String,
    field: String,
    short: Option<char>,
    help: String,
    /// What it takes (`None`: a flag).
    value: Option<Kind>,
    placeholder: String,
    many: bool,
    default: Value,
    choices: Vec<String>,
    env: Option<String>,
    required: bool,
}

struct Pos {
    name: String,
    field: String,
    help: String,
    optional: bool,
    many: bool,
    default: Value,
}

struct Cmd {
    name: String,
    about: String,
    opts: Vec<Opt>,
    pos: Vec<Pos>,
    commands: Vec<Cmd>,
}

/// Reads the records `Cli.flag` & co. made.
struct Reader<'a> {
    rt: &'a Runtime,
}

impl Reader<'_> {
    fn get(&self, v: &Value, k: &str) -> Value {
        match v {
            Value::Record(r) => r
                .borrow()
                .fields
                .iter()
                .find(|(n, _)| self.rt.interner.resolve(*n) == k)
                .map_or(Value::Nil, |(_, v)| v.clone()),
            _ => Value::Nil,
        }
    }

    fn s(&self, v: &Value, k: &str) -> String {
        match &self.get(v, k) {
            Value::Str(s) => s.to_string(),
            _ => String::new(),
        }
    }

    fn b(&self, v: &Value, k: &str) -> bool {
        matches!(self.get(v, k), Value::Bool(true))
    }

    fn items(&self, v: &Value) -> Vec<Value> {
        match v {
            Value::List(l) => l.borrow().clone(),
            _ => Vec::new(),
        }
    }

    fn opt(&self, v: &Value) -> Result<Opt, String> {
        let k = self.s(v, "decl");
        if k != "flag" && k != "option" {
            return Err(format!(
                "`options:` holds `Cli.flag(…)` and `Cli.option(…)`, got {}",
                describe(&k, v)
            ));
        }
        let name = self.s(v, "name");
        let value = (k == "option").then(|| match self.s(v, "kind").as_str() {
            "int" => Kind::Int,
            "float" => Kind::Float,
            _ => Kind::Str,
        });
        let many = self.b(v, "many");
        let default = match (value, self.get(v, "default")) {
            (None, _) => Value::Bool(false),
            _ if many => Value::list(Vec::new()),
            (Some(Kind::Float), Value::Int(n)) => Value::Float(n as f64),
            (_, d) => d,
        };
        let placeholder = match self.s(v, "value") {
            p if p.is_empty() => name.clone(),
            p => p,
        };
        Ok(Opt {
            field: name.replace('-', "_"),
            short: self.s(v, "short").chars().next(),
            help: self.s(v, "help"),
            value,
            placeholder,
            many,
            default,
            choices: self
                .items(&self.get(v, "choices"))
                .iter()
                .filter_map(|c| match c {
                    Value::Str(s) => Some(s.to_string()),
                    _ => None,
                })
                .collect(),
            env: Some(self.s(v, "env")).filter(|e| !e.is_empty()),
            required: self.b(v, "required"),
            name,
        })
    }

    fn pos(&self, v: &Value) -> Result<Pos, String> {
        let k = self.s(v, "decl");
        if k != "arg" {
            return Err(format!(
                "`args:` holds `Cli.arg(…)`, got {}",
                describe(&k, v)
            ));
        }
        let name = self.s(v, "name");
        let many = self.b(v, "many");
        Ok(Pos {
            field: name.replace('-', "_"),
            help: self.s(v, "help"),
            optional: self.b(v, "optional"),
            many,
            default: if many {
                Value::list(Vec::new())
            } else {
                self.get(v, "default")
            },
            name,
        })
    }

    fn cmd(
        &self,
        name: String,
        about: String,
        opts: &Value,
        args: &Value,
        cmds: &Value,
    ) -> Result<Cmd, String> {
        let mut c = Cmd {
            name,
            about,
            opts: Vec::new(),
            pos: Vec::new(),
            commands: Vec::new(),
        };
        for o in self.items(opts) {
            c.opts.push(self.opt(&o)?);
        }
        for p in self.items(args) {
            c.pos.push(self.pos(&p)?);
        }
        for s in self.items(cmds) {
            let k = self.s(&s, "decl");
            if k != "command" {
                return Err(format!(
                    "`commands:` holds `Cli.command(…)`, got {}",
                    describe(&k, &s)
                ));
            }
            let sub = self.cmd(
                self.s(&s, "name"),
                self.s(&s, "about"),
                &self.get(&s, "options"),
                &self.get(&s, "args"),
                &self.get(&s, "commands"),
            )?;
            c.commands.push(sub);
        }
        if !c.commands.is_empty() && !c.pos.is_empty() {
            return Err(format!(
                "`{}` has both `args:` and `commands:` (the arguments go to the commands)",
                c.name
            ));
        }
        let mut optional = false;
        for (i, p) in c.pos.iter().enumerate() {
            if p.many && i + 1 < c.pos.len() {
                return Err(format!(
                    "`{}` takes the rest: it must be the last argument",
                    p.name
                ));
            }
            if optional && !p.optional {
                return Err(format!(
                    "`{}` is required after an optional argument",
                    p.name
                ));
            }
            optional |= p.optional;
        }
        Ok(c)
    }
}

fn describe(kind: &str, v: &Value) -> String {
    if kind.is_empty() {
        format!("a {}", v.type_name())
    } else {
        format!("a `Cli.{kind}`")
    }
}

/// Each name once along a chain of commands (their values share a record).
fn check_names(
    c: &Cmd,
    fields: &mut Vec<String>,
    longs: &mut Vec<String>,
    shorts: &mut Vec<char>,
) -> Result<(), String> {
    let marks = (fields.len(), longs.len(), shorts.len());
    for f in c
        .opts
        .iter()
        .map(|o| &o.field)
        .chain(c.pos.iter().map(|p| &p.field))
    {
        if f == "command" || fields.contains(f) {
            return Err(format!("`{f}` is declared twice (or is `command`)"));
        }
        fields.push(f.clone());
    }
    for o in &c.opts {
        if o.name == "help" || o.name == "version" || longs.contains(&o.name) {
            return Err(format!("--{} is declared twice (or is built in)", o.name));
        }
        longs.push(o.name.clone());
        if let Some(s) = o.short {
            if shorts.contains(&s) {
                return Err(format!("-{s} is declared twice"));
            }
            shorts.push(s);
        }
    }
    let mut seen = Vec::new();
    for s in &c.commands {
        if seen.contains(&&s.name) {
            return Err(format!("the command `{}` is declared twice", s.name));
        }
        seen.push(&s.name);
        check_names(s, fields, longs, shorts)?;
    }
    fields.truncate(marks.0);
    longs.truncate(marks.1);
    shorts.truncate(marks.2);
    Ok(())
}

// ---------------------------------------------------------------------------
// Help.

fn usage_line(path: &str, c: &Cmd) -> String {
    let mut u = format!("Usage: {path}");
    if !c.opts.is_empty() {
        u.push_str(" [options]");
    }
    if !c.commands.is_empty() {
        u.push_str(" <command>");
    }
    for p in &c.pos {
        let dots = if p.many { "..." } else { "" };
        if p.optional {
            u.push_str(&format!(" [<{}>{dots}]", p.name));
        } else {
            u.push_str(&format!(" <{}>{dots}", p.name));
        }
    }
    u
}

fn table(out: &mut String, title: &str, rows: &[(String, String)]) {
    if rows.is_empty() {
        return;
    }
    let w = rows
        .iter()
        .map(|(l, _)| l.chars().count())
        .max()
        .unwrap_or(0);
    out.push_str(&format!("\n{title}:\n"));
    for (l, r) in rows {
        if r.is_empty() {
            out.push_str(&format!("  {l}\n"));
        } else {
            out.push_str(&format!("  {l:w$}  {r}\n"));
        }
    }
}

fn shown(v: &Value) -> String {
    match v {
        Value::Str(s) => format!("{s:?}"),
        Value::Int(n) => n.to_string(),
        Value::Float(f) => format!("{f:?}"),
        _ => String::new(),
    }
}

fn help(path: &str, c: &Cmd, version: bool) -> String {
    let mut out = String::new();
    if !c.about.is_empty() {
        out.push_str(&c.about);
        out.push_str("\n\n");
    }
    out.push_str(&usage_line(path, c));
    out.push('\n');
    let args: Vec<(String, String)> = c
        .pos
        .iter()
        .map(|p| {
            let mut h = p.help.clone();
            if let Value::Str(d) = &p.default {
                h = format!("{h} (default: {d:?})").trim().to_string();
            }
            (format!("<{}>", p.name), h)
        })
        .collect();
    table(&mut out, "Arguments", &args);
    let mut opts: Vec<(String, String)> = c
        .opts
        .iter()
        .map(|o| {
            let mut l = match o.short {
                Some(s) => format!("-{s}, --{}", o.name),
                None => format!("    --{}", o.name),
            };
            if o.value.is_some() {
                l.push_str(&format!(" <{}>", o.placeholder));
                if o.many {
                    l.push_str("...");
                }
            }
            let mut notes = Vec::new();
            if !o.choices.is_empty() {
                notes.push(format!("one of: {}", o.choices.join(", ")));
            }
            if o.required {
                notes.push("required".into());
            } else if !matches!(o.default, Value::Nil | Value::Bool(_) | Value::List(_)) {
                notes.push(format!("default: {}", shown(&o.default)));
            }
            if let Some(e) = &o.env {
                notes.push(format!("env: {e}"));
            }
            let mut h = o.help.clone();
            if !notes.is_empty() {
                h = format!("{h} ({})", notes.join("; ")).trim().to_string();
            }
            (l, h)
        })
        .collect();
    opts.push(("-h, --help".into(), "Show this help".into()));
    if version {
        opts.push(("    --version".into(), "Show the version".into()));
    }
    table(&mut out, "Options", &opts);
    let cmds: Vec<(String, String)> = c
        .commands
        .iter()
        .map(|s| {
            let first = s.about.lines().next().unwrap_or("").to_string();
            (s.name.clone(), first)
        })
        .collect();
    table(&mut out, "Commands", &cmds);
    out
}

// ---------------------------------------------------------------------------
// Reading the arguments.

enum Outcome {
    Values(Vec<(String, Value)>),
    /// The help of the command at that depth.
    Help(usize),
    Version,
}

struct Failure {
    msg: String,
    /// The command it concerns (its depth).
    depth: usize,
}

fn convert(o: &Opt, v: &str) -> Result<Value, String> {
    if !o.choices.is_empty() && !o.choices.iter().any(|c| c == v) {
        return Err(format!(
            "--{} must be one of {}, got '{v}'",
            o.name,
            o.choices.join(", ")
        ));
    }
    Ok(match o.value {
        Some(Kind::Int) => Value::Int(
            v.parse()
                .map_err(|_| format!("--{} expects an integer, got '{v}'", o.name))?,
        ),
        Some(Kind::Float) => Value::Float(
            v.parse()
                .map_err(|_| format!("--{} expects a number, got '{v}'", o.name))?,
        ),
        _ => Value::str(v),
    })
}

/// A flag's value from its environment variable.
fn env_flag(o: &Opt, v: &str) -> Result<Value, String> {
    match v.to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Ok(Value::Bool(true)),
        "" | "0" | "false" | "no" | "off" => Ok(Value::Bool(false)),
        _ => Err(format!(
            "{} (for --{}) must be true or false, got '{v}'",
            o.env.as_deref().unwrap_or(""),
            o.name
        )),
    }
}

/// An option, from the innermost command outwards: (depth, index).
fn find(chain: &[&Cmd], f: impl Fn(&Opt) -> bool) -> Option<(usize, usize)> {
    (0..chain.len())
        .rev()
        .find_map(|d| chain[d].opts.iter().position(&f).map(|k| (d, k)))
}

type Vals = Vec<Vec<Option<Value>>>;

fn set(vals: &mut Vals, o: &Opt, d: usize, k: usize, raw: Option<&str>) -> Result<(), String> {
    let v = match raw {
        Some(r) => convert(o, r)?,
        None => Value::Bool(true),
    };
    if o.many {
        let mut l = match &vals[d][k] {
            Some(Value::List(l)) => l.borrow().clone(),
            _ => Vec::new(),
        };
        l.push(v);
        vals[d][k] = Some(Value::list(l));
    } else {
        vals[d][k] = Some(v);
    }
    Ok(())
}

fn read(root: &Cmd, argv: &[String], env_ok: bool, version: bool) -> Result<Outcome, Failure> {
    // The commands chosen, from the root; per command, its options' values and its
    // positional arguments.
    let mut chain: Vec<&Cmd> = vec![root];
    let mut vals: Vals = vec![root.opts.iter().map(|_| None).collect()];
    let mut posv: Vec<Vec<String>> = vec![Vec::new()];
    let fail = |depth: usize, msg: String| Failure { msg, depth };
    let mut only_pos = false;
    let mut i = 0;
    while i < argv.len() {
        let a = &argv[i];
        i += 1;
        let depth = chain.len() - 1;
        let numeric = a.len() > 1 && a[1..].parse::<f64>().is_ok();
        if only_pos || a == "-" || !a.starts_with('-') || numeric {
            let here = chain[depth];
            if here.commands.is_empty() {
                posv[depth].push(a.clone());
                continue;
            }
            let Some(sub) = here.commands.iter().find(|c| c.name == *a) else {
                return Err(fail(depth, format!("unknown command '{a}'")));
            };
            chain.push(sub);
            vals.push(sub.opts.iter().map(|_| None).collect());
            posv.push(Vec::new());
        } else if a == "--" {
            only_pos = true;
        } else if let Some(body) = a.strip_prefix("--") {
            let (name, inline) = match body.split_once('=') {
                Some((n, v)) => (n, Some(v)),
                None => (body, None),
            };
            if name == "help" {
                return Ok(Outcome::Help(depth));
            }
            if name == "version" && version {
                return Ok(Outcome::Version);
            }
            let Some((d, k)) = find(&chain, |o| o.name == name) else {
                return Err(fail(depth, format!("unknown option --{name}")));
            };
            let o = &chain[d].opts[k];
            if o.value.is_some() {
                let v = match inline {
                    Some(v) => v.to_string(),
                    None if i < argv.len() => {
                        i += 1;
                        argv[i - 1].clone()
                    }
                    None => return Err(fail(depth, format!("--{name} expects a value"))),
                };
                set(&mut vals, o, d, k, Some(&v)).map_err(|m| fail(depth, m))?;
            } else if inline.is_some() {
                return Err(fail(depth, format!("--{name} takes no value")));
            } else {
                set(&mut vals, o, d, k, None).map_err(|m| fail(depth, m))?;
            }
        } else {
            let body = &a[1..];
            for (j, c) in body.char_indices() {
                if c == 'h' {
                    return Ok(Outcome::Help(depth));
                }
                let Some((d, k)) = find(&chain, |o| o.short == Some(c)) else {
                    return Err(fail(depth, format!("unknown option -{c}")));
                };
                let o = &chain[d].opts[k];
                if o.value.is_some() {
                    let rest = &body[j + c.len_utf8()..];
                    let v = if !rest.is_empty() {
                        rest.to_string()
                    } else if i < argv.len() {
                        i += 1;
                        argv[i - 1].clone()
                    } else {
                        return Err(fail(depth, format!("-{c} expects a value")));
                    };
                    set(&mut vals, o, d, k, Some(&v)).map_err(|m| fail(depth, m))?;
                    break;
                }
                set(&mut vals, o, d, k, None).map_err(|m| fail(depth, m))?;
            }
        }
    }
    let last = chain.len() - 1;
    if !chain[last].commands.is_empty() {
        return Err(fail(last, "missing <command>".into()));
    }
    let mut out = Vec::new();
    if !root.commands.is_empty() {
        let names: Vec<&str> = chain[1..].iter().map(|c| c.name.as_str()).collect();
        out.push(("command".to_string(), Value::str(&names.join(" "))));
    }
    for (d, c) in chain.iter().enumerate() {
        for (k, o) in c.opts.iter().enumerate() {
            let v = match vals[d][k].take() {
                Some(v) => v,
                None => {
                    let from_env = match &o.env {
                        Some(e) if env_ok => std::env::var(e).ok(),
                        _ => None,
                    };
                    let conv = |e: &str| convert(o, e).map_err(|m| fail(d, m));
                    match from_env {
                        Some(e) if o.value.is_none() => env_flag(o, &e).map_err(|m| fail(d, m))?,
                        Some(e) if o.many => Value::list(vec![conv(&e)?]),
                        Some(e) => conv(&e)?,
                        None if o.required => {
                            return Err(fail(d, format!("missing --{}", o.name)));
                        }
                        None => o.default.clone(),
                    }
                }
            };
            out.push((o.field.clone(), v));
        }
        let given = &posv[d];
        let mut idx = 0;
        for (k, p) in c.pos.iter().enumerate() {
            let need_after = c.pos[k + 1..].iter().filter(|p| !p.optional).count();
            let free = (given.len() - idx).saturating_sub(need_after);
            let v = if p.many {
                if free == 0 && !p.optional {
                    return Err(fail(d, format!("missing <{}>", p.name)));
                }
                let l = given[idx..idx + free]
                    .iter()
                    .map(|s| Value::str(s))
                    .collect();
                idx += free;
                Value::list(l)
            } else if free > 0 {
                idx += 1;
                Value::str(&given[idx - 1])
            } else if p.optional {
                p.default.clone()
            } else {
                return Err(fail(d, format!("missing <{}>", p.name)));
            };
            out.push((p.field.clone(), v));
        }
        if idx < given.len() {
            return Err(fail(d, format!("unexpected argument '{}'", given[idx])));
        }
    }
    Ok(Outcome::Values(out))
}

/// The command at `depth` of what `argv` chose, and how it is written (`deploy build`).
fn command_at<'a>(root: &'a Cmd, argv: &[String], depth: usize) -> (String, &'a Cmd) {
    let mut c = root;
    let mut path = root.name.clone();
    let mut words = argv.iter();
    for _ in 0..depth {
        let Some(n) = words.find(|n| c.commands.iter().any(|s| s.name == **n)) else {
            break;
        };
        c = c.commands.iter().find(|s| s.name == *n).unwrap();
        path = format!("{path} {n}");
    }
    (path, c)
}

/// `Cli.parse(name:, about:, version:, options: […], args: […], commands: […])`: the
/// script's arguments (`Sys.args()`, or `argv:`) read after the declarations, in a
/// record (`-` in names becomes `_`). `-h` / `--help` prints the help made from them and
/// ends the script; a wrong argument prints the error and the usage line on the error
/// output, and ends it with code 2.
fn parse(rt: &mut Runtime, a: &mut Args) -> R {
    a.at_most(0)?;
    let name = a.named_str(rt, "name")?.unwrap_or_else(|| "script".into());
    let about = a.named_str(rt, "about")?.unwrap_or_default();
    let version = a.named_str(rt, "version")?;
    let opts = list_arg(rt, a, "options")?;
    let args = list_arg(rt, a, "args")?;
    let cmds = list_arg(rt, a, "commands")?;
    let argv: Vec<String> = match &a.named(rt, "argv") {
        None => rt.script_args.clone(),
        Some(Value::List(l)) => {
            let mut v = Vec::new();
            for x in l.borrow().iter() {
                match x {
                    Value::Str(s) => v.push(s.to_string()),
                    x => {
                        return Err(
                            a.err(format!("`argv:` must hold strs, got a {}", x.type_name()))
                        );
                    }
                }
            }
            v
        }
        Some(v) => {
            return Err(a.err(format!("`argv:` must be a list, got {}", v.type_name())));
        }
    };
    let root = Reader { rt }
        .cmd(name.clone(), about, &opts, &args, &cmds)
        .map_err(|e| a.err(e))?;
    check_names(&root, &mut Vec::new(), &mut Vec::new(), &mut Vec::new()).map_err(|e| a.err(e))?;
    let env_ok = rt.caps.contains(Caps::ENV);
    match read(&root, &argv, env_ok, version.is_some()) {
        Ok(Outcome::Values(fields)) => {
            let fields = fields
                .iter()
                .map(|(n, v)| (n.as_str(), v.clone()))
                .collect();
            Ok(super::record(rt, fields))
        }
        Ok(Outcome::Help(depth)) => {
            let (path, c) = command_at(&root, &argv, depth);
            let h = help(&path, c, version.is_some() && depth == 0);
            (rt.output)(&h);
            Err(Error::exit(0, a.span))
        }
        Ok(Outcome::Version) => {
            (rt.output)(&format!("{name} {}\n", version.unwrap_or_default()));
            Err(Error::exit(0, a.span))
        }
        Err(f) => {
            let (path, c) = command_at(&root, &argv, f.depth);
            let m = format!(
                "{name}: {}\n{}\nTry '{path} --help' for more information.\n",
                f.msg,
                usage_line(&path, c)
            );
            (rt.err_output)(&m);
            Err(Error::exit(2, a.span))
        }
    }
}
