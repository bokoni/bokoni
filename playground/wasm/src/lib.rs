//! Mentue in the browser (interpreter only: native code cannot be generated inside
//! WebAssembly).
//!
//! A minimal interface for JavaScript, without `wasm-bindgen`: the source is written
//! (UTF-8) into memory obtained with `alloc`, `run` or `check` is called, and the answer,
//! a JSON object, is read at `result_ptr()` for `result_len()` bytes. What the script
//! prints goes to the imported `env.bk_output` as it happens.
//!
//! Typed functions are compiled to WebAssembly (`mentue::wasm_jit`): the imported
//! `env.bk_compile` instantiates each module and appends its functions to this module's
//! table.
//!
//! ```json
//! {"value": "[1, 2]" | null,
//!  "diagnostics": [{"severity": "error", "kind": "type", "message": "…",
//!                   "rendered": "…", "line": 1, "col": 5, "endLine": 1, "endCol": 9}]}
//! ```
//! Columns count UTF-16 units (as JavaScript strings do), from 1.

use mentue::{Engine, Error, ErrorKind};
use std::cell::{Cell, RefCell};
use std::fmt::Write;

#[link(wasm_import_module = "env")]
unsafe extern "C" {
    /// Text printed by the script (UTF-8).
    fn bk_output(ptr: *const u8, len: usize);
    /// Instantiates the module (`len` bytes at `ptr`) against this module's memory and
    /// table, appends its exports `f0`, `f1`… to the table; the index of `f0`, or -1.
    fn bk_compile(ptr: *const u8, len: usize) -> i32;
}

thread_local! {
    static RESULT: RefCell<String> = const { RefCell::new(String::new()) };
    static JIT: Cell<u32> = const { Cell::new(1) };
    /// Calls of a function before it is compiled (`Engine::set_jit_threshold`).
    static JIT_THRESHOLD: Cell<u32> = const { Cell::new(0) };
    /// The engine of `run_again`, kept from one call to the next.
    static KEPT: RefCell<Option<Engine>> = const { RefCell::new(None) };
}

/// Name of the script in messages.
const FILE: &str = "main.mtu";

/// Calls of the script into each other at most: deeper, an error rather than a crash.
/// Each one takes room on the browser's native stack (wasm frames), which cannot grow and
/// is small in a Chrome worker (about 1 MB): measured there, about 680 nested calls fit
/// (fewer through `map` and other built-ins).
const MAX_CALL_DEPTH: usize = 400;

/// `len` bytes for JavaScript to write into.
#[unsafe(no_mangle)]
pub extern "C" fn alloc(len: usize) -> *mut u8 {
    let mut v = Vec::<u8>::with_capacity(len);
    let p = v.as_mut_ptr();
    std::mem::forget(v);
    p
}

/// Frees memory obtained with `alloc(len)`.
///
/// # Safety
/// `ptr` comes from `alloc(len)` and is not used afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dealloc(ptr: *mut u8, len: usize) {
    // SAFETY: allocated by `alloc` with this capacity; no element to drop.
    drop(unsafe { Vec::from_raw_parts(ptr, 0, len) });
}

#[unsafe(no_mangle)]
pub extern "C" fn result_ptr() -> *const u8 {
    RESULT.with(|r| r.borrow().as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn result_len() -> usize {
    RESULT.with(|r| r.borrow().len())
}

/// Runs the script `len` bytes at `ptr` (in a new engine).
///
/// # Safety
/// `ptr` points to `len` bytes written by JavaScript.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn run(ptr: *const u8, len: usize) {
    // SAFETY: see above.
    let src = unsafe { source(ptr, len) };
    let mut e = engine();
    // SAFETY: the imported function only reads the `len` bytes during the call.
    e.set_output(|s| unsafe { bk_output(s.as_ptr(), s.len()) });
    eval(&mut e, src);
}

/// Runs the script in the engine of the previous call (its definitions kept), or a new
/// one: for tests of what a later script changes (a function redefined).
///
/// # Safety
/// `ptr` points to `len` bytes written by JavaScript.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn run_again(ptr: *const u8, len: usize) {
    // SAFETY: see above.
    let src = unsafe { source(ptr, len) };
    let mut e = KEPT.with(|k| k.borrow_mut().take()).unwrap_or_else(|| {
        let mut e = engine();
        // SAFETY: the imported function only reads the `len` bytes during the call.
        e.set_output(|s| unsafe { bk_output(s.as_ptr(), s.len()) });
        e
    });
    eval(&mut e, src);
    KEPT.with(|k| *k.borrow_mut() = Some(e));
}

fn eval(e: &mut Engine, src: &str) {
    let r = e.eval_named(src, FILE);
    let (value, mut errors) = match r {
        Ok(v) => (Some(e.inspect(&v)), Vec::new()),
        Err(errs) => (None, errs.0),
    };
    errors.extend(e.take_warnings());
    answer(src, value.as_deref(), &errors);
}

/// Static checks only (the script is compiled, not run): for the editor, as one types.
///
/// # Safety
/// `ptr` points to `len` bytes written by JavaScript.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn check(ptr: *const u8, len: usize) {
    // SAFETY: see above.
    let src = unsafe { source(ptr, len) };
    let mut e = engine();
    let mut errors = match e.check(src, FILE) {
        Ok(()) => Vec::new(),
        Err(errs) => errs.0,
    };
    errors.extend(e.take_warnings());
    answer(src, None, &errors);
}

