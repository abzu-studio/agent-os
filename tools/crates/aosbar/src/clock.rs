//! Local wall-clock time without a date/time crate.
//!
//! Reads /etc/localtime (TZif) once. Times covered by the transition table
//! use it; later times use the POSIX TZ rule in the footer (Arch ships
//! "slim" TZif files, so the footer matters for every DST zone).

use std::time::{SystemTime, UNIX_EPOCH};

pub struct Zone {
    transitions: Vec<(i64, i32)>, // (utc time, utc offset after it)
    initial: i32,
    rule: Option<Rule>,
}

struct Rule {
    std: i32,
    dst: Option<Dst>,
}

struct Dst {
    off: i32,
    start: (Date, i32),
    end: (Date, i32),
}

/// `Mm.w.d`: month, week (5 = last), weekday (0 = Sunday).
#[derive(Clone, Copy)]
struct Date(u32, u32, u32);

impl Zone {
    pub fn load() -> Self {
        let path = std::env::var("TZ")
            .ok()
            .and_then(|tz| tz.strip_prefix(':').map(str::to_owned).or(Some(tz)))
            .filter(|tz| !tz.is_empty())
            .map(|tz| {
                if tz.starts_with('/') {
                    tz
                } else {
                    format!("/usr/share/zoneinfo/{tz}")
                }
            })
            .unwrap_or_else(|| "/etc/localtime".into());
        std::fs::read(&path)
            .ok()
            .and_then(|b| parse_tzif(&b))
            .unwrap_or(Zone {
                transitions: Vec::new(),
                initial: 0,
                rule: None,
            })
    }

    pub fn offset(&self, t: i64) -> i32 {
        match self.transitions.binary_search_by(|&(at, _)| at.cmp(&t)) {
            Ok(i) => self.transitions[i].1,
            Err(0) => self.initial,
            Err(i) if i < self.transitions.len() => self.transitions[i - 1].1,
            Err(i) => match &self.rule {
                Some(r) => r.offset(t),
                None => self.transitions[i - 1].1,
            },
        }
    }
}

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// Milliseconds until the next wall-clock minute.
pub fn ms_to_next_minute() -> u64 {
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64);
    60_000 - ms % 60_000 + 5
}

/// "Tue 9 Dec  14:05"
pub fn format(zone: &Zone, t: i64) -> String {
    const WD: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MO: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let local = t + zone.offset(t) as i64;
    let days = local.div_euclid(86_400);
    let secs = local.rem_euclid(86_400);
    let (_, m, d) = civil_from_days(days);
    format!(
        "{} {} {}  {:02}:{:02}",
        WD[days.rem_euclid(7) as usize],
        d,
        MO[(m - 1) as usize],
        secs / 3600,
        secs % 3600 / 60
    )
}

impl Rule {
    fn offset(&self, t: i64) -> i32 {
        let Some(dst) = &self.dst else {
            return self.std;
        };
        let year = civil_from_days((t + self.std as i64).div_euclid(86_400)).0;
        // Start is given in local standard time, end in local daylight time.
        let start = date_days(year, dst.start.0) * 86_400 + dst.start.1 as i64 - self.std as i64;
        let end = date_days(year, dst.end.0) * 86_400 + dst.end.1 as i64 - dst.off as i64;
        let in_dst = if start < end {
            t >= start && t < end
        } else {
            !(t >= end && t < start)
        };
        if in_dst { dst.off } else { self.std }
    }
}

