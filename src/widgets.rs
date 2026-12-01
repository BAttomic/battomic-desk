//! Peças pequenas de interface: ícones desenhados (traço único de 1,5 px), botões e marcadores.

use std::f32::consts::TAU;

use eframe::egui::{self, Color32, Rect, Response, RichText, Sense, Shape, Stroke, Ui, pos2, vec2};

use crate::theme;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Close,
    ChevronUp,
    ChevronDown,
    ChevronRight,
    Menu,
    Eye,
    EyeOff,
    Plus,
    Refresh,
}

pub fn paint_icon(painter: &egui::Painter, rect: Rect, icon: Icon, color: Color32) {
    let stroke = Stroke::new(1.5, color);
    let c = rect.center();
    let r = rect.width().min(rect.height()) / 2.0;
    match icon {
        Icon::Close => {
            let d = r * 0.8;
            painter.line_segment([c + vec2(-d, -d), c + vec2(d, d)], stroke);
            painter.line_segment([c + vec2(-d, d), c + vec2(d, -d)], stroke);
        }
        Icon::ChevronUp | Icon::ChevronDown => {
            let dy = if icon == Icon::ChevronUp { -1.0 } else { 1.0 } * r * 0.45;
            let pts = vec![
                c + vec2(-r * 0.9, -dy),
                c + vec2(0.0, dy),
                c + vec2(r * 0.9, -dy),
            ];
            painter.add(Shape::line(pts, stroke));
        }
        Icon::ChevronRight => {
            let dx = r * 0.45;
            let pts = vec![
                c + vec2(-dx, -r * 0.9),
                c + vec2(dx, 0.0),
                c + vec2(-dx, r * 0.9),
            ];
            painter.add(Shape::line(pts, stroke));
        }
        Icon::Menu => {
            // As três linhas clássicas (☰).
            for dy in [-0.7, 0.0, 0.7] {
                let y = c.y + dy * r;
                painter.line_segment([egui::pos2(c.x - r, y), egui::pos2(c.x + r, y)], stroke);
            }
        }
        Icon::Eye | Icon::EyeOff => {
            // Contorno do olho (duas curvas) e a pupila.
            let w = r;
            let h = r * 0.55;
            let curve = |sign: f32| -> Vec<egui::Pos2> {
                (0..=16)
                    .map(|i| {
                        let t = i as f32 / 16.0;
                        let x = -w + 2.0 * w * t;
                        let y = sign * h * (1.0 - (x / w).powi(2));
                        c + vec2(x, y)
                    })
                    .collect()
            };
            painter.add(Shape::line(curve(-1.0), stroke));
            painter.add(Shape::line(curve(1.0), stroke));
            painter.circle_stroke(c, r * 0.28, stroke);
            if icon == Icon::EyeOff {
                painter.line_segment([c + vec2(-r, r), c + vec2(r, -r)], stroke);
            }
        }
        Icon::Plus => {
            painter.line_segment([c + vec2(-r, 0.0), c + vec2(r, 0.0)], stroke);
            painter.line_segment([c + vec2(0.0, -r), c + vec2(0.0, r)], stroke);
        }
        Icon::Refresh => {
            let radius = r * 0.85;
            let start = -0.2 * TAU;
            let end = 0.62 * TAU;
            let pts: Vec<_> = (0..=20)
                .map(|i| {
                    let a = start + (end - start) * i as f32 / 20.0;
                    c + vec2(a.cos(), a.sin()) * radius
                })
                .collect();
            let tip = *pts.last().expect("arco");
            painter.add(Shape::line(pts, stroke));
            // Ponta da seta, tangente ao fim do arco.
            let tangent = vec2(-end.sin(), end.cos());
            let normal = vec2(end.cos(), end.sin());
            let s = r * 0.55;
            painter.add(Shape::line(
                vec![
                    tip - tangent * s + normal * s * 0.6,
                    tip,
                    tip - tangent * s - normal * s * 0.6,
                ],
                stroke,
            ));
        }
    }
}

