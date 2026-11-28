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
