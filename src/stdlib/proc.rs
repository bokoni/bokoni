//! `Proc`: running programs (`Caps::PROC`), and the command literal
//! `` $`git log -n #{n}` ``.
//!
//! A command never goes through a shell: its text is split into words here, as a shell
//! would (quotes, `\`, `~`, `*` and `?` matched against the files), and each value
//! interpolated is one argument (a list: one per element), so nothing needs escaping.
//! `|` makes a pipe; `<`, `>`, `>>`, `2>`, `2>>`, `2>&1` redirect.

use super::{Args, Caps, R, StdFn};
use crate::value::{Record, Value};
use crate::vm::Runtime;
use std::io::{self, BufRead, Read};
use std::process::{Child, Command, Stdio};

macro_rules! fns {
    ($($name:literal => $f:ident $([$($n:literal),*])?),* $(,)?) => {
        pub(super) static FNS: &[StdFn] = &[$(StdFn {
            name: $name,
            cap: Caps::PROC,
            named: &[$($($n),*)?],
            f: $f,
        }),*];
    };
}

fns! {
    // The command literal (the parser's names, which a script cannot write).
    "Proc::$cmd" => cmd, "Proc::$cmd?" => cmd_opt,
    "Proc::$run" => run_live, "Proc::$run?" => run_live_opt,
    "Proc::run" => run ["cwd", "env", "input", "live"],
    "Proc::run?" => run_opt ["cwd", "env", "input", "live"],
    "Proc::sh" => sh ["cwd", "env", "input", "live"],
    "Proc::sh?" => sh_opt ["cwd", "env", "input", "live"],
    "Proc::which" => which,
    "Proc::spawn" => spawn ["cwd", "env", "input", "live"],
    "Proc::wait" => wait, "Proc::wait?" => wait_opt,
    "Proc::running" => running, "Proc::kill" => kill,
}

/// The `\u{1}` the parser puts in place of each interpolation.
const HOLE: char = '\u{1}';

/// Where a stream goes, if not captured (or shown as it goes: `live`).
#[derive(Clone, Debug, PartialEq)]
enum Sink {
    File(String, bool),
    /// `2>&1`
    ToOut,
}

#[derive(Debug, Default)]
struct Stage {
    argv: Vec<String>,
    stdin: Option<String>,
    stdout: Option<Sink>,
    stderr: Option<Sink>,
}

/// A word being read.
#[derive(Default)]
struct Word {
    text: String,
    /// The same as a glob pattern: what an interpolated value brings matched as is
    /// (`*` written `[*]`).
    pat: String,
    /// Something was written (`""` is a word).
    started: bool,
    /// `*`, `?` or `[` outside quotes, in the command's text.
    glob: bool,
    /// `~` first, outside quotes.
    tilde: bool,
    /// A list interpolated as the whole word: its elements.
    list: Option<Vec<String>>,
}

impl Word {
    fn push(&mut self, c: char) {
        self.text.push(c);
        self.pat.push(c);
    }

    /// A character that is not a glob's (quoted, escaped, interpolated).
    fn push_quoted(&mut self, c: char) {
        self.text.push(c);
        if matches!(c, '*' | '?' | '[') {
            self.pat.push_str(&format!("[{c}]"));
        } else {
            self.pat.push(c);
        }
    }
}

enum Tok {
    Word(Word),
    Pipe,
    /// `<`, `>`, `>>`, `2>`, `2>>`, `2>&1`
    Redir(u8, bool),
    ErrToOut,
}

/// The text of a value interpolated in a command.
fn arg_text(rt: &mut Runtime, a: &Args, v: &Value) -> R<String> {
    match v {
        Value::Str(s) => Ok(s.to_string()),
        Value::Int(_) | Value::Float(_) | Value::Bool(_) => rt.display(v, a.span),
        Value::Nil => Err(a.err("`nil` interpolated in a command")),
        _ => Err(a.err(format!(
            "{} interpolated in a command (a str, a number, or a list of them)",
            v.type_name()
        ))),
    }
}

