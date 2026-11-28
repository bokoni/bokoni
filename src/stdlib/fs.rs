//! `Fs`: files and directories (`Caps::FS`), in place of `cat`, `ls`, `cp`, `mv`, `rm`,
//! `mkdir`, `find`.
//!
//! A path is a `str`; a leading `~` is the home directory. An operation that fails
//! (missing file, no permission…) raises an error naming the path; its `?` variant
//! (`Fs.read?`) returns `nil` instead (a wrong argument is still an error).

use super::{Args, Caps, R, StdFn};
use crate::value::Value;
use crate::vm::Runtime;
use std::io;
use std::path::{Path, PathBuf};

macro_rules! fns {
    ($($name:literal => $f:ident $([$($n:literal),*])?),* $(,)?) => {
        pub(super) static FNS: &[StdFn] = &[$(StdFn {
            name: $name,
            cap: Caps::FS,
            named: &[$($($n),*)?],
            f: $f,
        }),*];
    };
}

fns! {
    "Fs::read" => read, "Fs::read?" => read_opt,
    "Fs::lines" => lines, "Fs::lines?" => lines_opt,
    "Fs::write" => write, "Fs::append" => append,
    "Fs::exists" => exists, "Fs::is_dir" => is_dir, "Fs::is_file" => is_file,
    "Fs::list" => list ["hidden"], "Fs::list?" => list_opt ["hidden"], "Fs::glob" => glob,
    "Fs::copy" => copy ["recursive"], "Fs::move" => move_,
    "Fs::remove" => remove ["recursive"], "Fs::remove?" => remove_opt ["recursive"],
    "Fs::mkdir" => mkdir ["parents"],
    "Fs::size" => size, "Fs::size?" => size_opt,
    "Fs::modified" => modified, "Fs::modified?" => modified_opt,
    "Fs::temp_dir" => temp_dir,
}

/// The home directory, for a leading `~`.
pub(super) fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

/// `~` and `~/…`: in the home directory.
pub(super) fn expand(p: &str) -> PathBuf {
    match p.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') || rest.starts_with('\\') => {
            match home() {
                Some(h) => h.join(rest.trim_start_matches(['/', '\\'])),
                None => PathBuf::from(p),
            }
        }
        _ => PathBuf::from(p),
    }
}

/// An I/O error as a sentence (without "(os error 2)").
fn io_msg(e: &io::Error) -> String {
    let s = e.to_string();
    match s.rfind(" (os error ") {
        Some(i) => s[..i].to_string(),
        None => s,
    }
}

/// The result of an operation on `path`: its I/O error raised, or `nil` (`opt`).
fn done(a: &Args, path: &str, r: io::Result<Value>, opt: bool) -> R {
    match r {
        Ok(v) => Ok(v),
        Err(_) if opt => Ok(Value::Nil),
        Err(e) => Err(a.err(format!("{path}: {}", io_msg(&e)))),
    }
}

fn strs(items: impl IntoIterator<Item = String>) -> Value {
    Value::list(items.into_iter().map(|s| Value::str(&s)).collect())
}

fn read_impl(a: &mut Args, opt: bool) -> R {
    a.at_most(1)?;
    let p = a.str(0)?;
    let r = std::fs::read_to_string(expand(&p)).map(|s| Value::str(&s));
    done(a, &p, r, opt)
}

/// `Fs.read(path)`: the whole file, as text.
fn read(_: &mut Runtime, a: &mut Args) -> R {
    read_impl(a, false)
}

fn read_opt(_: &mut Runtime, a: &mut Args) -> R {
    read_impl(a, true)
}

fn lines_impl(a: &mut Args, opt: bool) -> R {
    a.at_most(1)?;
    let p = a.str(0)?;
    let r = std::fs::read_to_string(expand(&p)).map(|s| strs(s.lines().map(str::to_string)));
    done(a, &p, r, opt)
}

/// `Fs.lines(path)`: its lines, without their ends.
fn lines(_: &mut Runtime, a: &mut Args) -> R {
    lines_impl(a, false)
}

fn lines_opt(_: &mut Runtime, a: &mut Args) -> R {
    lines_impl(a, true)
}

