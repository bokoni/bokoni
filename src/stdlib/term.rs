//! `Term`: the terminal (colors, width, questions to the user).
//!
//! Colors are on when the output is a terminal and `NO_COLOR` is not set (`FORCE_COLOR`
//! turns them on anyway); `Term.set_color` decides instead.

use super::{Args, Caps, R, StdFn};
use crate::value::Value;
use crate::vm::Runtime;
use std::io::{BufRead, IsTerminal};

macro_rules! styles {
    ($($name:literal => $f:ident $code:literal),* $(,)?) => {
        $(fn $f(rt: &mut Runtime, a: &mut Args) -> R {
            style(rt, a, $code)
        })*
        static STYLES: &[StdFn] = &[$(StdFn {
            name: $name,
            cap: Caps::NONE,
            named: &[],
            f: $f,
        }),*];
    };
}

styles! {
    "Term::bold" => bold "1", "Term::dim" => dim "2", "Term::italic" => italic "3",
    "Term::underline" => underline "4",
    "Term::red" => red "31", "Term::green" => green "32", "Term::yellow" => yellow "33",
    "Term::blue" => blue "34", "Term::magenta" => magenta "35", "Term::cyan" => cyan "36",
    "Term::gray" => gray "90",
}

static OTHERS: &[StdFn] = &[
    StdFn {
        name: "Term::color",
        cap: Caps::NONE,
        named: &[],
        f: color,
    },
    StdFn {
        name: "Term::set_color",
        cap: Caps::NONE,
        named: &[],
        f: set_color,
    },
    StdFn {
        name: "Term::strip",
        cap: Caps::NONE,
        named: &[],
        f: strip,
    },
    StdFn {
        name: "Term::is_tty",
        cap: Caps::NONE,
        named: &[],
        f: is_tty,
    },
    StdFn {
        name: "Term::width",
        cap: Caps::NONE,
        named: &[],
        f: width,
    },
    StdFn {
        name: "Term::ask",
        cap: Caps::STDIN,
        named: &["default"],
        f: ask,
    },
    StdFn {
        name: "Term::confirm",
        cap: Caps::STDIN,
        named: &["default"],
        f: confirm,
    },
    StdFn {
        name: "Term::choose",
        cap: Caps::STDIN,
        named: &["default"],
        f: choose,
    },
];

pub(super) fn fns() -> impl Iterator<Item = &'static StdFn> {
    STYLES.iter().chain(OTHERS)
}

/// Whether colors are on (decided once, unless `Term.set_color`).
fn colored(rt: &mut Runtime) -> bool {
    *rt.color.get_or_insert_with(|| {
        let set = |k: &str| std::env::var_os(k).is_some_and(|v| !v.is_empty() && v != "0");
        if set("NO_COLOR") {
            false
        } else if set("FORCE_COLOR") {
            true
        } else {
            rt.out_is_stdout
                && std::io::stdout().is_terminal()
                && std::env::var_os("TERM").is_none_or(|t| t != "dumb")
        }
    })
}

/// `Term.red("error")`: the text in that style (as is when colors are off).
fn style(rt: &mut Runtime, a: &mut Args, code: &str) -> R {
    a.at_most(1)?;
    let s = a.str(0)?;
    if !colored(rt) {
        return Ok(Value::str(&s));
    }
    Ok(Value::str(&format!("\x1b[{code}m{s}\x1b[0m")))
}

/// `Term.color()`: whether colors are on.
fn color(rt: &mut Runtime, a: &mut Args) -> R {
    a.at_most(0)?;
    Ok(Value::Bool(colored(rt)))
}

/// `Term.set_color(true)`, `false`, or `nil` (decided from the terminal again).
fn set_color(rt: &mut Runtime, a: &mut Args) -> R {
    a.at_most(1)?;
    rt.color = match a.opt(0) {
        Some(Value::Bool(b)) => Some(*b),
        Some(Value::Nil) => None,
        Some(v) => return Err(a.err(format!("expects a bool or nil, got {}", v.type_name()))),
        None => return Err(a.err("missing argument 1")),
    };
    Ok(Value::Nil)
}