/// Splits the command's text into stages.
fn parse(rt: &mut Runtime, a: &Args, text: &str, holes: &[Value]) -> R<(Vec<Stage>, bool)> {
    let mut background = false;
    let mut toks: Vec<Tok> = Vec::new();
    let mut w = Word::default();
    let mut hole = 0;
    let mut chars = text.chars().peekable();
    // Quotes: `'`, `"`.
    let mut quote: Option<char> = None;
    macro_rules! flush {
        () => {
            if w.started || w.list.is_some() {
                toks.push(Tok::Word(std::mem::take(&mut w)));
            }
        };
    }
    while let Some(c) = chars.next() {
        if c == HOLE {
            let v = holes.get(hole).cloned().unwrap_or(Value::Nil);
            hole += 1;
            if let Value::List(items) = &v {
                let boundary = matches!(chars.peek(), None | Some(' ' | '\t' | '\n' | '|'));
                if quote.is_some() || w.started || !boundary {
                    return Err(a.err(
                        "a list interpolated in a command must be a word of its own \
                         (outside quotes)",
                    ));
                }
                let items = items.borrow().clone();
                let mut words = Vec::new();
                for i in &items {
                    words.push(arg_text(rt, a, i)?);
                }
                w.list = Some(words);
                continue;
            }
            let s = arg_text(rt, a, &v)?;
            for c in s.chars() {
                w.push_quoted(c);
            }
            w.started = true;
            continue;
        }
        match quote {
            Some('\'') => {
                if c == '\'' {
                    quote = None;
                } else {
                    w.push_quoted(c);
                }
                continue;
            }
            Some(_) => {
                match c {
                    '"' => quote = None,
                    '\\' if matches!(chars.peek(), Some('"' | '\\' | '`' | '$')) => {
                        w.push_quoted(chars.next().unwrap());
                    }
                    _ => w.push_quoted(c),
                }
                continue;
            }
            None => {}
        }
        match c {
            ' ' | '\t' | '\n' | '\r' => flush!(),
            '\'' | '"' => {
                quote = Some(c);
                w.started = true;
            }
            '\\' => match chars.next() {
                // A line continued.
                Some('\n') => {}
                Some(n) => {
                    w.push_quoted(n);
                    w.started = true;
                }
                None => return Err(a.err("`\\` at the end of the command")),
            },
            '|' => {
                if chars.peek() == Some(&'|') {
                    return Err(a.err("`||` in a command: run the commands one after the other"));
                }
                flush!();
                toks.push(Tok::Pipe);
            }
            '<' => {
                flush!();
                toks.push(Tok::Redir(0, false));
            }
            '>' => {
                // `2>`: the `2` just before.
                let fd = if w.started && w.text == "2" && !w.glob && w.list.is_none() {
                    w = Word::default();
                    2
                } else {
                    flush!();
                    1
                };
                let append = chars.peek() == Some(&'>');
                if append {
                    chars.next();
                }
                if fd == 2 && !append && chars.peek() == Some(&'&') {
                    chars.next();
                    if chars.next() != Some('1') {
                        return Err(a.err("expected `2>&1`"));
                    }
                    toks.push(Tok::ErrToOut);
                } else {
                    toks.push(Tok::Redir(fd, append));
                }
            }
            // `&` at the end: in the background.
            '&' if chars.clone().all(char::is_whitespace) => {
                background = true;
                break;
            }
            '&' | ';' => {
                return Err(a.err(format!(
                    "`{c}` in a command: run the commands one after the other (`$` runs no shell)"
                )));
            }
            '$' => {
                return Err(a.err(
                    "`$` in a command: interpolate with `#{…}` (`#{Sys.env(\"HOME\")}`), \
                     or quote it (`'$'`)",
                ));
            }
            '`' => return Err(a.err("`` ` `` in a command")),
            '*' | '?' | '[' => {
                w.glob = true;
                w.started = true;
                w.push(c);
            }
            '~' if !w.started => {
                w.tilde = true;
                w.started = true;
                w.push(c);
            }
            _ => {
                w.push(c);
                w.started = true;
            }
        }
    }
    if quote.is_some() {
        return Err(a.err("unclosed quote in the command"));
    }
    flush!();
    // Words expanded, stages built.
    let mut stages = vec![Stage::default()];
    let mut it = toks.into_iter().peekable();
    while let Some(t) = it.next() {
        let st = stages.last_mut().unwrap();
        match t {
            Tok::Word(w) => st.argv.extend(expand(a, w)?),
            Tok::Pipe => {
                if st.argv.is_empty() {
                    return Err(a.err("`|` without a command before it"));
                }
                stages.push(Stage::default());
            }
            Tok::ErrToOut => st.stderr = Some(Sink::ToOut),
            Tok::Redir(fd, append) => {
                let target = match it.next() {
                    Some(Tok::Word(w)) => {
                        let mut v = expand(a, w)?;
                        if v.len() != 1 {
                            return Err(a.err("a redirection takes one file"));
                        }
                        v.pop().unwrap()
                    }
                    _ => return Err(a.err("a redirection without its file")),
                };
                match fd {
                    0 => st.stdin = Some(target),
                    1 => st.stdout = Some(Sink::File(target, append)),
                    _ => st.stderr = Some(Sink::File(target, append)),
                }
            }
        }
    }
    if stages.iter().any(|s| s.argv.is_empty()) {
        return Err(a.err("empty command"));
    }
    Ok((stages, background))
}

