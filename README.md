# Mentue

A scripting language embedded in Rust: Ruby-like syntax, gradual typing (optional
annotations), with a Cranelift JIT for typed code as the end goal.

```ruby
def fib(n: int): int
  if n < 2 then n else fib(n - 1) + fib(n - 2) end
end

let ages = {"alice" => 30, "bob" => 25}
for name, age in ages
  print("#{name.capitalize()} is #{age}")
end

[1, 2, 3, 4].filter(|n| n % 2 == 0).map(|n| n * n)   # [4, 16]
```

Before running, the whole program is checked (syntax, names, types) and **all** errors
are reported at once, with suggestions:

```text
type error: `str` has no method `lenght` (did you mean `len`?)
 --> script.mtu:12:1
   |
12 | "abc".lenght()
   | ^^^^^^^^^^^^^^
```

Gradual typing: only certain errors are reported; everything else is checked at run
time.

Errors are exceptions, as in Crystal (custom errors are classes that inherit from
`Error`):

```ruby
let ratio = begin
  total / count
rescue e: Error
  print("cannot compute: #{e.message}")
  0
ensure
  close(file)
end
```

Fully typed functions are compiled to native code (Cranelift JIT) on their first call:
`fib(25)` goes from 28 ms (interpreted) to 0.5 ms. A generic function
(`def max(a: T, b: T): T forall T`) is compiled once per type it is called with, a
result without annotation is guessed (`def fib(n) = …` too), and methods, lists and
strings are compiled too; where an assumption of the native code does not hold, the
interpreter takes over at that point.
Untyped functions get lighter native code that calls the interpreter for anything beyond
simple arithmetic (about twice as fast), with exactly the same result. Inside WebAssembly,
where Cranelift cannot produce machine code, the same JIT builds its code and translates
it into WebAssembly modules the host compiles (`wasm-jit` feature, used by the
playground; [docs/execution.md](docs/execution.md)).

Macros, as in Crystal, generate code at parse time:

```ruby
macro getters(*names)
  {% for name in names %}
    def {{name}} = @{{name}}
  {% end %}
end

class User
  def init(@name: str, @email: str)
  end

  getters name, email
end
```

## Using it from Rust

```rust
use mentue::Engine;

let mut engine = Engine::new();
engine.register_fn("double", |x: i64| x * 2);

let v: i64 = engine.eval_as("double(21)")?;          // 42
engine.eval("def square(x: int): int = x * x")?;
let s: i64 = engine.call_as("square", (7,))?;        // 49
```

Arguments and return values are converted automatically (`i64`, `f64`, `bool`, `String`,
`Vec<T>`, `Option<T>`, `Value`…); a function may return `Result<T, E: Display>`.

Values are reference counted; reference cycles (a closure that captures itself, objects
that point to each other) are freed by a cycle collector, run automatically
(`engine.collect_cycles()` to run it now).

The script's declarations and their annotations can be read from Rust:

```rust
engine.eval("annotation Column\n  name: str\nend\n\
             type User\n  @[Column(\"user_name\")]\n  name: str = \"\"\nend")?;
let ty = engine.type_info("User")?;
let col = ty.field("name").unwrap().annotation("Column").unwrap();
let column: String = col.get("name")?;               // "user_name"
```

`require "name"` asks the host for the file (from disk, an archive, the network…):

```rust
engine.set_loader(|name, _from| match assets.get(name) {
    Some(text) => Ok(Source { name: format!("{name}.mtu"), text: text.clone() }),
    None => Err(format!("unknown file `{name}`")),
});
```

With the `serde` feature, a value serializes into any `serde` format:

```rust
let v = engine.eval("{name: \"a\", tags: [1, 2]}")?;
let json = serde_json::to_string(&engine.serializable(&v))?; // {"name":"a","tags":[1,2]}
```

Lists and tuples become sequences; hashes, records and objects (their fields) maps; an
enum variant its value (`enum E: str`) or its name. A function, a range or a structure
that contains itself is an error.

`engine.check(src, "name.mtu")` gives the errors `eval` would report before running
(syntax, static checks) without running anything: for an editor, a linter.

## Playground

**Try it: https://bokoni.github.io/bokoni/**

[`playground/`](playground/README.md): Mentue in the browser (the interpreter compiled to
WebAssembly, its functions compiled to WebAssembly as it runs, a Monaco editor,
errors as one types). `cd playground/web && bun install &&
bun run dev`.

## Command line

```sh
cargo run                         # REPL
cargo run -- script.mtu           # run a file
cargo run -- -e '1 + 2'           # => 3
cargo run -- --ast -e '1 + 2 * 3' # (+ 1 (* 2 3))
cargo run -- --ir script.mtu      # IR being executed (typed registers, basic blocks)
cargo run -- --no-jit script.mtu  # without native compilation
```

## Documentation

- [docs/syntax.md](docs/syntax.md) — the syntax (specification)
- [docs/execution.md](docs/execution.md) — how a script runs: interpreter, Cranelift JIT,
  WebAssembly backend
- [hosts/wasmtime](hosts/wasmtime/README.md) — Mentue compiled to WebAssembly in a native
  host's sandbox (fuel, memory limit)
- [docs/roadmap.md](docs/roadmap.md) — roadmap to the JIT, progress, performance

## Development

```sh
cargo test                                       # tests (including every example in syntax.md)
cargo test --features serde                      # with serialization
cargo run --release --example bench_parser       # parser vs peg
cargo run --release --example bench_interp       # execution speed (with / without JIT)
cargo build --no-default-features                # without the JIT (platforms without Cranelift)
cargo build --no-default-features --features wasm-jit  # functions compiled to WebAssembly
```
