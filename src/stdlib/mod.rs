//! Standard library: modules of Rust functions (`Sys`, …) that reach the interpreter
//! (their named arguments, `print`'s output, errors at the call's position).
//!
//! Those that touch the system need a capability the host gives (`Engine::allow`); an
//! embedded engine has none by default. The functions are always declared, so a script
//! is checked the same way wherever it runs: without the capability, a call is an error.

mod fs;
mod json;
mod math;
mod path;
mod proc;
mod re;
mod sys;
mod time;
mod tz;

use crate::diagnostic::Error;
use crate::intern::Symbol;
use crate::span::Span;
use crate::value::Value;
use crate::vm::{CallArgs, Runtime};

/// What a host lets scripts do to the system.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Caps(u32);

impl Caps {
    /// Nothing (the default of an embedded engine): pure functions only.
    pub const NONE: Caps = Caps(0);
    /// Environment variables (`Sys.env`, `Sys.set_env`).
    pub const ENV: Caps = Caps(1);
    /// Standard input (`Sys.read_line`, `Sys.stdin_lines`).
    pub const STDIN: Caps = Caps(2);
    /// Files, directories and the current directory (`Fs`, `Sys.cwd`, `Sys.cd`).
    pub const FS: Caps = Caps(4);
    /// Running programs.
    pub const PROC: Caps = Caps(8);
    /// Everything (the `bokoni` command).
    pub const ALL: Caps = Caps(15);

    pub fn contains(self, o: Caps) -> bool {
        self.0 & o.0 == o.0
    }

    fn describe(self) -> &'static str {
        match self {
            Caps::ENV => "access to the environment: variables, time zones (`Caps::ENV`)",
            Caps::STDIN => "reading the standard input (`Caps::STDIN`)",
            Caps::FS => "access to files (`Caps::FS`)",
            Caps::PROC => "running programs (`Caps::PROC`)",
            _ => "this",
        }
    }
}

impl std::ops::BitOr for Caps {
    type Output = Caps;
    fn bitor(self, o: Caps) -> Caps {
        Caps(self.0 | o.0)
    }
}

impl std::ops::BitOrAssign for Caps {
    fn bitor_assign(&mut self, o: Caps) {
        self.0 |= o.0;
    }
}

pub(crate) type R<T = Value> = Result<T, Error>;

/// A function of the standard library.
pub struct StdFn {
    /// Qualified name (`Sys::env`), called `Sys.env(…)`.
    pub name: &'static str,
    /// Capability it needs (`Caps::NONE`: always allowed).
    pub cap: Caps,
    /// The named arguments it takes (`recursive`), checked before it runs.
    pub named: &'static [&'static str],
    pub(crate) f: fn(&mut Runtime, &mut Args) -> R,
}

impl StdFn {
    /// Name as written in a call (`Sys.env`).
    pub fn call_name(&self) -> String {
        self.name.replacen("::", ".", 1)
    }
}

/// Every function of the standard library.
pub(crate) fn functions() -> impl Iterator<Item = &'static StdFn> {
    sys::FNS
        .iter()
        .chain(fs::FNS)
        .chain(path::FNS)
        .chain(proc::FNS)
        .chain(re::FNS)
        .chain(json::FNS)
        .chain(time::FNS)
        .chain(math::FNS)
}

/// Constants of the standard library (`Math::PI`).
pub(crate) fn constants() -> Vec<(&'static str, Value)> {
    math::constants()
}

/// Modules of the standard library (for name resolution).
pub(crate) fn modules() -> impl Iterator<Item = &'static str> {
    functions()
        .map(|f| f.name)
        .chain(constants().into_iter().map(|(n, _)| n))
        .filter_map(|n| n.split_once("::").map(|(m, _)| m))
}