/// A word's arguments: a list's elements, the files a glob matches, `~` expanded.
fn expand(a: &Args, w: Word) -> R<Vec<String>> {
    if let Some(items) = w.list {
        return Ok(items);
    }
    let mut text = w.text;
    if w.tilde && (text == "~" || text.starts_with("~/")) {
        text = super::fs::expand(&text).to_string_lossy().into_owned();
    }
    if w.glob {
        let mut pat = w.pat;
        if w.tilde && (pat == "~" || pat.starts_with("~/")) {
            pat = super::fs::expand(&pat).to_string_lossy().into_owned();
        }
        let found = super::fs::glob_paths(&pat);
        if found.is_empty() {
            return Err(a.err(format!("no file matches `{text}`")));
        }
        return Ok(found);
    }
    Ok(vec![text])
}

/// How a run is done.
struct Opts {
    /// Output shown as it goes, not captured.
    live: bool,
    /// No error if the command fails (`?`).
    lenient: bool,
    cwd: Option<String>,
    env: Vec<(String, Option<String>)>,
    input: Option<String>,
}

#[derive(Clone)]
struct Output {
    out: String,
    err: String,
    code: i64,
}

fn file(path: &str, append: bool) -> io::Result<std::fs::File> {
    let p = super::fs::expand(path);
    if append {
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(p)
    } else {
        std::fs::File::create(p)
    }
}

/// Commands started: their output being read.
struct Running {
    children: Vec<Child>,
    out: OutSrc,
    err: std::thread::JoinHandle<Vec<u8>>,
    /// What they write shown through the script's outputs (`live`, not inherited).
    forward: bool,
}

enum OutSrc {
    /// Not read here (a file, the terminal).
    None,
    /// Shown line by line as it comes, when waited for.
    Forward(io::PipeReader),
    /// Captured by a thread (a command in the background does not block on it).
    Thread(std::thread::JoinHandle<Vec<u8>>),
}

fn read_all(r: io::PipeReader) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut s = Vec::new();
        let mut r = r;
        let _ = r.read_to_end(&mut s);
        s
    })
}

