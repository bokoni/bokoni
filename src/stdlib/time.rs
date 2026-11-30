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
        name: "Time::parse",
        cap: Caps::NONE,
        named: &["tz"],
        f: parse,
    },
    StdFn {
        name: "Time::parse?",
        cap: Caps::NONE,
        named: &["tz"],
        f: parse_opt,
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

const MONTH_NAMES: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];
const DAY_NAMES: [&str; 7] = [
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
    "sunday",
];

/// What a text gives of a date.
#[derive(Default)]
struct Read {
    year: Option<i64>,
    month: Option<i64>,
    day: Option<i64>,
    yday: Option<i64>,
    hour: i64,
    minute: i64,
    second: i64,
    frac: f64,
    offset: Option<i64>,
    epoch: Option<f64>,
}

struct Cursor<'a> {
    s: &'a [u8],
    pos: usize,
}

impl Cursor<'_> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.pos).copied()
    }

    fn eat(&mut self, c: u8) -> bool {
        if self.peek() == Some(c) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    /// `min` to `max` digits.
    fn num(&mut self, min: usize, max: usize, what: &str) -> Result<i64, String> {
        let start = self.pos;
        while self.pos - start < max && self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.pos += 1;
        }
        if self.pos - start < min {
            return Err(format!("expected the {what} at {start}"));
        }
        let t = std::str::from_utf8(&self.s[start..self.pos]).unwrap();
        t.parse().map_err(|_| format!("invalid {what} at {start}"))
    }

    /// The digits after a `.`, as a fraction of a second.
    fn frac(&mut self) -> Result<f64, String> {
        let start = self.pos;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.pos += 1;
        }
        if self.pos == start {
            return Err(format!("expected digits at {start}"));
        }
        let t = std::str::from_utf8(&self.s[start..self.pos]).unwrap();
        Ok(format!("0.{t}").parse().unwrap())
    }

    /// `Z`, `+02`, `+0200`, `+02:00`.
    fn offset(&mut self) -> Result<i64, String> {
        if self.eat(b'Z') || self.eat(b'z') {
            return Ok(0);
        }
        let sign = match self.peek() {
            Some(b'+') => 1,
            Some(b'-') => -1,
            _ => {
                return Err(format!(
                    "expected an offset (`Z`, `+02:00`) at {}",
                    self.pos
                ));
            }
        };
        self.pos += 1;
        let h = self.num(2, 2, "offset")?;
        let colon = self.eat(b':');
        let m = if colon || self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.num(2, 2, "offset")?
        } else {
            0
        };
        if h > 23 || m > 59 {
            return Err("invalid offset".into());
        }
        Ok(sign * (h * 3600 + m * 60))
    }

    /// One of `names` (whole or its first three letters), any case: its index.
    fn name(&mut self, names: &[&str], what: &str) -> Result<i64, String> {
        let rest = &self.s[self.pos..];
        let lower: Vec<u8> = rest.iter().take(9).map(u8::to_ascii_lowercase).collect();
        for (i, n) in names.iter().enumerate() {
            for len in [n.len(), 3] {
                if lower.starts_with(&n.as_bytes()[..len]) {
                    self.pos += len;
                    return Ok(i as i64);
                }
            }
        }
        Err(format!("expected a {what} name at {}", self.pos))
    }
}

/// ISO 8601: `2026-03-29`, then `T` (or a space) and `14:30`, `:05`, `.250`, then `Z` or
/// an offset.
fn read_iso(c: &mut Cursor) -> Result<Read, String> {
    let mut r = Read::default();
    let neg = c.eat(b'-');
    let y = c.num(4, 6, "year")?;
    r.year = Some(if neg { -y } else { y });
    if !c.eat(b'-') {
        return Err(format!("expected `-` at {}", c.pos));
    }
    r.month = Some(c.num(2, 2, "month")?);
    if !c.eat(b'-') {
        return Err(format!("expected `-` at {}", c.pos));
    }
    r.day = Some(c.num(2, 2, "day")?);
    if c.peek().is_none() {
        return Ok(r);
    }
    if !(c.eat(b'T') || c.eat(b't') || c.eat(b' ')) {
        return Err(format!("expected `T` at {}", c.pos));
    }
    r.hour = c.num(2, 2, "hour")?;
    if !c.eat(b':') {
        return Err(format!("expected `:` at {}", c.pos));
    }
    r.minute = c.num(2, 2, "minute")?;
    if c.eat(b':') {
        r.second = c.num(2, 2, "second")?;
        if c.eat(b'.') || c.eat(b',') {
            r.frac = c.frac()?;
        }
    }
    if c.peek().is_some() {
        r.offset = Some(c.offset()?);
    }
    Ok(r)
}

