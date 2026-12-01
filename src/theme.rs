//! Cores e estilo da interface: a identidade B_Attomic (a mesma do site).
//!
//! Superfícies em cinzas neutros quase pretos, texto em três níveis (branco, cinza claro e
//! cinza médio), um único destaque amarelo-claro para seleção, foco e ação principal, e
//! mono (Geist Mono) nos menus, botões e rótulos. Cores de estado só onde há estado.

use eframe::egui::{
    self, Color32, CornerRadius, FontFamily, FontId, Margin, Shadow, Stroke, TextStyle, Theme,
    Visuals, vec2,
};

use crate::fonts::{HEADING, UI_MONO, UI_MONO_MEDIUM};

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// Fundo do terminal, da barra de menus e das abas ativas (`--bg-primary`).
pub const BG_TERM: Color32 = rgb(0x181818);
/// Painel lateral e barra de abas (`--bg-secondary`).
pub const BG_PANEL: Color32 = rgb(0x1f1f1f);
/// Campos, botões e diálogos (`--bg-card`).
pub const BG_RAISED: Color32 = rgb(0x242424);
/// Passar o mouse e item selecionado da lista (`--bg-hover`).
pub const BG_HOVER: Color32 = rgb(0x2a2a2a);
/// Seleção de texto: o destaque bem diluído.
pub const BG_SELECTED: Color32 = rgb(0x3d3c33);
pub const BORDER: Color32 = rgb(0x2b2b2b);
pub const BORDER_LIGHT: Color32 = rgb(0x3a3a3a);
pub const TEXT: Color32 = rgb(0xb1b1b1);
pub const TEXT_STRONG: Color32 = rgb(0xffffff);
pub const TEXT_MUTED: Color32 = rgb(0x8f8f8f);
pub const ACCENT: Color32 = rgb(0xf7f4be);
pub const ON_ACCENT: Color32 = rgb(0x181818);
pub const OK: Color32 = rgb(0x5aee6c);
pub const WARN: Color32 = rgb(0xf0a85a);
pub const DANGER: Color32 = rgb(0xff6b6b);
pub const DANGER_BG: Color32 = rgb(0x3a2224);
pub const DANGER_FILL: Color32 = rgb(0xb83f45);

/// Fonte mono da interface no tamanho dado.
pub fn ui_mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(UI_MONO.into()))
}

pub fn apply(ctx: &egui::Context) {
    ctx.set_theme(Theme::Dark);
    ctx.options_mut(|o| o.zoom_with_keyboard = false);

    let mut v = Visuals::dark();
    v.panel_fill = BG_PANEL;
    v.window_fill = BG_RAISED;
    v.window_stroke = Stroke::new(1.0, BORDER_LIGHT);
    v.window_corner_radius = CornerRadius::same(12);
    v.window_shadow = Shadow {
        offset: [0, 10],
        blur: 28,
        spread: 0,
        color: Color32::from_black_alpha(160),
    };
    v.popup_shadow = Shadow {
        offset: [0, 4],
        blur: 14,
        spread: 0,
        color: Color32::from_black_alpha(130),
    };
    v.menu_corner_radius = CornerRadius::same(8);
    v.extreme_bg_color = BG_TERM;
    v.faint_bg_color = BG_RAISED;
    v.code_bg_color = BG_TERM;
    v.hyperlink_color = ACCENT;
    v.warn_fg_color = WARN;
    v.error_fg_color = DANGER;
    v.selection.bg_fill = BG_SELECTED;
    v.selection.stroke = Stroke::new(1.0, ACCENT);
    v.text_cursor.stroke = Stroke::new(2.0, ACCENT);

    let radius = CornerRadius::same(4);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = BG_PANEL;
    w.noninteractive.weak_bg_fill = BG_PANEL;
    w.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    w.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    w.noninteractive.corner_radius = radius;

    w.inactive.bg_fill = BG_RAISED;
    w.inactive.weak_bg_fill = BG_RAISED;
    w.inactive.bg_stroke = Stroke::new(1.0, BORDER_LIGHT);
    w.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    w.inactive.corner_radius = radius;

    w.hovered.bg_fill = BG_HOVER;
    w.hovered.weak_bg_fill = BG_HOVER;
    w.hovered.bg_stroke = Stroke::new(1.0, TEXT_MUTED);
    w.hovered.fg_stroke = Stroke::new(1.5, TEXT_STRONG);
    w.hovered.corner_radius = radius;
    w.hovered.expansion = 0.0;

    w.active.bg_fill = BG_HOVER;
    w.active.weak_bg_fill = BG_HOVER;
    w.active.bg_stroke = Stroke::new(1.0, ACCENT);
    w.active.fg_stroke = Stroke::new(1.5, TEXT_STRONG);
    w.active.corner_radius = radius;
    w.active.expansion = 0.0;

    w.open = w.hovered;
    ctx.set_visuals_of(Theme::Dark, v);

    ctx.style_mut_of(Theme::Dark, |s| {
        s.spacing.item_spacing = vec2(8.0, 6.0);
        s.spacing.button_padding = vec2(12.0, 5.0);
        s.spacing.interact_size.y = 26.0;
        s.spacing.window_margin = Margin::same(18);
        s.spacing.menu_margin = Margin::same(6);
        s.text_styles = [
            (
                TextStyle::Small,
                FontId::new(11.5, FontFamily::Proportional),
            ),
            (TextStyle::Body, FontId::new(13.5, FontFamily::Proportional)),
            (
                TextStyle::Button,
                FontId::new(12.0, FontFamily::Name(UI_MONO_MEDIUM.into())),
            ),
            (
                TextStyle::Heading,
                FontId::new(17.0, FontFamily::Name(HEADING.into())),
            ),
            (
                TextStyle::Monospace,
                FontId::new(12.5, FontFamily::Monospace),
            ),
        ]
        .into();
    });
}

/// Converte `#rrggbb` (ou `rrggbb`) numa cor.
pub fn parse_color(text: &str) -> Option<Color32> {
    let hex = text.trim().trim_start_matches('#');
    if hex.len() != 6 {
        return None;
    }
    u32::from_str_radix(hex, 16).ok().map(rgb)
}

pub fn color_hex(c: Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}

/// Cor de um perfil, com cinza quando não definida ou inválida.
pub fn profile_color(color: Option<&str>) -> Color32 {
    color.and_then(parse_color).unwrap_or(TEXT_MUTED)
}
