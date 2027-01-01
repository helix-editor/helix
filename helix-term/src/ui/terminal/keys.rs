//! What terminals send to programs for keys and the mouse.

use alacritty_terminal::term::TermMode;
use helix_view::{
    input::{KeyEvent, MouseButton, MouseEvent, MouseEventKind},
    keyboard::{KeyCode, KeyModifiers},
};

/// The bytes for a key, like xterm sends them. Empty if there is nothing to send for it.
pub fn encode_key(key: KeyEvent, mode: TermMode) -> Vec<u8> {
    let KeyEvent { code, modifiers } = key;
    let is_shift = modifiers.contains(KeyModifiers::SHIFT);
    let is_alt = modifiers.contains(KeyModifiers::ALT);
    let is_ctrl = modifiers.contains(KeyModifiers::CONTROL);

    let mut bytes = Vec::new();
    // a key that is only a character, with Alt as an escape before it
    let mut push_char = |char: char| {
        if is_alt {
            bytes.push(b'\x1b');
        }
        bytes.extend_from_slice(char.encode_utf8(&mut [0; 4]).as_bytes());
    };
    match code {
        KeyCode::Char(char) => {
            let control = if is_ctrl { control_char(char) } else { None };
            push_char(control.unwrap_or(char));
            return bytes;
        }
        KeyCode::Enter => push_char('\r'),
        KeyCode::Esc => push_char('\x1b'),
        KeyCode::Backspace => push_char(if is_ctrl { '\x08' } else { '\x7f' }),
        KeyCode::Tab if is_shift => bytes.extend_from_slice(b"\x1b[Z"),
        KeyCode::Tab => push_char('\t'),
        _ => (),
    }
    if !bytes.is_empty() {
        return bytes;
    }

    let modifiers = 1 + is_shift as u8 + 2 * is_alt as u8 + 4 * is_ctrl as u8;
    // keys that end with a letter, and keys that end with a tilde after their number
    let letter = match code {
        KeyCode::Up => 'A',
        KeyCode::Down => 'B',
        KeyCode::Right => 'C',
        KeyCode::Left => 'D',
        KeyCode::End => 'F',
        KeyCode::Home => 'H',
        KeyCode::F(1) => 'P',
        KeyCode::F(2) => 'Q',
        KeyCode::F(3) => 'R',
        KeyCode::F(4) => 'S',
        _ => {
            let number = match code {
                KeyCode::Insert => 2,
                KeyCode::Delete => 3,
                KeyCode::PageUp => 5,
                KeyCode::PageDown => 6,
                KeyCode::F(5) => 15,
                KeyCode::F(number @ 6..=10) => number + 11,
                KeyCode::F(number @ 11..=14) => number + 12,
                KeyCode::F(number @ 15..=16) => number + 13,
                KeyCode::F(number @ 17..=20) => number + 14,
                _ => return Vec::new(),
            };
            return if modifiers == 1 {
                format!("\x1b[{number}~")
            } else {
                format!("\x1b[{number};{modifiers}~")
            }
            .into_bytes();
        }
    };
    let is_function = matches!(code, KeyCode::F(_));
    if modifiers != 1 {
        format!("\x1b[1;{modifiers}{letter}")
    } else if is_function || mode.contains(TermMode::APP_CURSOR) {
        format!("\x1bO{letter}")
    } else {
        format!("\x1b[{letter}")
    }
    .into_bytes()
}

/// The control character that a key with Control stands for.
fn control_char(char: char) -> Option<char> {
    let byte = match char {
        'a'..='z' | 'A'..='Z' | '[' | '\\' | ']' | '^' | '_' => char as u8 & 0x1f,
        ' ' | '@' | '2' => 0,
        '3'..='7' => char as u8 - b'3' + 0x1b,
        '/' => 0x1f,
        '8' | '?' => 0x7f,
        _ => return None,
    };
    Some(byte as char)
}

/// Whether the program wants to know about this event.
pub fn wants_mouse(kind: MouseEventKind, mode: TermMode) -> bool {
    match kind {
        MouseEventKind::Moved => mode.contains(TermMode::MOUSE_MOTION),
        MouseEventKind::Drag(_) => mode.intersects(TermMode::MOUSE_MOTION | TermMode::MOUSE_DRAG),
        _ => mode.intersects(TermMode::MOUSE_MODE),
    }
}

/// The bytes for a mouse event at a position in the terminal, which starts at 0.
pub fn encode_mouse(event: &MouseEvent, column: u16, row: u16, mode: TermMode) -> Vec<u8> {
    let button = |button| match button {
        MouseButton::Left => 0,
        MouseButton::Middle => 1,
        MouseButton::Right => 2,
    };
    let is_sgr = mode.contains(TermMode::SGR_MOUSE);
    let is_release = matches!(event.kind, MouseEventKind::Up(_));
    let mut code: u16 = match event.kind {
        MouseEventKind::Down(pressed) => button(pressed),
        MouseEventKind::Up(released) if is_sgr => button(released),
        MouseEventKind::Up(_) => 3,
        MouseEventKind::Drag(pressed) => 32 + button(pressed),
        MouseEventKind::Moved => 32 + 3,
        MouseEventKind::ScrollUp => 64,
        MouseEventKind::ScrollDown => 65,
        MouseEventKind::ScrollLeft => 66,
        MouseEventKind::ScrollRight => 67,
    };
    for (modifier, bit) in [
        (KeyModifiers::SHIFT, 4),
        (KeyModifiers::ALT, 8),
        (KeyModifiers::CONTROL, 16),
    ] {
        if event.modifiers.contains(modifier) {
            code += bit;
        }
    }

    if is_sgr {
        let end = if is_release { 'm' } else { 'M' };
        return format!("\x1b[<{code};{};{}{end}", column + 1, row + 1).into_bytes();
    }
    let mut bytes = b"\x1b[M".to_vec();
    for value in [code, column + 1, row + 1] {
        let value = value as u32 + 32;
        if mode.contains(TermMode::UTF8_MOUSE) {
            let char = char::from_u32(value).unwrap_or(' ');
            bytes.extend_from_slice(char.encode_utf8(&mut [0; 4]).as_bytes());
        } else if let Ok(value) = u8::try_from(value) {
            bytes.push(value);
        } else {
            // too far away to be expressed
            return Vec::new();
        }
    }
    bytes
}

