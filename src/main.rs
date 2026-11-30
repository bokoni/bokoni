//! `mentue`: runs a script or an expression, or starts the REPL.

use mentue::{Engine, Source, Value};
use std::io::{self, BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "\
usage:
  mentue                    REPL
  mentue file.mtu [args…]   runs a file (its arguments: `Sys.args()`)
  mentue -e \"code\" [args…]  runs code and prints the result
  mentue --ast file.mtu     prints the syntax tree (S-expressions)
  mentue --ir file.mtu      prints the IR (what the interpreter runs)
  (--ast and --ir also accept -e \"code\")
  --no-jit                  no native compilation (interpreter only)
  (options come before the file; what follows it goes to the script)
  a script may start with `#!/usr/bin/env mentue`
  `require \"lib/http\"` loads lib/http.mtu, relative to the requiring file";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut ast = false;
    let mut ir = false;
    let mut jit = true;
    let mut code: Option<(String, String)> = None;
    let mut script_args: Vec<String> = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        // After the file (or `-e`): the script's arguments.
        if code.is_some() {
            script_args.push(a.clone());
            continue;
        }
        match a.as_str() {
            "-h" | "--help" => {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            "--ast" => ast = true,
            "--ir" => ir = true,
            "--no-jit" => jit = false,
            "-e" => match it.next() {
                Some(src) => code = Some((src.clone(), "<-e>".into())),
                None => return usage_error("`-e` expects code"),
            },
            path if !path.starts_with('-') => match std::fs::read_to_string(path) {
                Ok(src) => code = Some((src, path.to_string())),
                Err(e) => {
                    eprintln!("cannot read {path}: {e}");
                    return ExitCode::FAILURE;
                }
            },
            other => return usage_error(&format!("unknown argument `{other}`")),
        }
    }

    let mut engine = Engine::new();
    engine.set_loader(load_file);
    // Warnings (`@[Deprecated]` declarations…): printed before execution.
    engine.set_warning_handler(|w| eprint!("{}", w.render("", "")));
    engine.set_jit(jit);
    // A script run from the shell may do what the user can.
    engine.allow(mentue::Caps::ALL);
    engine.set_args(script_args);
    match code {
        None if ast || ir => usage_error("`--ast` / `--ir` expect a file or `-e`"),
        Some((src, name)) if ir => match engine.ir(&src) {
            Ok(s) => {
                print!("{s}");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprint!("{}", e.render(&src, &name));
                ExitCode::FAILURE
            }
        },
        None => repl(&mut engine),
        Some((src, name)) if ast => match engine.ast(&src) {
            Ok(s) => {
                print!("{s}");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprint!("{}", e.render(&src, &name));
                ExitCode::FAILURE
            }
        },
        Some((src, name)) => match engine.eval_named(&src, &name) {
            Ok(v) => {
                // With `-e`, the result is printed (unless nil); a file does not print it.
                if name == "<-e>" && !matches!(v, Value::Nil) {
                    println!("{}", engine.inspect(&v));
                }
                ExitCode::SUCCESS
            }
            Err(e) => match e.exit_code() {
                Some(c) => ExitCode::from(c.clamp(0, 255) as u8),
                None => {
                    eprint!("{}", e.render(&src, &name));
                    ExitCode::FAILURE
                }
            },
        },
    }
}

/// `require "name"`: `name.mtu` (unless it has an extension), relative to the directory
/// of the requiring file (the current directory for `-e` and the REPL).
fn load_file(name: &str, from: &str) -> Result<Source, String> {
    let base = match from.starts_with('<') {
        true => PathBuf::from("."),
        false => Path::new(from)
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default(),
    };
    let mut path = base.join(name);
    if path.extension().is_none() {
        path.set_extension("mtu");
    }
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    // One name per file, however it is reached: relative to the current directory
    // when possible.
    let full = std::fs::canonicalize(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let shown = std::env::current_dir()
        .ok()
        .and_then(|cwd| full.strip_prefix(cwd).ok().map(Path::to_path_buf))
        .unwrap_or(full);
    Ok(Source {
        name: shown.display().to_string(),
        text,
    })
}

fn usage_error(msg: &str) -> ExitCode {
    eprintln!("{msg}\n\n{USAGE}");
    ExitCode::from(2)
}

fn repl(engine: &mut Engine) -> ExitCode {
    let interactive = io::stdin().is_terminal();
    if interactive {
        println!(
            "mentue {} — `:q` or Ctrl-D to quit",
            env!("CARGO_PKG_VERSION")
        );
    }
    let stdin = io::stdin();
    let mut lines = stdin.lock().lines();
    let mut buffer = String::new();
    let mut n = 0;
    loop {
        if interactive {
            print!("{}", if buffer.is_empty() { ">> " } else { ".. " });
            let _ = io::stdout().flush();
        }
        let Some(Ok(line)) = lines.next() else {
            if interactive {
                println!();
            }
            return ExitCode::SUCCESS;
        };
        if buffer.is_empty() && matches!(line.trim(), ":q" | ":quit" | "exit") {
            return ExitCode::SUCCESS;
        }
        buffer.push_str(&line);
        buffer.push('\n');
        if buffer.trim().is_empty() {
            buffer.clear();
            continue;
        }
        n += 1;
        let name = format!("<repl:{n}>");
        match engine.eval_named(&buffer, &name) {
            Ok(Value::Nil) => {}
            Ok(v) => println!("=> {}", engine.inspect(&v)),
            // Construct not finished yet (`def` without `end`…): read the next line.
            Err(e) if e.is_incomplete() => {
                n -= 1;
                continue;
            }
            Err(e) if e.exit_code().is_some() => {
                return ExitCode::from(e.exit_code().unwrap().clamp(0, 255) as u8);
            }
            Err(e) => eprint!("{}", e.render(&buffer, &name)),
        }
        buffer.clear();
    }
}
