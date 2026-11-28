//! `Math`: functions of numbers (an `int` taken as a `float`), random numbers;
//! `Math::PI`, `Math::E`.

use super::{Args, Caps, R, StdFn};
use crate::value::Value;
use crate::vm::Runtime;
use std::cell::Cell;

macro_rules! unary {
    ($($name:literal => $f:ident),* $(,)?) => {
        $(fn $f(_: &mut Runtime, a: &mut Args) -> R {
            a.at_most(1)?;
            Ok(Value::Float(a.num(0)?.$f()))
        })*
    };
}

unary! {
    "sin" => sin, "cos" => cos, "tan" => tan, "asin" => asin, "acos" => acos, "atan" => atan,
    "exp" => exp, "ln" => ln, "log10" => log10, "log2" => log2, "sqrt" => sqrt,
}

macro_rules! fns {
    ($($name:literal => $f:ident),* $(,)?) => {
        pub(super) static FNS: &[StdFn] = &[$(StdFn {
            name: $name,
            cap: Caps::NONE,
            named: &[],
            f: $f,
        }),*];
    };
}

fns! {
    "Math::sin" => sin, "Math::cos" => cos, "Math::tan" => tan, "Math::asin" => asin,
    "Math::acos" => acos, "Math::atan" => atan, "Math::atan2" => atan2, "Math::exp" => exp,
    "Math::ln" => ln, "Math::log10" => log10, "Math::log2" => log2, "Math::pow" => pow,
    "Math::hypot" => hypot, "Math::random" => random, "Math::random_int" => random_int,
    "Math::seed" => seed, "Math::sqrt" => sqrt,
}

/// The constants of the module.
pub(super) fn constants() -> Vec<(&'static str, Value)> {
    vec![
        ("Math::PI", Value::Float(std::f64::consts::PI)),
        ("Math::E", Value::Float(std::f64::consts::E)),
    ]
}

/// `Math.atan2(y, x)`.
fn atan2(_: &mut Runtime, a: &mut Args) -> R {
    a.at_most(2)?;
    Ok(Value::Float(a.num(0)?.atan2(a.num(1)?)))
}

/// `Math.pow(2, 10)`: an `int` if both are and it fits, a `float` otherwise.
fn pow(_: &mut Runtime, a: &mut Args) -> R {
    a.at_most(2)?;
    if let (Some(Value::Int(b)), Some(Value::Int(e))) = (a.opt(0), a.opt(1))
        && let Ok(e) = u32::try_from(*e)
        && let Some(r) = b.checked_pow(e)
    {
        return Ok(Value::Int(r));
    }
    Ok(Value::Float(a.num(0)?.powf(a.num(1)?)))
}

fn hypot(_: &mut Runtime, a: &mut Args) -> R {
    a.at_most(2)?;
    Ok(Value::Float(a.num(0)?.hypot(a.num(1)?)))
}

thread_local! {
    /// State of the generator (xorshift64*), seeded from the clock.
    static RNG: Cell<u64> = Cell::new({
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as u64);
        (t ^ 0x9E37_79B9_7F4A_7C15) | 1
    });
}

fn next() -> u64 {
    RNG.with(|r| {
        let mut x = r.get();
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        r.set(x);
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    })
}

/// `Math.random()`: a `float` in `[0, 1)` (not for secrets).
fn random(_: &mut Runtime, a: &mut Args) -> R {
    a.at_most(0)?;
    Ok(Value::Float((next() >> 11) as f64 / (1u64 << 53) as f64))
}

/// `Math.random_int(1, 6)`: an `int` between both, included.
fn random_int(_: &mut Runtime, a: &mut Args) -> R {
    a.at_most(2)?;
    let (lo, hi) = (a.int(0)?, a.int(1)?);
    if lo > hi {
        return Err(a.err(format!("empty range {lo}..{hi}")));
    }
    let span = (hi as i128 - lo as i128 + 1) as u128;
    let r = (next() as u128 * span) >> 64;
    Ok(Value::Int((lo as i128 + r as i128) as i64))
}

/// `Math.seed(42)`: the same numbers from now on, each time.
fn seed(_: &mut Runtime, a: &mut Args) -> R {
    a.at_most(1)?;
    let s = a.int(0)? as u64;
    RNG.with(|r| r.set((s ^ 0x9E37_79B9_7F4A_7C15) | 1));
    Ok(Value::Nil)
}
