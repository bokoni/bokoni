//! The standard library: `Sys`, capabilities given by the host.

use mentue::{Caps, Engine};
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
        r.contains("`Sys.env`: the host does not allow access to the environment"),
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
    let d = std::env::temp_dir().join(format!("mentue-{}-{name}", std::process::id()));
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

#[test]
fn string_methods() {
    assert_eq!(
        run(
            "[\" a\\nb \\r\\n\".lines(), \"x  y\\tz\".words(), \"7\".pad_left(3, \"0\"), \
             \"ab\".pad_right(4) + \"|\", \"abc\".pad_left(2), \"ab\".repeat(3), \"\".repeat(0), \
             \"héllo\".index_of(\"l\"), \"a\".index_of(\"z\"), \"héllo\".slice(1, 3), \
             \"héllo\".slice(-2), \"ab\".slice(5), \"  x \".trim_start(), \"  x \".trim_end() + \"|\", \
             \"abab\".count(\"ab\"), \"v1.2\".remove_prefix(\"v\"), \"a.rs\".remove_suffix(\".rs\"), \
             \"a\".remove_prefix(\"z\")]",
            Caps::NONE
        ),
        r#"[[" a", "b "], ["x", "y", "z"], "007", "ab  |", "abc", "ababab", "", 2, nil, "éll", "lo", "", "x ", "  x|", 2, "1.2", "a", "a"]"#
    );
    // Typed by the static checks.
    assert_eq!(
        run(
            "def f(s: str): int? = s.index_of(\"x\")\nf(\"ax\")",
            Caps::NONE
        ),
        "1"
    );
    let r = run("\"a\".pad_left(3, 0)", Caps::NONE);
    assert!(r.contains("expected type `str`, got `int`"), "{r}");
    let r = run("\"a\".pad_left(3, \"ab\")", Caps::NONE);
    assert!(r.contains("the fill must be one character"), "{r}");
    let r = run("\"a\".repeat(-1)", Caps::NONE);
    assert!(r.contains("negative count"), "{r}");
}

#[test]
fn regular_expressions() {
    assert_eq!(
        run(
            "[Re.test(\"^v\\\\d+\", \"v12\"), Re.test(\"^v\\\\d+\", \"x\"), Re.find(\"\\\\d+\", \"ab 42 7\"), \
             Re.find(\"\\\\d\", \"ab\"), Re.find_all(\"\\\\d+\", \"ab 42 7\"), \
             Re.captures(\"(\\\\w+)@(\\\\w+)(x)?\", \"me@host\"), Re.captures(\"(a)\", \"b\"), \
             Re.captures_all(\"(\\\\d)(\\\\w)\", \"1a 2b\"), \
             Re.replace(\"(\\\\w+)=(\\\\w+)\", \"a=1 b=2\", \"$2:$1\"), \
             Re.replace(\"\\\\d+\", \"a1b22\", |m| \"<\" + m[0] + \">\"), \
             Re.split(\",\\\\s*\", \"a, b,c\"), Re.escape(\"a.b*\")]",
            Caps::NONE
        ),
        r#"[true, false, "42", nil, ["42", "7"], ["me@host", "me", "host", nil], nil, [["1a", "1", "a"], ["2b", "2", "b"]], "1:a 2:b", "a<1>b<22>", ["a", "b", "c"], "a\\.b\\*"]"#
    );
    let r = run("Re.test(\"(\", \"x\")", Caps::NONE);
    assert!(r.contains("`Re.test`: invalid pattern"), "{r}");
    let r = run("Re.replace(\"a\", \"a\", |m| 1)", Caps::NONE);
    assert!(r.contains("the function must return a str, got int"), "{r}");
}