/// # Safety
/// `ptr` points to `len` bytes.
unsafe fn source<'a>(ptr: *const u8, len: usize) -> &'a str {
    // SAFETY: see above.
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
    // JavaScript's `TextEncoder` writes valid UTF-8.
    std::str::from_utf8(bytes).unwrap_or("")
}

fn engine() -> Engine {
    mentue::wasm_jit::set_compiler(Some(compile));
    let mut e = Engine::new();
    e.set_max_call_depth(MAX_CALL_DEPTH);
    let jit = JIT.with(Cell::get);
    e.set_jit(jit != 0);
    e.set_jit_eager(jit >= 2);
    e.set_jit_threshold(JIT_THRESHOLD.with(Cell::get));
    mentue::wasm_jit::set_structured(jit != 3);
    e
}

fn compile(bytes: &[u8]) -> Option<u32> {
    // SAFETY: the imported function only reads the bytes during the call.
    let base = unsafe { bk_compile(bytes.as_ptr(), bytes.len()) };
    u32::try_from(base).ok()
}

/// Functions compiled to WebAssembly (1, the default), every one from its first call (2,
/// for tests; 3, also without structured control flow), or none (0), from the next
/// engine (`run_again` starts a new one).
#[unsafe(no_mangle)]
pub extern "C" fn set_jit(mode: u32) {
    JIT.with(|j| j.set(mode));
    KEPT.with(|k| k.borrow_mut().take());
}

/// Calls of a function before it is compiled (0: the default, typed code on the first
/// call), from the next engine; a function with a loop is compiled on its first call.
#[unsafe(no_mangle)]
pub extern "C" fn set_jit_threshold(calls: u32) {
    JIT_THRESHOLD.with(|j| j.set(calls));
    KEPT.with(|k| k.borrow_mut().take());
}

/// Number of typed functions compiled so far.
#[unsafe(no_mangle)]
pub extern "C" fn jit_compiled() -> u32 {
    mentue::wasm_jit::compiled_functions()
}

/// Number of functions compiled to baseline code so far.
#[unsafe(no_mangle)]
pub extern "C" fn jit_baseline() -> u32 {
    mentue::wasm_jit::baseline_functions()
}

/// Number of functions that could not be translated to WebAssembly so far.
#[unsafe(no_mangle)]
pub extern "C" fn jit_untranslated() -> u32 {
    mentue::wasm_jit::untranslated_functions()
}

/// Number of functions compiled without structured control flow so far.
#[unsafe(no_mangle)]
pub extern "C" fn jit_dispatched() -> u32 {
    mentue::wasm_jit::dispatched_functions()
}

/// Writes the JSON answer into `RESULT`.
fn answer(src: &str, value: Option<&str>, errors: &[Error]) {
    let mut out = String::from("{\"value\":");
    match value {
        Some(v) => string(&mut out, v),
        None => out.push_str("null"),
    }
    out.push_str(",\"diagnostics\":[");
    for (k, err) in errors.iter().enumerate() {
        if k > 0 {
            out.push(',');
        }
        diagnostic(&mut out, src, err);
    }
    out.push_str("]}");
    RESULT.with(|r| *r.borrow_mut() = out);
}

fn diagnostic(out: &mut String, src: &str, err: &Error) {
    let (severity, kind) = match err.kind {
        ErrorKind::Syntax => ("error", "syntax"),
        ErrorKind::Type => ("error", "type"),
        ErrorKind::Runtime => ("error", "runtime"),
        ErrorKind::Warning => ("warning", "warning"),
        // `Sys.exit(code)`: not an error, shown as a note.
        ErrorKind::Exit(_) => ("warning", "exit"),
    };
    let _ = write!(
        out,
        "{{\"severity\":\"{severity}\",\"kind\":\"{kind}\",\"message\":"
    );
    string(out, &err.message);
    out.push_str(",\"rendered\":");
    string(out, &err.render(src, FILE));
    // A position in this script (not in a file it requires).
    let here = err.src.as_ref().is_none_or(|(name, _)| &**name == FILE);
    if let Some(span) = err.span.filter(|_| here) {
        let (line, col) = position(src, span.start);
        let (end_line, end_col) = position(src, span.end.max(span.start + 1));
        let _ = write!(
            out,
            ",\"line\":{line},\"col\":{col},\"endLine\":{end_line},\"endCol\":{end_col}"
        );
    }
    out.push('}');
}

/// Line (from 1) and column (from 1, in UTF-16 units) of byte `offset`.
fn position(src: &str, offset: u32) -> (usize, usize) {
    let mut offset = (offset as usize).min(src.len());
    while !src.is_char_boundary(offset) {
        offset -= 1;
    }
    let before = &src[..offset];
    let line = before.bytes().filter(|&b| b == b'\n').count() + 1;
    let start = before.rfind('\n').map_or(0, |i| i + 1);
    let col = before[start..].encode_utf16().count() + 1;
    (line, col)
}

/// `s` as a JSON string.
fn string(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_count_utf16_units() {
        let src = "let é = 1\n😀x";
        assert_eq!(position(src, 0), (1, 1));
        assert_eq!(position(src, 6), (1, 6));
        assert_eq!(position(src, 11), (2, 1));
        assert_eq!(position(src, 15), (2, 3));
    }

    #[test]
    fn json_strings_are_escaped() {
        let mut out = String::new();
        string(&mut out, "a\"b\\c\nd\u{1}");
        assert_eq!(out, r#""a\"b\\c\nd\u0001""#);
    }
}