/// After `fmt` (the directives of `Time.format`, `%Z` excepted).
fn read_fmt(c: &mut Cursor, fmt: &str) -> Result<Read, String> {
    let mut r = Read::default();
    let mut f = fmt.chars();
    while let Some(ch) = f.next() {
        if ch.is_whitespace() {
            while c.peek().is_some_and(|b| b.is_ascii_whitespace()) {
                c.pos += 1;
            }
            continue;
        }
        if ch != '%' {
            let mut buf = [0; 4];
            for &b in ch.encode_utf8(&mut buf).as_bytes() {
                if !c.eat(b) {
                    return Err(format!("expected {ch:?} at {}", c.pos));
                }
            }
            continue;
        }
        match f.next() {
            Some('Y') => {
                let neg = c.eat(b'-');
                let y = c.num(1, 6, "year")?;
                r.year = Some(if neg { -y } else { y });
            }
            Some('m') => r.month = Some(c.num(1, 2, "month")?),
            Some('d') => r.day = Some(c.num(1, 2, "day")?),
            Some('H') => r.hour = c.num(1, 2, "hour")?,
            Some('M') => r.minute = c.num(1, 2, "minute")?,
            Some('S') => r.second = c.num(1, 2, "second")?,
            Some('f') => r.frac = c.frac()?,
            Some('j') => r.yday = Some(c.num(1, 3, "day of the year")?),
            Some('b') => r.month = Some(c.name(&MONTH_NAMES, "month")? + 1),
            Some('a') => {
                c.name(&DAY_NAMES, "day")?;
            }
            Some('u') => {
                c.num(1, 1, "weekday")?;
            }
            Some('F') => {
                let mut s = read_fmt(c, "%Y-%m-%d")?;
                (r.year, r.month, r.day) = (s.year.take(), s.month.take(), s.day.take());
            }
            Some('T') => {
                let s = read_fmt(c, "%H:%M:%S")?;
                (r.hour, r.minute, r.second) = (s.hour, s.minute, s.second);
            }
            Some('z') => r.offset = Some(c.offset()?),
            Some('s') => {
                let neg = c.eat(b'-');
                let n = c.num(1, 15, "seconds")? as f64;
                let fr = if c.eat(b'.') { c.frac()? } else { 0.0 };
                r.epoch = Some(if neg { -(n + fr) } else { n + fr });
            }
            Some('%') => {
                if !c.eat(b'%') {
                    return Err(format!("expected '%' at {}", c.pos));
                }
            }
            Some(o) => return Err(format!("`%{o}` cannot be read")),
            None => return Err("`%` at the end of the format".into()),
        }
    }
    Ok(r)
}

fn parse_impl(rt: &mut Runtime, a: &mut Args, opt: bool) -> R {
    a.at_most(2)?;
    let text = a.str(0)?;
    let fmt = a.opt_str(1)?;
    let z = tz_arg(rt, a)?;
    let mut c = Cursor {
        s: text.trim().as_bytes(),
        pos: 0,
    };
    let r = match &fmt {
        None => read_iso(&mut c),
        Some(f) => read_fmt(&mut c, f),
    }
    .and_then(|r| {
        if c.pos < c.s.len() {
            return Err(format!("unexpected text at {}", c.pos));
        }
        if let Some(e) = r.epoch {
            return Ok(e);
        }
        let y = r.year.unwrap_or(1970);
        if !(-100_000..=100_000).contains(&y) {
            return Err(format!("year out of range: {y}"));
        }
        let (m, d) = match (r.month, r.day, r.yday) {
            (None, None, Some(j)) => {
                let leap = tz::month_len(y, 2) == 29;
                if j < 1 || j > 365 + leap as i64 {
                    return Err(format!("invalid day of the year {j}"));
                }
                let mut m = 1;
                let mut left = j;
                while left > tz::month_len(y, m) {
                    left -= tz::month_len(y, m);
                    m += 1;
                }
                (m, left)
            }
            (m, d, _) => (m.unwrap_or(1), d.unwrap_or(1)),
        };
        if !(1..=12).contains(&m) {
            return Err(format!("invalid month {m}"));
        }
        if d < 1 || d > tz::month_len(y, m) {
            return Err(format!("invalid day {d} for {y}-{m:02}"));
        }
        // (A leap second, 60, is taken as the next minute's 0.)
        if r.hour > 24
            || r.minute > 59
            || r.second > 60
            || (r.hour == 24 && (r.minute, r.second, r.frac) != (0, 0, 0.0))
        {
            return Err(format!(
                "invalid time {}:{:02}:{:02}",
                r.hour, r.minute, r.second
            ));
        }
        let local =
            tz::days_from_civil(y, m, d) * 86_400 + r.hour * 3600 + r.minute * 60 + r.second;
        let utc = match r.offset {
            Some(o) => local - o,
            None => z.to_utc(local),
        };
        Ok(utc as f64 + r.frac)
    });
    match r {
        Ok(t) => Ok(Value::Float(t)),
        Err(_) if opt => Ok(Value::Nil),
        Err(e) => Err(a.err(format!("{text:?}: {e}"))),
    }
}

/// `Time.parse("2026-03-29T14:30:00Z")`: the instant (seconds since 1970) of an ISO 8601
/// date (`2026-03-29`, `2026-03-29 14:30`, `…:05.250`, `…+02:00`); `Time.parse(s, fmt)`:
/// after the directives of `Time.format` (`%Z` excepted; a space matches any spaces).
/// Without an offset in the text, the time is in `tz:` (UTC by default). `Time.parse?`:
/// `nil` if it cannot be read.
fn parse(rt: &mut Runtime, a: &mut Args) -> R {
    parse_impl(rt, a, false)
}

fn parse_opt(rt: &mut Runtime, a: &mut Args) -> R {
    parse_impl(rt, a, true)
}
