//! `Path`: paths as text, without touching the disk (except `Path.abs`).

use super::{Args, Caps, R, StdFn};
use crate::value::Value;
use crate::vm::Runtime;
use std::path::{Component, Path, PathBuf};

pub(super) static FNS: &[StdFn] = &[
    StdFn {
        name: "Path::join",
        cap: Caps::NONE,
        named: &[],
        f: join,
    },
    StdFn {
        name: "Path::name",
        cap: Caps::NONE,
        named: &[],
        f: name,
    },
    StdFn {
        name: "Path::stem",
        cap: Caps::NONE,
        named: &[],
        f: stem,
    },
    StdFn {
        name: "Path::ext",
        cap: Caps::NONE,
        named: &[],
        f: ext,
    },
    StdFn {
        name: "Path::parent",
        cap: Caps::NONE,
        named: &[],
        f: parent,
    },
    StdFn {
        name: "Path::parts",
        cap: Caps::NONE,
        named: &[],
        f: parts,
    },
    StdFn {
        name: "Path::is_abs",
        cap: Caps::NONE,
        named: &[],
        f: is_abs,
    },
    StdFn {
        name: "Path::normalize",
        cap: Caps::NONE,
        named: &[],
        f: normalize,
    },
    StdFn {
        name: "Path::abs",
        cap: Caps::FS,
        named: &[],
        f: abs,
    },
    StdFn {
        name: "Path::home",
        cap: Caps::ENV,
        named: &[],
        f: home,
    },
];

fn text(p: &Path) -> Value {
    Value::str(&p.to_string_lossy())
}

fn one(a: &mut Args) -> R<String> {
    a.at_most(1)?;
    a.str(0)
}

/// `Path.join("src", "lib", "a.rs")`: `"src/lib/a.rs"` (an absolute part starts again
/// from it).
fn join(_: &mut Runtime, a: &mut Args) -> R {
    let mut p = PathBuf::new();
    let mut i = 0;
    while a.opt(i).is_some() {
        p.push(a.str(i)?);
        i += 1;
    }
    if i == 0 {
        return Err(a.err("expects at least one part"));
    }
    Ok(text(&p))
}

/// `Path.name("a/b.tar.gz")`: `"b.tar.gz"` (`""` for `/` or `..`).
fn name(_: &mut Runtime, a: &mut Args) -> R {
    let p = one(a)?;
    let n = Path::new(&p)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned());
    Ok(Value::str(n.as_deref().unwrap_or("")))
}

/// `Path.stem("a/b.tar.gz")`: `"b.tar"`.
fn stem(_: &mut Runtime, a: &mut Args) -> R {
    let p = one(a)?;
    let n = Path::new(&p)
        .file_stem()
        .map(|n| n.to_string_lossy().into_owned());
    Ok(Value::str(n.as_deref().unwrap_or("")))
}

/// `Path.ext("a/b.tar.gz")`: `"gz"`, `""` without one.
fn ext(_: &mut Runtime, a: &mut Args) -> R {
    let p = one(a)?;
    let n = Path::new(&p)
        .extension()
        .map(|n| n.to_string_lossy().into_owned());
    Ok(Value::str(n.as_deref().unwrap_or("")))
}

/// `Path.parent("a/b/c")`: `"a/b"`; `"."` for a name alone, `nil` for `/`.
fn parent(_: &mut Runtime, a: &mut Args) -> R {
    let p = one(a)?;
    Ok(match Path::new(&p).parent() {
        None => Value::Nil,
        Some(q) if q.as_os_str().is_empty() => Value::str("."),
        Some(q) => text(q),
    })
}

/// `Path.parts("/a/b")`: `["/", "a", "b"]`.
fn parts(_: &mut Runtime, a: &mut Args) -> R {
    let p = one(a)?;
    Ok(Value::list(
        Path::new(&p)
            .components()
            .map(|c| Value::str(&c.as_os_str().to_string_lossy()))
            .collect(),
    ))
}

fn is_abs(_: &mut Runtime, a: &mut Args) -> R {
    let p = one(a)?;
    Ok(Value::Bool(Path::new(&p).is_absolute()))
}

/// `.` removed, `..` applied to what precedes it (as text: a link is not followed).
fn lexical(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => match out.components().next_back() {
                Some(Component::Normal(_)) => {
                    out.pop();
                }
                Some(Component::RootDir | Component::Prefix(_)) => {}
                _ => out.push(".."),
            },
            c => out.push(c),
        }
    }
    if out.as_os_str().is_empty() {
        out.push(".");
    }
    out
}

/// `Path.normalize("a/./b/../c")`: `"a/c"`.
fn normalize(_: &mut Runtime, a: &mut Args) -> R {
    let p = one(a)?;
    Ok(text(&lexical(Path::new(&p))))
}

/// `Path.abs("src")`: from the current directory, normalized (`~` expanded).
fn abs(_: &mut Runtime, a: &mut Args) -> R {
    let p = one(a)?;
    let p = super::fs::expand(&p);
    let cwd = std::env::current_dir().map_err(|e| a.err(e))?;
    Ok(text(&lexical(&cwd.join(p))))
}

/// `Path.home()`: the home directory, `nil` if unknown.
fn home(_: &mut Runtime, a: &mut Args) -> R {
    a.at_most(0)?;
    Ok(super::fs::home().map_or(Value::Nil, |h| text(&h)))
}
