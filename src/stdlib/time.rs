//! `Time`: the clock (seconds since 1970, UTC), waiting, dates in a time zone (UTC by
//! default; `tz: "local"`, `"Europe/Zurich"`, `"+02:00"`).

use super::tz::{self, Zone};
use super::{Args, Caps, R, StdFn};
use crate::value::{Record, Value};
use crate::vm::Runtime;
use std::rc::Rc;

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
        named: &["tz"],
        f: format,
    },
    StdFn {
        name: "Time::parts",
        cap: Caps::NONE,
        named: &["tz"],
        f: parts,
    },
    StdFn {
        name: "Time::make",
        cap: Caps::NONE,
        named: &["tz"],
        f: make,
    },
    StdFn {
        name: "Time::zone",
        cap: Caps::ENV,
        named: &[],
        f: zone,
    },
];

/// The zone of `tz:` (UTC without it). The system's zones need `Caps::ENV`.
fn tz_arg(rt: &mut Runtime, a: &mut Args) -> R<Rc<Zone>> {
    let name = match &a.named(rt, "tz") {
        None | Some(Value::Nil) => "UTC".to_string(),
        Some(Value::Str(s)) => s.to_string(),
        Some(v) => return Err(a.err(format!("`tz:` must be a str, got {}", v.type_name()))),
    };
    if !tz::is_builtin(&name) && !rt.caps.contains(Caps::ENV) {
        return Err(a.err(format!(
            "time zone `{name}`: the host does not allow access to the system's time zones \
             (`Caps::ENV`)"
        )));
    }
    tz::zone(&name).map_err(|e| a.err(e))
}

/// The local time of `t` in `z`, as seconds since 1970 of that clock, and the offset.
fn local(z: &Zone, t: f64) -> (f64, tz::Local) {
    let l = z.at(t.floor() as i64);
    (t + l.offset as f64, l)
}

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

/// `Time.format(t, "%Y-%m-%d %H:%M:%S", tz:)` (that format by default): `%Y` `%m` `%d`
/// `%H` `%M` `%S`, `%f` the milliseconds, `%j` the day of the year, `%u` the weekday
/// (1 = Monday), `%a` / `%b` the day's and month's names (`Mon`, `Jan`), `%F` =
/// `%Y-%m-%d`, `%T` = `%H:%M:%S`, `%z` the offset (`+0200`), `%Z` its name (`CEST`), `%s`
/// the seconds since 1970, `%%`.
fn format(rt: &mut Runtime, a: &mut Args) -> R {
    a.at_most(2)?;
    let t = time_arg(a)?;
    let z = tz_arg(rt, a)?;
    let fmt = match a.opt(1) {
        Some(_) => a.str(1)?,
        None => "%Y-%m-%d %H:%M:%S".to_string(),
    };
    let (lt, l) = local(&z, t);
    let c = civil(lt);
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
            Some('z') => {
                let o = l.offset.abs();
                let sign = if l.offset < 0 { '-' } else { '+' };
                out.push_str(&format!("{sign}{:02}{:02}", o / 3600, o % 3600 / 60));
            }
            Some('Z') => out.push_str(&l.abbr),
            Some('%') => out.push('%'),
            Some(o) => return Err(a.err(format!("unknown format `%{o}`"))),
            None => return Err(a.err("`%` at the end of the format")),
        }
    }
    Ok(Value::str(&out))
}

/// `Time.parts(t, tz:)`: `{year, month, day, hour, minute, second, weekday, offset,
/// zone}` (weekday 1 = Monday; offset in seconds east of UTC, zone its name: `CEST`).
fn parts(rt: &mut Runtime, a: &mut Args) -> R {
    a.at_most(1)?;
    let t = time_arg(a)?;
    let z = tz_arg(rt, a)?;
    let (lt, l) = local(&z, t);
    let c = civil(lt);
    let mut f = |n: &str, v: Value| (rt.interner.intern(n), v);
    let fields = vec![
        f("year", Value::Int(c.year)),
        f("month", Value::Int(c.month)),
        f("day", Value::Int(c.day)),
        f("hour", Value::Int(c.hour)),
        f("minute", Value::Int(c.minute)),
        f("second", Value::Int(c.second)),
        f("weekday", Value::Int(c.weekday)),
        f("offset", Value::Int(l.offset)),
        f("zone", Value::str(&l.abbr)),
    ];
    let v = Value::Record(std::rc::Rc::new(std::cell::RefCell::new(Record { fields })));
    crate::gc::track(&v);
    Ok(v)
}

/// `Time.make(2026, 3, 29, 14, 30, 0, tz: "Europe/Zurich")`: the instant (seconds since
/// 1970) of that date; hour, minute, second 0 by default. A time the clocks skip is
/// taken as if they had not changed yet; one they go through twice, the first.
fn make(rt: &mut Runtime, a: &mut Args) -> R {
    a.at_most(6)?;
    let y = a.int(0)?;
    let m = a.int(1)?;
    let d = a.int(2)?;
    let h = a.opt_int(3)?.unwrap_or(0);
    let mi = a.opt_int(4)?.unwrap_or(0);
    let sec = match a.opt(5) {
        Some(_) => a.num(5)?,
        None => 0.0,
    };
    if !(-100_000..=100_000).contains(&y) {
        return Err(a.err(format!("year out of range: {y}")));
    }
    if !(1..=12).contains(&m) {
        return Err(a.err(format!("invalid month {m}")));
    }
    if d < 1 || d > tz::month_len(y, m) {
        return Err(a.err(format!("invalid day {d} for {y}-{m:02}")));
    }
    if !(0..24).contains(&h) || !(0..60).contains(&mi) || !(0.0..60.0).contains(&sec) {
        return Err(a.err(format!("invalid time {h}:{mi:02}:{sec:02}")));
    }
    let z = tz_arg(rt, a)?;
    let whole = sec.floor();
    let local = tz::days_from_civil(y, m, d) * 86_400 + h * 3600 + mi * 60 + whole as i64;
    Ok(Value::Float(z.to_utc(local) as f64 + (sec - whole)))
}

/// `Time.zone()`: the name of the local time zone (`"Europe/Zurich"`).
fn zone(_: &mut Runtime, a: &mut Args) -> R {
    a.at_most(0)?;
    Ok(Value::str(&tz::local_name()))
}
