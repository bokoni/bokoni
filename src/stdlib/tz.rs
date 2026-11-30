//! Time zones: the system's database (TZif files, `/usr/share/zoneinfo`), the local
//! zone (`TZ`, `/etc/localtime`), fixed offsets (`+02:00`), UTC.
//!
//! A TZif file lists the zone's past changes of offset; after the last one, the POSIX
//! rule at its end (`CET-1CEST,M3.5.0,M10.5.0/3`) gives the following years.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// An offset from UTC and what it is called (`CEST`).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Local {
    /// Seconds east of UTC.
    pub offset: i64,
    pub abbr: String,
    pub dst: bool,
}

/// A daylight saving rule of the POSIX form.
#[derive(Clone, Debug)]
struct Rule {
    std: Local,
    /// Daylight saving time: its offset, when it starts and ends (in local time).
    dst: Option<(Local, Day, i64, Day, i64)>,
}

/// A day of the year in a POSIX rule.
#[derive(Clone, Copy, Debug)]
enum Day {
    /// `Jn`: 1 to 365, February 29th never counted.
    Julian(i64),
    /// `n`: 0 to 365.
    Zero(i64),
    /// `Mm.w.d`: day `d` (0 = Sunday) of week `w` (5: the last) of month `m`.
    Month(i64, i64, i64),
}

#[derive(Debug)]
pub(super) struct Zone {
    /// Instants (UTC seconds) the offset changes at, and the offset from then on.
    transitions: Vec<(i64, usize)>,
    types: Vec<Local>,
    rule: Option<Rule>,
}