/// `Fs.write(path, text)`: the file replaced (created if needed).
fn write(_: &mut Runtime, a: &mut Args) -> R {
    a.at_most(2)?;
    let p = a.str(0)?;
    let t = a.str(1)?;
    let r = std::fs::write(expand(&p), t).map(|_| Value::Nil);
    done(a, &p, r, false)
}

/// `Fs.append(path, text)`: added at the end (created if needed).
fn append(_: &mut Runtime, a: &mut Args) -> R {
    a.at_most(2)?;
    let p = a.str(0)?;
    let t = a.str(1)?;
    let r = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(expand(&p))
        .and_then(|mut f| io::Write::write_all(&mut f, t.as_bytes()))
        .map(|_| Value::Nil);
    done(a, &p, r, false)
}

fn test_path(a: &mut Args, f: fn(&Path) -> bool) -> R {
    a.at_most(1)?;
    let p = a.str(0)?;
    Ok(Value::Bool(f(&expand(&p))))
}

fn exists(_: &mut Runtime, a: &mut Args) -> R {
    test_path(a, |p| p.exists())
}

fn is_dir(_: &mut Runtime, a: &mut Args) -> R {
    test_path(a, Path::is_dir)
}

fn is_file(_: &mut Runtime, a: &mut Args) -> R {
    test_path(a, Path::is_file)
}

fn list_impl(rt: &Runtime, a: &mut Args, opt: bool) -> R {
    a.at_most(1)?;
    let p = if a.opt(0).is_some() {
        a.str(0)?
    } else {
        ".".to_string()
    };
    let hidden = a.named_bool(rt, "hidden")?;
    let r = std::fs::read_dir(expand(&p)).and_then(|it| {
        let mut names = Vec::new();
        for e in it {
            let name = e?.file_name().to_string_lossy().into_owned();
            if hidden || !name.starts_with('.') {
                names.push(name);
            }
        }
        names.sort();
        Ok(strs(names))
    });
    done(a, &p, r, opt)
}

/// `Fs.list(dir = ".")`: the names of its entries, sorted (`hidden: true` with those
/// starting with `.`).
fn list(rt: &mut Runtime, a: &mut Args) -> R {
    list_impl(rt, a, false)
}

fn list_opt(rt: &mut Runtime, a: &mut Args) -> R {
    list_impl(rt, a, true)
}

/// `Fs.glob("src/**/*.rs")`: the paths that match, sorted. `*` and `?` within a
/// name, `[a-z]` a character among them, `**` any number of directories; names
/// starting with `.` only matched by a pattern that starts with `.`.
fn glob(_: &mut Runtime, a: &mut Args) -> R {
    a.at_most(1)?;
    let pat = a.str(0)?;
    Ok(strs(glob_paths(&pat)))
}

/// The paths that match `pat`, sorted.
pub(super) fn glob_paths(pat: &str) -> Vec<String> {
    let full = expand(pat).to_string_lossy().replace('\\', "/");
    let (root, shown) = if full.starts_with('/') {
        (PathBuf::from("/"), "/".to_string())
    } else {
        (PathBuf::from("."), String::new())
    };
    let segs: Vec<&str> = full
        .split('/')
        .filter(|s| !s.is_empty() && *s != ".")
        .collect();
    let mut out = Vec::new();
    walk(&root, &shown, &segs, &mut out);
    out.sort();
    out.dedup();
    out
}

