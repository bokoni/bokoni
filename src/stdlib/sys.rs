//! `Sys`: the script's process (arguments, environment, exit, standard input).

use super::{Args, Caps, R, StdFn};
use crate::diagnostic::Error;
use crate::value::{HashKey, HashMap, Value};
use crate::vm::Runtime;
use std::io::BufRead;

pub(super) static FNS: &[StdFn] = &[
    StdFn {
        name: "Sys::args",
        cap: Caps::NONE,
        named: &[],
        f: args,
    },
    StdFn {
        name: "Sys::env",
        cap: Caps::ENV,
        named: &[],
        f: env,
    },
    StdFn {
        name: "Sys::set_env",
        cap: Caps::ENV,
        named: &[],
        f: set_env,
    },
    StdFn {
        name: "Sys::exit",
        cap: Caps::NONE,
        named: &[],
        f: exit,
    },
    StdFn {
        name: "Sys::os",
        cap: Caps::NONE,
        named: &[],
        f: os,
    },
    StdFn {
        name: "Sys::cwd",
        cap: Caps::FS,
        named: &[],
        f: cwd,
    },
    StdFn {
        name: "Sys::cd",
        cap: Caps::FS,
        named: &[],
        f: cd,
    },
    StdFn {
        name: "Sys::read_line",
        cap: Caps::STDIN,
        named: &[],
        f: read_line,
    },
    StdFn {
        name: "Sys::stdin_lines",
        cap: Caps::STDIN,
        named: &[],
        f: stdin_lines,
    },
    StdFn {
        name: "Sys::stdin",
        cap: Caps::STDIN,
        named: &[],
        f: stdin,
    },
];

fn strs(items: impl IntoIterator<Item = String>) -> Value {
    Value::list(items.into_iter().map(|s| Value::str(&s)).collect())
}

/// `Sys.args()`: the arguments given to the script (`mentue script.mtu a b`).
fn args(rt: &mut Runtime, a: &mut Args) -> R {
    a.at_most(0)?;
    Ok(strs(rt.script_args.iter().cloned()))
}

/// `Sys.env("HOME")`: the variable, `nil` if it is not set; `Sys.env()`: all of them,
/// in a hash.
fn env(_: &mut Runtime, a: &mut Args) -> R {
    a.at_most(1)?;
    if a.opt(0).is_none() {
        let mut h = HashMap::default();
        let mut vars: Vec<(String, String)> = std::env::vars_os()
            .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
            .collect();
        vars.sort();
        for (k, v) in vars {
            h.insert(HashKey::Str(k.as_str().into()), Value::str(&v));
        }
        let v = Value::Hash(std::rc::Rc::new(std::cell::RefCell::new(h)));
        crate::gc::track(&v);
        return Ok(v);
    }
    let name = a.str(0)?;
    Ok(std::env::var(&name).map_or(Value::Nil, |v| Value::str(&v)))
}

/// `Sys.set_env("K", "v")`, `Sys.set_env("K", nil)` to remove it.
fn set_env(_: &mut Runtime, a: &mut Args) -> R {
    a.at_most(2)?;
    let name = a.str(0)?;
    if name.is_empty() || name.contains(['=', '\0']) {
        return Err(a.err(format!("invalid variable name {name:?}")));
    }
    let value = match a.opt(1) {
        Some(Value::Nil) | None => None,
        Some(_) => Some(a.str(1)?),
    };
    if value.as_ref().is_some_and(|v| v.contains('\0')) {
        return Err(a.err("the value contains a NUL character"));
    }
    // SAFETY: the interpreter runs on one thread; a host that reads the environment
    // from other threads should not give `Caps::ENV`.
    unsafe {
        match value {
            Some(v) => std::env::set_var(&name, v),
            None => std::env::remove_var(&name),
        }
    }
    Ok(Value::Nil)
}

/// `Sys.exit(code)`: ends the script (`0` by default); not caught by `rescue`.
fn exit(_: &mut Runtime, a: &mut Args) -> R {
    a.at_most(1)?;
    let code = a.opt_int(0)?.unwrap_or(0);
    let code = i32::try_from(code).map_err(|_| a.err(format!("exit code out of range: {code}")))?;
    Err(Error::exit(code, a.span))
}

/// `Sys.os()`: `"linux"`, `"macos"`, `"windows"`, `"wasm"`…
fn os(_: &mut Runtime, a: &mut Args) -> R {
    a.at_most(0)?;
    let os = if cfg!(target_family = "wasm") {
        "wasm"
    } else {
        std::env::consts::OS
    };
    Ok(Value::str(os))
}

fn cwd(_: &mut Runtime, a: &mut Args) -> R {
    a.at_most(0)?;
    let d = std::env::current_dir().map_err(|e| a.err(e))?;
    Ok(Value::str(&d.to_string_lossy()))
}

/// `Sys.cd(path)`: changes the current directory (of the whole process).
fn cd(_: &mut Runtime, a: &mut Args) -> R {
    a.at_most(1)?;
    let path = a.str(0)?;
    std::env::set_current_dir(&path).map_err(|e| a.err(format!("{path}: {e}")))?;
    Ok(Value::Nil)
}

/// `Sys.read_line()`: the next line of the standard input, without its end of line;
/// `nil` at the end.
fn read_line(_: &mut Runtime, a: &mut Args) -> R {
    a.at_most(0)?;
    let mut line = String::new();
    let n = std::io::stdin()
        .lock()
        .read_line(&mut line)
        .map_err(|e| a.err(e))?;
    if n == 0 {
        return Ok(Value::Nil);
    }
    if line.ends_with('\n') {
        line.pop();
        if line.ends_with('\r') {
            line.pop();
        }
    }
    Ok(Value::str(&line))
}

/// `Sys.stdin_lines()`: the lines left of the standard input.
fn stdin_lines(_: &mut Runtime, a: &mut Args) -> R {
    a.at_most(0)?;
    let lines: Result<Vec<String>, _> = std::io::stdin().lock().lines().collect();
    Ok(strs(lines.map_err(|e| a.err(e))?))
}

/// `Sys.stdin()`: the rest of the standard input, as one string.
fn stdin(_: &mut Runtime, a: &mut Args) -> R {
    a.at_most(0)?;
    let mut s = String::new();
    std::io::Read::read_to_string(&mut std::io::stdin(), &mut s).map_err(|e| a.err(e))?;
    Ok(Value::str(&s))
}
