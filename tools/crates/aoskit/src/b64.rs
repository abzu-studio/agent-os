//! Base64 (RFC 4648, standard alphabet), for the tools that speak web and mail
//! protocols: the companion app's WebSocket handshake, mail's MIME and SASL.

const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn enc(b: &[u8]) -> String {
    b.chunks(3)
        .flat_map(|c| {
            let n = u32::from_be_bytes([0, c[0], *c.get(1).unwrap_or(&0), *c.get(2).unwrap_or(&0)]);
            (0..4).map(move |i| {
                if i <= c.len() {
                    A[(n >> (18 - 6 * i) & 63) as usize] as char
                } else {
                    '='
                }
            })
        })
        .collect()
}

/// Decodes, skipping whitespace and anything outside the alphabet (line
/// breaks in MIME bodies); also takes the URL-safe alphabet.
pub fn dec(s: &[u8]) -> Vec<u8> {
    let mut o = Vec::with_capacity(s.len() * 3 / 4);
    let (mut n, mut k) = (0u32, 0);
    for &c in s {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            _ => continue,
        };
        n = n << 6 | v as u32;
        k += 1;
        if k == 4 {
            o.extend_from_slice(&n.to_be_bytes()[1..]);
            (n, k) = (0, 0);
        }
    }
    match k {
        2 => o.push((n >> 4) as u8),
        3 => o.extend_from_slice(&((n >> 2) as u16).to_be_bytes()),
        _ => {}
    }
    o
}

#[cfg(test)]
mod tests {
    #[test]
    fn both_ways() {
        for s in ["", "f", "fo", "foo", "foob", "fooba", "foobar"] {
            assert_eq!(
                super::dec(super::enc(s.as_bytes()).as_bytes()),
                s.as_bytes()
            );
        }
        assert_eq!(super::enc(b"foobar"), "Zm9vYmFy");
        assert_eq!(super::dec(b"Zm9v\r\nYmE="), b"fooba");
    }
}