fn parse_tzif(b: &[u8]) -> Option<Zone> {
    if b.get(0..4)? != b"TZif" {
        return None;
    }
    let version = *b.get(4)?;
    let counts = |at: usize| -> Option<[usize; 6]> {
        let mut c = [0; 6];
        for (i, v) in c.iter_mut().enumerate() {
            let o = at + 20 + i * 4;
            *v = u32::from_be_bytes(b.get(o..o + 4)?.try_into().ok()?) as usize;
        }
        Some(c)
    };
    // [isutcnt, isstdcnt, leapcnt, timecnt, typecnt, charcnt]
    let mut c = counts(0)?;
    let mut at = 44;
    let mut tsize = 4;
    if version >= b'2' {
        // Skip the 32-bit block; use the 64-bit one that follows.
        at += c[3] * 5 + c[4] * 6 + c[5] + c[2] * 8 + c[1] + c[0];
        c = counts(at)?;
        at += 44;
        tsize = 8;
    }
    let [isut, isstd, leap, timecnt, typecnt, charcnt] = c;
    let times = at;
    let idx = times + timecnt * tsize;
    let types = idx + timecnt;
    let ty_off = |i: usize| -> Option<i32> {
        let o = types + i * 6;
        Some(i32::from_be_bytes(b.get(o..o + 4)?.try_into().ok()?))
    };
    let mut transitions = Vec::with_capacity(timecnt);
    for i in 0..timecnt {
        let o = times + i * tsize;
        let t = if tsize == 8 {
            i64::from_be_bytes(b.get(o..o + 8)?.try_into().ok()?)
        } else {
            i32::from_be_bytes(b.get(o..o + 4)?.try_into().ok()?) as i64
        };
        transitions.push((t, ty_off(*b.get(idx + i)? as usize)?));
    }
    let initial = if typecnt > 0 { ty_off(0)? } else { 0 };
    let end = types + typecnt * 6 + charcnt + leap * (tsize + 4) + isstd + isut;
    let rule = if tsize == 8 {
        b.get(end + 1..)
            .and_then(|f| f.split(|&c| c == b'\n').next())
            .and_then(|f| std::str::from_utf8(f).ok())
            .and_then(parse_rule)
    } else {
        None
    };
    Some(Zone {
        transitions,
        initial,
        rule,
    })
}

/// Parse a POSIX TZ string such as `CET-1CEST,M3.5.0,M10.5.0/3`.
fn parse_rule(s: &str) -> Option<Rule> {
    let mut p = s.as_bytes();
    skip_name(&mut p)?;
    let std = -parse_hms(&mut p)?;
    if p.is_empty() {
        return Some(Rule { std, dst: None });
    }
    skip_name(&mut p)?;
    let off = if p.first().is_some_and(|&c| c != b',') {
        -parse_hms(&mut p)?
    } else {
        std + 3600
    };
    let start = parse_date(&mut p)?;
    let end = parse_date(&mut p)?;
    Some(Rule {
        std,
        dst: Some(Dst { off, start, end }),
    })
}

fn skip_name(p: &mut &[u8]) -> Option<()> {
    if p.first() == Some(&b'<') {
        let close = p.iter().position(|&c| c == b'>')?;
        *p = &p[close + 1..];
    } else {
        let n = p.iter().take_while(|c| c.is_ascii_alphabetic()).count();
        if n < 3 {
            return None;
        }
        *p = &p[n..];
    }
    Some(())
}

fn parse_num(p: &mut &[u8]) -> Option<i32> {
    let n = p.iter().take_while(|c| c.is_ascii_digit()).count();
    let v = std::str::from_utf8(&p[..n]).ok()?.parse().ok()?;
    *p = &p[n..];
    Some(v)
}

/// `[+-]hh[:mm[:ss]]` in seconds.
fn parse_hms(p: &mut &[u8]) -> Option<i32> {
    let sign = match p.first() {
        Some(b'-') => {
            *p = &p[1..];
            -1
        }
        Some(b'+') => {
            *p = &p[1..];
            1
        }
        _ => 1,
    };
    let mut secs = parse_num(p)? * 3600;
    for mul in [60, 1] {
        if p.first() != Some(&b':') {
            break;
        }
        *p = &p[1..];
        secs += parse_num(p)? * mul;
    }
    Some(sign * secs)
}

/// `,Mm.w.d[/time]`. Julian-day forms are rare and not supported.
fn parse_date(p: &mut &[u8]) -> Option<(Date, i32)> {
    *p = p.strip_prefix(b",M")?;
    let m = parse_num(p)? as u32;
    *p = p.strip_prefix(b".")?;
    let w = parse_num(p)? as u32;
    *p = p.strip_prefix(b".")?;
    let d = parse_num(p)? as u32;
    let time = if p.first() == Some(&b'/') {
        *p = &p[1..];
        parse_hms(p)?
    } else {
        7200
    };
    Some((Date(m, w, d), time))
}