#[test]
fn json_read_and_written() {
    assert_eq!(
        run(
            "let v = Json.parse(\"{\\\"a\\\": [1, 2.5, \\\"x\\\\u00e9\\\\n\\\", true, null], \\\"b\\\": {\\\"c\\\": -3e2}}\")\n\
             [v[\"a\"], v[\"b\"][\"c\"], Json.write(v), Json.parse?(\"{oops\"), Json.parse(\"  7 \")]",
            Caps::NONE
        ),
        r#"[[1, 2.5, "xé\n", true, nil], -300.0, "{\"a\":[1,2.5,\"xé\\n\",true,null],\"b\":{\"c\":-300.0}}", nil, 7]"#
    );
    let src = "type P\n  x: int = 0\n  y = \"a\"\nend\nenum Color\n  Red\n  Green\nend\n\
               enum Code: int\n  Ok = 200\nend\n\
               Json.write({p: P(x: 2), c: Color::Green, k: Code::Ok, t: (1, \"z\"), h: {\"k\" => [1, []]}}, pretty: true)";
    assert_eq!(
        run(src, Caps::NONE),
        "\"{\\n  \\\"p\\\": {\\n    \\\"x\\\": 2,\\n    \\\"y\\\": \\\"a\\\"\\n  },\\n  \\\"c\\\": \\\"Green\\\",\\n  \\\"k\\\": 200,\\n  \\\"t\\\": [\\n    1,\\n    \\\"z\\\"\\n  ],\\n  \\\"h\\\": {\\n    \\\"k\\\": [\\n      1,\\n      []\\n    ]\\n  }\\n}\""
    );
    let r = run("Json.parse(\"[1, 2,]\")", Caps::NONE);
    assert!(
        r.contains("`Json.parse`: invalid value at line 1, column 7"),
        "{r}"
    );
    let r = run("let l: [any] = [1]\nl.push(l)\nJson.write(l)", Caps::NONE);
    assert!(r.contains("a structure that contains itself"), "{r}");
    let r = run("Json.write(|x| x)", Caps::NONE);
    assert!(r.contains("cannot be written as JSON"), "{r}");
    let deep = format!("Json.parse(\"{}\")", "[".repeat(100_000));
    assert!(run(&deep, Caps::NONE).contains("nested too deeply"));
}

#[test]
fn time_and_math() {
    assert_eq!(
        run(
            "[Time.format(0), Time.format(951782400.25, \"%F %T.%f %a %b %j %u %s %%\"), \
             Time.format(-1), Time.parts(1709210096), Time.now() > 1.7e9]",
            Caps::NONE
        ),
        r#"["1970-01-01 00:00:00", "2000-02-29 00:00:00.250 Tue Feb 060 2 951782400 %", "1969-12-31 23:59:59", {year: 2024, month: 2, day: 29, hour: 12, minute: 34, second: 56, weekday: 4, offset: 0, zone: "UTC"}, true]"#
    );
    let r = run("Time.format(0, \"%Q\")", Caps::NONE);
    assert!(r.contains("unknown format `%Q`"), "{r}");
    assert_eq!(
        run(
            "[Math::PI, Math.pow(2, 10), Math.pow(2, -1), Math.pow(2, 0.5), Math.sin(0), \
             Math.ln(Math::E), Math.atan2(1, 1) * 4, Math.hypot(3, 4), Math.sqrt(16)]",
            Caps::NONE
        ),
        "[3.141592653589793, 1024, 0.5, 1.4142135623730951, 0.0, 1.0, 3.141592653589793, 5.0, 4.0]"
    );
    assert_eq!(
        run(
            "Math.seed(1)\nlet a = [Math.random_int(1, 6), Math.random()]\n\
             Math.seed(1)\nlet b = [Math.random_int(1, 6), Math.random()]\n\
             [a == b, (0...2000).map(|_| Math.random_int(-1, 1)).all(|x| x >= -1 and x <= 1), \
             (0...2000).map(|_| Math.random()).all(|x| x >= 0.0 and x < 1.0)]",
            Caps::NONE
        ),
        "[true, true, true]"
    );
    let r = run("Math.random_int(3, 1)", Caps::NONE);
    assert!(r.contains("empty range 3..1"), "{r}");
}

