//! Hotkeys written as `Win+Alt+Space`.

/// A key combination. `key` is a Windows virtual-key code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hotkey {
    pub win: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub key: u16,
}

const NAMED: &[(&str, u16)] = &[
    ("Space", 0x20),
    ("Enter", 0x0D),
    ("Tab", 0x09),
    ("Esc", 0x1B),
    ("Backspace", 0x08),
    ("Insert", 0x2D),
    ("Delete", 0x2E),
    ("Home", 0x24),
    ("End", 0x23),
    ("PageUp", 0x21),
    ("PageDown", 0x22),
    ("Left", 0x25),
    ("Up", 0x26),
    ("Right", 0x27),
    ("Down", 0x28),
    ("`", 0xC0),
    ("-", 0xBD),
    ("=", 0xBB),
    (",", 0xBC),
    (".", 0xBE),
];

impl Hotkey {
    /// Modifiers in any order, then one key. At least one modifier is needed,
    /// except for the function keys.
    pub fn parse(text: &str) -> Result<Self, String> {
        let bad = |why: &str| format!("hotkey {text:?}: {why}");
        let mut hotkey = Hotkey {
            win: false,
            ctrl: false,
            alt: false,
            shift: false,
            key: 0,
        };
        let mut parts = text.split('+').map(str::trim).peekable();
        while let Some(part) = parts.next() {
            if parts.peek().is_none() {
                hotkey.key = key_code(part).ok_or_else(|| bad("unknown key"))?;
                break;
            }
            let flag = match part.to_ascii_lowercase().as_str() {
                "win" => &mut hotkey.win,
                "ctrl" => &mut hotkey.ctrl,
                "alt" => &mut hotkey.alt,
                "shift" => &mut hotkey.shift,
                _ => return Err(bad("modifiers are Win, Ctrl, Alt and Shift")),
            };
            *flag = true;
        }
        let function_key = (0x70..=0x87).contains(&hotkey.key);
        if !(hotkey.win || hotkey.ctrl || hotkey.alt || hotkey.shift || function_key) {
            return Err(bad("needs a modifier"));
        }
        Ok(hotkey)
    }

    /// The name of a virtual-key code that [`Hotkey::parse`] understands.
    pub fn key_name(code: u16) -> Option<String> {
        match code {
            0x30..=0x39 | 0x41..=0x5A => Some(char::from(code as u8).to_string()),
            0x70..=0x87 => Some(format!("F{}", code - 0x6F)),
            _ => NAMED
                .iter()
                .find(|(_, c)| *c == code)
                .map(|(name, _)| (*name).to_owned()),
        }
    }
}

fn key_code(name: &str) -> Option<u16> {
    let upper = name.to_ascii_uppercase();
    if let [byte] = upper.as_bytes()
        && byte.is_ascii_alphanumeric()
    {
        return Some(u16::from(*byte));
    }
    if let Some(number) = upper.strip_prefix('F')
        && let Ok(number @ 1..=24) = number.parse::<u16>()
    {
        return Some(0x6F + number);
    }
    NAMED
        .iter()
        .find(|(known, _)| known.eq_ignore_ascii_case(name))
        .map(|(_, code)| *code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_defaults() {
        let open = Hotkey::parse("Win+Alt+Space").unwrap();
        assert!(open.win && open.alt && !open.ctrl && !open.shift);
        assert_eq!(open.key, 0x20);
        assert_eq!(Hotkey::parse("win+alt+n").unwrap().key, u16::from(b'N'));
        assert_eq!(Hotkey::parse("F13").unwrap().key, 0x7C);
    }

    #[test]
    fn rejects_incomplete_or_unknown_combinations() {
        for text in ["", "A", "Win+", "Hyper+A", "Ctrl+Alt", "Ctrl+F25"] {
            assert!(Hotkey::parse(text).is_err(), "{text:?}");
        }
    }

    #[test]
    fn names_round_trip() {
        for code in [0x20, 0x41, 0x35, 0x70, 0x2E] {
            assert_eq!(key_code(&Hotkey::key_name(code).unwrap()), Some(code));
        }
    }
}
