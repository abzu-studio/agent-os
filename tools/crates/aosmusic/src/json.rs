//! Just enough JSON: read DevTools replies and the page's results, quote strings.

#[derive(Debug, Default)]
pub enum J {
    #[default]
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<J>),
    Obj(Vec<(String, J)>),
}

static NULL: J = J::Null;

impl J {
    pub fn parse(s: &str) -> Option<J> {
        let mut p = P(s.as_bytes(), 0);
        p.val()
    }
    pub fn get(&self, k: &str) -> &J {
        match self {
            J::Obj(o) => o.iter().find(|(n, _)| n == k).map_or(&NULL, |(_, v)| v),
            _ => &NULL,
        }
    }
    pub fn arr(&self) -> &[J] {
        match self {
            J::Arr(a) => a,
            _ => &[],
        }
    }
    pub fn str(&self) -> &str {
        match self {
            J::Str(s) => s,
            _ => "",
        }
    }
    pub fn num(&self) -> Option<f64> {
        match *self {
            J::Num(n) => Some(n),
            _ => None,
        }
    }
    pub fn truthy(&self) -> bool {
        matches!(self, J::Bool(true))
    }
}

/// `s` as a JSON string literal.
pub fn q(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            c if (c as u32) < 0x20 || c == '\u{2028}' || c == '\u{2029}' => {
                o.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

struct P<'a>(&'a [u8], usize);

impl P<'_> {
    fn ws(&mut self) -> Option<u8> {
        while self.0.get(self.1)?.is_ascii_whitespace() {
            self.1 += 1;
        }
        self.0.get(self.1).copied()
    }
    fn lit(&mut self, w: &str, v: J) -> Option<J> {
        self.0[self.1..].starts_with(w.as_bytes()).then(|| {
            self.1 += w.len();
            v
        })
    }
    fn val(&mut self) -> Option<J> {
        Some(match self.ws()? {
            b'{' => {
                self.1 += 1;
                let mut o = Vec::new();
                loop {
                    match self.ws()? {
                        b'}' => break,
                        b',' => self.1 += 1,
                        _ => {
                            let J::Str(k) = self.val()? else { return None };
                            (self.ws()? == b':').then_some(())?;
                            self.1 += 1;
                            o.push((k, self.val()?));
                        }
                    }
                }
                self.1 += 1;
                J::Obj(o)
            }
            b'[' => {
                self.1 += 1;
                let mut a = Vec::new();
                loop {
                    match self.ws()? {
                        b']' => break,
                        b',' => self.1 += 1,
                        _ => a.push(self.val()?),
                    }
                }
                self.1 += 1;
                J::Arr(a)
            }
            b'"' => J::Str(self.str()?),
            b't' => self.lit("true", J::Bool(true))?,
            b'f' => self.lit("false", J::Bool(false))?,
            b'n' => self.lit("null", J::Null)?,
            _ => {
                let s = self.1;
                while self
                    .0
                    .get(self.1)
                    .is_some_and(|c| matches!(c, b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9'))
                {
                    self.1 += 1;
                }
                J::Num(std::str::from_utf8(&self.0[s..self.1]).ok()?.parse().ok()?)
            }
        })
    }
    fn str(&mut self) -> Option<String> {
        self.1 += 1;
        let mut o = Vec::new();
        loop {
            let c = *self.0.get(self.1)?;
            self.1 += 1;
            match c {
                b'"' => return String::from_utf8(o).ok(),
                b'\\' => {
                    let e = *self.0.get(self.1)?;
                    self.1 += 1;
                    let ch = match e {
                        b'n' => '\n',
                        b't' => '\t',
                        b'r' => '\r',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'u' => {
                            let mut u = self.hex()?;
                            if (0xd800..0xdc00).contains(&u) && self.0[self.1..].starts_with(b"\\u")
                            {
                                self.1 += 2;
                                u = 0x10000
                                    + ((u - 0xd800) << 10)
                                    + (self.hex()?.wrapping_sub(0xdc00) & 0x3ff);
                            }
                            char::from_u32(u).unwrap_or('\u{fffd}')
                        }
                        c => c as char,
                    };
                    o.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes());
                }
                c => o.push(c),
            }
        }
    }
    fn hex(&mut self) -> Option<u32> {
        let h = std::str::from_utf8(self.0.get(self.1..self.1 + 4)?).ok()?;
        self.1 += 4;
        u32::from_str_radix(h, 16).ok()
    }
}