/// Calls `f`, if the host allows it.
pub(crate) fn call(rt: &mut Runtime, f: &'static StdFn, args: CallArgs, span: Span) -> R {
    if !rt.caps.contains(f.cap) {
        let msg = if f.name.contains('$') {
            // (A command literal.)
            format!("the host does not allow {}", f.cap.describe())
        } else {
            format!(
                "`{}`: the host does not allow {}",
                f.call_name(),
                f.cap.describe()
            )
        };
        return Err(Error::runtime(msg, span));
    }
    if let Some((n, _)) = args
        .named
        .iter()
        .find(|(n, _)| !f.named.contains(&rt.interner.resolve(*n)))
    {
        return Err(Error::runtime(
            format!(
                "`{}`: unknown named argument `{}`",
                f.call_name(),
                rt.interner.resolve(*n)
            ),
            span,
        ));
    }
    let mut a = Args {
        f,
        pos: args.pos,
        named: args.named,
        span,
    };
    (f.f)(rt, &mut a)
}

/// Arguments of a call, read by the function (each one checked).
pub(crate) struct Args {
    f: &'static StdFn,
    pos: Vec<Value>,
    named: Vec<(Symbol, Value)>,
    pub span: Span,
}

impl Args {
    pub fn err(&self, msg: impl std::fmt::Display) -> Error {
        // (A command literal: the message names the command.)
        if self.f.name.contains('$') {
            return Error::runtime(msg.to_string(), self.span);
        }
        Error::runtime(format!("`{}`: {msg}", self.f.call_name()), self.span)
    }

    fn type_err(&self, what: &str, expected: &str, got: &Value) -> Error {
        Error::type_error(
            format!(
                "`{}`: {what} must be {expected}, got {}",
                self.f.call_name(),
                got.type_name()
            ),
            self.span,
        )
    }

    fn nth(i: usize) -> String {
        format!("argument {}", i + 1)
    }

    /// Positional argument `i`, if given.
    pub fn opt(&self, i: usize) -> Option<&Value> {
        self.pos.get(i)
    }

    pub fn str(&self, i: usize) -> R<String> {
        match self.pos.get(i) {
            Some(Value::Str(s)) => Ok(s.to_string()),
            Some(v) => Err(self.type_err(&Self::nth(i), "a str", v)),
            None => Err(self.err(format!("missing {}", Self::nth(i)))),
        }
    }

    pub fn int(&self, i: usize) -> R<i64> {
        match self.pos.get(i) {
            Some(Value::Int(n)) => Ok(*n),
            Some(v) => Err(self.type_err(&Self::nth(i), "an int", v)),
            None => Err(self.err(format!("missing {}", Self::nth(i)))),
        }
    }

    /// A number (an `int` as a `float`).
    pub fn num(&self, i: usize) -> R<f64> {
        match self.pos.get(i) {
            Some(Value::Int(n)) => Ok(*n as f64),
            Some(Value::Float(f)) => Ok(*f),
            Some(v) => Err(self.type_err(&Self::nth(i), "a number", v)),
            None => Err(self.err(format!("missing {}", Self::nth(i)))),
        }
    }

    pub fn opt_int(&self, i: usize) -> R<Option<i64>> {
        match self.pos.get(i) {
            Some(Value::Int(n)) => Ok(Some(*n)),
            Some(v) => Err(self.type_err(&Self::nth(i), "an int", v)),
            None => Ok(None),
        }
    }

    /// Named argument `name` (`recursive: true`), taken out.
    pub fn named(&mut self, rt: &Runtime, name: &str) -> Option<Value> {
        let k = self
            .named
            .iter()
            .position(|(n, _)| rt.interner.resolve(*n) == name)?;
        Some(self.named.remove(k).1)
    }

    pub fn named_bool(&mut self, rt: &Runtime, name: &str) -> R<bool> {
        match self.named(rt, name) {
            None => Ok(false),
            Some(Value::Bool(b)) => Ok(b),
            Some(v) => Err(self.type_err(&format!("`{name}:`"), "a bool", &v)),
        }
    }

    /// At most `n` positional arguments.
    pub fn at_most(&self, n: usize) -> R<()> {
        if self.pos.len() > n {
            return Err(self.err(format!(
                "expects at most {n} argument{}, got {}",
                if n == 1 { "" } else { "s" },
                self.pos.len()
            )));
        }
        Ok(())
    }
}