/// Starts the stages, piped into each other. In the background (`background`), what
/// they write is read by threads; shown live only through the terminal's streams.
fn start(rt: &mut Runtime, stages: &[Stage], o: &Opts, background: bool) -> io::Result<Running> {
    // Live: the terminal's streams, if `print` writes to it; otherwise forwarded.
    let inherit_out = o.live && rt.out_is_stdout;
    let inherit_err = o.live && rt.err_is_stderr;
    let (err_r, err_w) = io::pipe()?;
    let mut children: Vec<Child> = Vec::new();
    let mut prev: Option<io::PipeReader> = None;
    let mut out_r: Option<io::PipeReader> = None;
    let n = stages.len();
    for (i, st) in stages.iter().enumerate() {
        let mut cmd = Command::new(&st.argv[0]);
        cmd.args(&st.argv[1..]);
        if let Some(d) = &o.cwd {
            cmd.current_dir(super::fs::expand(d));
        }
        for (k, v) in &o.env {
            match v {
                Some(v) => cmd.env(k, v),
                None => cmd.env_remove(k),
            };
        }
        // Input: the previous stage, a file, the text given, or the script's own.
        let mut feed = None;
        if let Some(f) = &st.stdin {
            cmd.stdin(std::fs::File::open(super::fs::expand(f))?);
        } else if let Some(r) = prev.take() {
            cmd.stdin(r);
        } else if i == 0
            && let Some(text) = &o.input
        {
            cmd.stdin(Stdio::piped());
            feed = Some(text.clone());
        }
        // Output: the next stage, a file, captured or shown.
        let mut out_w: Option<io::PipeWriter> = None;
        match &st.stdout {
            Some(Sink::File(p, app)) => {
                cmd.stdout(file(p, *app)?);
            }
            _ if i + 1 < n => {
                let (r, w) = io::pipe()?;
                out_w = Some(w.try_clone()?);
                cmd.stdout(w);
                prev = Some(r);
            }
            _ if inherit_out => {
                cmd.stdout(Stdio::inherit());
            }
            _ => {
                let (r, w) = io::pipe()?;
                out_w = Some(w.try_clone()?);
                cmd.stdout(w);
                out_r = Some(r);
            }
        }
        match &st.stderr {
            Some(Sink::File(p, app)) => {
                cmd.stderr(file(p, *app)?);
            }
            Some(Sink::ToOut) => match (&st.stdout, &out_w) {
                (Some(Sink::File(p, _)), _) => {
                    cmd.stderr(file(p, true)?);
                }
                (_, Some(w)) => {
                    cmd.stderr(w.try_clone()?);
                }
                _ => {
                    cmd.stderr(Stdio::inherit());
                }
            },
            _ if inherit_err => {
                cmd.stderr(Stdio::inherit());
            }
            _ => {
                cmd.stderr(err_w.try_clone()?);
            }
        }
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                for mut c in children {
                    let _ = c.kill();
                    let _ = c.wait();
                }
                return Err(e);
            }
        };
        // (Our copies of the pipes' ends: closed, so a reader sees the end.)
        drop(cmd);
        drop(out_w);
        if let Some(text) = feed {
            let mut stdin = child.stdin.take().unwrap();
            std::thread::spawn(move || {
                let _ = io::Write::write_all(&mut stdin, text.as_bytes());
            });
        }
        children.push(child);
    }
    drop(err_w);
    let err = read_all(err_r);
    let out = match out_r {
        None => OutSrc::None,
        Some(r) if o.live && !background => OutSrc::Forward(r),
        Some(r) => OutSrc::Thread(read_all(r)),
    };
    Ok(Running {
        children,
        out,
        err,
        forward: o.live && !background,
    })
}

/// Waits for the commands started: what they wrote, the code of the last one.
fn finish(rt: &mut Runtime, r: Running) -> io::Result<Output> {
    let mut out = Vec::new();
    match r.out {
        OutSrc::None => {}
        OutSrc::Forward(p) => {
            // Shown line by line, through `print`'s output.
            let mut p = io::BufReader::new(p);
            let mut line = Vec::new();
            while p.read_until(b'\n', &mut line)? > 0 {
                (rt.output)(&String::from_utf8_lossy(&line));
                line.clear();
            }
        }
        OutSrc::Thread(t) => out = t.join().unwrap_or_default(),
    }
    let n = r.children.len();
    let mut code = 0;
    for (i, mut c) in r.children.into_iter().enumerate() {
        let st = c.wait()?;
        if i + 1 == n {
            code = exit_code(st);
        }
    }
    let err = String::from_utf8_lossy(&r.err.join().unwrap_or_default()).into_owned();
    if r.forward && !err.is_empty() {
        (rt.err_output)(&err);
    }
    let trim = |s: String| s.trim_end_matches(['\n', '\r']).to_string();
    Ok(Output {
        out: trim(String::from_utf8_lossy(&out).into_owned()),
        err: if r.forward { String::new() } else { trim(err) },
        code,
    })
}

fn exit_code(st: std::process::ExitStatus) -> i64 {
    if let Some(c) = st.code() {
        return c as i64;
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(s) = st.signal() {
            return 128 + s as i64;
        }
    }
    -1
}

/// How the command is shown in an error.
fn shown(stages: &[Stage]) -> String {
    let word = |w: &String| {
        if !w.is_empty() && !w.contains([' ', '\t', '\n', '\'', '"', '\\', '|', '<', '>']) {
            w.clone()
        } else {
            format!("'{}'", w.replace('\'', "'\\''"))
        }
    };
    stages
        .iter()
        .map(|s| s.argv.iter().map(word).collect::<Vec<_>>().join(" "))
        .collect::<Vec<_>>()
        .join(" | ")
}

/// Runs `stages`: `{out, err, code, ok}`, an error if it fails (unless `lenient`).
fn run_stages(rt: &mut Runtime, a: &Args, stages: Vec<Stage>, o: Opts) -> R {
    let r = start(rt, &stages, &o, false).and_then(|r| finish(rt, r));
    result(rt, a, &stages[0].argv[0], &shown(&stages), r, o.lenient)
}

