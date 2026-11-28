//! `Time`: the clock (seconds since 1970, UTC), waiting, dates.

use super::{Args, Caps, R, StdFn};
use crate::value::{Record, Value};
use crate::vm::Runtime;

pub(super) static FNS: &[StdFn] = &[
    StdFn {
        name: "Time::now",
        cap: Caps::NONE,
        named: &[],
        f: now,
    },
    StdFn {
        name: "Time::sleep",
        cap: Caps::NONE,
        named: &[],
        f: sleep,
    },
    StdFn {
        name: "Time::format",
        cap: Caps::NONE,
        named: &[],
        f: format,
    },
    StdFn {
        name: "Time::parts",
        cap: Caps::NONE,
        named: &[],
        f: parts,
    },
];

/// `Time.now()`: seconds since 1970-01-01 UTC, a `float` (to the microsecond).
fn now(_: &mut Runtime, a: &mut Args) -> R {
    a.at_most(0)?;
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64());
    Ok(Value::Float(t))
}

/// `Time.sleep(0.5)`: waits that many seconds.
fn sleep(_: &mut Runtime, a: &mut Args) -> R {
    a.at_most(1)?;
    let s = a.num(0)?;
    if !(0.0..=1e9).contains(&s) {
        return Err(a.err(format!("invalid duration {s}")));
    }
    std::thread::sleep(std::time::Duration::from_secs_f64(s));
    Ok(Value::Nil)
}

/// Date of `t` (UTC): year, month, day, hour, minute, second, weekday (1 = Monday), day
/// of the year, and the fraction of the second.
struct Civil {
    year: i64,
    month: i64,
    day: i64,
    hour: i64,
    minute: i64,
    second: i64,
    weekday: i64,
    yday: i64,
    frac: f64,
}

fn civil(t: f64) -> Civil {
    let secs = t.floor();
    let frac = t - secs;
    let secs = secs as i64;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // H. Hinnant, "chrono-compatible low-level date algorithms".
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + (month <= 2) as i64;
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    const BEFORE: [i64; 12] = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
    let yday = BEFORE[(month - 1) as usize] + day + (leap && month > 2) as i64;
    Civil {
        year,
        month,
        day,
        hour: rem / 3600,
        minute: rem % 3600 / 60,
        second: rem % 60,
        weekday: (days + 3).rem_euclid(7) + 1,
        yday,
        frac,
    }
}

fn time_arg(a: &Args) -> R<f64> {
    let t = a.num(0)?;
    if !t.is_finite() || t.abs() > 1e14 {
        return Err(a.err(format!("invalid time {t}")));
    }
    Ok(t)
}

/// `Time.format(t, "%Y-%m-%d %H:%M:%S")` (the default), in UTC: `%Y` `%m` `%d` `%H` `%M`
/// `%S`, `%f` the milliseconds, `%j` the day of the year, `%u` the weekday (1 = Monday),
/// `%a` / `%b` the day's and month's names (`Mon`, `Jan`), `%F` = `%Y-%m-%d`,
/// `%T` = `%H:%M:%S`, `%s` the seconds since 1970, `%%`.
fn format(_: &mut Runtime, a: &mut Args) -> R {
    a.at_most(2)?;
    let t = time_arg(a)?;
    let fmt = match a.opt(1) {
        Some(_) => a.str(1)?,
        None => "%Y-%m-%d %H:%M:%S".to_string(),
    };
    let c = civil(t);
    const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let mut out = String::new();
    let mut it = fmt.chars();
    while let Some(ch) = it.next() {
        if ch != '%' {
            out.push(ch);
            continue;
        }
        match it.next() {
            Some('Y') => out.push_str(&format!("{:04}", c.year)),
            Some('m') => out.push_str(&format!("{:02}", c.month)),
            Some('d') => out.push_str(&format!("{:02}", c.day)),
            Some('H') => out.push_str(&format!("{:02}", c.hour)),
            Some('M') => out.push_str(&format!("{:02}", c.minute)),
            Some('S') => out.push_str(&format!("{:02}", c.second)),
            Some('f') => out.push_str(&format!("{:03}", ((c.frac * 1000.0) as i64).min(999))),
            Some('j') => out.push_str(&format!("{:03}", c.yday)),
            Some('u') => out.push_str(&c.weekday.to_string()),
            Some('a') => out.push_str(DAYS[(c.weekday - 1) as usize]),
            Some('b') => out.push_str(MONTHS[(c.month - 1) as usize]),
            Some('F') => out.push_str(&format!("{:04}-{:02}-{:02}", c.year, c.month, c.day)),
            Some('T') => out.push_str(&format!("{:02}:{:02}:{:02}", c.hour, c.minute, c.second)),
            Some('s') => out.push_str(&(t.floor() as i64).to_string()),
            Some('%') => out.push('%'),
            Some(o) => return Err(a.err(format!("unknown format `%{o}`"))),
            None => return Err(a.err("`%` at the end of the format")),
        }
    }
    Ok(Value::str(&out))
}

/// `Time.parts(t)`: `{year, month, day, hour, minute, second, weekday}` (UTC; weekday
/// 1 = Monday).
fn parts(rt: &mut Runtime, a: &mut Args) -> R {
    a.at_most(1)?;
    let c = civil(time_arg(a)?);
    let mut f = |n: &str, v: i64| (rt.interner.intern(n), Value::Int(v));
    let fields = vec![
        f("year", c.year),
        f("month", c.month),
        f("day", c.day),
        f("hour", c.hour),
        f("minute", c.minute),
        f("second", c.second),
        f("weekday", c.weekday),
    ];
    let v = Value::Record(std::rc::Rc::new(std::cell::RefCell::new(Record { fields })));
    crate::gc::track(&v);
    Ok(v)
}
