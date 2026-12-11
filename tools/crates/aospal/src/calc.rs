//! The palette's calculator: arithmetic and unit conversions typed straight into
//! the box (`2^10`, `15% of 80`, `sqrt(2)`, `3.5 km in mi`, `72 f to c`,
//! `255 to hex`). Plain std; the companion app reaches it through `aospal --calc`.

/// A result: the value to copy, how it was read, and (for a quantity) the same
/// quantity in the other units of its kind.
pub struct Calc {
    pub value: String,
    pub expr: String,
    pub table: Vec<(String, &'static str)>,
}

/// Unit families: 0 length (m), 1 mass (g), 2 data (B), 3 time (s), 4 speed
/// (m/s), 5 volume (l), 6 temperature (handled apart). Names lowercase; the
/// first one is how a unit is shown.
const UNITS: &[(&[&str], u8, f64)] = &[
    (&["mm"], 0, 1e-3),
    (&["cm"], 0, 1e-2),
    (&["m", "meter", "meters", "metre", "metres"], 0, 1.0),
    (&["km", "kilometer", "kilometers"], 0, 1e3),
    (&["in", "inch", "inches", "\""], 0, 0.0254),
    (&["ft", "foot", "feet", "'"], 0, 0.3048),
    (&["yd", "yard", "yards"], 0, 0.9144),
    (&["mi", "mile", "miles"], 0, 1609.344),
    (&["mg"], 1, 1e-3),
    (&["g", "gram", "grams"], 1, 1.0),
    (&["kg", "kilo", "kilos"], 1, 1e3),
    (&["t", "tonne", "tonnes"], 1, 1e6),
    (&["oz", "ounce", "ounces"], 1, 28.349523125),
    (&["lb", "lbs", "pound", "pounds"], 1, 453.59237),
    (&["b", "byte", "bytes"], 2, 1.0),
    (&["kb"], 2, 1e3),
    (&["mb"], 2, 1e6),
    (&["gb"], 2, 1e9),
    (&["tb"], 2, 1e12),
    (&["kib"], 2, 1024.0),
    (&["mib"], 2, 1048576.0),
    (&["gib"], 2, 1073741824.0),
    (&["tib"], 2, 1099511627776.0),
    (&["ms"], 3, 1e-3),
    (&["s", "sec", "secs", "second", "seconds"], 3, 1.0),
    (&["min", "mins", "minute", "minutes"], 3, 60.0),
    (&["h", "hr", "hrs", "hour", "hours"], 3, 3600.0),
    (&["d", "day", "days"], 3, 86400.0),
    (&["wk", "week", "weeks"], 3, 604800.0),
    (&["m/s"], 4, 1.0),
    (&["km/h", "kmh", "kph"], 4, 1.0 / 3.6),
    (&["mph"], 4, 0.44704),
    (&["kn", "knot", "knots"], 4, 0.514444),
    (&["ml"], 5, 1e-3),
    (&["l", "liter", "liters", "litre", "litres"], 5, 1.0),
    (&["gal", "gallon", "gallons"], 5, 3.785411784),
    (&["floz"], 5, 0.0295735295625),
    (&["cup", "cups"], 5, 0.2365882365),
    (&["°c", "c", "celsius"], 6, 0.0),
    (&["°f", "f", "fahrenheit"], 6, 1.0),
    (&["k", "kelvin"], 6, 2.0),
];

fn unit(s: &str) -> Option<usize> {
    let s = s.trim().to_lowercase();
    UNITS.iter().position(|u| u.0.contains(&s.as_str()))
}

/// A quantity in unit `u` to its family's base (temperatures to °C).
fn to_base(v: f64, u: usize) -> f64 {
    match (UNITS[u].1, UNITS[u].2 as u8) {
        (6, 1) => (v - 32.0) * 5.0 / 9.0,
        (6, 2) => v - 273.15,
        (6, _) => v,
        _ => v * UNITS[u].2,
    }
}

fn from_base(v: f64, u: usize) -> f64 {
    match (UNITS[u].1, UNITS[u].2 as u8) {
        (6, 1) => v * 9.0 / 5.0 + 32.0,
        (6, 2) => v + 273.15,
        (6, _) => v,
        _ => v / UNITS[u].2,
    }
}

/// What the query works out to, or None when it is not a calculation (a plain
/// number or a word is a search, not a sum).
pub fn eval(q: &str) -> Option<Calc> {
    let q = q.trim();
    // "<quantity> to|in|as <unit or base>"
    for sep in [" to ", " in ", " as ", "->", "=>"] {
        let Some((l, r)) = q.rsplit_once(sep) else {
            continue;
        };
        let r = r.trim().to_lowercase();
        if let Some(radix) = match r.as_str() {
            "hex" => Some(16),
            "bin" | "binary" => Some(2),
            "oct" | "octal" => Some(8),
            "dec" | "decimal" => Some(10),
            _ => None,
        } {
            let v = expr(l)?.0;
            if v.fract() != 0.0 || v.abs() > 2f64.powi(53) {
                return None;
            }
            let n = v as i64;
            let (sign, a) = (if n < 0 { "-" } else { "" }, n.unsigned_abs());
            let value = match radix {
                16 => format!("{sign}0x{a:x}"),
                2 => format!("{sign}0b{a:b}"),
                8 => format!("{sign}0o{a:o}"),
                _ => n.to_string(),
            };
            return Some(Calc {
                value,
                expr: format!("{} in {r}", l.trim()),
                table: Vec::new(),
            });
        }
        let to = unit(&r)?;
        let (v, from) = quantity(l)?;
        if UNITS[from].1 != UNITS[to].1 {
            return None;
        }
        let base = to_base(v, from);
        let fam = UNITS[to].1;
        let table = UNITS
            .iter()
            .enumerate()
            .filter(|(i, u)| u.1 == fam && *i != to)
            .map(|(i, u)| (from_base(base, i), u.0[0]))
            .filter(|(x, _)| fam == 6 || (1e-3..1e9).contains(&x.abs()))
            .take(7)
            .map(|(x, n)| (num(x), n))
            .collect();
        return Some(Calc {
            value: num(from_base(base, to)),
            expr: format!("{} {} in {}", num(v), UNITS[from].0[0], UNITS[to].0[0]),
            table,
        });
    }
    let (v, ops) = expr(q)?;
    (ops > 0).then(|| Calc {
        value: num(v),
        expr: q.into(),
        table: Vec::new(),
    })
}

/// "3.5 km", "3.5km", "(1+2) ft": an expression and the unit after it.
fn quantity(s: &str) -> Option<(f64, usize)> {
    let s = s.trim();
    // The longest unit name the text ends with whose rest is a number.
    (1..=s.len().min(11))
        .rev()
        .filter(|&n| s.is_char_boundary(s.len() - n))
        .find_map(|n| {
            let (l, u) = s.split_at(s.len() - n);
            let ok = l.ends_with(|c: char| c.is_ascii_digit() || c == ' ' || c == ')');
            Some((expr(l).filter(|_| ok)?.0, unit(u)?))
        })
}

/// A number as the palette shows and copies it: up to 10 significant digits.
pub fn num(x: f64) -> String {
    if x == 0.0 {
        return "0".into();
    }
    let a = x.abs();
    if !(1e-6..1e15).contains(&a) {
        return format!("{x:.6e}");
    }
    let d = (9 - a.log10().floor() as i32).clamp(0, 10) as usize;
    let s = format!("{x:.d$}");
    let s = if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.')
    } else {
        &s
    };
    if s == "-0" { "0".into() } else { s.into() }
}