fn walk(dir: &Path, shown: &str, segs: &[&str], out: &mut Vec<String>) {
    let Some((&seg, rest)) = segs.split_first() else {
        if !shown.is_empty() {
            out.push(shown.trim_end_matches('/').to_string());
        }
        return;
    };
    let entries = || -> Vec<(String, bool)> {
        let Ok(it) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut v: Vec<(String, bool)> = it
            .filter_map(Result::ok)
            .map(|e| {
                let is_dir = e.path().is_dir();
                (e.file_name().to_string_lossy().into_owned(), is_dir)
            })
            .collect();
        v.sort();
        v
    };
    if seg == "**" && rest.is_empty() {
        // At the end: everything below.
        for (name, is_dir) in entries() {
            if !name.starts_with('.') {
                out.push(format!("{shown}{name}"));
                if is_dir {
                    walk(&dir.join(&name), &format!("{shown}{name}/"), segs, out);
                }
            }
        }
    } else if seg == "**" {
        // No directory, then each one below.
        walk(dir, shown, rest, out);
        for (name, is_dir) in entries() {
            if is_dir && !name.starts_with('.') {
                walk(&dir.join(&name), &format!("{shown}{name}/"), segs, out);
            }
        }
    } else if !seg.contains(['*', '?', '[']) {
        let p = dir.join(seg);
        if rest.is_empty() {
            if p.exists() {
                out.push(format!("{shown}{seg}"));
            }
        } else if p.is_dir() {
            walk(&p, &format!("{shown}{seg}/"), rest, out);
        }
    } else {
        for (name, is_dir) in entries() {
            if name.starts_with('.') && !seg.starts_with('.') {
                continue;
            }
            if !matches(seg.as_bytes(), name.as_bytes()) {
                continue;
            }
            if rest.is_empty() {
                out.push(format!("{shown}{name}"));
            } else if is_dir {
                walk(&dir.join(&name), &format!("{shown}{name}/"), rest, out);
            }
        }
    }
}

/// A name against a pattern of `*`, `?`, `[…]` (`[a-z]`, `[!a]`).
pub(super) fn matches(p: &[u8], s: &[u8]) -> bool {
    let (mut pi, mut si) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while si < s.len() {
        if pi < p.len() {
            match p[pi] {
                b'*' => {
                    star = Some((pi, si));
                    pi += 1;
                    continue;
                }
                b'?' => {
                    pi += 1;
                    si += 1;
                    continue;
                }
                b'[' => {
                    if let Some((ok, len)) = class(&p[pi..], s[si])
                        && ok
                    {
                        pi += len;
                        si += 1;
                        continue;
                    }
                }
                c if c == s[si] => {
                    pi += 1;
                    si += 1;
                    continue;
                }
                _ => {}
            }
        }
        match star {
            Some((sp, ss)) => {
                pi = sp + 1;
                si = ss + 1;
                star = Some((sp, ss + 1));
            }
            None => return false,
        }
    }
    p[pi..].iter().all(|&c| c == b'*')
}

/// `[…]` at the start of `p`: whether `c` is in it, and its length.
fn class(p: &[u8], c: u8) -> Option<(bool, usize)> {
    let end = p.iter().skip(1).position(|&b| b == b']')? + 1;
    let mut body = &p[1..end];
    let neg = matches!(body.first(), Some(b'!' | b'^'));
    if neg {
        body = &body[1..];
    }
    let mut hit = false;
    let mut i = 0;
    while i < body.len() {
        if i + 2 < body.len() && body[i + 1] == b'-' {
            hit |= body[i] <= c && c <= body[i + 2];
            i += 3;
        } else {
            hit |= body[i] == c;
            i += 1;
        }
    }
    Some((hit != neg, end + 1))
}

/// Where `from` goes: into `to` if it is a directory (as `cp` and `mv` do).
fn target(from: &Path, to: &Path) -> PathBuf {
    match (to.is_dir(), from.file_name()) {
        (true, Some(name)) => to.join(name),
        _ => to.to_path_buf(),
    }
}

fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let (src, dst) = (e.path(), to.join(e.file_name()));
        if e.file_type()?.is_dir() {
            copy_tree(&src, &dst)?;
        } else {
            std::fs::copy(&src, &dst)?;
        }
    }
    Ok(())
}

/// `Fs.copy(from, to)`: a file (into `to` if it is a directory); a directory with
/// `recursive: true`. Returns where it went.
fn copy(rt: &mut Runtime, a: &mut Args) -> R {
    a.at_most(2)?;
    let (f, t) = (a.str(0)?, a.str(1)?);
    let recursive = a.named_bool(rt, "recursive")?;
    let (from, to) = (expand(&f), expand(&t));
    let dst = target(&from, &to);
    if from.is_dir() && !recursive {
        return Err(a.err(format!("{f}: a directory (`recursive: true` to copy it)")));
    }
    let r = if from.is_dir() {
        copy_tree(&from, &dst)
    } else {
        std::fs::copy(&from, &dst).map(|_| ())
    };
    done(a, &f, r.map(|_| Value::str(&dst.to_string_lossy())), false)
}