/// The value of a run: `{out, err, code, ok}`; an error if it failed (unless
/// `lenient`).
fn result(
    rt: &mut Runtime,
    a: &Args,
    program: &str,
    shown: &str,
    r: io::Result<Output>,
    lenient: bool,
) -> R {
    let r = match r {
        Ok(r) => r,
        Err(e) if e.kind() == io::ErrorKind::NotFound && !lenient => {
            return Err(a.err(format!("{program}: command not found")));
        }
        Err(e) if !lenient => {
            return Err(a.err(format!("{shown}: {e}")));
        }
        Err(e) => Output {
            out: String::new(),
            err: e.to_string(),
            code: if e.kind() == io::ErrorKind::NotFound {
                127
            } else {
                126
            },
        },
    };
    if r.code != 0 && !lenient {
        let mut msg = format!("`{shown}` failed with code {}", r.code);
        let tail: Vec<&str> = r.err.lines().rev().take(10).collect();
        if !tail.is_empty() {
            msg.push_str(":\n");
            msg.push_str(&tail.into_iter().rev().collect::<Vec<_>>().join("\n"));
        }
        return Err(a.err(msg));
    }
    let f = |rt: &mut Runtime, n: &str| rt.interner.intern(n);
    let fields = vec![
        (f(rt, "out"), Value::str(&r.out)),
        (f(rt, "err"), Value::str(&r.err)),
        (f(rt, "code"), Value::Int(r.code)),
        (f(rt, "ok"), Value::Bool(r.code == 0)),
    ];
    let v = Value::Record(std::rc::Rc::new(std::cell::RefCell::new(Record { fields })));
    crate::gc::track(&v);
    Ok(v)
}

fn literal(rt: &mut Runtime, a: &mut Args, live: bool, lenient: bool) -> R {
    let text = a.str(0)?;
    let holes = match a.opt(1) {
        Some(Value::List(l)) => l.borrow().clone(),
        _ => Vec::new(),
    };
    let (stages, background) = parse(rt, a, &text, &holes)?;
    let o = Opts {
        live,
        lenient,
        cwd: None,
        env: Vec::new(),
        input: None,
    };
    if background {
        return spawn_job(rt, a, stages, o);
    }
    run_stages(rt, a, stages, o)
}

/// `` $`…` ``: run, its output captured.
fn cmd(rt: &mut Runtime, a: &mut Args) -> R {
    literal(rt, a, false, false)
}

fn cmd_opt(rt: &mut Runtime, a: &mut Args) -> R {
    literal(rt, a, false, true)
}

/// `` $`…` `` alone on its line: its output shown as it goes.
fn run_live(rt: &mut Runtime, a: &mut Args) -> R {
    literal(rt, a, true, false)
}

fn run_live_opt(rt: &mut Runtime, a: &mut Args) -> R {
    literal(rt, a, true, true)
}

/// `cwd:`, `env:`, `input:`, `live:`.
fn opts(rt: &mut Runtime, a: &mut Args, lenient: bool) -> R<Opts> {
    let live = a.named_bool(rt, "live")?;
    let cwd = match &a.named(rt, "cwd") {
        None | Some(Value::Nil) => None,
        Some(Value::Str(s)) => Some(s.to_string()),
        Some(v) => return Err(a.err(format!("`cwd:` must be a str, got {}", v.type_name()))),
    };
    let input = match &a.named(rt, "input") {
        None | Some(Value::Nil) => None,
        Some(Value::Str(s)) => Some(s.to_string()),
        Some(v) => return Err(a.err(format!("`input:` must be a str, got {}", v.type_name()))),
    };
    let mut env = Vec::new();
    let pairs: Vec<(String, Value)> = match &a.named(rt, "env") {
        None | Some(Value::Nil) => Vec::new(),
        Some(Value::Hash(h)) => h
            .borrow()
            .iter()
            .map(|(k, v)| (k.to_value().to_display(&rt.interner), v.clone()))
            .collect(),
        Some(Value::Record(r)) => r
            .borrow()
            .fields
            .iter()
            .map(|(k, v)| (rt.interner.resolve(*k).to_string(), v.clone()))
            .collect(),
        Some(v) => {
            return Err(a.err(format!(
                "`env:` must be a hash or a record, got {}",
                v.type_name()
            )));
        }
    };
    for (k, v) in pairs {
        match &v {
            Value::Nil => env.push((k, None)),
            Value::Str(s) => env.push((k, Some(s.to_string()))),
            v => {
                let s = arg_text(rt, a, v)?;
                env.push((k, Some(s)));
            }
        }
    }
    Ok(Opts {
        live,
        lenient,
        cwd,
        env,
        input,
    })
}

