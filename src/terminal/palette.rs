//! Paleta de cores do terminal (tema escuro) e conversão das cores ANSI.

use alacritty_terminal::term::color::Colors;
use alacritty_terminal::vte::ansi::{Color, NamedColor, Rgb};
use eframe::egui::Color32;

pub struct Palette {
    ansi: [Color32; 16],
    pub fg: Color32,
    pub bg: Color32,
    pub cursor: Color32,
    pub selection: Color32,
    /// Resultados da busca (Ctrl+Shift+F) e o resultado atual.
    pub search_match: Color32,
    pub search_focus: Color32,
}

const fn hex(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

impl Default for Palette {
    fn default() -> Self {
        Self {
            ansi: [
                hex(0x242424), // black
                hex(0xe06c75), // red
                hex(0x98c379), // green
                hex(0xe5c07b), // yellow
                hex(0x61afef), // blue
                hex(0xc678dd), // magenta
                hex(0x56b6c2), // cyan
                hex(0xc8ccd4), // white
                hex(0x6b6b6b), // bright black
                hex(0xff7a85), // bright red
                hex(0xb5e890), // bright green
                hex(0xffd68a), // bright yellow
                hex(0x82c4ff), // bright blue
                hex(0xdc9cf0), // bright magenta
                hex(0x7fd4df), // bright cyan
                hex(0xf2f4f8), // bright white
            ],
            fg: hex(0xe4e4e4),
            bg: hex(0x181818),
            cursor: hex(0xf7f4be),
            selection: hex(0x454439),
            search_match: hex(0x4b4220),
            search_focus: hex(0xd19a66),
        }
    }
}

pub fn from_rgb(c: Rgb) -> Color32 {
    Color32::from_rgb(c.r, c.g, c.b)
}

fn to_rgb(c: Color32) -> Rgb {
    Rgb {
        r: c.r(),
        g: c.g(),
        b: c.b(),
    }
}

pub fn dim(c: Color32) -> Color32 {
    let f = |v: u8| (v as f32 * 0.66) as u8;
    Color32::from_rgb(f(c.r()), f(c.g()), f(c.b()))
}

impl Palette {
    /// Cores 0–255 do padrão xterm (16 ANSI + cubo 6×6×6 + 24 tons de cinza).
    pub fn indexed(&self, i: u8) -> Color32 {
        match i {
            0..=15 => self.ansi[i as usize],
            16..=231 => {
                let i = i - 16;
                let level = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
                Color32::from_rgb(level(i / 36), level((i / 6) % 6), level(i % 6))
            }
            _ => {
                let v = 8 + (i - 232) * 10;
                Color32::from_rgb(v, v, v)
            }
        }
    }

    pub fn named(&self, color: NamedColor) -> Color32 {
        let index = color as usize;
        if index < 16 {
            return self.ansi[index];
        }
        match color {
            NamedColor::Foreground | NamedColor::BrightForeground => self.fg,
            NamedColor::Background => self.bg,
            NamedColor::Cursor => self.cursor,
            NamedColor::DimForeground => dim(self.fg),
            // DimBlack..DimWhite
            other => {
                let base = (other as usize).saturating_sub(NamedColor::DimBlack as usize);
                if base < 8 {
                    dim(self.ansi[base])
                } else {
                    self.fg
                }
            }
        }
    }

    /// Resolve uma cor de célula, respeitando cores redefinidas pelo programa (OSC 4/10/11).
    pub fn resolve(&self, color: Color, overrides: &Colors) -> Color32 {
        match color {
            Color::Spec(rgb) => from_rgb(rgb),
            Color::Indexed(i) => overrides[i as usize]
                .map(from_rgb)
                .unwrap_or_else(|| self.indexed(i)),
            Color::Named(n) => overrides[n].map(from_rgb).unwrap_or_else(|| self.named(n)),
        }
    }

    /// Cor de um índice da tabela do terminal, para responder consultas de cor.
    pub fn by_index(&self, index: usize, overrides: &Colors) -> Rgb {
        if let Some(rgb) = overrides[index] {
            return rgb;
        }
        let color = match index {
            0..=255 => self.indexed(index as u8),
            256 => self.fg,
            257 => self.bg,
            258 => self.cursor,
            _ => self.fg,
        };
        to_rgb(color)
    }
}