/// Days since 1970-01-01 of a date (proleptic Gregorian).
pub(super) fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub(super) fn is_leap(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

pub(super) fn month_len(y: i64, m: i64) -> i64 {
    match m {
        2 if is_leap(y) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// The year of a UTC instant.
fn year_of(t: i64) -> i64 {
    let days = t.div_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    yoe + era * 400 + (month <= 2) as i64
}

impl Day {
    /// Days since 1970 of this day in year `y`.
    fn in_year(self, y: i64) -> i64 {
        let jan1 = days_from_civil(y, 1, 1);
        match self {
            Day::Julian(n) => jan1 + n - 1 + (is_leap(y) && n >= 60) as i64,
            Day::Zero(n) => jan1 + n,
            Day::Month(m, w, d) => {
                let first = days_from_civil(y, m, 1);
                // (1970-01-01 was a Thursday.)
                let wd = (first + 4).rem_euclid(7);
                let mut day = first + (d - wd).rem_euclid(7) + (w - 1) * 7;
                while day >= first + month_len(y, m) {
                    day -= 7;
                }
                day
            }
        }
    }
}

impl Rule {
    fn at(&self, t: i64) -> Local {
        let Some((dst, start, st, end, et)) = &self.dst else {
            return self.std.clone();
        };
        let y = year_of(t + self.std.offset);
        // Each change in the local time in effect before it.
        let s = start.in_year(y) * 86_400 + st - self.std.offset;
        let e = end.in_year(y) * 86_400 + et - dst.offset;
        let summer = if s < e {
            s <= t && t < e
        } else {
            !(e <= t && t < s)
        };
        if summer {
            dst.clone()
        } else {
            self.std.clone()
        }
    }

    fn offsets(&self) -> Vec<i64> {
        let mut v = vec![self.std.offset];
        if let Some((d, ..)) = &self.dst {
            v.push(d.offset);
        }
        v
    }
}

/// Reads a POSIX TZ rule (`CET-1CEST,M3.5.0,M10.5.0/3`).
fn parse_rule(s: &str) -> Option<Rule> {
    let b = s.as_bytes();
    let mut i = 0;
    let name = |i: &mut usize| -> Option<String> {
        if b.get(*i) == Some(&b'<') {
            let end = s[*i..].find('>')? + *i;
            let n = s[*i + 1..end].to_string();
            *i = end + 1;
            return Some(n);
        }
        let start = *i;
        while b.get(*i).is_some_and(u8::is_ascii_alphabetic) {
            *i += 1;
        }
        (*i - start >= 3).then(|| s[start..*i].to_string())
    };
    // `[+-]hh[:mm[:ss]]`, in seconds.
    let hms = |i: &mut usize| -> Option<i64> {
        let neg = match b.get(*i) {
            Some(b'-') => {
                *i += 1;
                true
            }
            Some(b'+') => {
                *i += 1;
                false
            }
            _ => false,
        };
        let mut total = 0;
        for (k, mult) in [3600, 60, 1].into_iter().enumerate() {
            if k > 0 {
                if b.get(*i) != Some(&b':') {
                    break;
                }
                *i += 1;
            }
            let start = *i;
            while b.get(*i).is_some_and(u8::is_ascii_digit) {
                *i += 1;
            }
            let n: i64 = s.get(start..*i)?.parse().ok()?;
            total += n * mult;
        }
        Some(if neg { -total } else { total })
    };
    let std_name = name(&mut i)?;
    // (POSIX offsets are west of UTC: `CET-1` is UTC+1.)
    let std_off = -hms(&mut i)?;
    let std = Local {
        offset: std_off,
        abbr: std_name,
        dst: false,
    };
    if i >= b.len() {
        return Some(Rule { std, dst: None });
    }
    let dst_name = name(&mut i)?;
    let dst_off = if b.get(i).is_some_and(|c| *c != b',') {
        -hms(&mut i)?
    } else {
        std_off + 3600
    };
    let day = |i: &mut usize| -> Option<(Day, i64)> {
        if b.get(*i) != Some(&b',') {
            return None;
        }
        *i += 1;
        let num = |i: &mut usize| -> Option<i64> {
            let start = *i;
            while b.get(*i).is_some_and(u8::is_ascii_digit) {
                *i += 1;
            }
            s.get(start..*i)?.parse().ok()
        };
        let d = match b.get(*i) {
            Some(b'M') => {
                *i += 1;
                let m = num(i)?;
                (b.get(*i) == Some(&b'.')).then_some(())?;
                *i += 1;
                let w = num(i)?;
                (b.get(*i) == Some(&b'.')).then_some(())?;
                *i += 1;
                Day::Month(m, w, num(i)?)
            }
            Some(b'J') => {
                *i += 1;
                Day::Julian(num(i)?)
            }
            _ => Day::Zero(num(i)?),
        };
        let time = if b.get(*i) == Some(&b'/') {
            *i += 1;
            hms(i)?
        } else {
            7200
        };
        Some((d, time))
    };
    let (start, st) = day(&mut i)?;
    let (end, et) = day(&mut i)?;
    let dst = Local {
        offset: dst_off,
        abbr: dst_name,
        dst: true,
    };
    Some(Rule {
        std,
        dst: Some((dst, start, st, end, et)),
    })
}

/// Reads a TZif file.
fn parse_tzif(data: &[u8]) -> Option<Zone> {
    if !data.starts_with(b"TZif") {
        return None;
    }
    let be32 = |p: usize| -> Option<u32> {
        Some(u32::from_be_bytes(data.get(p..p + 4)?.try_into().ok()?))
    };
    let counts = |at: usize| -> Option<[usize; 6]> {
        let mut c = [0; 6];
        for (k, x) in c.iter_mut().enumerate() {
            *x = be32(at + 20 + 4 * k)? as usize;
        }
        Some(c)
    };
    let version = data[4];
    let [isut, isstd, leap, timecnt, typecnt, charcnt] = counts(0)?;
    // Header of the block read.
    let mut hdr = 0;
    let mut wide = false;
    if version >= b'2' {
        // The second block, with 64-bit times.
        hdr = 44 + timecnt * 5 + typecnt * 6 + charcnt + leap * 8 + isstd + isut;
        if data.get(hdr..hdr + 4) != Some(b"TZif") {
            return None;
        }
        wide = true;
    }
    let [isut, isstd, leap, timecnt, typecnt, charcnt] = counts(hdr)?;
    let tsize = if wide { 8 } else { 4 };
    let times_at = hdr + 44;
    let idx_at = times_at + timecnt * tsize;
    let types_at = idx_at + timecnt;
    let chars_at = types_at + typecnt * 6;
    let end = chars_at + charcnt + leap * (tsize + 4) + isstd + isut;
    let chars = data.get(chars_at..chars_at + charcnt)?;
    let mut types = Vec::new();
    for k in 0..typecnt {
        let p = types_at + k * 6;
        let off = i32::from_be_bytes(data.get(p..p + 4)?.try_into().ok()?) as i64;
        let dst = *data.get(p + 4)? != 0;
        let ai = *data.get(p + 5)? as usize;
        let abbr = chars
            .get(ai..)?
            .split(|&c| c == 0)
            .next()
            .map(|a| String::from_utf8_lossy(a).into_owned())?;
        types.push(Local {
            offset: off,
            abbr,
            dst,
        });
    }
    let mut transitions = Vec::new();
    for k in 0..timecnt {
        let p = times_at + k * tsize;
        let t = if wide {
            i64::from_be_bytes(data.get(p..p + 8)?.try_into().ok()?)
        } else {
            i32::from_be_bytes(data.get(p..p + 4)?.try_into().ok()?) as i64
        };
        let ty = *data.get(idx_at + k)? as usize;
        if ty >= types.len() {
            return None;
        }
        transitions.push((t, ty));
    }
    let rule = if wide {
        data.get(end..)
            .and_then(|f| std::str::from_utf8(f).ok())
            .map(|f| f.trim_matches('\n'))
            .filter(|f| !f.is_empty())
            .and_then(parse_rule)
    } else {
        None
    };
    if types.is_empty() {
        return None;
    }
    Some(Zone {
        transitions,
        types,
        rule,
    })
}

impl Zone {
    fn fixed(name: &str, offset: i64) -> Zone {
        Zone {
            transitions: Vec::new(),
            types: vec![Local {
                offset,
                abbr: name.to_string(),
                dst: false,
            }],
            rule: None,
        }
    }

    /// The local time in effect at `t` (UTC seconds).
    pub fn at(&self, t: i64) -> Local {
        let k = self.transitions.partition_point(|(at, _)| *at <= t);
        if k == 0 {
            // Before the first change: the first standard time listed.
            if self.transitions.is_empty()
                && let Some(r) = &self.rule
            {
                return r.at(t);
            }
            return self
                .types
                .iter()
                .find(|l| !l.dst)
                .unwrap_or(&self.types[0])
                .clone();
        }
        if k == self.transitions.len()
            && let Some(r) = &self.rule
        {
            return r.at(t);
        }
        self.types[self.transitions[k - 1].1].clone()
    }

    /// The UTC instant of a local time (seconds as if it were UTC). Of two (when the
    /// clocks go back), the first; in a gap (when they go forward), as if the change
    /// had not happened yet.
    pub fn to_utc(&self, local: i64) -> i64 {
        let mut offsets: Vec<i64> = self.types.iter().map(|l| l.offset).collect();
        if let Some(r) = &self.rule {
            offsets.extend(r.offsets());
        }
        offsets.sort_unstable();
        offsets.dedup();
        let mut found: Option<i64> = None;
        for off in offsets {
            let t = local - off;
            if self.at(t).offset == off {
                found = Some(found.map_or(t, |f| f.min(t)));
            }
        }
        found.unwrap_or_else(|| local - self.at(local - 86_400).offset)
    }
}

thread_local! {
    static ZONES: RefCell<HashMap<String, Rc<Zone>>> = RefCell::new(HashMap::new());
}

const ZONEINFO: [&str; 3] = [
    "/usr/share/zoneinfo",
    "/usr/lib/zoneinfo",
    "/usr/share/lib/zoneinfo",
];

/// `+02:00`, `-0530`, `+5`: a fixed offset.
fn fixed_offset(s: &str) -> Option<i64> {
    let (sign, rest) = match s.as_bytes().first()? {
        b'+' => (1, &s[1..]),
        b'-' => (-1, &s[1..]),
        _ => return None,
    };
    let digits: String = rest.chars().filter(|c| *c != ':').collect();
    if digits.is_empty() || digits.len() > 4 || !digits.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let (h, m) = if digits.len() <= 2 {
        (digits.parse::<i64>().ok()?, 0)
    } else {
        let (h, m) = digits.split_at(digits.len() - 2);
        (h.parse::<i64>().ok()?, m.parse::<i64>().ok()?)
    };
    if h > 24 || m > 59 {
        return None;
    }
    Some(sign * (h * 3600 + m * 60))
}

/// Whether a zone is found without the system's database (no capability needed).
pub(super) fn is_builtin(name: &str) -> bool {
    matches!(name, "UTC" | "Z" | "GMT") || fixed_offset(name).is_some()
}

/// The name of the local zone (`TZ`, or where `/etc/localtime` points).
pub(super) fn local_name() -> String {
    if let Ok(tz) = std::env::var("TZ") {
        let tz = tz.trim_start_matches(':');
        if !tz.is_empty() {
            return tz.to_string();
        }
    }
    if let Ok(target) = std::fs::read_link("/etc/localtime") {
        let t = target.to_string_lossy();
        if let Some(i) = t.find("zoneinfo/") {
            return t[i + 9..].to_string();
        }
    }
    "UTC".to_string()
}

fn load(name: &str) -> Result<Zone, String> {
    if matches!(name, "UTC" | "Z" | "GMT") {
        return Ok(Zone::fixed("UTC", 0));
    }
    if let Some(off) = fixed_offset(name) {
        return Ok(Zone::fixed(name, off));
    }
    let unknown = || format!("unknown time zone `{name}`");
    if name == "local" {
        let n = local_name();
        if n.starts_with('/') {
            let data = std::fs::read(&n).map_err(|e| format!("{n}: {e}"))?;
            return parse_tzif(&data).ok_or_else(unknown);
        }
        if let Ok(z) = load(&n) {
            return Ok(z);
        }
        // `TZ` itself a rule (`CET-1CEST,M3.5.0,M10.5.0/3`), or the file of the system.
        if let Some(r) = parse_rule(&n) {
            return Ok(Zone {
                transitions: Vec::new(),
                types: vec![r.std.clone()],
                rule: Some(r),
            });
        }
        let data = std::fs::read("/etc/localtime").map_err(|_| unknown())?;
        return parse_tzif(&data).ok_or_else(unknown);
    }
    // A name of the database: no way out of it.
    let valid = !name.is_empty()
        && !name.starts_with('/')
        && name
            .split('/')
            .all(|p| !p.is_empty() && p != "." && p != "..")
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"/_-+".contains(&c));
    if !valid {
        return Err(unknown());
    }
    let mut dirs: Vec<String> = std::env::var("TZDIR").ok().into_iter().collect();
    dirs.extend(ZONEINFO.iter().map(|d| d.to_string()));
    for d in dirs {
        if let Ok(data) = std::fs::read(format!("{d}/{name}")) {
            return parse_tzif(&data).ok_or_else(unknown);
        }
    }
    Err(unknown())
}

/// The zone called `name` (`"Europe/Zurich"`, `"local"`, `"UTC"`, `"+02:00"`), read once.
pub(super) fn zone(name: &str) -> Result<Rc<Zone>, String> {
    if let Some(z) = ZONES.with(|z| z.borrow().get(name).cloned()) {
        return Ok(z);
    }
    let z = Rc::new(load(name)?);
    ZONES.with(|zs| zs.borrow_mut().insert(name.to_string(), z.clone()));
    Ok(z)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn posix_rules() {
        let r = parse_rule("CET-1CEST,M3.5.0,M10.5.0/3").unwrap();
        // 2026-07-01 12:00 UTC: summer; 2026-01-15: winter.
        assert_eq!(r.at(1_782_907_200).abbr, "CEST");
        assert_eq!(r.at(1_782_907_200).offset, 7200);
        assert_eq!(r.at(1_768_478_400).offset, 3600);
        // 2026-03-29 01:00 UTC: the change (02:00 CET → 03:00 CEST).
        assert_eq!(r.at(1_774_746_000 - 1).offset, 3600);
        assert_eq!(r.at(1_774_746_000).offset, 7200);
        // Southern hemisphere: summer from October to April.
        let s = parse_rule("<-03>3<-02>,M10.1.0/0,M3.3.0/0").unwrap();
        assert_eq!(s.std.offset, -3 * 3600);
        assert!(s.at(1_768_478_400).dst);
        assert!(!s.at(1_782_907_200).dst);
        let f = parse_rule("EST5").unwrap();
        assert_eq!(f.at(0).offset, -5 * 3600);
        assert!(parse_rule("x").is_none());
    }

    #[test]
    fn dates() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2000, 3, 1), 11_017);
        assert_eq!(
            Day::Month(3, 5, 0).in_year(2026),
            days_from_civil(2026, 3, 29)
        );
        assert_eq!(
            Day::Month(10, 5, 0).in_year(2026),
            days_from_civil(2026, 10, 25)
        );
        assert_eq!(Day::Julian(60).in_year(2024), days_from_civil(2024, 3, 1));
        assert_eq!(fixed_offset("+02:00"), Some(7200));
        assert_eq!(fixed_offset("-0530"), Some(-19_800));
        assert_eq!(fixed_offset("+5"), Some(18_000));
        assert_eq!(fixed_offset("2"), None);
    }

    #[test]
    fn system_zone() {
        // (Only where the system has its database.)
        let Ok(z) = zone("Europe/Zurich") else {
            return;
        };
        assert_eq!(z.at(0).offset, 3600);
        assert_eq!(z.at(days_from_civil(1981, 6, 1) * 86_400).abbr, "CEST");
        // After the last change listed: the rule.
        assert_eq!(z.at(days_from_civil(2090, 7, 1) * 86_400).offset, 7200);
        assert_eq!(z.at(days_from_civil(2090, 12, 1) * 86_400).abbr, "CET");
        assert!(zone("../etc/passwd").is_err());
        assert!(zone("Nowhere/City").is_err());
    }

    #[test]
    fn local_times_to_utc() {
        let z = Zone {
            transitions: Vec::new(),
            types: vec![],
            rule: parse_rule("CET-1CEST,M3.5.0,M10.5.0/3"),
        };
        let mut z = z;
        z.types.push(z.rule.as_ref().unwrap().std.clone());
        let local = |y: i64, m: i64, d: i64, h: i64| days_from_civil(y, m, d) * 86_400 + h * 3600;
        assert_eq!(z.to_utc(local(2026, 7, 1, 14)), 1_782_907_200);
        // Twice 02:30 on 2026-10-25: the first (still CEST).
        let t = z.to_utc(local(2026, 10, 25, 2) + 1800);
        assert_eq!(z.at(t).offset, 7200);
        // 02:30 on 2026-03-29 does not exist: as if still CET (03:30 CEST).
        let t = z.to_utc(local(2026, 3, 29, 2) + 1800);
        assert_eq!(t, local(2026, 3, 29, 1) + 1800);
    }
}
