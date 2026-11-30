# Syntax

A scripting language embedded in Rust, with syntax inspired by Ruby / Crystal and gradual typing.

## Principles

- Syntax close to Ruby: `… end` blocks, `#` for comments, no braces for blocks.
- Everything is an expression: the last value of a block is its value.
- Function calls always take parentheses: `print(x)`, not `print x`.
- End of line = end of statement. A line ending with an operator, `,` or `(` continues on the next one.

## Gradual typing

Annotations are optional. When present, they are checked.

| Case                         | Type                                  |
|------------------------------|---------------------------------------|
| `let x: int = 1`             | `int` (annotated)                     |
| `let x = 1`                  | `int` (inferred from the value)       |
| parameter `a: int`           | `int`                                 |
| parameter `a` without a type | `any` (dynamic, checked at run time)  |

A variable keeps its type: `let x = 1` followed by `x = "a"` is an error.

### Static checking

Before running, the whole program is checked and **all** errors are reported at once
(syntax, then names and types):

- names: undefined variable, used before its declaration, assigned without `let`,
  constant or function modified, unknown field in a construction block;
- types: `let` and reassignments, arguments (count, types, names), return, operators,
  fields, methods, enum variants, unknown types in annotations;
- inference: variable types, return type of unannotated functions, parameters of lambdas
  passed to `map`, `filter`, `each`… (`[1, 2].map(|n| n.upper())` is rejected).

A misspelled name gets a suggestion: `` `str` has no method `lenght` (did you mean `len`?) ``.

**Only certain errors are reported** (gradual typing):

- a value of unknown type (`any`: unannotated parameter, Rust function) is never an
  error;
- for a value that may have several types (`int?`, `int | str`), an operation is rejected
  only if none of those types allows it;
- a `str` may be passed where `"dev" | "prod"` is expected: the exact value is checked at
  run time.

A test of `nil` refines a variable's type where its result is known, as in Crystal:

```ruby
def label(a: int?): str
  if a.nil?
    "none"                     # here `a` is `nil`
  else
    a.to_s()                   # here `a` is `int`
  end
end

def size(s: str?): int
  return 0 if s.nil?           # after: `s` is `str`
  s.len()
end
```

- Tests: `x.nil?` (on any value), `x == nil`, `x != nil`, `if x` (not `nil` when
  true), `x.is_a?(T)`, `x.responds_to?(name)` (see below), `not`, `unless`,
  `and` / `or` (also for their right side: `x != nil and x > 0`); a branch that ends
  with `return`, `raise`, `break` or `next` refines the rest of the block.