/// The bytes for text that is pasted.
pub fn encode_paste(text: &str, mode: TermMode) -> Vec<u8> {
    if mode.contains(TermMode::BRACKETED_PASTE) {
        // the text must not be able to end the paste
        let text = text.replace(['\x1b', '\x03'], "");
        format!("\x1b[200~{text}\x1b[201~").into_bytes()
    } else {
        text.replace("\r\n", "\r").replace('\n', "\r").into_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode(key: &str, mode: TermMode) -> String {
        String::from_utf8(encode_key(key.parse().unwrap(), mode)).unwrap()
    }

    #[test]
    fn keys() {
        for (key, expected) in [
            ("a", "a"),
            ("A", "A"),
            ("é", "é"),
            ("space", " "),
            ("A-a", "\x1ba"),
            ("C-a", "\x01"),
            ("C-space", "\0"),
            ("C-\\", "\x1c"),
            ("C-4", "\x1c"),
            ("C-7", "\x1f"),
            ("C-A-c", "\x1b\x03"),
            ("C-é", "é"),
            ("ret", "\r"),
            ("A-ret", "\x1b\r"),
            ("backspace", "\x7f"),
            ("C-backspace", "\x08"),
            ("A-backspace", "\x1b\x7f"),
            ("tab", "\t"),
            ("S-tab", "\x1b[Z"),
            ("esc", "\x1b"),
            ("up", "\x1b[A"),
            ("C-left", "\x1b[1;5D"),
            ("home", "\x1b[H"),
            ("S-A-end", "\x1b[1;4F"),
            ("del", "\x1b[3~"),
            ("C-pageup", "\x1b[5;5~"),
            ("F1", "\x1bOP"),
            ("S-F1", "\x1b[1;2P"),
            ("F5", "\x1b[15~"),
            ("F6", "\x1b[17~"),
            ("F10", "\x1b[21~"),
            ("F11", "\x1b[23~"),
            ("F12", "\x1b[24~"),
            ("F15", "\x1b[28~"),
            ("F17", "\x1b[31~"),
            ("menu", ""),
        ] {
            assert_eq!(encode(key, TermMode::NONE), expected, "{key}");
        }
        for (key, expected) in [
            ("up", "\x1bOA"),
            ("home", "\x1bOH"),
            ("C-left", "\x1b[1;5D"),
            ("del", "\x1b[3~"),
        ] {
            assert_eq!(encode(key, TermMode::APP_CURSOR), expected, "{key}");
        }
    }

    #[test]
    fn mouse() {
        let encode = |kind, modifiers, column, mode| {
            let event = MouseEvent {
                kind,
                column: 99,
                row: 99,
                modifiers,
            };
            String::from_utf8_lossy(&encode_mouse(&event, column, 4, mode)).into_owned()
        };
        let none = KeyModifiers::NONE;
        let down = MouseEventKind::Down(MouseButton::Left);
        let up = MouseEventKind::Up(MouseButton::Right);
        let sgr = TermMode::SGR_MOUSE;
        assert_eq!(encode(down, none, 2, sgr), "\x1b[<0;3;5M");
        assert_eq!(encode(up, none, 2, sgr), "\x1b[<2;3;5m");
        assert_eq!(
            encode(MouseEventKind::ScrollDown, KeyModifiers::CONTROL, 2, sgr),
            "\x1b[<81;3;5M"
        );
        assert_eq!(encode(down, none, 2, TermMode::NONE), "\x1b[M #%");
        assert_eq!(encode(up, none, 2, TermMode::NONE), "\x1b[M##%");
        assert_eq!(encode(down, none, 300, TermMode::NONE), "");
        assert_eq!(encode(down, none, 300, TermMode::UTF8_MOUSE), "\x1b[M ō%");

        assert!(!wants_mouse(down, TermMode::NONE));
        assert!(wants_mouse(down, TermMode::MOUSE_REPORT_CLICK));
        assert!(!wants_mouse(
            MouseEventKind::Moved,
            TermMode::MOUSE_REPORT_CLICK
        ));
    }

    #[test]
    fn paste() {
        assert_eq!(encode_paste("a\r\nb\n", TermMode::NONE), b"a\rb\r");
        assert_eq!(
            encode_paste("a\n\x1b[201~b", TermMode::BRACKETED_PASTE),
            b"\x1b[200~a\n[201~b\x1b[201~"
        );
    }
}
