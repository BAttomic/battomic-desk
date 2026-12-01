//! Conversão de teclas e mouse do egui para as sequências que o terminal espera (xterm).

use alacritty_terminal::term::TermMode;
use eframe::egui::{Key, Modifiers};

/// Parâmetro de modificadores do xterm: 1 + shift + 2·alt + 4·ctrl.
fn modifier_param(m: Modifiers) -> u8 {
    1 + m.shift as u8 + ((m.alt as u8) << 1) + ((m.ctrl as u8) << 2)
}

/// Bytes de uma tecla especial ou combinação com Ctrl. Texto comum chega por `Event::Text`.
pub fn key_bytes(key: Key, m: Modifiers, mode: TermMode) -> Option<Vec<u8>> {
    // No Windows o AltGr chega como Ctrl+Alt e o egui descarta o texto; recupera o caractere.
    if m.ctrl && m.alt {
        return altgr_char(key).map(|c| c.to_string().into_bytes());
    }

    let param = modifier_param(m);
    let app_cursor = mode.contains(TermMode::APP_CURSOR);
    let cursor = |c: char| {
        if param > 1 {
            format!("\x1b[1;{param}{c}")
        } else if app_cursor {
            format!("\x1bO{c}")
        } else {
            format!("\x1b[{c}")
        }
        .into_bytes()
    };
    let tilde = |n: u8| {
        if param > 1 {
            format!("\x1b[{n};{param}~")
        } else {
            format!("\x1b[{n}~")
        }
        .into_bytes()
    };
    let ss3 = |c: char| {
        if param > 1 {
            format!("\x1b[1;{param}{c}")
        } else {
            format!("\x1bO{c}")
        }
        .into_bytes()
    };

    let bytes = match key {
        // Shift+Enter / Alt+Enter = ESC+CR: o Claude Code trata como nova linha.
        Key::Enter if m.shift || m.alt => b"\x1b\r".to_vec(),
        Key::Enter => b"\r".to_vec(),
        Key::Tab if m.shift => b"\x1b[Z".to_vec(),
        Key::Tab => b"\t".to_vec(),
        // Ctrl+Backspace apaga a palavra anterior (^W), como no Windows.
        Key::Backspace if m.ctrl => vec![0x17],
        Key::Backspace if m.alt => b"\x1b\x7f".to_vec(),
        Key::Backspace => vec![0x7f],
        Key::Escape => vec![0x1b],
        Key::ArrowUp => cursor('A'),
        Key::ArrowDown => cursor('B'),
        Key::ArrowRight => cursor('C'),
        Key::ArrowLeft => cursor('D'),
        Key::Home => cursor('H'),
        Key::End => cursor('F'),
        Key::Insert => tilde(2),
        Key::Delete => tilde(3),
        Key::PageUp => tilde(5),
        Key::PageDown => tilde(6),
        Key::F1 => ss3('P'),
        Key::F2 => ss3('Q'),
        Key::F3 => ss3('R'),
        Key::F4 => ss3('S'),
        Key::F5 => tilde(15),
        Key::F6 => tilde(17),
        Key::F7 => tilde(18),
        Key::F8 => tilde(19),
        Key::F9 => tilde(20),
        Key::F10 => tilde(21),
        Key::F11 => tilde(23),
        Key::F12 => tilde(24),
        _ if m.ctrl => {
            let c = ctrl_char(key)?;
            if m.alt { vec![0x1b, c] } else { vec![c] }
        }
        _ => return None,
    };
    Some(bytes)
}

const LETTERS: [Key; 26] = [
    Key::A,
    Key::B,
    Key::C,
    Key::D,
    Key::E,
    Key::F,
    Key::G,
    Key::H,
    Key::I,
    Key::J,
    Key::K,
    Key::L,
    Key::M,
    Key::N,
    Key::O,
    Key::P,
    Key::Q,
    Key::R,
    Key::S,
    Key::T,
    Key::U,
    Key::V,
    Key::W,
    Key::X,
    Key::Y,
    Key::Z,
];

/// Caractere de controle de Ctrl+tecla (Ctrl+A = 0x01 ... Ctrl+Z = 0x1A).
fn ctrl_char(key: Key) -> Option<u8> {
    if let Some(i) = LETTERS.iter().position(|k| *k == key) {
        return Some(i as u8 + 1);
    }
    match key {
        Key::Space | Key::Num2 => Some(0x00),
        Key::OpenBracket | Key::Num3 => Some(0x1b),
        Key::Backslash | Key::Num4 => Some(0x1c),
        Key::CloseBracket | Key::Num5 => Some(0x1d),
        Key::Num6 => Some(0x1e),
        Key::Slash | Key::Minus | Key::Num7 => Some(0x1f),
        _ => None,
    }
}