- For local variables and parameters, in the same function (not in a lambda); an
  assignment or a loop ends it. `a ?? b` has the type of `a` without `nil` (or `b`'s).

A field (`@a`) is not refined: a method called in between may change it. Its tests are
done on a local copy, which `if let` declares for the whole `if`:

```ruby
if let pet = @pet              # `pet` not `nil` (nor `false`)
  pet.name
end
if let n = @count and n > 10   # the value stops before `and` / `or`
  "many"
end
if (let p = @pet).is_a?(Dog)   # in parentheses: the first operand of the condition
  p.bark
elsif let p = @pet
  p.name
end
```

### Type reflection

As in Crystal, pseudo-methods that take a type (or a method name) and refine types:

```ruby
def describe(v: int | str | Animal): str
  if v.is_a?(int)
    "number #{v + 1}"          # here `v` is `int`
  elsif v.is_a?(str)
    "text of #{v.len()}"       # here `v` is `str`
  else
    v.name                     # here `v` is `Animal`
  end
end

let port = input.as?(int) ?? 8080
let s = value.as(str)          # an error if `value` is not a `str`
if x.responds_to?(len)
  x.len()                      # here `x` has the types that have `len`
end
```

| Pseudo-method          | Result                                                        |
|------------------------|---------------------------------------------------------------|
| `x.is_a?(T)`           | `x` is of type `T` (a subclass, a trait it includes, a member of a union `T`: also); refines `x` to `T` (`else`: without `T`) |
| `x.as(T)`              | `x`, of type `T`: checked as an annotation (an error at run time, or before running if it can never be); `as` does not convert |
| `x.as?(T)`             | `x` if it is a `T`, otherwise `nil`: `x.as?(int) ?? 0`         |
| `x.responds_to?(name)` | `x` has that method (or, for a `type` or a record, that field); refines `x` to the types that have it |
| `typeof(x)`            | the name of `x`'s type at run time (`"int"`)                   |

`T` is any type of the annotations: `int`, `int | str`, `[int]`, `int?`, a class, a
trait, a generic type (its arguments are not checked at run time: `Box(int)` is
checked as a `Box`).

`case` tests types too: a `when` pattern that is a type is an `is_a?` of the subject,
which is refined in that arm (and, in the arms after it and in `else`, to the types
left):

```ruby
def describe(v: int | float | str | Animal | nil): str
  case v
  when int, float then "number #{v}"
  when str then "text of #{v.len()}"
  when nil then "nothing"
  else v.name                  # here `v` is `Animal`
  end
end
```

- A type pattern: `int`, `float`, `str`, `bool`, `any` or a capitalized name
  (`Animal`), alone or in a union (`int | str`) or with `?`. An UPPERCASE name
  (`MAX`), `Color::Red` or `Point(1, 2)` is a value, compared as before.
- Without `else`, a `case` whose arms cover every type of the subject is not `nil`.

Whatever is not certain is checked at run time. From Rust, static checking can be
disabled (`engine.set_static_checks(false)`).

### Types

| Type              | Example                       |
|-------------------|-------------------------------|
| `int`             | `42`, `-1`, `1_000`           |
| `float`           | `3.14`, `1e300`, `2.5e-8`     |
| `str`             | `"hello #{name}"`             |
| `bool`            | `true`, `false`               |
| `nil`             | `nil`                         |
| `any`             | any value                     |
| `[T]`             | `[1, 2, 3]`                   |
| `{K => V}`        | hash: `{"a" => 1}`            |
| `{a: T, b: U}`    | record: `{a: 1, b: "x"}`      |
| `(A, B)`          | tuple: `(1, "x")`             |
| `T?`              | `str?` = `str \| nil`         |
| `A \| B`          | `int \| str`                  |
| literals          | `"dev" \| "prod"`, `2 \| 4`   |
| `(A, B): R`       | type of a function / lambda   |

A float is displayed with the shortest form that gives back exactly its value: `3.0`,
`0.1`, `1e300`, `5e-324`, `1.2345678901234568e17` (scientific notation for very large and
very small numbers), `inf`, `-inf`, `NaN`. That form reads back as a literal.

Primitive types are lowercase; user types start with an uppercase letter.

## Variables

```ruby
let name = "Vincent"          # declaration (inferred type: str)
let age: int = 42             # annotated declaration
age = 43                      # reassignment of an existing variable
MAX_PORT = 65535              # constant (UPPERCASE, cannot be reassigned)

total = 1                     # error: "total" is not declared
```

- `let` declares, `=` alone reassigns.
- Assigning an undeclared variable is an error (avoids silent typos).
- Compound operators: `+=`, `-=`, `*=`, `/=`, `<<` (append to a list).

## Collections and structures

### List

```ruby
let nums = [1, 2, 3]          # [int]
let empty: [str] = []

nums[0]                       # 1
nums[-1]                      # 3 (from the end)
nums << 4                     # append
nums.len()                    # 4
```

### Hash (dynamic keys)

A hash maps keys to values, all of the same type. Keys are expressions, separated by `=>`.

```ruby
let ages = {"alice" => 30, "bob" => 25}     # {str => int}
let names = {1 => "one", 2 => "two"}        # {int => str}
let key = "carol"
let scores: {str => int} = {}

ages["alice"]                 # 30: type int? (nil if the key is missing)
ages["dave"] = 41             # insert / update
ages.has("bob")               # true
ages.delete("bob")
ages.keys()                   # ["alice", "dave"]
scores[key] = 10              # computed key

for name, age in ages
  print("#{name} is #{age}")
end
```

### Record (anonymous structure)

A record has a fixed set of fields, each with its own type. Field names are written directly, followed by `:`.

```ruby
let point = {x: 1, y: 2}                    # {x: int, y: int}
let user = {name: "Vincent", age: 42, tags: ["admin"]}

point.x                       # 1
point.x = 5                   # update of an existing field
point.z = 3                   # error: the record has no field "z"

let x = 10
let p2 = {x, y: 20}           # shorthand: {x: x, y: 20}

def dist(p: {x: int, y: int}): float
  (p.x * p.x + p.y * p.y).sqrt()
end
```

A `type` is a named record, with default values. An anonymous record is for one-off values (multiple returns, options, data passed to a function).

### Record / type compatibility

`type` and `class` are **nominal**: two different types are never interchangeable, even if they have the same fields.

```ruby
type Euro
  amount: float
end

type Dollar
  amount: float
end

def pay(e: Euro) … end

pay(Dollar(amount: 10.0))     # error: Dollar is not Euro
```

Exception: a **record literal** written directly where a type is expected is converted to that type. Fields are checked, and default values apply.

```ruby
def register(r: Route) … end

register({path: "/users"})               # OK: converted to Route (methods = ["GET"])
let s: Server = {host: "api", port: 443} # OK: same for an annotation
register({path: "/x", verb: "GET"})      # error: Route has no field "verb"

let r = {path: "/users"}
register(r)                              # error: r is a record, not a Route
register(Route(path: r.path))            # OK
```

The conversion happens wherever the expected type is known: function argument, `let x: T = …`, return value of a `: T` function, element of a `[T]` list.

### Hash or record?

|                   | Hash `{k => v}`                    | Record `{k: v}`                  |
|-------------------|------------------------------------|----------------------------------|
| keys              | any expression                     | fixed names, known when written  |
| value types       | all the same (`V`)                 | one type per field               |
| access            | `h["key"]` (may be `nil`)          | `r.field` (checked)              |
| adding a key      | yes                                | no                               |
| use               | dictionary, index, cache           | structure, configuration         |

### Tuple and destructuring

```ruby
let pair = (1, "one")         # (int, str)
pair.0                        # 1

def min_max(nums: [int]): (int, int)
  (nums.min(), nums.max())
end

let (lo, hi) = min_max([3, 1, 4])
let {x, y} = point            # destructuring a record
let [first, ...rest] = nums   # destructuring a list
```

## Functions

```ruby
def add(a: int, b: int = 0): int
  a + b
end

def greet(who)                # untyped parameter → any, inferred return
  print("Hello #{who}")
end

def double(x: int): int = x * 2   # short one-line form

add(1, 2)
add(a: 1, b: 2)               # named arguments
```

- The return type is written `: type` after the parameters.
- `return` exists to exit early; otherwise the last expression is returned.

## Lambdas and blocks

```ruby
let inc = |x| x + 1
let add = |a: int, b: int| a + b
let hello = || print("hello")

[1, 2, 3].map(|n| n * 2)

[1, 2, 3].each do |n|
  print(n)
end
```

`do |params| … end` passes a block as the last argument of the call before it.

## Control flow

```ruby
let level = if age >= 18
  "adult"
elsif age >= 12
  "teen"
else
  "child"
end

let short = if ok then "yes" else "no" end
let size = large ? "200Gi" : "20Gi"     # same, as an operator (`?` after a space)
let sign = n < 0 ? "-" : n == 0 ? "0" : "+"

let kind = case port
  when 80, 443 then "web"
  when 8000..8999 then "dev"
  else "other"
end

while age < 50
  age += 1
end

while let job = queue.pop()   # until `nil` (or `false`); `job` not `nil` in the body
  run(job)
end
while let line = Sys.read_line() and line != "quit"   # as `if let`: then `and` / `or`
  print(line)
end

for t in tags
  print(t)
end

for i in 0..10                # 0..10 inclusive, 0...10 exclusive
  next if i % 2 == 0
  break if i > 7
  print(i)
end

for (name, age) in [("ann", 31), ("bob", 27)]   # destructured, as with `let`
  print("#{name}: #{age}")
end
# also `for name, age in …` (a hash: its keys and values), `for (i, (a, b)) in …`,
# `for {x, y} in points`, `for [first, ...rest] in rows`
```

End-of-line modifiers: `expr if cond`, `expr unless cond`.

## Error handling

> Modeled on [Crystal](https://crystal-lang.org/reference/1.22/syntax_and_semantics/exception_handling.html): exceptions, `raise`, `begin` / `rescue` / `else` / `ensure`.

```ruby
class ConfigError < Error
  def init(@path: str)
    super("missing #{path}")
  end
  def path = @path
end

def load(path: str): str
  raise ConfigError(path) unless exists(path)
  read(path)
end

let text = begin
  load("app.yml")
rescue e: ConfigError          # by class (`A | B` for several)
  print("config: #{e.message} (#{e.path})")
  ""
rescue e: Error                # any other error: division by zero, index…
  print(e.message)
  ""
else                           # no error in the body
  print("loaded")
  ""
ensure                         # always: after the body, a `rescue`, a `return`…
  print("done")
end
```

- `raise "message"` raises an `Error`, a class of the prelude (`Error("message")`,
  `e.message`); `raise obj` raises an object of any `type` / `class` as is. Any other
  value is a type error. Custom errors inherit from `Error`: `rescue e: Error` then
  catches them too.
- Runtime errors (`1 / 0`, an index out of bounds, a type error at run time, too many
  nested calls…) can be rescued as an `Error`. Syntax errors and errors reported by the
  static checks cannot: the script does not run.
- `rescue`, `rescue e`, `rescue e: T`, `rescue T`: clauses are tried in order; a name
  that starts with an uppercase letter is a type. With no clause matching, the error
  goes on up unchanged (position and call stack included). A clause for a class also
  catches its subclasses: put the most specific first.
- The value of a `begin` is the value of its body (or of the `else`), or that of the
  `rescue` clause that ran; the value of `ensure` is ignored.
- `ensure` also runs when `return`, `break` or `next` leaves the `begin`, and when the
  error goes on up. An error raised inside `ensure` replaces the first one.
- The body of a `def` or of a `do` block can take `rescue` / `else` / `ensure` directly,
  without `begin`:

```ruby
def parse_port(s: str): int
  s.to_i()
rescue
  80
end

let ratios = [4, 0, 2].map do |x|
  100 / x
rescue
  nil
end                            # [25, nil, 50]
```

- An uncaught error stops the script: `runtime error: ConfigError: missing app.yml`
  (the `message` field of the object, if it has one).

### `?` variants: `nil` instead of an error

For a failure that is expected (input to validate), a `?` variant returns `nil` instead
of raising: cheaper than an exception, and the type (`int?`) says that the case must be
handled.

```ruby
"8080".to_i?()                 # 8080
"80x".to_i?()                  # nil   ("80x".to_i() raises an error)
"1.5".to_f?()                  # 1.5
1e300.to_i?()                  # nil   (too large for an `int`)
xs[10]?                        # nil when out of bounds (also for a `str`, a tuple)

let port = s.to_i?() ?? 80     # `a ?? b`: `b` only if `a` is `nil`
let port = s.to_i?() or 80     # `or`: also replaces `false`
```

`??` evaluates its left side once; it binds tighter than comparisons and looser than
arithmetic (`n ?? 0 + 1` is `n ?? (0 + 1)`, `n ?? 0 > 5` is `(n ?? 0) > 5`).

`a?.b`: `nil` if `a` is `nil`, otherwise `a.b`; the rest of the chain is then skipped
too (`a?.b.c` is `nil` for a `nil` `a`), and the arguments of `a?.m(x)` are not
evaluated. `xs?[i]` is the same for an index (`nil` if `xs` is `nil`; the `?`
against both). `xs[i]?.name`: `nil` out of bounds or for a `nil` element.

```ruby
user?.name ?? "anonymous"
order.customer?.address?.city
find(id)?.greet("hi")
config?["port"] ?? 8080
```

A method whose name ends with `?` can be called without parentheses (`s.to_i?`,
`user.admin?`): a field's name never has a `?`. Before `.` or `?.`, write the
parentheses: `s.to_i?().abs()` (`s.to_i?.abs()` reads `?.`).

A wrong type is still an error (`xs["a"]?`). The other built-in methods already return
`nil` when there is nothing to return: `first()`, `last()`, `pop()`, `min()`, `max()`,
`find()`, `h[key]`, `get(key)`.

The name of a function or a method can end with `?` (`def empty?() = …`,
`valid?(s)`), as in Ruby and Crystal.

## Enum

```ruby
enum Color
  Red
  Green
  Blue
end

enum Protocol: str
  Tcp = "TCP"
  Udp = "UDP"
end

let p = Protocol::Tcp
p.value                       # "TCP"
p.name                        # "Tcp"
Color::Green.value            # 1 (without a value: the index; for a `: str` enum, the name)

Protocol.values()             # [Protocol::Tcp, Protocol::Udp]
Protocol.from("UDP")          # Protocol::Udp (nil if no variant has that value)

enum Level: int
  Low = 1
  High = 10

  def is_high: bool = self == Level::High   # method, `self` = the variant
end
```

## Type (data)

`type`, `class`, `annotation` and `enum` declarations are made at the top level of the
script (not inside a function or a block). They are visible in the whole script, even
before their declaration.

A `type` describes a data structure: fields, with types and default values. A field's
default may depend on the previous fields.

```ruby
type Route
  path: str
  methods: [str] = ["GET"]
end

type Server
  host: str = "localhost"
  protocol = Protocol::Tcp
  port: int = if protocol == Protocol::Tcp then 80 else 40 end
  debug: bool = false
  mode: "dev" | "prod" = "dev"
  routes: [Route] = []
end
```

A field without a default value (`path: str`) is required at construction.

### Construction

Short form, with named arguments:

```ruby
let r = Route(path: "/health")
```

Block form, for configuration:

```ruby
let env = "prod"

let s = Server do
  let base = 8000             # variable local to the block
  host = "api.example.com"    # fills the "host" field
  mode = env                  # reads an outer variable
  port = if mode == "prod" then 443 else base + 80 end
  debug = mode == "dev"

  routes << Route do
    path = "/users"
    methods = ["GET", "POST"]
  end

  for p in ["/health", "/metrics"]
    routes << Route(path: p)
  end

  prot = 443                  # error: Server has no field "prot"
end
```

Rules in a construction block:

- `field = value` fills a field of the type.
- `let x = …` declares a variable local to the block.
- An undeclared name that is not a field is an error.
- A field read in the block (`routes << …`) first receives its default value.
- Fields never touched take their default value **after** the block: it sees the fields
  filled by the block (`protocol = Protocol::Udp` gives `port = 40`).
- A circular dependency between default values is an error.

The fields of a `type` are public (`s.port`, `s.port = 8080`, with type checking). Two
values of the same `type` are equal if all their fields are.

## Class (objects)

A `class` carries state and methods. `@field` denotes an attribute of the instance.

```ruby
class User
  # @name and @email are declared and assigned directly by the constructor
  def init(@name: str, @email: str? = nil)
  end

  def name: str = @name                 # getter

  def name=(value: str)                 # setter
    @name = value.capitalize()
  end

  def to_s: str = "User(#{@name})"
end

let u = User("vincent")
u.name = "bob"                           # calls name=
print(u.name)
```

- `init` is the only constructor; an `@x` parameter declares and assigns the field.
- Fields are private: read and modified through `@x` in methods; from outside, only
  through a getter (`def name`) or a setter (`def name=(v)`).
- A field may also be declared in the body, with a default value (`count = 0`); every
  field must be initialized by the end of `init`.
- `self` denotes the instance. `to_s` is used by `print` and interpolation.
- Two instances are equal only if they are the same object.
- No destructor.

### Inheritance

Single inheritance, for classes only (a `type` describes data and does not inherit):

```ruby
class Animal
  def init(@name: str)
  end
  def speak(): str = "..."
  def describe(): str = "#{@name} says #{self.speak()}"
end

class Dog < Animal
  def speak(): str = "woof"                 # redefined
end

class Puppy < Dog
  def init(@name: str, @age: int)          # `@name`: the field of `Animal`
  end
  def speak(): str = super() + " (#{@age})" # `Dog`'s version
end

let pets: [Animal] = [Dog("rex"), Puppy("bit", 1)]
pets.map(|p| p.describe())                 # ["rex says woof", "bit says woof (1)"]
```

- The subclass has the parent's fields (first) and methods, `init` included; it can
  redefine a method, and add fields (not redeclare one of the parent's).
- `super(args)` calls the parent's version of the current method, in any method
  (`init` included), and also inside a `do` block of the method.
- A subclass instance is accepted wherever the parent is expected (`a: Animal`,
  `[Animal]`, `rescue e: Animal`); the reverse is a type error.
- The parent must be declared before, in the same script or a previous one. No multiple
  inheritance: share behavior with traits.

### Traits

A `trait` describes behavior shared by classes that are not related: methods to provide
(`abstract def`, a signature without body) and methods provided (with a body, which
can call the others through `self`). A class takes them with `include`, as many as it
needs:

```ruby
trait Greet
  abstract def name(): str
  def greet(): str = "Hello #{self.name()}"
end

class User
  include Greet
  def init(@name: str)
  end
  def name(): str = @name
end

class Robot
  include Greet
  def name(): str = "R2"
  def greet(): str = "beep"                 # redefines the trait's
end

def welcome(x: Greet): str = x.greet()      # a trait is a type
welcome(User("ann"))                        # "Hello ann"
```

- Precedence: the class's own methods, then the included traits' (in order), then the
  parent's.
- A class that does not define a required method is an error (before running):
  `` `User` must define `name` (required by `Greet`) ``. A method provided by another
  trait or by the parent counts.
- A trait has no fields and is not instantiated; it is nominal: only the classes that
  `include` it are of its type (`x: Greet`, `[Greet]`, `rescue e: Retryable`).
- `include` in a class or a trait. A trait that includes another one has its methods
  and requires what it requires; a class that includes it is of both types:

```ruby
trait Named
  abstract def name(): str
  def tag(): str = "<#{self.name()}>"
end

trait Greeter
  include Named
  def hello(): str = "Hello #{self.tag()}"
end

class Bot
  include Greeter
  def name(): str = "bot"
end

def show(x: Named): str = x.tag()
show(Bot())                                 # "<bot>": a `Greeter` is a `Named`
Bot().hello()                               # "Hello <bot>"
```

  A generic trait passes its arguments on (`trait Ord(T)` with `include Eq(T)`); the
  trait included is declared before.

### Abstract classes

```ruby
abstract class Shape
  abstract def area(): float
  def describe(): str = "area #{self.area()}"
end

class Square < Shape
  def init(@side: float)
  end
  def area(): float = @side * @side
end

Shape()                                     # error: an abstract class
```

An `abstract class` cannot be instantiated and may declare `abstract def`s; its
subclasses must define them, unless they are abstract too.

### `private` and `protected` methods

```ruby
class Account
  def init(@cents: int)
  end

  private def valid(n: int): bool = n > 0
  protected def cents = @cents

  def deposit(n: int)
    raise Error("invalid amount") unless self.valid(n)   # on `self`: allowed
    @cents += n
  end

  def richer(o: Account): bool = self.cents > o.cents    # another Account: allowed
end

let a = Account(10)
a.deposit(5)
a.valid(1)          # error: `valid` is a private method of `Account`
a.cents             # error: `cents` is a protected method of `Account`
```

As in Ruby and Crystal:

- A `private` method is called on `self` only (`self.valid(n)`), in the methods of
  its class and of its subclasses; not on another object, even of the same class.
- A `protected` method is also called on other objects, but only in the methods of
  the class (or trait) that declares it and of its subclasses (or of the classes that
  include the trait).
- This applies to getters and setters too (`private def name=(v)`), and to the
  methods of a trait or a `type`. `init` stays public.
- The checker reports a misuse before running; without static checks, the same error
  happens when running.

## Generics

Functions and types may take type parameters, as in Crystal. They are checked by the
checker and erased at run time (a `T` is checked as `any`, a `Box(int)` as a `Box`).
The JIT compiles a `forall` function once per type it is called with (`max` for
`int`, `max` for `float`), as fast as a function written for that type; likewise the
methods of a generic class, per type of its fields.

```ruby
def first(xs: [T]): T? forall T = xs[0]?

def map(xs: [T], f: (T): U): [U] forall T, U
  let out: [U] = []
  for x in xs
    out << f(x)
  end
  out
end

first([1, 2])                      # int?
map(["a", "bcd"], |s| s.len())     # [int]
```

- `forall T, U` after the signature declares the parameters of a function or a
  method. At each call they are found from the arguments (then from the expected
  type: `let xs: [int] = empty()`).
- In the body, a `T` is any type, the same everywhere: `def f(x: T): T = 1` is an
  error.

### Generic types

```ruby
class Box(T)
  def init(@value: T)
  end
  def get(): T = @value
  def set(v: T) = @value = v
  def map(f: (T): U): Box(U) forall U = Box(f(@value))
end

type Pair(A, B)
  a: A
  b: B
end

let b: Box(int) = Box(1)           # `T` found from `1`
b.get() + 1                        # int
b.set("x")                         # error: expected type `int`
let p = Pair(a: 1, b: "z")         # Pair(int, str)

class IntBox < Box(int)            # a generic parent, with its arguments
end
class Labeled(T) < Box(T)
end
```

- A `class`, a `type` or a `trait` takes parameters after its name: `Box(T)`, with no
  space. `Box(int)` in an annotation gives the arguments; `Box` alone is `Box(any)`.
- At construction, the arguments are found from the values, then from the expected
  type (`let s: Stack(int) = Stack()`).
- A generic type is compatible with another one if its arguments are
  (`Box(int)` is not a `Box(str)`; an `IntBox` is a `Box(int)`).

### Generic traits and bounds

```ruby
trait Comparable(T)
  abstract def cmp(o: T): int
  def lt(o: T): bool = self.cmp(o) < 0
end

class Money
  include Comparable(Money)
  def init(@cents: int)
  end
  def cents = @cents
  def cmp(o: Money): int = @cents - o.cents
end

def max(a: T, b: T): T forall T: Comparable(T)
  if a.cmp(b) >= 0 then a else b end
end

max(Money(3), Money(5))           # Money
max(1, 2)                         # error: `int` (for `T`) is not a `Comparable(int)`
```

- `T: Bound` (in `forall` or after a type's name: `class Sorted(T: Comparable(T))`)
  restricts `T`: in the body, a `T` has the methods of its bound; at a call or in an
  annotation, the type found must satisfy it.
- Without a bound, a `T` can do anything in the body, checked at run time (gradual
  typing).

## Modules

A `module` groups declarations under a name: constants, functions, types, classes,
traits, enums, other modules.

```ruby
module Http
  let VERSION = "1.1"

  class Request
    def init(@url: str)
    end
    def url = @url
  end

  class Failure < Error
  end

  def get(url: str): Request = Request(url)   # a function of the module

  module Mime
    let JSON = "application/json"
  end
end

let r: Http::Request = Http.get("example.org")   # `::` for a member, `.` for a call
Http::VERSION                                    # "1.1"
Http::Mime::JSON
class ApiError < Http::Failure                    # also after `<` and `include`
end
```

- Outside, a member is named `Module::name`; a function of the module is called with
  `Module.f(…)`. A module is not a value (`let m = Http` is an error).
- Inside, short names are looked up in the module first, then outside: the module's
  functions can call the script's functions.
- A module's body runs when the block that contains it starts, before the block's
  statements (like the declarations of types): its statements cannot use the script's
  variables, its functions can (they run later).
- A module can be reopened, also by a later script, to add members.
- `private` before a declaration keeps it inside the module (and the modules nested
  in it): `Http.sign(…)` or `Http::Conn` outside is an error, reported before running.

```ruby
module Http
  private let TOKEN = "t0k"
  private def sign(s: str): str = "#{s}+#{TOKEN}"
  def get(url: str): str = sign(url)
end

Http.get("a.org")      # "a.org+t0k"
Http.sign("a.org")     # error: `sign` is private to module `Http`
```
- A module is declared at the top level of the script, or in a module.

### Files: `require`

```ruby
require "lib/http"            # lib/http.mtu, relative to this file

Http.get("example.org")
```

- A required file is loaded once (by its name), before the script is checked: its
  declarations are known as those of a previous script. Nested `require`s are loaded
  first; a cycle is an error.
- `require` is written at the top level of the script, with a literal name.
- Embedded, the files are provided by the host (`Engine::set_loader`); the `mentue`
  command reads them from disk (`.mtu` added when the name has no extension).

## Standard library

Modules of Rust functions, called as those of a script's modules: `Sys.env("HOME")`.

### Capabilities

What touches the system needs the host's permission: an embedded engine has none
(`Engine::new()`), the `mentue` command gives them all. Without it, a call is an error
(caught by `rescue`):

```ruby
Sys.env("HOME")   # error: `Sys.env`: the host does not allow access to the environment: variables, time zones (`Caps::ENV`)
```

```rust
engine.allow(Caps::ENV | Caps::FS);   // Caps::STDIN, Caps::PROC, Caps::ALL
```

### `Sys`: the script's process

```ruby
#!/usr/bin/env mentue
# mentue deploy.mtu prod --dry

let [target, ...flags] = Sys.args()        # ["prod", "--dry"]
let home = Sys.env("HOME")                 # str, nil if not set (Caps::ENV)
Sys.set_env("MODE", "ci")                  # nil removes it
Sys.cwd()                                  # current directory (Caps::FS)
Sys.cd("/tmp")
Sys.os()                                   # "linux", "macos", "windows", "wasm"

while let line = Sys.read_line()           # next line of the input, nil at its end (Caps::STDIN)
  print(line.upper())
end
Sys.stdin_lines()                          # the lines left, a [str]
Sys.stdin()                                # the rest, one str

eprint("warning: no target")               # to the error output (as print, to stdout)
Sys.exit(2)                                # ends the script with that code
```

- `Sys.exit(code)` ends the script at once, even inside `begin … rescue`; the `mentue`
  command exits with that code (1 after an error, 0 otherwise).
- `mentue script.mtu a b`: what follows the file goes to the script (`Sys.args()`); the
  options of `mentue` come before it. A first line `#!…` is a comment.
- Embedded: `Engine::set_args`, `Engine::set_error_output`.

### `Fs`: files and directories (`Caps::FS`)

```ruby
let conf = Fs.read("~/.config/app.toml")      # the whole file (`~`: the home directory)
for line in Fs.lines("hosts.txt")             # without their line ends
  print(line)
end
Fs.write("out/report.txt", text)              # replaced, or created
Fs.append("build.log", "done\n")

Fs.exists("Cargo.toml")                       # also Fs.is_dir, Fs.is_file
Fs.list("src")                                # names, sorted (`hidden: true` with the `.…` ones)
Fs.glob("src/**/*.rs")                        # paths, sorted: `*`, `?`, `[a-z]`, `**`
Fs.size("a.bin")                              # bytes
Fs.modified("a.bin")                          # seconds since 1970 (float)

Fs.mkdir("out/logs", parents: true)           # mkdir -p
Fs.copy("a.txt", "backup/")                   # into a directory, as cp; returns where it went
Fs.copy("assets", "dist/assets", recursive: true)
Fs.move("draft.md", "posts/")                 # mv
Fs.remove("tmp", recursive: true)             # rm -r
Fs.temp_dir()                                 # the system's temporary directory

Fs.write("config.json", text, atomic: true)   # beside it, then renamed: never half-written
Fs.walk("src")                                # every path below, a directory before its content
Fs.stat("a.bin")                              # {kind, size, modified, mode, readonly}
Fs.chmod("run.sh", "+x")                      # also "755", "u+x,go-w", "a=r" (Unix)
Fs.symlink("v2.1", "current")                 # ln -s; also Fs.is_link, Fs.read_link
let tmp = Fs.temp(".json")                    # a new empty file, removed at the end of the script
let work = Fs.temp(dir: true, keep: true)     # a directory, kept
```

- An operation that fails raises an error naming the path
  (`` `Fs.read`: hosts.txt: No such file or directory ``); its `?` variant returns `nil`
  instead: `Fs.read?`, `Fs.lines?`, `Fs.list?`, `Fs.size?`, `Fs.modified?`, `Fs.stat?`,
  `Fs.remove?` (`rm -f`). A wrong argument is still an error.
- A glob does not match the names that start with `.`, unless its pattern does; nor
  does `Fs.walk` go into them, unless `hidden: true`. It does not follow links to
  directories.
- `Fs.stat` describes a link itself (`kind: "link"`), not what it points to; `mode` is
  the permissions in octal (`"644"`), `nil` outside Unix.

### `Path`: paths as text

```ruby
Path.join("src", "lib", "a.rs")    # "src/lib/a.rs"
Path.name("a/b.tar.gz")            # "b.tar.gz"
Path.stem("a/b.tar.gz")            # "b.tar"
Path.ext("a/b.tar.gz")             # "gz" ("" without one)
Path.parent("a/b/c")               # "a/b" ("." for a name alone, nil for "/")
Path.parts("/a/b")                 # ["/", "a", "b"]
Path.normalize("a/./b/../c")       # "a/c"
Path.is_abs("/etc")                # true
Path.abs("src")                    # from the current directory (Caps::FS)
Path.home()                        # (Caps::ENV)
```

### Commands: `` $`…` `` and `Proc` (`Caps::PROC`)

```ruby
$`cargo build --release`                   # alone on its line: its output shown as it goes

let n = 5
let log = $`git log -n #{n} --oneline`     # used: its output captured
print(log.out)                             # {out, err, code, ok}; `out` without its last line end

let dir = "my docs"
$`ls -la #{dir}`                           # ls gets 2 arguments: -la, "my docs"
let files = ["a.txt", "b c.txt"]
$`wc -l #{files}`                          # a list: one argument per element
$`cat *.md | grep -c TODO > count.txt`     # globs, pipes, redirections
$`make test 2>&1 | tee test.log`

let r = $`git diff --quiet`?               # `?`: no error if it fails
if not r.ok then print("changes: code #{r.code}") end
```

- No shell runs the command: its text is split into words here, as `sh` would (quotes
  `'…'` and `"…"`, `\`, `~`, `*` `?` `[…]` matched against the files, an error if none
  matches). Each `#{…}` is one argument, never split nor matched again, so nothing needs
  escaping; a list is one argument per element (a word of its own).
- `|` pipes; `<`, `>`, `>>`, `2>`, `2>>`, `2>&1` redirect. Not `&&`, `;`, `&` nor `$VAR`:
  the script does that (`#{Sys.env("HOME")}`), or `Proc.sh` runs a shell on purpose.
- A command that ends with a code other than 0 (or is not found) raises an error with
  the end of what it wrote to its error output; with `?` it returns its result anyway
  (code 127 if not found). The code of a pipe is that of its last command.
- Captured, its output and error output are in `out` and `err`; alone on its line, they
  go to the script's (`print`'s, `eprint`'s) as they come.

```ruby
Proc.run(["git", "commit", "-m", msg])                 # the program and its arguments
Proc.run(["npm", "test"], cwd: "web", env: {CI: "1"}, live: true)
Proc.run(["sort"], input: "b\na\n").out               # "a\nb"
Proc.sh("make && make install")                         # through `sh -c` (`cmd /C` on Windows)
Proc.run?([…]), Proc.sh?(…)                             # no error if it fails
Proc.which("git")                                       # its path, nil if not in PATH
```

In the background: a command ending with `&`, or `Proc.spawn`, starts and the script
goes on; `Proc.wait` gives its result.

```ruby
let build = $`cargo build --release &`          # {id, pid, cmd}
let tests = Proc.spawn(["npm", "test"], cwd: "web")
let r = Proc.wait(build)                        # {out, err, code, ok}; an error if it failed
Proc.wait?(tests).ok                            # no error if it failed
let jobs = hosts.map(|h| $`ping -c 1 #{h} &`)
let answers = jobs.map(|j| Proc.wait?(j).ok)    # all at once
Proc.running(build)                             # still going?
Proc.kill(build)

$`python3 -m http.server 8000 &`                # alone on its line: its output to the terminal
```

- Captured, what it writes is kept for `Proc.wait` (read meanwhile, so it never
  blocks); alone on its line or with `live: true`, it goes to the terminal as it comes.
- Waiting for a job again gives the same result; a job killed ends with code 137.
- A command not waited for keeps running after the script.

### Lists

Besides `map`, `filter`, `find`, `any`, `all`, `reduce`, `sum`, `min`, `max`, `sort`…:

```ruby
files.sort_by(|f| Fs.size(f))           # by a key (computed once each); equal keys keep their order
files.sort_by(|f| -Fs.size(f))          # largest first
[3, 1, 3, 2].uniq()                     # [3, 1, 2]: the first of each
words.group_by(|w| w.len())             # {3 => ["ant", "bee"], 4 => ["frog"]}: a hash, in order
[("b", 2), ("a", 9)].sort()             # tuples and lists element by element; false before true
```

### Strings

Methods of `str` (positions and lengths count characters, not bytes):

```ruby
"a\nb\r\n".lines()          # ["a", "b"]
"x  y\tz".words()            # ["x", "y", "z"] (as split())
"a,b".split(",")             # ["a", "b"]
"7".pad_left(3, "0")         # "007" (also pad_right; a space by default)
"ab".repeat(3)               # "ababab"
"héllo".index_of("l")        # 2, nil if absent
"héllo".slice(1, 3)          # "éll"; slice(-2): "lo"
"abab".count("ab")           # 2
"v1.2".remove_prefix("v")    # "1.2" (also remove_suffix); unchanged if absent
"  x ".trim()                # also trim_start, trim_end
"x".upper()                  # also lower, capitalize, reverse, chars
"abc".contains("b")          # also starts_with, ends_with
"a-b".replace("-", "+")      # every occurrence
"42".to_i()                  # also to_f; to_i?() and to_f?() give nil if not a number
```

### `Re`: regular expressions

The syntax of Rust's `regex`, without Unicode classes (`\d` is `[0-9]`, `\w`
`[0-9A-Za-z_]`).

```ruby
Re.test("^v\\d+$", tag)                    # bool
Re.find("\\d+", "ab 42 7")                  # "42", nil if none
Re.find_all("\\d+", "ab 42 7")              # ["42", "7"]
Re.captures("(\\w+)@(\\w+)", "me@host")     # ["me@host", "me", "host"], nil if none
Re.captures_all("(\\d)(\\w)", "1a 2b")      # [["1a", "1", "a"], ["2b", "2", "b"]]
Re.replace("(\\w+)=(\\w+)", s, "$2:$1")     # every match ($1, ${name}, $$)
Re.replace("\\d+", s, |m| "<#{m[0]}>")      # by a function of [match, group 1, …]
Re.split(",\\s*", "a, b,c")                 # ["a", "b", "c"]
Re.escape("a.b")                            # "a\\.b"
```

### `Json`

```ruby
let conf = Json.parse(Fs.read("package.json"))   # objects → hashes, arrays → lists
conf["scripts"]["test"]
Json.parse?(text)                                 # nil if it is not JSON
Json.write({name: "a", tags: [1, 2]})             # "{\"name\":\"a\",\"tags\":[1,2]}"
Json.write(config, pretty: true)                  # indented by two spaces
```

- A number is read as an `int` when written as one (and it fits), a `float` otherwise.
- Written: hashes, records and objects (their fields, in order) as objects, lists and
  tuples as arrays, a variant as its value (an enum with values) or its name; a
  function, a non-finite float, or a structure that contains itself is an error.

### `Cli`: options and arguments

Declared; the help is made from the declarations.

```ruby
let o = Cli.parse(
  name: "deploy", about: "Deploys the app.", version: "1.2.0",
  options: [
    Cli.flag("force", short: "f", help: "Overwrite what exists"),
    Cli.option("port", short: "p", default: 8080, help: "Port"),
    Cli.option("tag", short: "t", many: true),
    Cli.option("env", choices: ["dev", "prod"], default: "dev"),
    Cli.option("token", required: true, env: "DEPLOY_TOKEN"),
    Cli.flag("dry-run"),
  ],
  args: [Cli.arg("target"), Cli.arg("files", many: true, optional: true)],
)
o.force       # false
o.port        # 8080: an int, as its default
o.tag         # [] (--tag a -t b: ["a", "b"])
o.dry_run     # "-" becomes "_"
o.target      # "prod"
o.files       # ["a.txt", "b.txt"]
```

- `Cli.flag(name, short:, help:, env:)`: `true` when given.
- `Cli.option(name, short:, help:, default:, kind:, many:, choices:, env:, required:,
  value:)`: takes a value, of the type of its `default:` (or `kind: "int"`, `"float"`,
  `"str"`); `nil` without one. `many:` repeatable (a list); `choices:` the values
  allowed; `env:` the variable read when it is not given (with `Caps::ENV`); `value:`
  its name in the help (`--port <n>`).
- `Cli.arg(name, help:, optional:, many:, default:)`: a positional argument; `many:`
  takes the rest (a list), the last one.
- Read as usual: `-fp 9000`, `-p9000`, `--port=9000`, `--` (what follows is arguments).
- `-h` / `--help` prints the help and ends the script; `--version` when `version:` is
  given. A wrong argument prints `deploy: unknown option -x`, the usage line, and ends
  the script with code 2. Wrong declarations (a name twice, `short: "h"`…) are errors.
- `argv:` reads that list instead of `Sys.args()`.

Sub-commands (`git commit …`), each with its own options and arguments; the options of
the commands around them are accepted too. The values join the record, the command's
name in `command`:

```ruby
let o = Cli.parse(name: "tool", options: [Cli.flag("verbose", short: "v")], commands: [
  Cli.command("build", about: "Builds", options: [Cli.flag("release")],
              args: [Cli.arg("target", default: "all")]),
  Cli.command("push", about: "Pushes", options: [Cli.option("token", required: true)]),
])
case o.command
  when "build" then print("building #{o.target}")
  when "push" then print("pushing")
end
```

### `Term`: the terminal

```ruby
print(Term.red("error:"), "disk full")      # also green yellow blue magenta cyan gray,
print(Term.bold(Term.green("ok")))          # bold dim italic underline
Term.strip(s)                               # without its colors
Term.is_tty()                               # the output is a terminal ("stderr", "stdin")
Term.width()                                # columns (80 if unknown)

let name = Term.ask("Name", default: "me")              # (Caps::STDIN)
let sure = Term.confirm("Delete #{n} files?", default: false)   # y, yes, n, no
let env = Term.choose("Environment", ["dev", "prod"])   # by number or by name
```

- Colors are on when the output is a terminal and `NO_COLOR` is not set (`FORCE_COLOR`
  turns them on anyway); otherwise the text comes back as is. `Term.set_color(true)`,
  `false`, or `nil` (decided again) instead; `Term.color()` tells.
- The questions are written on the error output, so that the output can be piped. At
  the end of the input, the default (`nil`, or `false` for `confirm`, without one).

### `Csv`

```ruby
let rows = Csv.parse(Fs.read("people.csv"))   # [{"name" => "Ann", "age" => "31"}, …]
Csv.parse(text, header: false)                # [["name", "age"], ["Ann", "31"], …]
Csv.parse(text, sep: ";")                     # also "\t"
Csv.write([{name: "Ann", age: 31}])           # "name,age\nAnn,31\n"
Csv.write([["a", "b,c"]], header: false)      # lists: no header; "a,\"b,c\"\n"
```

- RFC 4180: quoted fields (`""` within them, line breaks), `\n` or `\r\n` between rows;
  blank lines skipped. Fields are read as `str`.
- A row shorter than the header gives `nil` for what it lacks; a longer one is an error.
- Written: hashes or records (a header first, from the first row's keys) or lists;
  fields `str`, numbers, bools, `nil` (empty).

### `Base64`, `Hex`, `Digest`, `Uuid`

```ruby
Base64.encode("user:pass")                 # "dXNlcjpwYXNz" (url: true: - _ and no =)
Base64.decode(s)                           # either alphabet, = optional
Hex.encode("hi")                           # "6869"; Hex.decode("6869")
Digest.sha256("abc")                       # hex; also sha1, md5
Digest.file("release.tar.gz")              # as sha256sum (Caps::FS); "sha1", "md5"
Uuid.v4()                                  # random
Uuid.v7()                                  # starts with the time: sorts by creation
```

- What is decoded must be UTF-8 text (strings are text).
- SHA-1 and MD5 are there to compare with existing sums, not for security; nor are
  the ids secrets (they are unpredictable enough to be unique).

### `Time` and `Math`

```ruby
let t0 = Time.now()                         # seconds since 1970 (UTC), a float
Time.sleep(0.5)
print("took #{Time.now() - t0} s")
Time.format(t0)                             # "2026-11-28 14:03:59" (UTC by default)
Time.format(t0, "%F %T.%f")                 # %Y %m %d %H %M %S %f %j %u %a %b %F %T %z %Z %s %%
Time.format(t0, "%F %T %Z", tz: "local")    # "2026-11-28 15:03:59 CET"
Time.format(t0, "%T %z", tz: "America/New_York")
Time.parts(t0, tz: "Asia/Tokyo")            # {year, month, day, hour, minute, second, weekday, offset, zone}
Time.make(2026, 3, 29, 14, 30, tz: "Europe/Zurich")   # the instant of a date (hour, minute, second: 0)
Time.zone()                                 # the local zone: "Europe/Zurich"
Time.parse("2026-03-29T14:30:00+02:00")     # ISO 8601: the instant; also "2026-03-29", "… 14:30Z"
Time.parse("29/03/2026 14:30", "%d/%m/%Y %H:%M", tz: "local")   # the directives above, %Z excepted
Time.parse?(text)                           # nil if it cannot be read

Math::PI                                    # also Math::E
Math.sqrt(2)                                # also 2.sqrt(); sin cos tan asin acos atan atan2
Math.pow(2, 10)                             # 1024 (an int when both are and it fits)
Math.ln(x)                                  # also exp, log10, log2, hypot(3, 4)
Math.random()                               # [0, 1); not for secrets
Math.random_int(1, 6)                       # both included
Math.seed(42)                               # the same numbers each time
```

- `tz:` is `"UTC"` (the default), a fixed offset (`"+02:00"`, `"-0530"`), `"local"` (`TZ`,
  otherwise `/etc/localtime`), or a name of the system's database (`"Europe/Zurich"`,
  read from `/usr/share/zoneinfo`; `Caps::ENV`). Past dates follow the database's
  changes, future ones its rule.
- `Time.parse` takes a time without an offset in `tz:` (UTC by default); a space of the
  format matches any spaces; `%b` and `%a` read whole names or their first three letters,
  in any case.
- `Time.make` of a time the clocks skip (02:30 when they go forward) takes it as if
  they had not changed yet; of a time they go through twice, the first.

## Comments

```ruby
# single-line comment
```

## Annotations

> Inspired by [Crystal](https://crystal-lang.org/reference/1.22/syntax_and_semantics/annotations/index.html).

An annotation attaches metadata to a declaration. By itself it changes nothing at run time: it is read by the host Rust code (and, later, by macros).

### Declaration

An annotation is declared like a `type`: its arguments are therefore typed and checked.

```ruby
annotation Validate
  min: int? = nil
  max: int? = nil
end

annotation Column
  name: str? = nil
  primary: bool = false
end

annotation Tag                # no argument
end
```

### Application

`@[Name]` or `@[Name(args)]`, placed before the declaration. No conflict with `@field`: `@[` is a distinct token.

```ruby
@[Tag]
type Server
  @[Validate(min: 1, max: 65535)]
  port: int = 80

  @[Column(name: "host_name")]
  @[Deprecated("use address")]
  host: str = "localhost"
end

@[Deprecated("use add")]
def plus(a: int, b: int): int = a + b

def connect(@[Validate(min: 0)] timeout: int)
end

enum Protocol: str
  @[Deprecated]
  Ftp = "FTP"
  Tcp = "TCP"
end
```

- Targets: `type`, `class`, `enum`, enum variant, field, method, function, parameter.
- Named arguments (`min: 1`) or positional ones in field order (`Validate(1, 65535)`).
- Several annotations, including of the same type, on the same target.
- Arguments are checked before running, like a construction: unknown annotation,
  nonexistent field, argument type, missing required field.
- They are evaluated **when read** (from Rust), not at declaration; they are constants:
  they may use globals (`@[Limit(MAX + 2)]`), not local variables.

### Reading

In a macro (see [Macros](#macros)):

```ruby
macro validate_fields
  def validate(): [str]
    let errors: [str] = []
    {% for f in @type.fields %}
      {% if v = f.annotation(Validate) %}
        {% if v.min %}
          errors << "{{f.name}} < {{v.min}}" if @{{f.name}} < {{v.min}}
        {% end %}
      {% end %}
    {% end %}
    errors
  end
end
```

- `x.annotation(A)`: the last `A` annotation (or `nil`), on `@type`, a field, `@def` or
  a parameter.
- `x.annotations(A)` / `x.annotations()`: all `A` annotations / all of them.
- Arguments are read like fields: `v.min`, `v.max` (named or positional, in the order of
  the annotation's fields; the declared default otherwise, `nil` read as absent);
  `v.name`, `v.args` (all the arguments) when the annotation has no such field.
- `{% if v = … %}` binds `v` and tests it.

From Rust:

```rust
let ty = engine.type_info("Server")?;          // also: function_info, enum_info
for field in ty.fields() {
    if let Some(v) = field.annotation("Validate") {
        let min: Option<i64> = v.get("min")?;
    }
}
let doc = ty.doc();                              // text of @[Doc("…")]
let deprecated = ty.field("host").unwrap().deprecated(); // Some(Some("use address"))
```

`type_info`, `function_info` and `enum_info` return a description (fields with their type,
methods, parameters, variants with their value) that no longer depends on the engine. On
each element: `annotation(name)` (the last one), `annotations(name)`, `all_annotations()`,
`doc()`, `deprecated()`; on an annotation: `name()`, `fields()`, `get::<T>(field)`.

### Built-in annotations

| Annotation             | Effect                                                  |
|------------------------|---------------------------------------------------------|
| `@[Deprecated(msg?)]`  | warning on every use                                    |
| `@[Doc("…")]`          | documentation (alternative to comments)                 |

They are declared by the engine as ordinary annotations
(`Deprecated(message: str? = nil)`, `Doc(text: str)`).

The `Deprecated` warning is emitted by the checker, before running, on every use: call or
mention of a function, a type, an enum, a variant (`Protocol::Ftp`), read of a field or
passing it by name, method call, argument passed to a deprecated parameter — including
from a later script. From Rust: `engine.take_warnings()` or
`engine.set_warning_handler(…)`; the command line prints them on standard error.

```text
warning: `plus` is deprecated: use add
 --> script.mtu:17:7
   |
17 | print(plus(1, 2))
   |       ^^^^
```

## Macros

> Inspired by [Crystal](https://crystal-lang.org/reference/1.22/syntax_and_semantics/macros/index.html).

A macro runs **at parse time**: it receives the source code of its arguments (not their
values) and generates code that is parsed in place of its call.

- `{{ expr }}`: inserts a value into the generated code (an argument's source code, the
  characters of a string, the items of a list separated by `, `).
- `{% … %}`: logic run at expansion time: `{% for x in list %}`, `{% if c %}` /
  `{% elsif c %}` / `{% else %}`, `{% let x = expr %}`, each closed by `{% end %}`.

```ruby
macro getters(*names)
  {% for name in names %}
    def {{name}} = @{{name}}
  {% end %}
end

class User
  def init(@name: str, @email: str)
  end

  getters name, email         # generates: def name = @name / def email = @email
end
```

```ruby
macro derive_to_s
  def to_s: str
    {% let parts = @type.fields.map(|f| "#{f.name}=\#{@#{f.name}}") %}
    "{{@type.name}}({{parts.join(", ")}})"
  end
end

type Point
  x: int = 0
  y: int = 0
  derive_to_s
end

Point(x: 1).to_s()            # "Point(x=1, y=0)"
```

A call is expanded where it stands: as statements (in a block or at the top level), as
members (in the body of a type), or as an expression (`let a = twice(x)`: the generated
code is a `begin … end` whose value is the last expression).

### Declaration

- `macro name(a, b = default, *rest, c = default) … end`: `*rest` receives the
  remaining positional arguments as a list; a parameter after it is given by name only;
  a default value is source code, inserted when the argument is not given. The
  parentheses can be left out when there are no parameters.
- At the top level or in the body of a type; a macro is known from its declaration on,
  in the rest of the script, in later scripts of the same engine and in the files that
  `require` the file declaring it.

### Calls

- With parentheses, `prop(host, kind: str)`, or without: `prop host, kind: str` takes
  the arguments up to the end of the line (after a comma, the next line continues
  them); `derive_to_s` alone has none. Named arguments (`name: code`) come after the
  positional ones.
- A known macro's name always calls it (`one + 1` is the expansion of `one`, plus 1):
  it hides a variable or a function of the same name, except as the target of an
  assignment.

```ruby
macro prop(name, kind = int, default = 0)
  {{name}}: {{kind}} = {{default}}
end

type Config
  prop port, default: 8080
  prop host, kind: str, default: "localhost"
end
```

### Expressions in `{{ }}` and `{% %}`

- Names (parameters, `let`, loop variables), integers, `true`, `false`, `nil`, `[a, b]`,
  strings with `#{expr}` (`\#` for a literal `#`), `==`, `!=`, `+` (integers, lists,
  otherwise text), `and`, `or`, `not`.
- Methods: `.id` (an identifier), `.stringify` (a string literal of the source),
  `.map(|v| expr)`, `.join(sep)`, `.size`, `.first`, `.last`, `.empty?`, `.upper`,
  `.lower`, `.capitalize`.

### Context available in a macro

| Variable     | Content                                               |
|--------------|-------------------------------------------------------|
| `@type`      | in the body of a type, the type as declared before the call: `name`, `fields` (fields declared by `init(@x)` included), `methods`, `annotation(…)` |
| `@def`       | in the body of a method: `name`, `params`, `return_type`, `annotation(…)` |
| a field or a parameter | `name`, `type` (`any` if not annotated), `default` (`nil` if none), `annotation(…)` |
| `name.id`    | a node converted to an identifier                     |
| `node.stringify` | the source code of a node, as a `str`             |

### Rules

- The generated code must be valid on its own (no lone `when` outside a `case`).
- Hygiene: variables declared with `let` in the macro's own text are renamed
  (`tmp` → `tmp__m1`): they do not clash with the caller's. What `{{ }}` inserts is not
  renamed.
- Errors in the generated code point to the faulty generated line and name the macro and
  the line of its call; expansion stops at 32 nested levels (a recursive macro).

## Reserved words

`let def end if elsif else unless then case when while for in do break next return
module require private protected forall
begin rescue ensure raise super trait abstract include type class enum annotation macro true false nil and or not`

## Open questions

- Variance of generic types: compatible when their arguments are (covariant, like
  lists), which is lenient for a `Box(T)` that can be modified.
- Type arguments kept in each object (`Acc(int)`, as in C#), rather than only in the
  annotations (the JIT's use today): stricter checks at run time, at a cost in memory.