/// The expression's value and how many operators or functions it used.
fn expr(s: &str) -> Option<(f64, u32)> {
    let mut p = P {
        s: s.as_bytes(),
        i: 0,
        ops: 0,
    };
    let v = p.sum()?;
    p.ws();
    (p.i == p.s.len() && v.is_finite()).then_some((v, p.ops))
}

struct P<'a> {
    s: &'a [u8],
    i: usize,
    ops: u32,
}

impl P<'_> {
    fn ws(&mut self) {
        while self.s.get(self.i) == Some(&b' ') {
            self.i += 1;
        }
    }

    /// The next non-space byte, taken if it is one of `set`.
    fn eat(&mut self, set: &[u8]) -> Option<u8> {
        self.ws();
        let c = *self.s.get(self.i)?;
        set.contains(&c).then(|| {
            self.i += 1;
            c
        })
    }

    fn word(&mut self, w: &str) -> bool {
        self.ws();
        let ok = self.s[self.i..].starts_with(w.as_bytes())
            && !self
                .s
                .get(self.i + w.len())
                .is_some_and(u8::is_ascii_alphanumeric);
        if ok {
            self.i += w.len();
        }
        ok
    }

    fn sum(&mut self) -> Option<f64> {
        let mut v = self.product()?;
        while let Some(c) = self.eat(b"+-") {
            let r = self.product()?;
            self.ops += 1;
            v = if c == b'+' { v + r } else { v - r };
        }
        Some(v)
    }

    fn product(&mut self) -> Option<f64> {
        let mut v = self.unary()?;
        loop {
            let c = if let Some(c) = self.eat(b"*/x") {
                c
            } else if self.word("of") {
                b'*'
            } else if self.word("mod") {
                b'%'
            } else {
                return Some(v);
            };
            let r = self.unary()?;
            self.ops += 1;
            v = match c {
                b'/' => v / r,
                b'%' => v.rem_euclid(r),
                _ => v * r,
            };
        }
    }

    fn unary(&mut self) -> Option<f64> {
        match self.eat(b"-+") {
            Some(b'-') => Some(-self.unary()?),
            Some(_) => self.unary(),
            None => self.power(),
        }
    }

    fn power(&mut self) -> Option<f64> {
        let b = self.postfix()?;
        if self.eat(b"^").is_some() {
            self.ops += 1;
            return Some(b.powf(self.unary()?));
        }
        Some(b)
    }

    fn postfix(&mut self) -> Option<f64> {
        let mut v = self.atom()?;
        while let Some(c) = self.eat(b"%!") {
            self.ops += 1;
            v = if c == b'%' {
                v / 100.0
            } else if v.fract() == 0.0 && (0.0..=170.0).contains(&v) {
                (1..=v as u32).map(f64::from).product()
            } else {
                return None;
            };
        }
        Some(v)
    }

    fn atom(&mut self) -> Option<f64> {
        self.ws();
        let rest = &self.s[self.i..];
        if self.eat(b"(").is_some() {
            let v = self.sum()?;
            self.eat(b")")?;
            return Some(v);
        }
        // 0x / 0b / 0o literals.
        if let [b'0', r @ (b'x' | b'b' | b'o'), ..] = rest {
            let radix = match r {
                b'x' => 16,
                b'b' => 2,
                _ => 8,
            };
            let n = rest[2..]
                .iter()
                .take_while(|c| c.is_ascii_alphanumeric())
                .count();
            let v = i64::from_str_radix(std::str::from_utf8(&rest[2..2 + n]).ok()?, radix).ok()?;
            self.i += 2 + n;
            self.ops += 1;
            return Some(v as f64);
        }
        let n = rest
            .iter()
            .take_while(|c| c.is_ascii_digit() || **c == b'.' || **c == b',' || **c == b'_')
            .count();
        if n > 0 {
            let t: String = std::str::from_utf8(&rest[..n])
                .ok()?
                .chars()
                .filter(|c| !matches!(c, ',' | '_'))
                .collect();
            self.i += n;
            // An exponent: 1e3, 2.5e-4.
            let mut e = 0;
            if let [b'e' | b'E', tail @ ..] = &self.s[self.i..] {
                let k = tail
                    .iter()
                    .enumerate()
                    .take_while(|(j, c)| c.is_ascii_digit() || (*j == 0 && **c == b'-'))
                    .count();
                if let Some(x) = std::str::from_utf8(&tail[..k])
                    .ok()
                    .and_then(|x| x.parse::<i32>().ok())
                {
                    e = x;
                    self.i += 1 + k;
                }
            }
            return Some(t.parse::<f64>().ok()? * 10f64.powi(e));
        }
        let n = rest.iter().take_while(|c| c.is_ascii_alphabetic()).count();
        let name = std::str::from_utf8(&rest[..n]).ok()?.to_ascii_lowercase();
        self.i += n;
        let c = match name.as_str() {
            "pi" => Some(std::f64::consts::PI),
            "tau" => Some(std::f64::consts::TAU),
            "e" => Some(std::f64::consts::E),
            _ => None,
        };
        if let Some(c) = c {
            self.ops += 1;
            return Some(c);
        }
        let f: fn(f64) -> f64 = match name.as_str() {
            "sqrt" => f64::sqrt,
            "abs" => f64::abs,
            "ln" => f64::ln,
            "log" => f64::log10,
            "exp" => f64::exp,
            "sin" => f64::sin,
            "cos" => f64::cos,
            "tan" => f64::tan,
            "round" => f64::round,
            "floor" => f64::floor,
            "ceil" => f64::ceil,
            _ => return None,
        };
        self.ops += 1;
        self.eat(b"(")?;
        let v = self.sum()?;
        self.eat(b")")?;
        Some(f(v))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(q: &str) -> Option<String> {
        eval(q).map(|c| c.value)
    }

    #[test]
    fn arithmetic() {
        assert_eq!(v("2+2*3").as_deref(), Some("8"));
        assert_eq!(v("(1+2)^2").as_deref(), Some("9"));
        assert_eq!(v("2^-1").as_deref(), Some("0.5"));
        assert_eq!(v("15% of 80").as_deref(), Some("12"));
        assert_eq!(v("sqrt(16)").as_deref(), Some("4"));
        assert_eq!(v("1/3").as_deref(), Some("0.3333333333"));
        assert_eq!(v("1,000 * 3").as_deref(), Some("3000"));
        assert_eq!(v("5!").as_deref(), Some("120"));
        assert_eq!(v("10 mod 3").as_deref(), Some("1"));
        assert_eq!(v("2e3 + 1").as_deref(), Some("2001"));
        // Searches, not sums.
        assert!(v("42").is_none());
        assert!(v("terminal").is_none());
        assert!(v("1/0").is_none());
        assert!(v("log in").is_none());
    }

    #[test]
    fn conversions() {
        assert_eq!(v("1 km in m").as_deref(), Some("1000"));
        assert_eq!(v("3.5km to mi").as_deref(), Some("2.174799173"));
        assert_eq!(v("212 f to c").as_deref(), Some("100"));
        assert_eq!(v("1 gib in mb").as_deref(), Some("1073.741824"));
        assert_eq!(v("90 min in h").as_deref(), Some("1.5"));
        assert_eq!(v("255 to hex").as_deref(), Some("0xff"));
        assert_eq!(v("0xff + 1").as_deref(), Some("256"));
        assert!(v("1 kg in m").is_none());
        assert!(eval("1 km in m").unwrap().table.iter().any(|t| t.1 == "mi"));
    }
}