fn altgr_char(key: Key) -> Option<char> {
    Some(match key {
        Key::Slash => '/',
        Key::Questionmark => '?',
        Key::Backslash => '\\',
        Key::Pipe => '|',
        Key::OpenBracket => '[',
        Key::CloseBracket => ']',
        Key::OpenCurlyBracket => '{',
        Key::CloseCurlyBracket => '}',
        Key::Colon => ':',
        Key::Semicolon => ';',
        Key::Comma => ',',
        Key::Period => '.',
        Key::Minus => '-',
        Key::Plus => '+',
        Key::Equals => '=',
        Key::Exclamationmark => '!',
        Key::Backtick => '`',
        Key::Quote => '\'',
        _ => return None,
    })
}

/// Texto colado: entre marcadores de "bracketed paste" quando o programa pede,
/// senão com quebras de linha convertidas para CR (como um Enter).
pub fn paste_bytes(text: &str, mode: TermMode) -> Vec<u8> {
    if mode.contains(TermMode::BRACKETED_PASTE) {
        let clean = text.replace('\x1b', "");
        format!("\x1b[200~{clean}\x1b[201~").into_bytes()
    } else {
        text.replace("\r\n", "\r").replace('\n', "\r").into_bytes()
    }
}

/// Quantas linhas viram comandos se o texto for colado sem confirmação. Zero quando não há
/// risco: o programa usa "bracketed paste" (Claude Code, bash 5.1+) ou é uma linha só.
pub fn risky_paste_lines(text: &str, mode: TermMode) -> usize {
    if mode.contains(TermMode::BRACKETED_PASTE) {
        return 0;
    }
    let lines = text.trim_end_matches(['\n', '\r']).lines().count();
    if lines > 1 { lines } else { 0 }
}

pub const MOUSE_LEFT: u8 = 0;
pub const MOUSE_MIDDLE: u8 = 1;
pub const MOUSE_WHEEL_UP: u8 = 64;
pub const MOUSE_WHEEL_DOWN: u8 = 65;
pub const MOUSE_MOTION: u8 = 32;

/// Relato de mouse para programas que capturam o mouse (tmux, htop, vim...).
pub fn mouse_report(
    button: u8,
    col: usize,
    row: usize,
    pressed: bool,
    m: Modifiers,
    mode: TermMode,
) -> Option<Vec<u8>> {
    let mut code = button;
    if m.shift {
        code += 4;
    }
    if m.alt {
        code += 8;
    }
    if m.ctrl {
        code += 16;
    }
    if mode.contains(TermMode::SGR_MOUSE) {
        let end = if pressed { 'M' } else { 'm' };
        return Some(format!("\x1b[<{code};{};{}{end}", col + 1, row + 1).into_bytes());
    }
    // Codificação antiga (X10): limitada a 223 colunas/linhas.
    if col >= 223 || row >= 223 {
        return None;
    }
    let code = if pressed { code } else { 3 + (code & !3) };
    Some(vec![
        0x1b,
        b'[',
        b'M',
        32 + code,
        32 + col as u8 + 1,
        32 + row as u8 + 1,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setas_e_modificadores() {
        let mode = TermMode::default();
        assert_eq!(
            key_bytes(Key::ArrowUp, Modifiers::NONE, mode).unwrap(),
            b"\x1b[A"
        );
        assert_eq!(
            key_bytes(Key::ArrowUp, Modifiers::NONE, TermMode::APP_CURSOR).unwrap(),
            b"\x1bOA"
        );
        assert_eq!(
            key_bytes(Key::ArrowRight, Modifiers::CTRL, mode).unwrap(),
            b"\x1b[1;5C"
        );
        assert_eq!(key_bytes(Key::A, Modifiers::CTRL, mode).unwrap(), [0x01]);
        assert_eq!(
            key_bytes(Key::Enter, Modifiers::SHIFT, mode).unwrap(),
            b"\x1b\r"
        );
        assert!(key_bytes(Key::A, Modifiers::NONE, mode).is_none());
    }

    #[test]
    fn colagem_arriscada() {
        let plain = TermMode::default();
        assert_eq!(risky_paste_lines("ls\n", plain), 0);
        assert_eq!(risky_paste_lines("ls\r\nrm x\r\n", plain), 2);
        assert_eq!(risky_paste_lines("a\nb\nc", TermMode::BRACKETED_PASTE), 0);
    }

    #[test]
    fn colar() {
        assert_eq!(paste_bytes("a\nb", TermMode::default()), b"a\rb");
        assert_eq!(
            paste_bytes("a\nb", TermMode::BRACKETED_PASTE),
            b"\x1b[200~a\nb\x1b[201~"
        );
    }
}