fn run_impl(rt: &mut Runtime, a: &mut Args, lenient: bool) -> R {
    a.at_most(1)?;
    let argv: Vec<String> = match a.opt(0) {
        Some(Value::List(l)) => {
            let items = l.borrow().clone();
            let mut v = Vec::new();
            for i in &items {
                v.push(arg_text(rt, a, i)?);
            }
            v
        }
        Some(v) => {
            return Err(a.err(format!(
                "expects the program and its arguments, a list (`[\"git\", \"status\"]`), got {}",
                v.type_name()
            )));
        }
        None => return Err(a.err("missing argument 1")),
    };
    if argv.is_empty() {
        return Err(a.err("empty command"));
    }
    let o = opts(rt, a, lenient)?;
    let stage = Stage {
        argv,
        ..Stage::default()
    };
    run_stages(rt, a, vec![stage], o)
}

/// `Proc.run(["git", "status"], cwd:, env:, input:, live:)`.
fn run(rt: &mut Runtime, a: &mut Args) -> R {
    run_impl(rt, a, false)
}

fn run_opt(rt: &mut Runtime, a: &mut Args) -> R {
    run_impl(rt, a, true)
}

fn sh_impl(rt: &mut Runtime, a: &mut Args, lenient: bool) -> R {
    a.at_most(1)?;
    let script = a.str(0)?;
    let o = opts(rt, a, lenient)?;
    let argv = if cfg!(windows) {
        vec!["cmd".to_string(), "/C".to_string(), script]
    } else {
        vec!["sh".to_string(), "-c".to_string(), script]
    };
    let stage = Stage {
        argv,
        ..Stage::default()
    };
    run_stages(rt, a, vec![stage], o)
}

/// `Proc.sh("make && make install")`: through the system's shell, on purpose.
fn sh(rt: &mut Runtime, a: &mut Args) -> R {
    sh_impl(rt, a, false)
}

fn sh_opt(rt: &mut Runtime, a: &mut Args) -> R {
    sh_impl(rt, a, true)
}

/// `Proc.which("git")`: where the program is (in `PATH`), `nil` if nowhere.
fn which(_: &mut Runtime, a: &mut Args) -> R {
    a.at_most(1)?;
    let name = a.str(0)?;
    if name.contains('/') {
        let p = super::fs::expand(&name);
        return Ok(if p.is_file() {
            Value::str(&p.to_string_lossy())
        } else {
            Value::Nil
        });
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    for dir in std::env::split_paths(&path) {
        let p = dir.join(&name);
        if p.is_file() {
            return Ok(Value::str(&p.to_string_lossy()));
        }
        if cfg!(windows) {
            let exe = dir.join(format!("{name}.exe"));
            if exe.is_file() {
                return Ok(Value::str(&exe.to_string_lossy()));
            }
        }
    }
    Ok(Value::Nil)
}

/// A command started in the background (`Proc.spawn`, `` $`…&` ``).
struct Job {
    running: Option<Running>,
    /// Its result, once waited for.
    done: Option<Result<Output, (io::ErrorKind, String)>>,
    program: String,
    shown: String,
    lenient: bool,
}

/// Starts `stages` in the background: `{id, pid, cmd}`, for `Proc.wait`.
fn spawn_job(rt: &mut Runtime, a: &Args, stages: Vec<Stage>, o: Opts) -> R {
    let program = stages[0].argv[0].clone();
    let shown = shown(&stages);
    let r = match start(rt, &stages, &o, true) {
        Ok(r) => r,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Err(a.err(format!("{program}: command not found")));
        }
        Err(e) => return Err(a.err(format!("{shown}: {e}"))),
    };
    let pid = r.children.last().map_or(0, Child::id);
    let id = rt.jobs.len();
    rt.jobs.push(Some(Box::new(Job {
        running: Some(r),
        done: None,
        program,
        shown: shown.clone(),
        lenient: o.lenient,
    })));
    let f = |rt: &mut Runtime, n: &str| rt.interner.intern(n);
    let fields = vec![
        (f(rt, "id"), Value::Int(id as i64)),
        (f(rt, "pid"), Value::Int(pid as i64)),
        (f(rt, "cmd"), Value::str(&shown)),
    ];
    let v = Value::Record(std::rc::Rc::new(std::cell::RefCell::new(Record { fields })));
    crate::gc::track(&v);
    Ok(v)
}