/// `Fs.move(from, to)`: renamed (into `to` if it is a directory), copied then removed
/// across devices. Returns where it went.
fn move_(_: &mut Runtime, a: &mut Args) -> R {
    a.at_most(2)?;
    let (f, t) = (a.str(0)?, a.str(1)?);
    let (from, to) = (expand(&f), expand(&t));
    let dst = target(&from, &to);
    let r = std::fs::rename(&from, &dst).or_else(|e| {
        // (Another device: `rename` cannot.)
        if e.kind() != io::ErrorKind::CrossesDevices {
            return Err(e);
        }
        if from.is_dir() {
            copy_tree(&from, &dst)?;
            std::fs::remove_dir_all(&from)
        } else {
            std::fs::copy(&from, &dst)?;
            std::fs::remove_file(&from)
        }
    });
    done(a, &f, r.map(|_| Value::str(&dst.to_string_lossy())), false)
}

fn remove_impl(rt: &Runtime, a: &mut Args, opt: bool) -> R {
    a.at_most(1)?;
    let p = a.str(0)?;
    let recursive = a.named_bool(rt, "recursive")?;
    let path = expand(&p);
    let r = match std::fs::symlink_metadata(&path) {
        Ok(m) if m.is_dir() && recursive => std::fs::remove_dir_all(&path),
        Ok(m) if m.is_dir() => std::fs::remove_dir(&path),
        Ok(_) => std::fs::remove_file(&path),
        Err(e) => Err(e),
    };
    done(a, &p, r.map(|_| Value::Nil), opt)
}

/// `Fs.remove(path)`: a file, an empty directory, or a whole tree with
/// `recursive: true`. `Fs.remove?`: nothing if it is not there (`rm -f`).
fn remove(rt: &mut Runtime, a: &mut Args) -> R {
    remove_impl(rt, a, false)
}

fn remove_opt(rt: &mut Runtime, a: &mut Args) -> R {
    remove_impl(rt, a, true)
}

/// `Fs.mkdir(path)`; with `parents: true` its parents too, and nothing if it exists
/// (`mkdir -p`).
fn mkdir(rt: &mut Runtime, a: &mut Args) -> R {
    a.at_most(1)?;
    let p = a.str(0)?;
    let parents = a.named_bool(rt, "parents")?;
    let r = if parents {
        std::fs::create_dir_all(expand(&p))
    } else {
        std::fs::create_dir(expand(&p))
    };
    done(a, &p, r.map(|_| Value::Nil), false)
}

fn meta(a: &mut Args, opt: bool, f: fn(&std::fs::Metadata) -> io::Result<Value>) -> R {
    a.at_most(1)?;
    let p = a.str(0)?;
    let r = std::fs::metadata(expand(&p)).and_then(|m| f(&m));
    done(a, &p, r, opt)
}

fn size_of(m: &std::fs::Metadata) -> io::Result<Value> {
    Ok(Value::Int(m.len() as i64))
}

fn modified_of(m: &std::fs::Metadata) -> io::Result<Value> {
    let t = m.modified()?;
    let secs = match t.duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => d.as_secs_f64(),
        Err(e) => -e.duration().as_secs_f64(),
    };
    Ok(Value::Float(secs))
}

/// `Fs.size(path)`: in bytes.
fn size(_: &mut Runtime, a: &mut Args) -> R {
    meta(a, false, size_of)
}

fn size_opt(_: &mut Runtime, a: &mut Args) -> R {
    meta(a, true, size_of)
}

/// `Fs.modified(path)`: when it last changed, in seconds since 1970 (a `float`).
fn modified(_: &mut Runtime, a: &mut Args) -> R {
    meta(a, false, modified_of)
}

fn modified_opt(_: &mut Runtime, a: &mut Args) -> R {
    meta(a, true, modified_of)
}

/// `Fs.temp_dir()`: the directory for temporary files.
fn temp_dir(_: &mut Runtime, a: &mut Args) -> R {
    a.at_most(0)?;
    Ok(Value::str(&std::env::temp_dir().to_string_lossy()))
}