#[test]
fn list_sort_by_uniq_group_by() {
    assert_eq!(
        run(
            "let files = [(\"b.rs\", 30), (\"a.rs\", 10), (\"c.rs\", 20)]\n\
             [files.sort_by(|f| f.1).map(|f| f.0), files.sort_by(|f| -f.1).map(|f| f.0), \
             files.sort().map(|f| f.0), [3, 1, 3, 2, 1].uniq(), [[1], [1], [2]].uniq(), \
             [\"ant\", \"bee\", \"ape\"].group_by(|w| w.slice(0, 1)), [true, false].sort(), \
             [[2, 1], [1, 5], [1]].sort(), [1, 2, 3, 4].group_by(|x| x % 2 == 0)]",
            Caps::NONE
        ),
        r#"[["a.rs", "c.rs", "b.rs"], ["b.rs", "c.rs", "a.rs"], ["a.rs", "b.rs", "c.rs"], [3, 1, 2], [[1], [2]], {"a" => ["ant", "ape"], "b" => ["bee"]}, [false, true], [[1], [1, 5], [2, 1]], {false => [1, 3], true => [2, 4]}]"#
    );
    // Stable: equal keys keep their order.
    assert_eq!(
        run(
            "[\"bb\", \"a\", \"cc\", \"d\"].sort_by(|w| w.len())",
            Caps::NONE
        ),
        r#"["a", "d", "bb", "cc"]"#
    );
    // Typed by the static checks.
    assert_eq!(
        run(
            "def f(xs: [str]): {str => [str]} = xs.group_by(|w| w.slice(0, 1))\nf([\"ab\", \"b\"])",
            Caps::NONE
        ),
        r#"{"a" => ["ab"], "b" => ["b"]}"#
    );
    let r = run("[1, \"a\"].sort_by(|x| x)", Caps::NONE);
    assert!(r.contains("`sort_by` cannot compare"), "{r}");
    let r = run("[1].group_by(|x| [x])", Caps::NONE);
    assert!(r.contains("a hash key must be"), "{r}");
}

#[test]
fn time_zones() {
    // Fixed offsets and UTC: no capability needed.
    assert_eq!(
        run(
            "let t = Time.make(2026, 7, 1, 14, 30, 15.5, tz: \"+05:30\")\n\
             [t, Time.format(t, \"%F %T.%f %z\", tz: \"+05:30\"), Time.format(t, \"%T %Z %z\"), \
             Time.make(2024, 2, 29)]",
            Caps::NONE
        ),
        r#"[1782896415.5, "2026-07-01 14:30:15.500 +0530", "09:00:15 UTC +0000", 1709164800.0]"#
    );
    let r = run("Time.format(0, tz: \"Europe/Zurich\")", Caps::NONE);
    assert!(
        r.contains("the host does not allow access to the system's time zones"),
        "{r}"
    );
    let r = run("Time.make(2026, 2, 30)", Caps::NONE);
    assert!(r.contains("invalid day 30 for 2026-02"), "{r}");
    let r = run("Time.format(0, tz: \"Nowhere/City\")", Caps::ENV);
    assert!(r.contains("unknown time zone `Nowhere/City`"), "{r}");
    let r = run("Time.format(0, tz: \"../../etc/passwd\")", Caps::ENV);
    assert!(r.contains("unknown time zone"), "{r}");
    // The system's database (where there is one).
    if !std::path::Path::new("/usr/share/zoneinfo/Europe/Zurich").exists() {
        return;
    }
    assert_eq!(
        run(
            "let t = Time.make(2026, 7, 1, 14, 0, 0, tz: \"Europe/Zurich\")\n\
             let w = Time.make(2026, 1, 15, 9, tz: \"Europe/Zurich\")\n\
             [Time.format(t, \"%F %T %z %Z\", tz: \"Europe/Zurich\"), \
             Time.format(t, \"%T %Z\", tz: \"America/New_York\"), \
             Time.format(t, \"%F %T %Z\", tz: \"Australia/Sydney\"), \
             Time.format(w, \"%T %Z\", tz: \"Europe/Zurich\"), \
             Time.parts(t, tz: \"Europe/Zurich\").offset, \
             Time.format(Time.make(2026, 3, 29, 2, 30, tz: \"Europe/Zurich\"), \"%T %Z\", tz: \"Europe/Zurich\"), \
             Time.format(Time.make(2026, 10, 25, 2, 30, tz: \"Europe/Zurich\"), \"%T %Z\", tz: \"Europe/Zurich\")]",
            Caps::ENV
        ),
        r#"["2026-07-01 14:00:00 +0200 CEST", "08:00:00 EDT", "2026-07-01 22:00:00 AEST", "09:00:00 CET", 7200, "03:30:00 CEST", "02:30:00 CEST"]"#
    );
}