/// The job given as argument 1 (what `Proc.spawn` returned).
fn job_of<'r>(rt: &'r mut Runtime, a: &Args) -> R<&'r mut Job> {
    let id = match a.opt(0) {
        Some(Value::Record(r)) => {
            let key = rt.interner.intern("id");
            match r.borrow().get(key) {
                Some(Value::Int(i)) => Some(*i),
                _ => None,
            }
        }
        _ => None,
    };
    let Some(id) = id else {
        return Err(a.err("expects a job (what `Proc.spawn` or `` $`…&` `` returns)"));
    };
    rt.jobs
        .get_mut(id as usize)
        .and_then(|j| j.as_mut())
        .and_then(|j| j.downcast_mut::<Job>())
        .ok_or_else(|| a.err(format!("no job {id}")))
}

fn wait_impl(rt: &mut Runtime, a: &mut Args, lenient: bool) -> R {
    a.at_most(1)?;
    let job = job_of(rt, a)?;
    if let Some(r) = job.running.take() {
        // (`finish` needs the runtime: what is running taken out of the job meanwhile.)
        let out = finish(rt, r).map_err(|e| (e.kind(), e.to_string()));
        job_of(rt, a)?.done = Some(out);
    }
    let job = job_of(rt, a)?;
    let lenient = lenient || job.lenient;
    let (program, shown) = (job.program.clone(), job.shown.clone());
    let r = match job.done.clone().unwrap() {
        Ok(o) => Ok(o),
        Err((k, m)) => Err(io::Error::new(k, m)),
    };
    result(rt, a, &program, &shown, r, lenient)
}

/// `Proc.wait(job)`: waits for it to end; `{out, err, code, ok}` as a command run at
/// once (an error if it failed). Waited for again: the same result.
fn wait(rt: &mut Runtime, a: &mut Args) -> R {
    wait_impl(rt, a, false)
}

fn wait_opt(rt: &mut Runtime, a: &mut Args) -> R {
    wait_impl(rt, a, true)
}

/// `Proc.running(job)`: whether one of its commands has not ended yet.
fn running(rt: &mut Runtime, a: &mut Args) -> R {
    a.at_most(1)?;
    let job = job_of(rt, a)?;
    let Some(r) = job.running.as_mut() else {
        return Ok(Value::Bool(false));
    };
    let mut any = false;
    for c in &mut r.children {
        if matches!(c.try_wait(), Ok(None)) {
            any = true;
        }
    }
    Ok(Value::Bool(any))
}

/// `Proc.kill(job)`: stops its commands (those still running).
fn kill(rt: &mut Runtime, a: &mut Args) -> R {
    a.at_most(1)?;
    let job = job_of(rt, a)?;
    if let Some(r) = job.running.as_mut() {
        for c in &mut r.children {
            if matches!(c.try_wait(), Ok(None)) {
                let _ = c.kill();
            }
        }
    }
    Ok(Value::Nil)
}

/// `Proc.spawn(["server", "--port", "8080"], cwd:, env:, input:, live:)`: started in
/// the background (`live:` its output to the terminal, otherwise captured for
/// `Proc.wait`).
fn spawn(rt: &mut Runtime, a: &mut Args) -> R {
    a.at_most(1)?;
    let argv: Vec<String> = match a.opt(0) {
        Some(Value::List(l)) => {
            let items = l.borrow().clone();
            let mut v = Vec::new();
            for i in &items {
                v.push(arg_text(rt, a, i)?);
            }
            v
        }
        Some(v) => {
            return Err(a.err(format!(
                "expects the program and its arguments, a list, got {}",
                v.type_name()
            )));
        }
        None => return Err(a.err("missing argument 1")),
    };
    if argv.is_empty() {
        return Err(a.err("empty command"));
    }
    let o = opts(rt, a, false)?;
    let stage = Stage {
        argv,
        ..Stage::default()
    };
    spawn_job(rt, a, vec![stage], o)
}