/// Days since 1970-01-01 of the given rule date in `year`.
fn date_days(year: i64, Date(m, w, d): Date) -> i64 {
    let first = days_from_civil(year, m, 1);
    let first_wd = (first + 4).rem_euclid(7) as u32; // 0 = Sunday
    let mut day = 1 + (d + 7 - first_wd) % 7 + (w.saturating_sub(1)) * 7;
    let dim = days_from_civil(if m == 12 { year + 1 } else { year }, m % 12 + 1, 1) - first;
    while day as i64 > dim {
        day -= 7;
    }
    first + day as i64 - 1
}

// Howard Hinnant's civil date algorithms.
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_roundtrip() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(days_from_civil(2026, 12, 9), 20_796);
        assert_eq!(civil_from_days(20_796), (2026, 12, 9));
    }

    #[test]
    fn us_eastern_rule() {
        let r = parse_rule("EST5EDT,M3.2.0,M11.1.0").unwrap();
        // 2026-07-01 12:00 UTC is summer: UTC-4.
        assert_eq!(
            r.offset(days_from_civil(2026, 7, 1) * 86_400 + 43_200),
            -4 * 3600
        );
        // 2026-12-09 is winter: UTC-5.
        assert_eq!(r.offset(days_from_civil(2026, 12, 9) * 86_400), -5 * 3600);
        // DST 2026 starts Sunday March 8 at 07:00 UTC.
        let start = days_from_civil(2026, 3, 8) * 86_400 + 7 * 3600;
        assert_eq!(r.offset(start - 1), -5 * 3600);
        assert_eq!(r.offset(start), -4 * 3600);
    }

    #[test]
    fn southern_and_fixed_rules() {
        let r = parse_rule("AEST-10AEDT,M10.1.0,M4.1.0/3").unwrap();
        assert_eq!(r.offset(days_from_civil(2026, 1, 15) * 86_400), 11 * 3600);
        assert_eq!(r.offset(days_from_civil(2026, 6, 15) * 86_400), 10 * 3600);
        let r = parse_rule("<-03>3").unwrap();
        assert_eq!(r.offset(0), -3 * 3600);
        let r = parse_rule("AST4").unwrap();
        assert_eq!(r.offset(0), -4 * 3600);
    }

    #[test]
    fn system_zone_matches_date_command() {
        let Ok(out) = std::process::Command::new("date").arg("+%z").output() else {
            return;
        };
        let z = String::from_utf8_lossy(&out.stdout);
        let z = z.trim();
        if z.len() != 5 || std::env::var_os("TZ").is_some() {
            return;
        }
        let sign = if z.starts_with('-') { -1 } else { 1 };
        let expect =
            sign * (z[1..3].parse::<i32>().unwrap() * 3600 + z[3..5].parse::<i32>().unwrap() * 60);
        assert_eq!(Zone::load().offset(now()), expect);
    }

    /// Compare against `date` for real zone files, at several instants
    /// including dates past the end of slim transition tables.
    #[test]
    fn zone_files_match_date_command() {
        let zones = [
            "America/New_York",
            "Europe/Berlin",
            "Australia/Sydney",
            "America/Puerto_Rico",
            "Asia/Kolkata",
        ];
        let times = [
            0i64,
            1_700_000_000,
            1_784_000_000,
            2_200_000_000,
            2_500_000_000,
        ];
        for z in zones {
            let path = format!("/usr/share/zoneinfo/{z}");
            let Some(zone) = std::fs::read(&path).ok().and_then(|b| parse_tzif(&b)) else {
                continue;
            };
            for t in times {
                let Ok(out) = std::process::Command::new("date")
                    .env("TZ", z)
                    .args(["-d", &format!("@{t}"), "+%z"])
                    .output()
                else {
                    return;
                };
                let s = String::from_utf8_lossy(&out.stdout);
                let s = s.trim();
                let sign = if s.starts_with('-') { -1 } else { 1 };
                let expect = sign
                    * (s[1..3].parse::<i32>().unwrap() * 3600
                        + s[3..5].parse::<i32>().unwrap() * 60);
                assert_eq!(zone.offset(t), expect, "{z} at {t}");
            }
        }
    }
}