#[cfg(unix)]
#[test]
fn commands_in_the_background() {
    let r = shell(
        "let t0 = Time.now()\n\
         let a = $`sh -c 'sleep 0.3; echo A' &`\n\
         let b = Proc.spawn([\"sh\", \"-c\", \"sleep 0.3; echo B; exit 3\"])\n\
         let r = [a.pid > 0, a.cmd, Proc.running(a)]\n\
         let ra = Proc.wait(a)\n\
         let rb = Proc.wait?(b)\n\
         r.push(ra.out)\n\
         r.push(rb.code)\n\
         r.push(Proc.running(a))\n\
         r.push(Time.now() - t0 < 0.55)\n\
         r.push(Proc.wait(a).out)\n\
         let c = Proc.spawn([\"sleep\", \"10\"])\n\
         Proc.kill(c)\n\
         r.push(Proc.wait?(c).code)\n\
         r.push((1..3).map(|i| $`echo #{i} &`).map(|j| Proc.wait(j).out))\n\
         r",
    );
    assert_eq!(
        r,
        r#"[true, "sh -c 'sleep 0.3; echo A'", true, "A", 3, false, true, "A", 137, ["1", "2", "3"]]"#
    );
    let r = shell("let b = Proc.spawn([\"false\"])\nProc.wait(b)");
    assert!(r.contains("`false` failed with code 1"), "{r}");
    let r = shell("Proc.wait({id: 99})");
    assert!(r.contains("no job 99"), "{r}");
    let r = shell("Proc.wait(1)");
    assert!(r.contains("expects a job"), "{r}");
    let r = shell("$`a & b`");
    assert!(r.contains("`&` in a command"), "{r}");
    let r = shell("let j = $`no-such-program-bk &`");
    assert!(r.contains("no-such-program-bk: command not found"), "{r}");
}

/// The output, error output and result (or exit code) of `src`.
fn streams(src: &str, caps: Caps) -> (String, String, String) {
    let (out, err) = (
        Rc::new(RefCell::new(String::new())),
        Rc::new(RefCell::new(String::new())),
    );
    let mut e = Engine::new();
    let o = out.clone();
    e.set_output(move |s| o.borrow_mut().push_str(s));
    let w = err.clone();
    e.set_error_output(move |s| w.borrow_mut().push_str(s));
    e.allow(caps);
    let r = match e.eval(src) {
        Ok(v) => e.inspect(&v),
        Err(err) => match err.exit_code() {
            Some(c) => format!("exit {c}"),
            None => err.render(src, "test"),
        },
    };
    let (o, w) = (out.borrow().clone(), err.borrow().clone());
    (o, w, r)
}

const DECL: &str = r#"let decl = [
  Cli.flag("force", short: "f", help: "Overwrite what exists"),
  Cli.option("port", short: "p", default: 8080, help: "Port"),
  Cli.option("tag", short: "t", many: true),
  Cli.option("env", choices: ["dev", "prod"], default: "dev"),
  Cli.flag("dry-run"),
]
let args = [Cli.arg("target"), Cli.arg("files", many: true, optional: true)]
"#;

fn cli(argv: &str) -> String {
    run(
        &format!(
            "{DECL}Cli.parse(name: \"deploy\", about: \"Deploys.\", options: decl, args: args, argv: {argv})"
        ),
        Caps::NONE,
    )
}

