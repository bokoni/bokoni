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
    "Fs::write" => write ["atomic"], "Fs::append" => append,
    "Fs::exists" => exists, "Fs::is_dir" => is_dir, "Fs::is_file" => is_file,
    "Fs::list" => list ["hidden"], "Fs::list?" => list_opt ["hidden"], "Fs::glob" => glob,
    "Fs::copy" => copy ["recursive"], "Fs::move" => move_,
    "Fs::remove" => remove ["recursive"], "Fs::remove?" => remove_opt ["recursive"],
    "Fs::mkdir" => mkdir ["parents"],
    "Fs::size" => size, "Fs::size?" => size_opt,
    "Fs::modified" => modified, "Fs::modified?" => modified_opt,
    "Fs::temp_dir" => temp_dir,
    "Fs::walk" => walk_fn ["hidden"],
    "Fs::stat" => stat, "Fs::stat?" => stat_opt,
    "Fs::chmod" => chmod,
    "Fs::is_link" => is_link, "Fs::symlink" => symlink, "Fs::read_link" => read_link,
    "Fs::temp" => temp ["dir", "keep"],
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
pub(super) fn io_msg(e: &io::Error) -> String {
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

/// `Fs.write(path, text)`: the file replaced (created if needed). `atomic: true`:
/// written beside it, then renamed over it: a reader sees the old file or the new one,
/// never a part of it (its permissions kept).
fn write(rt: &mut Runtime, a: &mut Args) -> R {
    a.at_most(2)?;
    let p = a.str(0)?;
    let t = a.str(1)?;
    let atomic = a.named_bool(rt, "atomic")?;
    let path = expand(&p);
    let r = if atomic {
        write_atomic(&path, t.as_bytes())
    } else {
        std::fs::write(&path, t)
    };
    done(a, &p, r.map(|_| Value::Nil), false)
}

fn write_atomic(path: &Path, data: &[u8]) -> io::Result<()> {
    let dir = match path.parent() {
        Some(d) if !d.as_os_str().is_empty() => d.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "not a file name"))?;
    let (tmp, f) = fresh(
        &dir,
        &format!(".{}.", name.to_string_lossy()),
        ".tmp",
        false,
    )?;
    let mut f = f.expect("a file");
    let r = (|| {
        io::Write::write_all(&mut f, data)?;
        if let Ok(m) = std::fs::metadata(path) {
            f.set_permissions(m.permissions())?;
        }
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)
    })();
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    r
}

