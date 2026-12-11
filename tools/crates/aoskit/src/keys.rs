//! Keyboard reach for kit panels, from raw `wl_keyboard` key codes (evdev), with
//! no keymap library: Tab and Shift+Tab (or the arrows) move the pointer's hover
//! from control to control, Enter or Space presses the one under it, Left and
//! Right nudge a slider. The hover a panel already draws (corner ticks in the
//! accent) is the focus mark, so focus costs no drawing of its own.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    Esc,
    Next,
    Prev,
    Go,
    Left,
    Right,
}

/// What evdev key `code` means here; `shift` from `wl_keyboard`'s modifiers
/// ([`shift`]).
pub fn key(code: u32, shift: bool) -> Option<Key> {
    Some(match code {
        1 => Key::Esc,
        15 if shift => Key::Prev,
        15 | 108 => Key::Next,   // Tab, Down
        103 => Key::Prev,        // Up
        28 | 57 | 96 => Key::Go, // Enter, Space, keypad Enter
        105 => Key::Left,
        106 => Key::Right,
        _ => return None,
    })
}

/// Shift held, from `wl_keyboard::Event::Modifiers`' `mods_depressed` (Shift
/// is the first modifier of every xkb keymap).
pub fn shift(mods_depressed: u32) -> bool {
    mods_depressed & 1 != 0
}

/// The control `d` steps from `cur` among `items` (in drawing order, each once),
/// wrapping; the first or last when nothing has focus.
pub fn cycle<T: Copy + PartialEq>(
    items: impl IntoIterator<Item = T>,
    cur: Option<T>,
    d: isize,
) -> Option<T> {
    let mut v: Vec<T> = Vec::new();
    for i in items {
        if !v.contains(&i) {
            v.push(i);
        }
    }
    let n = v.len() as isize;
    if n == 0 {
        return None;
    }
    let at = match cur.and_then(|c| v.iter().position(|x| *x == c)) {
        Some(i) => (i as isize + d).rem_euclid(n),
        None if d < 0 => n - 1,
        None => 0,
    };
    Some(v[at as usize])
}

/// The middle of a rectangle (x, y, w, h): where a key press "clicks".
pub fn centre((x, y, w, h): (f32, f32, f32, f32)) -> (f32, f32) {
    (x + w / 2.0, y + h / 2.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys() {
        assert_eq!(key(15, false), Some(Key::Next));
        assert_eq!(key(15, true), Some(Key::Prev));
        assert_eq!(key(57, false), Some(Key::Go));
        assert_eq!(key(30, false), None);
    }

    #[test]
    fn cycles() {
        let v = [1, 2, 2, 3];
        assert_eq!(cycle(v, None, 1), Some(1));
        assert_eq!(cycle(v, None, -1), Some(3));
        assert_eq!(cycle(v, Some(2), 1), Some(3));
        assert_eq!(cycle(v, Some(3), 1), Some(1));
        assert_eq!(cycle(v, Some(1), -1), Some(3));
        assert_eq!(cycle([0; 0], None, 1), None);
    }
}
