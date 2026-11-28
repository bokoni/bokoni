//! The standard library: `Sys`, capabilities given by the host.

use bokoni::{Caps, Engine};
use std::cell::RefCell;
use std::rc::Rc;

/// Result (or rendered error) of `src`, with `caps`, in the interpreter, then with the
/// JIT (each function compiled from its first call): both must agree.
fn run(src: &str, caps: Caps) -> String {
    let mut out = Vec::new();
    for jit in [false, true] {
        let mut e = Engine::new();
        e.set_output(|_| {});
        e.allow(caps);
        e.set_args(vec!["a".into(), "b c".into()]);
        e.set_jit(jit);
        #[cfg(feature = "jit")]
        e.set_jit_eager(jit);
        out.push(match e.eval(src) {
            Ok(v) => e.inspect(&v),
            Err(err) => match err.exit_code() {
                Some(c) => format!("exit {c}"),
                None => err.render(src, "test"),
            },
        });
    }
    assert_eq!(out[0], out[1], "interpreter and JIT differ for:\n{src}");
    out.pop().unwrap()
}

#[test]
fn script_arguments_and_os() {
    assert_eq!(run("Sys.args()", Caps::NONE), r#"["a", "b c"]"#);
    assert_eq!(run("Sys.args().len()", Caps::NONE), "2");
    assert_eq!(run("Sys.os().len() > 0", Caps::NONE), "true");
}

#[test]
fn capabilities_are_given_by_the_host() {
    // Nothing by default: a clear error at the call.
    let r = run("Sys.env(\"HOME\")", Caps::NONE);
    assert!(
        r.contains("`Sys.env`: the host does not allow access to environment variables"),
        "{r}"
    );
    let r = run("Sys.cwd()", Caps::ENV);
    assert!(
        r.contains("does not allow access to files (`Caps::FS`)"),
        "{r}"
    );
    let r = run("Sys.read_line()", Caps::ENV | Caps::FS);
    assert!(r.contains("`Caps::STDIN`"), "{r}");
    // Caught by `rescue`, as other errors.
    assert_eq!(
        run(
            "begin\n  Sys.env(\"X\")\nrescue e\n  \"denied\"\nend",
            Caps::NONE
        ),
        "\"denied\""
    );
}

#[test]
fn environment_variables() {
    let src = "Sys.set_env(\"BK_STDLIB_T\", \"v1\")\n\
               let a = Sys.env(\"BK_STDLIB_T\")\n\
               let all = Sys.env()\n\
               Sys.set_env(\"BK_STDLIB_T\", nil)\n\
               [a, all[\"BK_STDLIB_T\"], Sys.env(\"BK_STDLIB_T\")]";
    assert_eq!(run(src, Caps::ENV), r#"["v1", "v1", nil]"#);
    let r = run("Sys.env(1)", Caps::ENV);
    assert!(
        r.contains("`Sys.env`: argument 1 must be a str, got int"),
        "{r}"
    );
    let r = run("Sys.set_env(\"A=B\", \"x\")", Caps::ENV);
    assert!(r.contains("invalid variable name"), "{r}");
    let r = run("Sys.env(\"A\", \"B\")", Caps::ENV);
    assert!(r.contains("expects at most 1 argument, got 2"), "{r}");
}

#[test]
fn exit_ends_the_script_through_rescue() {
    assert_eq!(run("Sys.exit(3)\n1", Caps::NONE), "exit 3");
    assert_eq!(run("Sys.exit()", Caps::NONE), "exit 0");
    // From a typed function, through `rescue` and `ensure`.
    let src = "def f(c: int): int\n  Sys.exit(c)\n  0\nend\n\
               def g(): int\n  begin\n    f(4)\n  rescue e\n    -1\n  end\nend\n\
               g()";
    assert_eq!(run(src, Caps::NONE), "exit 4");
    let r = run("Sys.exit(10000000000)", Caps::NONE);
    assert!(r.contains("exit code out of range"), "{r}");
}

#[test]
fn eprint_writes_to_the_error_output() {
    let (out, err) = (
        Rc::new(RefCell::new(String::new())),
        Rc::new(RefCell::new(String::new())),
    );
    let mut e = Engine::new();
    let o = out.clone();
    e.set_output(move |s| o.borrow_mut().push_str(s));
    let w = err.clone();
    e.set_error_output(move |s| w.borrow_mut().push_str(s));
    e.eval("print(\"out\", 1)\neprint(\"err\", 2)").unwrap();
    assert_eq!(&*out.borrow(), "out 1\n");
    assert_eq!(&*err.borrow(), "err 2\n");
}

#[test]
fn unknown_functions_and_arguments() {
    let r = run("Sys.nope()", Caps::ALL);
    assert!(r.contains("nope"), "{r}");
    let r = run("Sys.os(x: 1)", Caps::ALL);
    assert!(r.contains("unknown named argument `x`"), "{r}");
}

/// An empty directory of its own for a test, as a path a script can use.
fn temp(name: &str) -> String {
    let d = std::env::temp_dir().join(format!("bokoni-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d.to_string_lossy().replace('\\', "/")
}

#[test]
fn files_written_read_and_removed() {
    let d = temp("files");
    let src = format!(
        "let d = \"{d}\"\n\
         Fs.mkdir(\"#{{d}}/a/b\", parents: true)\n\
         Fs.mkdir(\"#{{d}}/a/b\", parents: true)\n\
         Fs.write(\"#{{d}}/a/x.txt\", \"one\\ntwo\\n\")\n\
         Fs.append(\"#{{d}}/a/x.txt\", \"three\")\n\
         let r = [Fs.read(\"#{{d}}/a/x.txt\"), Fs.lines(\"#{{d}}/a/x.txt\"), Fs.size(\"#{{d}}/a/x.txt\"),\n\
           Fs.exists(\"#{{d}}/a\"), Fs.is_dir(\"#{{d}}/a\"), Fs.is_file(\"#{{d}}/a\"), Fs.list(d)]\n\
         Fs.remove(\"#{{d}}/a\", recursive: true)\n\
         r.push(Fs.exists(\"#{{d}}/a\"))\n\
         r"
    );
    assert_eq!(
        run(&src, Caps::FS),
        r#"["one\ntwo\nthree", ["one", "two", "three"], 13, true, true, false, ["a"], false]"#
    );
}

#[test]
fn copy_move_and_glob() {
    let d = temp("glob");
    let src = format!(
        "let d = \"{d}\"\n\
         Fs.mkdir(\"#{{d}}/src/lib\", parents: true)\n\
         for f in [\"src/main.rs\", \"src/lib/a.rs\", \"src/lib/b.txt\", \"src/.h.rs\"]\n\
           Fs.write(\"#{{d}}/#{{f}}\", f)\n\
         end\n\
         let n = d.len() + 1\n\
         let rel = |xs| xs.map(|p| p.replace(d + \"/\", \"\"))\n\
         let g = [rel(Fs.glob(\"#{{d}}/src/**/*.rs\")), rel(Fs.glob(\"#{{d}}/src/*\")),\n\
           rel(Fs.glob(\"#{{d}}/src/lib/[a-b].?s\")), rel(Fs.glob(\"#{{d}}/src/.*\")),\n\
           rel(Fs.glob(\"#{{d}}/nothing/*\"))]\n\
         Fs.copy(\"#{{d}}/src\", \"#{{d}}/copy\", recursive: true)\n\
         Fs.mkdir(\"#{{d}}/dst\")\n\
         let to = Fs.move(\"#{{d}}/copy/main.rs\", \"#{{d}}/dst\")\n\
         g.push(rel([to]))\n\
         g.push(rel(Fs.glob(\"#{{d}}/copy/**\")))\n\
         Fs.remove(d, recursive: true)\n\
         g"
    );
    assert_eq!(
        run(&src, Caps::FS),
        r#"[["src/lib/a.rs", "src/main.rs"], ["src/lib", "src/main.rs"], ["src/lib/a.rs"], ["src/.h.rs"], [], ["dst/main.rs"], ["copy/lib", "copy/lib/a.rs", "copy/lib/b.txt"]]"#
    );
}

#[test]
fn file_errors_and_their_nil_variants() {
    let d = temp("errors");
    let r = run(&format!("Fs.read(\"{d}/none.txt\")"), Caps::FS);
    assert!(r.contains(&format!("`Fs.read`: {d}/none.txt: ")), "{r}");
    let r = run(
        &format!("Fs.mkdir(\"{d}/x\", parents: true)\nFs.copy(\"{d}/x\", \"{d}/y\")"),
        Caps::FS,
    );
    assert!(
        r.contains("a directory (`recursive: true` to copy it)"),
        "{r}"
    );
    assert_eq!(
        run(
            &format!(
                "[Fs.read?(\"{d}/none\"), Fs.lines?(\"{d}/none\"), Fs.size?(\"{d}/none\"), \
                 Fs.list?(\"{d}/none\"), Fs.remove?(\"{d}/none\")]"
            ),
            Caps::FS
        ),
        "[nil, nil, nil, nil, nil]"
    );
    // A wrong argument is still an error.
    let r = run("Fs.read?(42)", Caps::FS);
    assert!(r.contains("argument 1 must be a str, got int"), "{r}");
    let r = run("Fs.remove(\".\", force: true)", Caps::FS);
    assert!(r.contains("unknown named argument `force`"), "{r}");
    let r = run("Fs.exists(\".\")", Caps::ENV);
    assert!(r.contains("access to files (`Caps::FS`)"), "{r}");
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn paths_as_text() {
    let src = "[Path.join(\"src\", \"lib\", \"a.rs\"), Path.join(\"a\", \"/b\"), \
               Path.name(\"a/b.tar.gz\"), Path.stem(\"a/b.tar.gz\"), Path.ext(\"a/b.tar.gz\"), \
               Path.ext(\"Makefile\"), Path.parent(\"a/b/c\"), Path.parent(\"a\"), Path.parent(\"/\"), \
               Path.parts(\"/a/b\"), Path.normalize(\"a/./b/../c\"), Path.normalize(\"../x/..\"), \
               Path.is_abs(\"/a\"), Path.is_abs(\"a\")]";
    assert_eq!(
        run(src, Caps::NONE),
        r#"["src/lib/a.rs", "/b", "b.tar.gz", "b.tar", "gz", "", "a/b", ".", nil, ["/", "a", "b"], "a/c", "..", true, false]"#
    );
    let r = run("Path.abs(\"x\")", Caps::NONE);
    assert!(r.contains("`Caps::FS`"), "{r}");
    assert_eq!(
        run(
            "Path.abs(\"~/x\") == Path.join(Path.home(), \"x\")",
            Caps::ALL
        ),
        "true"
    );
}

/// What `src` prints (`print` and the output of commands run live) and its result.
#[cfg(unix)]
fn shell(src: &str) -> String {
    let out = Rc::new(RefCell::new(String::new()));
    let mut e = Engine::new();
    let o = out.clone();
    e.set_output(move |s| o.borrow_mut().push_str(s));
    e.set_error_output(|_| {});
    e.allow(Caps::ALL);
    let r = match e.eval(src) {
        Ok(v) => e.inspect(&v),
        Err(err) => err.render(src, "test"),
    };
    format!("{}{r}", out.borrow())
}

#[cfg(unix)]
#[test]
fn command_words_and_interpolation() {
    // Each value one argument, never split again nor globbed; a list one per element.
    assert_eq!(
        shell(
            "let x = \"a b *\"\nlet xs = [\"1\", 2, \"3 4\"]\n\
             $`printf '[%s]' #{x} #{xs} pre#{x}post`.out"
        ),
        r#""[a b *][1][2][3 4][prea b *post]""#
    );
    // Quotes, escapes, `~`.
    assert_eq!(
        shell(r#"$`printf '[%s]' 'a  b' "c \"d\" $e" f\ g "" ~/x '~'`.out"#),
        format!(
            "\"[a  b][c \\\"d\\\" $e][f g][][{}/x][~]\"",
            std::env::var("HOME").unwrap()
        )
    );
    let r = shell("$`echo $HOME`");
    assert!(
        r.contains("`$` in a command: interpolate with `#{…}`"),
        "{r}"
    );
    let r = shell("$`a && b`");
    assert!(
        r.contains("`&` in a command: run the commands one after the other"),
        "{r}"
    );
    let r = shell("$`echo 'open`");
    assert!(r.contains("unclosed quote"), "{r}");
    let r = shell("let l = [1]\n$`echo x#{l}`");
    assert!(r.contains("must be a word of its own"), "{r}");
    let r = shell("$`echo #{nil}`");
    assert!(r.contains("`nil` interpolated in a command"), "{r}");
}

#[cfg(unix)]
#[test]
fn command_results_and_failures() {
    assert_eq!(
        shell("let r = $`sh -c 'echo out; echo err >&2; exit 3'`?\n[r.out, r.err, r.code, r.ok]"),
        r#"["out", "err", 3, false]"#
    );
    assert_eq!(shell("$`true`?.ok"), "true");
    let r = shell("let r = $`sh -c 'echo bad >&2; exit 2'`");
    assert!(
        r.contains("`sh -c 'echo bad >&2; exit 2'` failed with code 2:\nbad"),
        "{r}"
    );
    let r = shell("let r = $`no-such-program-bk`");
    assert!(r.contains("no-such-program-bk: command not found"), "{r}");
    assert_eq!(shell("$`no-such-program-bk`?.code"), "127");
    // Caught by `rescue`.
    assert_eq!(
        shell("begin\n  let r = $`false`\nrescue e\n  e.message\nend"),
        r#""`false` failed with code 1""#
    );
}

#[cfg(unix)]
#[test]
fn command_alone_on_its_line_shows_its_output() {
    assert_eq!(
        shell("$`echo one`\n$`printf 'two\\nthree\\n'`\n1"),
        "one\ntwo\nthree\n1"
    );
    // Captured otherwise.
    assert_eq!(shell("let r = $`echo one`\nr.out"), "\"one\"");
    // A failure is still an error, unless `?`.
    let r = shell("$`sh -c 'exit 4'`\n1");
    assert!(r.contains("failed with code 4"), "{r}");
    assert_eq!(shell("$`sh -c 'exit 4'`?\n1"), "1");
}

#[cfg(unix)]
#[test]
fn pipes_redirections_and_globs() {
    let d = temp("proc");
    let src = format!(
        "let d = \"{d}\"\n\
         Fs.write(\"#{{d}}/b.txt\", \"b\\na\\nc\\n\")\n\
         Fs.write(\"#{{d}}/a.txt\", \"x\")\n\
         Fs.write(\"#{{d}}/s*.txt\", \"star\")\n\
         let r = [$`sort #{{d}}/b.txt | head -n 2 | tr '\\n' ,`.out, $`sort < #{{d}}/b.txt`.out]\n\
         let r2 = $`echo one > #{{d}}/o.txt`\n\
         let r3 = $`echo two >> #{{d}}/o.txt`\n\
         r.push(Fs.read(\"#{{d}}/o.txt\"))\n\
         r.push($`sh -c 'echo e >&2' 2>&1`.out)\n\
         let r4 = $`sh -c 'echo e2 >&2' 2> #{{d}}/e.txt`\n\
         r.push(Fs.read(\"#{{d}}/e.txt\"))\n\
         r.push($`ls #{{d}}/*.txt`.out.split(\"\\n\").len())\n\
         Fs.write(\"#{{d}}/sz.txt\", \"z\")\n\
         let w = d + \"/s*\"\n\
         r.push($`cat #{{w}}.txt`.out)\n\
         Fs.remove(d, recursive: true)\n\
         r"
    );
    assert_eq!(
        shell(&src),
        r#"["a,b,", "a\nb\nc", "one\ntwo\n", "e", "e2\n", 5, "star"]"#
    );
    let r = shell(&format!("$`ls {d}-none/*.zz`"));
    assert!(r.contains("no file matches"), "{r}");
}

#[cfg(unix)]
#[test]
fn proc_run_sh_and_which() {
    assert_eq!(
        shell(
            "[Proc.run([\"printf\", \"[%s]\", \"a b\", 1]).out, Proc.run([\"cat\"], input: \"fed\").out, \
             Proc.run([\"sh\", \"-c\", \"echo $BK_V\"], env: {BK_V: \"v\"}).out, \
             Proc.run([\"pwd\"], cwd: \"/\").out, Proc.sh(\"echo a && echo b\").out, \
             Proc.sh?(\"exit 5\").code, Proc.which(\"sh\") != nil, Proc.which(\"no-such-bk\")]"
        ),
        r#"["[a b][1]", "fed", "v", "/", "a\nb", 5, true, nil]"#
    );
    assert_eq!(
        shell("Proc.run([\"echo\", \"hi\"], live: true)\n1"),
        "hi\n1"
    );
    let r = shell("Proc.run(\"ls -la\")");
    assert!(r.contains("a list (`[\"git\", \"status\"]`)"), "{r}");
    // Not allowed: an error before anything runs.
    let r = run("let r = $`echo hi`", Caps::FS | Caps::ENV);
    assert!(
        r.contains("the host does not allow running programs (`Caps::PROC`)"),
        "{r}"
    );
}