/// The text without its escape sequences (colors, styles).
fn plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c != '\x1b' {
            out.push(c);
            continue;
        }
        match it.peek() {
            // CSI: `ESC [` parameters, then a final byte in `@`..`~`.
            Some('[') => {
                it.next();
                for c in it.by_ref() {
                    if ('@'..='~').contains(&c) {
                        break;
                    }
                }
            }
            // OSC (links, titles): up to BEL or `ESC \`.
            Some(']') => {
                while let Some(c) = it.next() {
                    if c == '\x07' || (c == '\x1b' && it.next_if_eq(&'\\').is_some()) {
                        break;
                    }
                }
            }
            Some(_) => {
                it.next();
            }
            None => {}
        }
    }
    out
}

/// `Term.strip(s)`: `s` without its colors (to measure or write it to a file).
fn strip(_: &mut Runtime, a: &mut Args) -> R {
    a.at_most(1)?;
    Ok(Value::str(&plain(&a.str(0)?)))
}

/// `Term.is_tty()`: whether the output is a terminal (`"stderr"`, `"stdin"`: those).
fn is_tty(rt: &mut Runtime, a: &mut Args) -> R {
    a.at_most(1)?;
    let which = a.opt_str(0)?.unwrap_or_else(|| "stdout".into());
    let r = match which.as_str() {
        "stdout" => rt.out_is_stdout && std::io::stdout().is_terminal(),
        "stderr" => rt.err_is_stderr && std::io::stderr().is_terminal(),
        "stdin" => std::io::stdin().is_terminal(),
        o => return Err(a.err(format!("unknown stream {o:?} (stdout, stderr, stdin)"))),
    };
    Ok(Value::Bool(r))
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn tty_width() -> Option<i64> {
    #[repr(C)]
    #[derive(Default)]
    struct WinSize {
        row: u16,
        col: u16,
        xpixel: u16,
        ypixel: u16,
    }
    unsafe extern "C" {
        fn ioctl(fd: i32, req: std::ffi::c_ulong, ...) -> i32;
    }
    #[cfg(target_os = "linux")]
    const TIOCGWINSZ: std::ffi::c_ulong = 0x5413;
    #[cfg(target_os = "macos")]
    const TIOCGWINSZ: std::ffi::c_ulong = 0x4008_7468;
    for fd in [1, 2, 0] {
        let mut w = WinSize::default();
        // SAFETY: TIOCGWINSZ writes a `winsize` into the pointer.
        let r = unsafe { ioctl(fd, TIOCGWINSZ, &mut w as *mut WinSize) };
        if r == 0 && w.col > 0 {
            return Some(w.col as i64);
        }
    }
    None
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn tty_width() -> Option<i64> {
    None
}

/// `Term.width()`: the terminal's columns (`COLUMNS`, otherwise 80).
fn width(_: &mut Runtime, a: &mut Args) -> R {
    a.at_most(0)?;
    let w = std::env::var("COLUMNS")
        .ok()
        .and_then(|c| c.trim().parse().ok())
        .filter(|&c: &i64| c > 0)
        .or_else(tty_width)
        .unwrap_or(80);
    Ok(Value::Int(w))
}

/// The next line of the standard input, without its end; `None` at the end.
fn input_line(a: &Args) -> R<Option<String>> {
    let mut line = String::new();
    let n = std::io::stdin()
        .lock()
        .read_line(&mut line)
        .map_err(|e| a.err(e))?;
    if n == 0 {
        return Ok(None);
    }
    Ok(Some(line.trim_end_matches(['\n', '\r']).to_string()))
}

/// `Term.ask("Name", default: "me")`: what the user types (on the standard input, the
/// question on the error output); the default if nothing, `nil` at the end of the input.
fn ask(rt: &mut Runtime, a: &mut Args) -> R {
    a.at_most(1)?;
    let q = a.str(0)?;
    let def = a.named_str(rt, "default")?;
    let prompt = match &def {
        Some(d) => format!("{q} [{d}]: "),
        None => format!("{q}: "),
    };
    (rt.err_output)(&prompt);
    Ok(match input_line(a)? {
        Some(l) if !l.trim().is_empty() => Value::str(l.trim()),
        Some(_) => def.map_or_else(|| Value::str(""), |d| Value::str(&d)),
        None => def.map_or(Value::Nil, |d| Value::str(&d)),
    })
}

/// `Term.confirm("Continue?", default: true)`: yes or no (`y`, `yes`, `n`, `no`); asked
/// again otherwise. Without an answer (empty, or the end of the input): the default,
/// `false` without one.
fn confirm(rt: &mut Runtime, a: &mut Args) -> R {
    a.at_most(1)?;
    let q = a.str(0)?;
    let def = match a.named(rt, "default") {
        None | Some(Value::Nil) => None,
        Some(Value::Bool(b)) => Some(b),
        Some(v) => return Err(a.err(format!("`default:` must be a bool, got {}", v.type_name()))),
    };
    let hint = match def {
        Some(true) => "[Y/n]",
        Some(false) => "[y/N]",
        None => "[y/n]",
    };
    loop {
        (rt.err_output)(&format!("{q} {hint} "));
        let Some(l) = input_line(a)? else {
            return Ok(Value::Bool(def.unwrap_or(false)));
        };
        match l.trim().to_ascii_lowercase().as_str() {
            "y" | "yes" => return Ok(Value::Bool(true)),
            "n" | "no" => return Ok(Value::Bool(false)),
            "" if def.is_some() => return Ok(Value::Bool(def.unwrap())),
            _ => {}
        }
    }
}

/// `Term.choose("Env", ["dev", "prod"], default: "dev")`: one of them, chosen by its
/// number (or its text); asked again otherwise. `nil` at the end of the input (or the
/// default).
fn choose(rt: &mut Runtime, a: &mut Args) -> R {
    a.at_most(2)?;
    let q = a.str(0)?;
    let items: Vec<String> = match a.opt(1) {
        Some(Value::List(l)) => {
            let mut v = Vec::new();
            for x in l.borrow().iter() {
                match x {
                    Value::Str(s) => v.push(s.to_string()),
                    x => {
                        return Err(
                            a.err(format!("the choices must be strs, got a {}", x.type_name()))
                        );
                    }
                }
            }
            v
        }
        Some(v) => return Err(a.err(format!("argument 2 must be a list, got {}", v.type_name()))),
        None => return Err(a.err("missing argument 2")),
    };
    if items.is_empty() {
        return Err(a.err("nothing to choose from"));
    }
    let def = a.named_str(rt, "default")?;
    if let Some(d) = &def
        && !items.contains(d)
    {
        return Err(a.err(format!("the default {d:?} is not among the choices")));
    }
    let mut menu = format!("{q}\n");
    for (i, it) in items.iter().enumerate() {
        let mark = if def.as_ref() == Some(it) {
            " (default)"
        } else {
            ""
        };
        menu.push_str(&format!("  {}) {it}{mark}\n", i + 1));
    }
    (rt.err_output)(&menu);
    loop {
        (rt.err_output)(&format!("[1-{}]: ", items.len()));
        let Some(l) = input_line(a)? else {
            return Ok(def.map_or(Value::Nil, |d| Value::str(&d)));
        };
        let l = l.trim();
        if l.is_empty()
            && let Some(d) = &def
        {
            return Ok(Value::str(d));
        }
        if let Ok(n) = l.parse::<usize>()
            && (1..=items.len()).contains(&n)
        {
            return Ok(Value::str(&items[n - 1]));
        }
        if let Some(it) = items.iter().find(|it| it.as_str() == l) {
            return Ok(Value::str(it));
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn strips_escape_sequences() {
        assert_eq!(super::plain("\x1b[1;31mred\x1b[0m!"), "red!");
        assert_eq!(
            super::plain("\x1b]8;;http://x\x1b\\link\x1b]8;;\x07"),
            "link"
        );
    }
}
