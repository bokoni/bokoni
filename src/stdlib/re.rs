//! `Re`: regular expressions (the syntax of the `regex` crate, without its Unicode
//! classes: `\d` is `[0-9]`, `\w` `[0-9A-Za-z_]`).

use super::{Args, Caps, R, StdFn};
use crate::value::Value;
use crate::vm::Runtime;
use regex_lite::Regex;
use std::cell::RefCell;
use std::rc::Rc;

macro_rules! fns {
    ($($name:literal => $f:ident),* $(,)?) => {
        pub(super) static FNS: &[StdFn] = &[$(StdFn {
            name: $name,
            cap: Caps::NONE,
            named: &[],
            f: $f,
        }),*];
    };
}

fns! {
    "Re::test" => test, "Re::find" => find, "Re::find_all" => find_all,
    "Re::captures" => captures, "Re::captures_all" => captures_all,
    "Re::replace" => replace, "Re::split" => split, "Re::escape" => escape,
}

thread_local! {
    /// The patterns compiled lately (a loop does not compile its pattern each time).
    static CACHE: RefCell<Vec<(String, Rc<Regex>)>> = const { RefCell::new(Vec::new()) };
}

/// The pattern of argument 0, compiled.
fn pattern(a: &Args) -> R<Rc<Regex>> {
    let p = a.str(0)?;
    if let Some(re) = CACHE.with(|c| {
        c.borrow()
            .iter()
            .find(|(k, _)| *k == p)
            .map(|(_, r)| r.clone())
    }) {
        return Ok(re);
    }
    let re = Rc::new(Regex::new(&p).map_err(|e| a.err(format!("invalid pattern: {e}")))?);
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() >= 32 {
            c.remove(0);
        }
        c.push((p, re.clone()));
    });
    Ok(re)
}

fn strs<'a>(items: impl IntoIterator<Item = &'a str>) -> Value {
    Value::list(items.into_iter().map(Value::str).collect())
}

/// `Re.test("^v\\d+", s)`: whether it matches somewhere in `s`.
fn test(_: &mut Runtime, a: &mut Args) -> R {
    a.at_most(2)?;
    let re = pattern(a)?;
    Ok(Value::Bool(re.is_match(&a.str(1)?)))
}

/// `Re.find(pat, s)`: the first match, `nil` if none.
fn find(_: &mut Runtime, a: &mut Args) -> R {
    a.at_most(2)?;
    let re = pattern(a)?;
    let s = a.str(1)?;
    Ok(re.find(&s).map_or(Value::Nil, |m| Value::str(m.as_str())))
}

/// `Re.find_all(pat, s)`: every match.
fn find_all(_: &mut Runtime, a: &mut Args) -> R {
    a.at_most(2)?;
    let re = pattern(a)?;
    let s = a.str(1)?;
    Ok(strs(re.find_iter(&s).map(|m| m.as_str())))
}

fn groups(c: &regex_lite::Captures) -> Value {
    Value::list(
        c.iter()
            .map(|g| g.map_or(Value::Nil, |m| Value::str(m.as_str())))
            .collect(),
    )
}

/// `Re.captures("(\\w+)@(\\w+)", s)`: `[match, group 1, …]` of the first match (a
/// group that took no part: `nil`), `nil` if none.
fn captures(_: &mut Runtime, a: &mut Args) -> R {
    a.at_most(2)?;
    let re = pattern(a)?;
    let s = a.str(1)?;
    Ok(re.captures(&s).map_or(Value::Nil, |c| groups(&c)))
}

/// `Re.captures_all(pat, s)`: those of every match.
fn captures_all(_: &mut Runtime, a: &mut Args) -> R {
    a.at_most(2)?;
    let re = pattern(a)?;
    let s = a.str(1)?;
    Ok(Value::list(
        re.captures_iter(&s).map(|c| groups(&c)).collect(),
    ))
}

/// `Re.replace(pat, s, "$2-$1")`: every match replaced (`$1`, `${name}` its groups,
/// `$$` a `$`); or by what a function returns of `[match, group 1, …]`.
fn replace(rt: &mut Runtime, a: &mut Args) -> R {
    a.at_most(3)?;
    let re = pattern(a)?;
    let s = a.str(1)?;
    match a.opt(2) {
        Some(Value::Function(_)) => {
            let f = a.opt(2).unwrap().clone();
            let mut out = String::new();
            let mut last = 0;
            for c in re.captures_iter(&s) {
                let m = c.get(0).unwrap();
                out.push_str(&s[last..m.start()]);
                let v = rt.call1(&f, groups(&c), a.span)?;
                match &v {
                    Value::Str(t) => out.push_str(t),
                    v => {
                        return Err(a.err(format!(
                            "the function must return a str, got {}",
                            v.type_name()
                        )));
                    }
                }
                last = m.end();
            }
            out.push_str(&s[last..]);
            Ok(Value::str(&out))
        }
        _ => {
            let with = a.str(2)?;
            Ok(Value::str(&re.replace_all(&s, with.as_str())))
        }
    }
}

/// `Re.split(",\\s*", s)`: the parts between the matches.
fn split(_: &mut Runtime, a: &mut Args) -> R {
    a.at_most(2)?;
    let re = pattern(a)?;
    let s = a.str(1)?;
    Ok(strs(re.split(&s)))
}

/// `Re.escape("a.b")`: `"a\\.b"`, matched as is.
fn escape(_: &mut Runtime, a: &mut Args) -> R {
    a.at_most(1)?;
    Ok(Value::str(&regex_lite::escape(&a.str(0)?)))
}