#[test]
fn command_line_options() {
    assert_eq!(
        cli(r#"["prod"]"#),
        r#"{force: false, port: 8080, tag: [], env: "dev", dry_run: false, target: "prod", files: []}"#
    );
    assert_eq!(
        cli(
            r#"["-fp9000", "prod", "a", "--tag=x", "-t", "y", "--dry-run", "--env", "prod", "--", "-b"]"#
        ),
        r#"{force: true, port: 9000, tag: ["x", "y"], env: "prod", dry_run: true, target: "prod", files: ["a", "-b"]}"#
    );
    // The script's own arguments by default.
    assert_eq!(
        run(
            &format!("{DECL}let o = Cli.parse(options: decl, args: args)\n[o.target, o.files]"),
            Caps::NONE
        ),
        r#"["a", ["b c"]]"#
    );
}

#[test]
fn command_line_sub_commands_and_environment() {
    let src = |argv: &str| {
        format!(
            r#"Cli.parse(name: "tool", options: [Cli.flag("verbose", short: "v")], commands: [
  Cli.command("build", options: [Cli.option("jobs", short: "j", default: 4, env: "MENTUE_TEST_JOBS")],
              args: [Cli.arg("target", default: "all")]),
  Cli.command("push", options: [Cli.option("token", required: true)]),
], argv: {argv})"#
        )
    };
    assert_eq!(
        run(&src(r#"["build", "-vj8", "web"]"#), Caps::NONE),
        r#"{command: "build", verbose: true, jobs: 8, target: "web"}"#
    );
    // SAFETY: the only test that reads this variable.
    unsafe { std::env::set_var("MENTUE_TEST_JOBS", "2") };
    assert_eq!(
        run(&src(r#"["build"]"#), Caps::ENV),
        r#"{command: "build", verbose: false, jobs: 2, target: "all"}"#
    );
    // Without `Caps::ENV`, not read.
    assert_eq!(
        run(&src(r#"["build"]"#), Caps::NONE),
        r#"{command: "build", verbose: false, jobs: 4, target: "all"}"#
    );
    for (argv, msg, usage) in [
        ("[]", "missing <command>", "Usage: tool [options] <command>"),
        (
            r#"["ship"]"#,
            "unknown command 'ship'",
            "Usage: tool [options] <command>",
        ),
        (
            r#"["push"]"#,
            "missing --token",
            "Usage: tool push [options]",
        ),
    ] {
        let (out, err, r) = streams(&src(argv), Caps::NONE);
        assert_eq!((out.as_str(), r.as_str()), ("", "exit 2"), "{argv}");
        assert!(err.starts_with(&format!("tool: {msg}\n{usage}\n")), "{err}");
    }
    let (out, _, r) = streams(&src(r#"["build", "-h"]"#), Caps::NONE);
    assert_eq!(r, "exit 0");
    assert!(
        out.starts_with("Usage: tool build [options] [<target>]\n"),
        "{out}"
    );
    assert!(
        out.contains("-j, --jobs <jobs>  (default: 4; env: MENTUE_TEST_JOBS)"),
        "{out}"
    );
}

#[test]
fn command_line_help_and_errors() {
    let (out, err, r) = streams(
        &format!(
            "{DECL}Cli.parse(name: \"deploy\", about: \"Deploys.\", options: decl, args: args, argv: [\"-h\"])"
        ),
        Caps::NONE,
    );
    assert_eq!(r, "exit 0");
    assert_eq!(err, "");
    assert_eq!(
        out,
        "Deploys.

Usage: deploy [options] <target> [<files>...]

Arguments:
  <target>
  <files>

Options:
  -f, --force         Overwrite what exists
  -p, --port <port>   Port (default: 8080)
  -t, --tag <tag>...
      --env <env>     (one of: dev, prod; default: \"dev\")
      --dry-run
  -h, --help          Show this help
"
    );
    for (argv, msg) in [
        ("[]", "missing <target>"),
        (
            r#"["x", "--port", "abc"]"#,
            "--port expects an integer, got 'abc'",
        ),
        (r#"["x", "-z"]"#, "unknown option -z"),
        (r#"["x", "--port"]"#, "--port expects a value"),
        (r#"["x", "--force=1"]"#, "--force takes no value"),
        (
            r#"["x", "--env", "test"]"#,
            "--env must be one of dev, prod, got 'test'",
        ),
    ] {
        let (out, err, r) = streams(
            &format!("{DECL}Cli.parse(name: \"deploy\", options: decl, args: args, argv: {argv})"),
            Caps::NONE,
        );
        assert_eq!(r, "exit 2", "{argv}");
        assert_eq!(out, "");
        assert!(
            err.starts_with(&format!("deploy: {msg}\nUsage: deploy [options] <target>")),
            "{err}"
        );
    }
    // Declarations checked.
    for (src, msg) in [
        (
            r#"Cli.parse(options: [Cli.flag("a"), Cli.option("a")], argv: [])"#,
            "`a` is declared twice",
        ),
        (
            r#"Cli.parse(options: ["x"], argv: [])"#,
            "holds `Cli.flag(…)` and `Cli.option(…)`, got a str",
        ),
        (
            r#"Cli.option("n", default: [1])"#,
            "must be an int, a float or a str",
        ),
        (
            r#"Cli.option("n", kind: "int", default: "x")"#,
            "`default:` is not an int",
        ),
        (r#"Cli.flag("x", short: "h")"#, "`-h` is the help"),
        (r#"Cli.flag("--x")"#, "invalid name"),
        (
            r#"Cli.parse(args: [Cli.arg("a", many: true), Cli.arg("b")], argv: [])"#,
            "must be the last argument",
        ),
    ] {
        let r = run(src, Caps::NONE);
        assert!(r.contains(msg), "{src}: {r}");
    }
}

#[test]
fn terminal_styles() {
    // Not a terminal here: the text as is, until colors are asked for.
    assert_eq!(
        run(r#"Term.red("a") + Term.bold("b")"#, Caps::NONE),
        "\"ab\""
    );
    assert_eq!(
        run(
            r#"Term.set_color(true)
let s = Term.red("a")
[s.len(), Term.strip(s), Term.color()]"#,
            Caps::NONE
        ),
        r#"[10, "a", true]"#
    );
    assert_eq!(run("Term.is_tty()", Caps::NONE), "false");
    assert_eq!(run("Term.width() > 0", Caps::NONE), "true");
    let r = run(r#"Term.ask("x")"#, Caps::NONE);
    assert!(r.contains("`Caps::STDIN`"), "{r}");
}

#[test]
fn csv_both_ways() {
    assert_eq!(
        run(
            r#"Csv.parse("name,age\nann,3\n\"b, \"\"c\"\"\",4\r\n\nlast\n")"#,
            Caps::NONE
        ),
        r#"[{"name" => "ann", "age" => "3"}, {"name" => "b, \"c\"", "age" => "4"}, {"name" => "last", "age" => nil}]"#
    );
    assert_eq!(
        run(
            r#"Csv.parse("a;b\n1;2", sep: ";", header: false)"#,
            Caps::NONE
        ),
        r#"[["a", "b"], ["1", "2"]]"#
    );
    assert_eq!(
        run(
            r#"Csv.write([{a: 1, b: "x,y"}, {a: 2.5, b: nil}])"#,
            Caps::NONE
        ),
        r#""a,b\n1,\"x,y\"\n2.5,\n""#
    );
    assert_eq!(
        run(
            r#"Csv.write([["a", "say \"hi\""], [true, 3]], sep: "\t")"#,
            Caps::NONE
        ),
        r#""a\t\"say \"\"hi\"\"\"\ntrue\t3\n""#
    );
    let text = r#"let rows = [{"k" => "a\nb", "v" => "1"}]
Csv.parse(Csv.write(rows)) == rows"#;
    assert_eq!(run(text, Caps::NONE), "true");
    let r = run(r#"Csv.parse("a\n1,2")"#, Caps::NONE);
    assert!(r.contains("line 2: 2 fields, the header has 1"), "{r}");
}

#[test]
fn encodings_digests_and_ids() {
    assert_eq!(
        run(
            r#"[Base64.encode("héllo"), Base64.decode("aMOpbGxv"), Base64.encode("\u{fb}\u{ff}", url: true)]"#,
            Caps::NONE
        ),
        r#"["aMOpbGxv", "héllo", "w7vDvw"]"#
    );
    assert_eq!(
        run(r#"[Hex.encode("hi"), Hex.decode("6869")]"#, Caps::NONE),
        r#"["6869", "hi"]"#
    );
    let r = run(r#"Hex.decode("ff")"#, Caps::NONE);
    assert!(r.contains("not UTF-8"), "{r}");
    assert_eq!(
        run(
            r#"[Digest.sha256("abc"), Digest.sha1("abc"), Digest.md5("abc")]"#,
            Caps::NONE
        ),
        r#"["ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad", "a9993e364706816aba3e25717850c26c9cd0d89d", "900150983cd24fb0d6963f7d28e17f72"]"#
    );
    assert_eq!(
        run(
            r#"let ids = [Uuid.v4(), Uuid.v4()]
[ids[0].len(), ids[0][14], ids[0] != ids[1], Uuid.v7()[14]]"#,
            Caps::NONE
        ),
        r#"[36, "4", true, "7"]"#
    );
}

#[test]
fn more_files() {
    let d = temp("more");
    let src = format!(
        r##"let d = "{d}"
Fs.mkdir("#{{d}}/a/b", parents: true)
Fs.write("#{{d}}/a/b/f.txt", "x")
Fs.write("#{{d}}/.hidden", "")
Fs.write("#{{d}}/top", "old")
Fs.write("#{{d}}/top", "new", atomic: true)
let s = Fs.stat("#{{d}}/top")
let t = Fs.temp(".txt")
let td = Fs.temp(dir: true)
[Fs.walk(d).map(|p| p.remove_prefix(d)), Fs.walk(d, hidden: true).len(), Fs.read("#{{d}}/top"),
 s.kind, s.size, Fs.stat("#{{d}}/a").kind, Fs.stat?("#{{d}}/none"), Fs.list(d).len(),
 t.ends_with(".txt"), Fs.is_file(t), Fs.is_dir(td), Digest.file("#{{d}}/a/b/f.txt", "md5")]"##
    );
    assert_eq!(
        run(&src, Caps::FS),
        r#"[["/a", "/a/b", "/a/b/f.txt", "/top"], 5, "new", "file", 3, "dir", nil, 2, true, true, true, "9dd4e461268c8034f5c8564e155c67a6"]"#
    );
    // The temporary files are gone with the engine.
    let leftover = std::fs::read_dir(std::env::temp_dir())
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().starts_with("mentue-"))
        .filter(|e| e.file_name().to_string_lossy().ends_with(".txt"))
        .count();
    assert_eq!(leftover, 0);
}

#[cfg(unix)]
#[test]
fn permissions_and_links() {
    let d = temp("links");
    let src = format!(
        r##"let d = "{d}"
Fs.write("#{{d}}/run.sh", "")
Fs.chmod("#{{d}}/run.sh", "644")
Fs.chmod("#{{d}}/run.sh", "u+x,g+x")
let m = Fs.stat("#{{d}}/run.sh").mode
Fs.remove?("#{{d}}/link")
Fs.symlink("run.sh", "#{{d}}/link")
[m, Fs.is_link("#{{d}}/link"), Fs.read_link("#{{d}}/link"), Fs.stat("#{{d}}/link").kind]"##
    );
    assert_eq!(run(&src, Caps::FS), r#"["754", true, "run.sh", "link"]"#);
    let r = run(&format!(r#"Fs.chmod("{d}/run.sh", "q+x")"#), Caps::FS);
    assert!(r.contains("invalid mode"), "{r}");
}

#[test]
fn dates_read_from_text() {
    let t = |s: &str| run(s, Caps::NONE);
    assert_eq!(
        t(r#"Time.parse("2026-03-29T14:30:05.25+02:00")"#),
        "1774787405.25"
    );
    assert_eq!(t(r#"Time.parse("2026-03-29")"#), "1774742400.0");
    assert_eq!(t(r#"Time.parse("2026-03-29 14:30Z")"#), "1774794600.0");
    assert_eq!(
        t(r#"Time.parse("29/03/2026 14:30", "%d/%m/%Y %H:%M", tz: "+02:00")"#),
        "1774787400.0"
    );
    assert_eq!(t(r#"Time.parse("Mar 5 2026", "%b %d %Y")"#), "1772668800.0");
    assert_eq!(t(r#"Time.parse("2026-060", "%Y-%j")"#), "1772323200.0");
    assert_eq!(t(r#"Time.parse("@1700000000", "@%s")"#), "1700000000.0");
    // Back and forth with `Time.format`.
    assert_eq!(
        t(r#"let x = 1774787405.0
Time.parse(Time.format(x, "%a %d %b %Y %T %z"), "%a %d %b %Y %T %z") == x"#),
        "true"
    );
    assert_eq!(
        t(r#"[Time.parse?("nope"), Time.parse?("2026-02-30")]"#),
        "[nil, nil]"
    );
    let r = t(r#"Time.parse("2026-02-30")"#);
    assert!(r.contains("invalid day 30 for 2026-02"), "{r}");
    let r = t(r#"Time.parse("2026-03-29x")"#);
    assert!(r.contains("expected `T`"), "{r}");
}