/// Botão quadrado só com ícone; a dica explica a ação.
pub fn icon_button(ui: &mut Ui, icon: Icon, tooltip: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let color = if response.hovered() || response.has_focus() {
            painter.rect_filled(rect, 4.0, theme::BG_HOVER);
            theme::TEXT_STRONG
        } else {
            theme::TEXT_MUTED
        };
        paint_icon(painter, rect.shrink(7.0), icon, color);
    }
    response.on_hover_text(tooltip)
}

/// Marcador circular (cor do perfil, status do servidor).
pub fn dot(ui: &mut Ui, color: Color32, filled: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
    paint_dot(ui.painter(), rect.center(), color, filled);
    response
}

pub fn paint_dot(painter: &egui::Painter, center: egui::Pos2, color: Color32, filled: bool) {
    if filled {
        painter.circle_filled(center, 4.0, color);
    } else {
        painter.circle_stroke(center, 3.5, Stroke::new(1.5, color));
    }
}

/// Botão desenhado à mão: o fundo muda ao passar o mouse (os botões do egui com `fill`
/// têm uma cor só).
fn filled_button(
    text: &str,
    fill: Color32,
    hover: Color32,
    color: Color32,
) -> impl egui::Widget + '_ {
    move |ui: &mut Ui| {
        let font = egui::TextStyle::Button.resolve(ui.style());
        let galley = ui.painter().layout_no_wrap(text.to_owned(), font, color);
        let padding = ui.spacing().button_padding;
        let size = vec2(
            galley.size().x + padding.x * 2.0,
            (galley.size().y + padding.y * 2.0).max(ui.spacing().interact_size.y),
        );
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        if ui.is_rect_visible(rect) {
            let enabled = ui.is_enabled();
            let (bg, fg) = if !enabled {
                (theme::BG_HOVER, theme::TEXT_MUTED)
            } else if response.hovered() || response.has_focus() {
                (hover, color)
            } else {
                (fill, color)
            };
            ui.painter().rect_filled(rect, 4.0, bg);
            let pos = rect.center() - galley.size() / 2.0;
            ui.painter().galley(pos, galley, fg);
        }
        response
    }
}

/// Ação principal da tela: branca, e amarela ao passar o mouse (como os botões do site).
pub fn primary_button(text: &str) -> impl egui::Widget + '_ {
    filled_button(text, theme::TEXT_STRONG, theme::ACCENT, theme::ON_ACCENT)
}

/// Ação destrutiva ou de risco (produção, encerrar sessão).
pub fn danger_button(text: &str) -> impl egui::Widget + '_ {
    filled_button(text, theme::DANGER_FILL, theme::DANGER, theme::TEXT_STRONG)
}

/// Título pequeno de seção, em mono e minúsculas.
pub fn section_label(ui: &mut Ui, text: &str) {
    ui.label(
        RichText::new(text.to_lowercase())
            .font(theme::ui_mono(11.0))
            .color(theme::TEXT_MUTED),
    );
}

/// Texto secundário.
pub fn muted(text: impl Into<String>) -> RichText {
    RichText::new(text.into()).color(theme::TEXT_MUTED)
}

/// Linha clicável de lista, com fundo de hover e de seleção.
pub fn list_row(ui: &mut Ui, selected: bool, height: f32) -> (Rect, Response) {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    let fill = if selected {
        theme::BG_HOVER
    } else if response.hovered() {
        theme::BG_RAISED
    } else {
        Color32::TRANSPARENT
    };
    if fill != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, 4.0, fill);
    }
    if selected {
        // A barrinha amarela à esquerda do item ativo, como no menu do site.
        let bar = Rect::from_center_size(pos2(rect.min.x + 1.0, rect.center().y), vec2(2.0, 12.0));
        ui.painter().rect_filled(bar, 0.0, theme::ACCENT);
    }
    (rect, response)
}

/// Desenha texto à esquerda numa linha de lista, cortando com reticências se não couber.
pub fn row_text(
    ui: &Ui,
    rect: Rect,
    x: f32,
    text: &str,
    color: Color32,
    font: egui::FontId,
    max_width: f32,
) {
    let galley = ui.fonts_mut(|f| {
        let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(max_width.max(10.0));
        f.layout_job(job)
    });
    let pos = pos2(x, rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(pos, galley, color);
}