/// A new file (or directory) in `dir`, named `{prefix}{random}{suffix}`.
fn fresh(
    dir: &Path,
    prefix: &str,
    suffix: &str,
    is_dir: bool,
) -> io::Result<(PathBuf, Option<std::fs::File>)> {
    use std::hash::BuildHasher;
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    for _ in 0..100 {
        let r = std::hash::RandomState::new().hash_one(N.fetch_add(1, Ordering::Relaxed));
        let p = dir.join(format!("{prefix}{:012x}{suffix}", r & 0xffff_ffff_ffff));
        let made = if is_dir {
            std::fs::create_dir(&p).map(|_| None)
        } else {
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&p)
                .map(Some)
        };
        match made {
            Ok(f) => return Ok((p, f)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "no free temporary name",
    ))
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

/// `Fs.walk(dir = ".")`: every path below it (files and directories), a directory before
/// what it holds, sorted by name; not through links to directories. Without `hidden:
/// true`, not those starting with `.` (nor what they hold).
fn walk_fn(rt: &mut Runtime, a: &mut Args) -> R {
    a.at_most(1)?;
    let p = a.opt_str(0)?;
    let hidden = a.named_bool(rt, "hidden")?;
    let root = expand(p.as_deref().unwrap_or("."));
    let prefix = match &p {
        Some(p) => format!("{}/", p.trim_end_matches('/')),
        None => String::new(),
    };
    fn go(dir: &Path, shown: &str, hidden: bool, out: &mut Vec<String>) -> io::Result<()> {
        let mut entries: Vec<(String, bool)> = std::fs::read_dir(dir)?
            .filter_map(Result::ok)
            .map(|e| {
                let d = e.file_type().is_ok_and(|t| t.is_dir());
                (e.file_name().to_string_lossy().into_owned(), d)
            })
            .filter(|(n, _)| hidden || !n.starts_with('.'))
            .collect();
        entries.sort();
        for (name, is_dir) in entries {
            let s = format!("{shown}{name}");
            out.push(s.clone());
            if is_dir {
                // (A directory that cannot be read: its entries are left out.)
                let _ = go(&dir.join(&name), &format!("{s}/"), hidden, out);
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    let r = go(&root, &prefix, hidden, &mut out).map(|_| super::strs(out));
    done(a, p.as_deref().unwrap_or("."), r, false)
}

/// The permission bits as octal digits (`"755"`).
#[cfg(unix)]
fn mode_of(m: &std::fs::Metadata) -> Value {
    use std::os::unix::fs::PermissionsExt;
    Value::str(&format!("{:03o}", m.permissions().mode() & 0o7777))
}

#[cfg(not(unix))]
fn mode_of(_: &std::fs::Metadata) -> Value {
    Value::Nil
}

fn stat_impl(rt: &mut Runtime, a: &mut Args, opt: bool) -> R {
    a.at_most(1)?;
    let p = a.str(0)?;
    let m = match std::fs::symlink_metadata(expand(&p)) {
        Ok(m) => m,
        Err(_) if opt => return Ok(Value::Nil),
        Err(e) => return Err(a.err(format!("{p}: {}", io_msg(&e)))),
    };
    let t = m.file_type();
    let kind = if t.is_symlink() {
        "link"
    } else if t.is_dir() {
        "dir"
    } else if t.is_file() {
        "file"
    } else {
        "other"
    };
    let modified = modified_of(&m).unwrap_or(Value::Nil);
    Ok(super::record(
        rt,
        vec![
            ("kind", Value::str(kind)),
            ("size", Value::Int(m.len() as i64)),
            ("modified", modified),
            ("mode", mode_of(&m)),
            ("readonly", Value::Bool(m.permissions().readonly())),
        ],
    ))
}

/// `Fs.stat(path)`: `{kind, size, modified, mode, readonly}`; kind `"file"`, `"dir"`,
/// `"link"` (the link itself, not what it points to) or `"other"`; mode the permissions
/// in octal (`"644"`, `nil` outside Unix).
fn stat(rt: &mut Runtime, a: &mut Args) -> R {
    stat_impl(rt, a, false)
}

fn stat_opt(rt: &mut Runtime, a: &mut Args) -> R {
    stat_impl(rt, a, true)
}

/// The mode `spec` gives a file of mode `old`: octal (`"755"`) or symbolic (`"+x"`,
/// `"u+x,go-w"`, `"a=r"`).
#[cfg_attr(not(unix), allow(dead_code))]
pub(super) fn new_mode(spec: &str, old: u32, is_dir: bool) -> Result<u32, String> {
    if !spec.is_empty() && spec.bytes().all(|b| (b'0'..=b'7').contains(&b)) {
        return u32::from_str_radix(spec, 8)
            .ok()
            .filter(|m| *m <= 0o7777)
            .ok_or_else(|| format!("invalid mode {spec:?}"));
    }
    let mut mode = old;
    for clause in spec.split(',') {
        let ops = clause
            .find(['+', '-', '='])
            .ok_or_else(|| format!("invalid mode {spec:?}"))?;
        let (who, rest) = clause.split_at(ops);
        let mut mask = 0;
        for c in who.chars() {
            mask |= match c {
                'u' => 0o700,
                'g' => 0o070,
                'o' => 0o007,
                'a' => 0o777,
                _ => return Err(format!("invalid mode {spec:?}")),
            };
        }
        if mask == 0 {
            mask = 0o777;
        }
        let mut chars = rest.chars().peekable();
        while let Some(op) = chars.next() {
            let mut bits = 0;
            while let Some(&c) = chars.peek() {
                bits |= match c {
                    'r' => 0o444,
                    'w' => 0o222,
                    'x' => 0o111,
                    // Execute only for directories and what is already executable.
                    'X' if is_dir || old & 0o111 != 0 => 0o111,
                    'X' => 0,
                    '+' | '-' | '=' => break,
                    _ => return Err(format!("invalid mode {spec:?}")),
                };
                chars.next();
            }
            match op {
                '+' => mode |= bits & mask,
                '-' => mode &= !(bits & mask),
                _ => mode = (mode & !mask) | (bits & mask),
            }
        }
    }
    Ok(mode)
}

/// `Fs.chmod(path, "755")`, `"+x"`, `"u+x,go-w"`: its permissions (Unix).
fn chmod(_: &mut Runtime, a: &mut Args) -> R {
    a.at_most(2)?;
    let p = a.str(0)?;
    let spec = a.str(1)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let path = expand(&p);
        let m = std::fs::metadata(&path).map_err(|e| a.err(format!("{p}: {}", io_msg(&e))))?;
        let old = m.permissions().mode() & 0o7777;
        let mode = new_mode(&spec, old, m.is_dir()).map_err(|e| a.err(e))?;
        let r = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode));
        done(a, &p, r.map(|_| Value::Nil), false)
    }
    #[cfg(not(unix))]
    {
        let _ = (p, spec);
        Err(a.err("only on Unix"))
    }
}

fn is_link(_: &mut Runtime, a: &mut Args) -> R {
    test_path(a, Path::is_symlink)
}

/// `Fs.symlink(target, link)`: `link` made, pointing to `target` (as `ln -s`).
fn symlink(_: &mut Runtime, a: &mut Args) -> R {
    a.at_most(2)?;
    let (t, l) = (a.str(0)?, a.str(1)?);
    #[cfg(unix)]
    let r = std::os::unix::fs::symlink(expand(&t), expand(&l));
    #[cfg(windows)]
    let r = if expand(&t).is_dir() {
        std::os::windows::fs::symlink_dir(expand(&t), expand(&l))
    } else {
        std::os::windows::fs::symlink_file(expand(&t), expand(&l))
    };
    #[cfg(not(any(unix, windows)))]
    let r: io::Result<()> = {
        let _ = t;
        Err(io::Error::from(io::ErrorKind::Unsupported))
    };
    done(a, &l, r.map(|_| Value::Nil), false)
}

/// `Fs.read_link(link)`: where it points.
fn read_link(_: &mut Runtime, a: &mut Args) -> R {
    a.at_most(1)?;
    let p = a.str(0)?;
    let r = std::fs::read_link(expand(&p)).map(|t| Value::str(&t.to_string_lossy()));
    done(a, &p, r, false)
}

/// `Fs.temp(".txt")`: a new empty file in the temporary directory (`dir: true`: a
/// directory), removed at the end of the script unless `keep: true`. Returns its path.
fn temp(rt: &mut Runtime, a: &mut Args) -> R {
    a.at_most(1)?;
    let suffix = a.opt_str(0)?.unwrap_or_default();
    if suffix.contains(['/', '\\']) {
        return Err(a.err(format!("the suffix {suffix:?} contains a separator")));
    }
    let is_dir = a.named_bool(rt, "dir")?;
    let keep = a.named_bool(rt, "keep")?;
    let dir = std::env::temp_dir();
    let (p, _) = fresh(&dir, "bokoni-", &suffix, is_dir)
        .map_err(|e| a.err(format!("{}: {}", dir.display(), io_msg(&e))))?;
    if !keep {
        rt.temps.0.push(p.clone());
    }
    Ok(Value::str(&p.to_string_lossy()))
}

#[cfg(test)]
mod tests {
    #[test]
    fn modes() {
        let m = |s: &str, old: u32| super::new_mode(s, old, false).unwrap();
        assert_eq!(m("755", 0), 0o755);
        assert_eq!(m("0644", 0), 0o644);
        assert_eq!(m("+x", 0o644), 0o755);
        assert_eq!(m("u+x,go-w", 0o666), 0o744);
        assert_eq!(m("a=r", 0o755), 0o444);
        assert_eq!(m("o=", 0o777), 0o770);
        assert_eq!(m("u+rw-x", 0o100), 0o600);
        assert_eq!(m("+X", 0o644), 0o644);
        assert_eq!(super::new_mode("+X", 0o644, true).unwrap(), 0o755);
        assert!(super::new_mode("z+x", 0, false).is_err());
        assert!(super::new_mode("8", 0, false).is_err());
    }
}
