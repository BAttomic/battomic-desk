//! Widget do terminal: desenha a grade do `alacritty_terminal` e traduz teclado e mouse.
//!
//! Atalhos no padrão do Windows Terminal:
//! - Ctrl+C copia se houver seleção; sem seleção, envia ^C (interromper).
//! - Ctrl+V / Shift+Insert colam; botão direito copia a seleção ou cola.
//! - Ctrl+Shift+C copia; Shift+PageUp/PageDown rolam o histórico.
//! - A busca é aberta pelo app (atalho configurável), que chama `Search::show`.

use alacritty_terminal::Term;
use alacritty_terminal::grid::Scroll;
use alacritty_terminal::index::{Column, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{TermMode, point_to_viewport, viewport_to_point};
use alacritty_terminal::vte::ansi::{Color, CursorShape};
use eframe::egui::{
    self, Align2, Color32, CursorIcon, Event, EventFilter, FontId, Key, Modifiers, MouseWheelUnit,
    PointerButton, Pos2, Rect, Sense, Stroke, StrokeKind, pos2, vec2,
};

use super::input::{
    self, MOUSE_LEFT, MOUSE_MIDDLE, MOUSE_MOTION, MOUSE_WHEEL_DOWN, MOUSE_WHEEL_UP,
};
use super::palette::{self, Palette};
use super::search::SearchStatus;
use super::session::{Listener, Session};
use crate::widgets::{self, Icon};

pub struct TerminalStyle {
    pub font_size: f32,
    pub padding: f32,
}

impl Default for TerminalStyle {
    fn default() -> Self {
        Self {
            font_size: 14.0,
            padding: 6.0,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum ViewAction {
    None,
    Reconnect,
}

const MULTI_CLICK_SECS: f64 = 0.4;

/// Trecho de texto ASCII com o mesmo estilo, desenhado de uma vez só.
struct Run {
    pos: Pos2,
    row: usize,
    next_col: usize,
    text: String,
    color: Color32,
    bold: bool,
}

struct Glyph {
    pos: Pos2,
    text: String,
    color: Color32,
    bold: bool,
    /// Itálico vem de outra fonte (Consolas), então é desenhado célula a célula.
    italic: bool,
}

fn flush(run: &mut Option<Run>, glyphs: &mut Vec<Glyph>) {
    if let Some(r) = run.take() {
        glyphs.push(Glyph {
            pos: r.pos,
            text: r.text,
            color: r.color,
            bold: r.bold,
            italic: false,
        });
    }
}

fn copy_selection(ctx: &egui::Context, term: &mut Term<Listener>) -> bool {
    match term.selection_to_string().filter(|t| !t.is_empty()) {
        Some(text) => {
            ctx.copy_text(text);
            term.selection = None;
            true
        }
        None => false,
    }
}

/// Cola o texto, ou guarda para confirmar se várias linhas virariam comandos.
fn paste_or_ask(session: &mut Session, typed: &mut Vec<u8>, text: &str, mode: TermMode) {
    if input::risky_paste_lines(text, mode) > 0 {
        session.view.pending_paste = Some(text.to_owned());
    } else {
        typed.extend(input::paste_bytes(text, mode));
    }
}

fn read_clipboard() -> Option<String> {
    arboard::Clipboard::new().ok()?.get_text().ok()
}

pub fn show(
    ui: &mut egui::Ui,
    session: &mut Session,
    palette: &Palette,
    style: &TerminalStyle,
) -> ViewAction {
    let ctx = ui.ctx().clone();
    let font_id = FontId::monospace(style.font_size);
    let (cell_w, cell_h) =
        ctx.fonts_mut(|f| (f.glyph_width(&font_id, 'M'), f.row_height(&font_id)));

    let rect = ui.available_rect_before_wrap();
    let id = ui.scope_id().with("terminal");
    let response = ui.interact(rect, id, Sense::click_and_drag());
    ui.advance_cursor_after_rect(rect);

    let inner = rect.shrink(style.padding);
    let cols = ((inner.width() / cell_w).floor() as usize).max(2);
    let rows = ((inner.height() / cell_h).floor() as usize).max(1);
    session.resize(cols, rows, cell_w, cell_h);

    // Foco do teclado: o terminal fica com Tab, setas e Esc.
    if std::mem::take(&mut session.view.want_focus)
        || response.clicked()
        || response.drag_started()
        || response.secondary_clicked()
    {
        response.request_focus();
    }
    // Com um diálogo aberto o app desabilita a área do terminal: ele não recebe teclas.
    let focused = response.has_focus() && ui.is_enabled();
    if focused {
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                id,
                EventFilter {
                    tab: true,
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    escape: true,
                },
            )
        });
    }
    if response.hovered() {
        ctx.set_cursor_icon(CursorIcon::Text);
    }

    let term_arc = session.term.clone();
    let mut term = term_arc.lock();
    let mode = *term.mode();
    let exited = session.exited.is_some();

    if focused != session.view.had_focus {
        session.view.had_focus = focused;
        term.is_focused = focused;
        if mode.contains(TermMode::FOCUS_IN_OUT) && !exited {
            session.write(if focused {
                &b"\x1b[I"[..]
            } else {
                &b"\x1b[O"[..]
            });
        }
    }

    let (events, modifiers, now, pointer, primary_down) = ui.input(|i| {
        (
            i.events.clone(),
            i.modifiers,
            i.time,
            i.pointer.latest_pos(),
            i.pointer.primary_down(),
        )
    });
    // Com Shift o mouse volta a selecionar localmente, mesmo se o programa capturar o mouse.
    let mouse_mode = mode.intersects(TermMode::MOUSE_MODE) && !modifiers.shift && !exited;

    let cell_at = |pos: Pos2| -> (usize, usize, Side) {
        let x = ((pos.x - inner.min.x) / cell_w).max(0.0);
        let y = ((pos.y - inner.min.y) / cell_h).max(0.0);
        let col = (x as usize).min(cols - 1);
        let row = (y as usize).min(rows - 1);
        let side = if x.fract() < 0.5 {
            Side::Left
        } else {
            Side::Right
        };
        (col, row, side)
    };

    let mut action = ViewAction::None;
    let mut typed: Vec<u8> = Vec::new();

    for event in &events {
        match event {
            Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: m,
            } => {
                let inside = rect.contains(*pos);
                // Botão direito é sempre local, como no terminal do Windows: copia ou cola.
                if *button == PointerButton::Secondary {
                    if *pressed
                        && inside
                        && !exited
                        && !copy_selection(&ctx, &mut term)
                        && let Some(text) = read_clipboard()
                    {
                        paste_or_ask(session, &mut typed, &text, mode);
                    }
                    continue;
                }
                let code = match button {
                    PointerButton::Primary => MOUSE_LEFT,
                    PointerButton::Middle => MOUSE_MIDDLE,
                    _ => continue,
                };
                let (col, row, side) = cell_at(*pos);

                if mouse_mode {
                    if *pressed && inside {
                        session.view.mouse_button = Some(code);
                        session.view.last_mouse_cell = Some((col, row));
                        if let Some(b) = input::mouse_report(code, col, row, true, *m, mode) {
                            session.write(b);
                        }
                    } else if !*pressed && session.view.mouse_button == Some(code) {
                        session.view.mouse_button = None;
                        if let Some(b) = input::mouse_report(code, col, row, false, *m, mode) {
                            session.write(b);
                        }
                    }
                    continue;
                }

                if code != MOUSE_LEFT {
                    continue;
                }
                if *pressed && inside {
                    let count = match session.view.last_click {
                        Some((t, c, r)) if now - t < MULTI_CLICK_SECS && c == col && r == row => {
                            session.view.click_count % 3 + 1
                        }
                        _ => 1,
                    };
                    session.view.click_count = count;
                    session.view.last_click = Some((now, col, row));
                    let kind = match count {
                        2 => SelectionType::Semantic,
                        3 => SelectionType::Lines,
                        _ => SelectionType::Simple,
                    };
                    let offset = term.grid().display_offset();
                    let point = viewport_to_point(offset, Point::new(row, Column(col)));
                    term.selection = Some(Selection::new(kind, point, side));
                    session.view.selecting = true;
                } else if !*pressed && session.view.selecting {
                    session.view.selecting = false;
                    if term.selection.as_ref().is_some_and(|s| s.is_empty()) {
                        term.selection = None;
                    }
                }
            }

            Event::MouseWheel {
                unit,
                delta,
                modifiers: m,
                ..
            } if response.contains_pointer() => {
                let lines = match unit {
                    MouseWheelUnit::Point => delta.y / cell_h,
                    MouseWheelUnit::Line => delta.y * 3.0,
                    MouseWheelUnit::Page => delta.y * rows as f32,
                };
                session.view.wheel_acc += lines;
                let steps = session.view.wheel_acc.trunc() as i32;
                session.view.wheel_acc -= steps as f32;
                if steps == 0 {
                    continue;
                }
                if mouse_mode {
                    let (col, row, _) = cell_at(pointer.unwrap_or(inner.center()));
                    let button = if steps > 0 {
                        MOUSE_WHEEL_UP
                    } else {
                        MOUSE_WHEEL_DOWN
                    };
                    for _ in 0..steps.unsigned_abs() {
                        if let Some(b) = input::mouse_report(button, col, row, true, *m, mode) {
                            session.write(b);
                        }
                    }
                } else if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL)
                    && !exited
                {
                    // Programas em tela cheia (less, vim) recebem setas em vez de rolar o histórico.
                    let key = if steps > 0 {
                        Key::ArrowUp
                    } else {
                        Key::ArrowDown
                    };
                    for _ in 0..steps.unsigned_abs() {
                        if let Some(b) = input::key_bytes(key, Modifiers::NONE, mode) {
                            session.write(b);
                        }
                    }
                } else {
                    term.scroll_display(Scroll::Delta(steps));
                }
            }

            Event::Text(text) if focused && !exited && session.view.pending_paste.is_none() => {
                if modifiers.alt && !modifiers.ctrl {
                    typed.push(0x1b);
                }
                typed.extend_from_slice(text.as_bytes());
            }

            Event::Key {
                key,
                pressed: true,
                modifiers: m,
                ..
            } if focused => {
                if exited {
                    if *key == Key::Enter {
                        action = ViewAction::Reconnect;
                    }
                    continue;
                }
                // Colagem esperando confirmação: Enter cola, Esc cancela, o resto é ignorado.
                if let Some(text) = session.view.pending_paste.take() {
                    match key {
                        Key::Enter => typed.extend(input::paste_bytes(&text, mode)),
                        Key::Escape => {}
                        _ => session.view.pending_paste = Some(text),
                    }
                    continue;
                }
                if m.ctrl && m.shift && *key == Key::C {
                    copy_selection(&ctx, &mut term);
                    continue;
                }
                if m.shift
                    && !m.ctrl
                    && !mode.contains(TermMode::ALT_SCREEN)
                    && matches!(key, Key::PageUp | Key::PageDown)
                {
                    term.scroll_display(if *key == Key::PageUp {
                        Scroll::PageUp
                    } else {
                        Scroll::PageDown
                    });
                    continue;
                }
                if let Some(bytes) = input::key_bytes(*key, *m, mode) {
                    typed.extend(bytes);
                }
            }

            Event::Copy if focused => {
                if !copy_selection(&ctx, &mut term) && !exited {
                    typed.push(0x03);
                }
            }
            Event::Cut if focused && !exited => typed.push(0x18),
            Event::Paste(text) if focused && !exited => {
                paste_or_ask(session, &mut typed, text, mode)
            }
            _ => {}
        }
    }

    // Arrastar com o botão esquerdo: estende a seleção (com rolagem automática nas bordas).
    if session.view.selecting {
        if !primary_down {
            session.view.selecting = false;
        } else if let Some(pos) = pointer {
            if pos.y < inner.min.y {
                term.scroll_display(Scroll::Delta(1));
                ctx.request_repaint();
            } else if pos.y > inner.max.y {
                term.scroll_display(Scroll::Delta(-1));
                ctx.request_repaint();
            }
            let (col, row, side) = cell_at(pos);
            let offset = term.grid().display_offset();
            let point = viewport_to_point(offset, Point::new(row, Column(col)));
            if let Some(selection) = term.selection.as_mut() {
                selection.update(point, side);
            }
        }
    }

    // Arrastar com o mouse capturado pelo programa (tmux, vim...).
    if mouse_mode
        && mode.intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION)
        && let (Some(button), Some(pos)) = (session.view.mouse_button, pointer)
    {
        let (col, row, _) = cell_at(pos);
        if session.view.last_mouse_cell != Some((col, row)) {
            session.view.last_mouse_cell = Some((col, row));
            if let Some(b) =
                input::mouse_report(button + MOUSE_MOTION, col, row, true, modifiers, mode)
            {
                session.write(b);
            }
        }
    }

    if !typed.is_empty() {
        term.scroll_display(Scroll::Bottom);
        term.selection = None;
        session.write(typed);
    }

    // ---- Desenho ----
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, palette.bg);

    let matches = session.view.search.visible_matches(&term);
    let focused_match = session.view.search.focused().cloned();

    let content = term.renderable_content();
    let offset = content.display_offset;
    let selection = content.selection;
    let cursor = content.cursor;
    let colors = content.colors;
    let cursor_cell = point_to_viewport(offset, cursor.point)
        .filter(|p| p.line < rows && cursor.shape != CursorShape::Hidden && !exited);

    let mut backgrounds: Vec<(Rect, Color32)> = Vec::new();
    let mut glyphs: Vec<Glyph> = Vec::new();
    let mut lines: Vec<([Pos2; 2], Color32)> = Vec::new();
    let mut run: Option<Run> = None;

    for indexed in content.display_iter {
        let cell = indexed.cell;
        if cell
            .flags
            .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
        {
            continue;
        }
        let row = (indexed.point.line.0 + offset as i32) as usize;
        let col = indexed.point.column.0;
        let width = if cell.flags.contains(Flags::WIDE_CHAR) {
            2.0
        } else {
            1.0
        };
        let bold = cell.flags.contains(Flags::BOLD);
        let italic = cell.flags.contains(Flags::ITALIC);

        let mut fg_color = cell.fg;
        if bold
            && let Color::Named(n) = fg_color
            && (n as usize) < 8
        {
            fg_color = Color::Named(n.to_bright());
        }
        let mut fg = palette.resolve(fg_color, colors);
        let mut bg = palette.resolve(cell.bg, colors);
        if cell.flags.contains(Flags::DIM) {
            fg = palette::dim(fg);
        }
        if cell.flags.contains(Flags::INVERSE) {
            std::mem::swap(&mut fg, &mut bg);
        }
        if selection
            .as_ref()
            .is_some_and(|s| s.contains(indexed.point))
        {
            bg = palette.selection;
        }
        if let Some(m) = matches.iter().find(|m| m.contains(&indexed.point)) {
            if focused_match.as_ref() == Some(m) {
                bg = palette.search_focus;
                fg = palette.bg;
            } else {
                bg = palette.search_match;
            }
        }
        let is_cursor = cursor_cell == Some(Point::new(row, Column(col)));
        if is_cursor && focused && cursor.shape == CursorShape::Block {
            bg = palette.cursor;
            fg = palette.bg;
        }

        let pos = pos2(
            inner.min.x + col as f32 * cell_w,
            inner.min.y + row as f32 * cell_h,
        );
        if bg != palette.bg {
            let r = Rect::from_min_size(pos, vec2(cell_w * width, cell_h));
            match backgrounds.last_mut() {
                Some((last, c))
                    if *c == bg && (last.max.x - r.min.x).abs() < 0.5 && last.min.y == r.min.y =>
                {
                    last.max.x = r.max.x;
                }
                _ => backgrounds.push((r, bg)),
            }
        }

        let c = cell.c;
        let visible = !cell.flags.contains(Flags::HIDDEN) && !matches!(c, ' ' | '\t' | '\0');
        let simple = !italic && c.is_ascii() && width == 1.0 && cell.zerowidth().is_none();
        let same_spot = run
            .as_ref()
            .is_some_and(|r| r.row == row && r.next_col == col);
        let same_style = run
            .as_ref()
            .is_some_and(|r| r.color == fg && r.bold == bold);

        if visible && simple && same_spot && same_style || c == ' ' && same_spot {
            let r = run.as_mut().expect("run existente");
            r.text.push(c);
            r.next_col += 1;
        } else if visible && simple {
            flush(&mut run, &mut glyphs);
            run = Some(Run {
                pos,
                row,
                next_col: col + 1,
                text: c.to_string(),
                color: fg,
                bold,
            });
        } else {
            flush(&mut run, &mut glyphs);
            if visible {
                let mut text = c.to_string();
                if let Some(extra) = cell.zerowidth() {
                    text.extend(extra);
                }
                glyphs.push(Glyph {
                    pos,
                    text,
                    color: fg,
                    bold,
                    italic,
                });
            }
        }

        let right = pos.x + cell_w * width;
        if cell.flags.intersects(Flags::ALL_UNDERLINES) {
            let y = pos.y + cell_h - 1.5;
            lines.push(([pos2(pos.x, y), pos2(right, y)], fg));
        }
        if cell.flags.contains(Flags::STRIKEOUT) {
            let y = pos.y + cell_h * 0.5;
            lines.push(([pos2(pos.x, y), pos2(right, y)], fg));
        }
    }
    flush(&mut run, &mut glyphs);

    for (r, c) in backgrounds {
        painter.rect_filled(r, 0.0, c);
    }

    if let Some(p) = cursor_cell {
        let pos = pos2(
            inner.min.x + p.column.0 as f32 * cell_w,
            inner.min.y + p.line as f32 * cell_h,
        );
        let cell_rect = Rect::from_min_size(pos, vec2(cell_w, cell_h));
        match cursor.shape {
            CursorShape::Block if focused => {} // já desenhado como fundo da célula
            CursorShape::Beam => {
                painter.rect_filled(
                    Rect::from_min_size(pos, vec2(2.0, cell_h)),
                    0.0,
                    palette.cursor,
                );
            }
            CursorShape::Underline => {
                let r = Rect::from_min_size(pos2(pos.x, pos.y + cell_h - 2.0), vec2(cell_w, 2.0));
                painter.rect_filled(r, 0.0, palette.cursor);
            }
            _ => {
                painter.rect_stroke(
                    cell_rect,
                    0.0,
                    Stroke::new(1.0, palette.cursor),
                    StrokeKind::Inside,
                );
            }
        }
    }

    let italic_font = FontId::new(
        style.font_size,
        egui::FontFamily::Name(crate::fonts::MONO_ITALIC.into()),
    );
    for g in glyphs {
        // O itálico tem outras medidas: centraliza na altura da célula.
        let (pos, align, font) = if g.italic {
            (
                g.pos + vec2(0.0, cell_h / 2.0),
                Align2::LEFT_CENTER,
                &italic_font,
            )
        } else {
            (g.pos, Align2::LEFT_TOP, &font_id)
        };
        if g.bold {
            painter.text(pos + vec2(0.5, 0.0), align, &g.text, font.clone(), g.color);
        }
        painter.text(pos, align, g.text, font.clone(), g.color);
    }
    for (points, c) in lines {
        painter.line_segment(points, Stroke::new(1.0, c));
    }

    drop(term);

    if session.view.search.open {
        search_bar(&ctx, id, session, rect, !matches.is_empty());
    }
    if session.view.pending_paste.is_some() {
        paste_bar(&ctx, id, session, rect);
    }

    if let Some(message) = &session.exited {
        let bar = Rect::from_min_max(pos2(rect.min.x, rect.max.y - 32.0), rect.max);
        painter.rect_filled(bar, 0.0, Color32::from_rgb(0x2a, 0x1d, 0x21));
        painter.text(
            bar.left_center() + vec2(12.0, 0.0),
            Align2::LEFT_CENTER,
            format!("{message}  Enter reconecta"),
            FontId::proportional(14.0),
            palette.fg,
        );
    }

    action
}

/// Barra de busca flutuante no canto superior direito do terminal.
fn search_bar(
    ctx: &egui::Context,
    id: egui::Id,
    session: &mut Session,
    rect: Rect,
    visible_matches: bool,
) {
    const WIDTH: f32 = 340.0;
    let pos = pos2(
        (rect.max.x - WIDTH - 14.0).max(rect.min.x),
        rect.min.y + 10.0,
    );
    let mut changed = false;
    let mut step: Option<bool> = None;
    let mut close = false;

    egui::Area::new(id.with("search"))
        .fixed_pos(pos)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style())
                .inner_margin(egui::Margin::symmetric(8, 6))
                .show(ui, |ui| {
                    ui.set_width(WIDTH - 16.0);
                    ui.horizontal(|ui| {
                        let search = &mut session.view.search;
                        let edit = ui.add(
                            egui::TextEdit::singleline(&mut search.query)
                                .hint_text("Buscar no terminal")
                                .desired_width(170.0),
                        );
                        if std::mem::take(&mut search.want_focus) {
                            edit.request_focus();
                        }
                        changed = edit.changed();
                        if edit.lost_focus() {
                            let (enter, escape, shift) = ui.input(|i| {
                                (
                                    i.key_pressed(Key::Enter),
                                    i.key_pressed(Key::Escape),
                                    i.modifiers.shift,
                                )
                            });
                            if enter {
                                step = Some(!shift);
                                edit.request_focus();
                            } else if escape {
                                close = true;
                            }
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            if widgets::icon_button(ui, Icon::Close, "Fechar (Esc)").clicked() {
                                close = true;
                            }
                            if widgets::icon_button(
                                ui,
                                Icon::ChevronDown,
                                "Mais recente (Shift+Enter)",
                            )
                            .clicked()
                            {
                                step = Some(false);
                            }
                            if widgets::icon_button(ui, Icon::ChevronUp, "Mais antigo (Enter)")
                                .clicked()
                            {
                                step = Some(true);
                            }
                            if search.status == SearchStatus::NotFound && !visible_matches {
                                ui.label(widgets::muted("Nada encontrado").small());
                            }
                        });
                    });
                });
        });

    let term_arc = session.term.clone();
    let mut term = term_arc.lock();
    if changed {
        session.view.search.update_query(&mut term);
    }
    if let Some(older) = step {
        session.view.search.step(&mut term, older);
    }
    drop(term);
    if close {
        session.view.search.hide();
        session.view.want_focus = true;
    }
}

/// Confirmação de colagem com várias linhas, no rodapé do terminal.
fn paste_bar(ctx: &egui::Context, id: egui::Id, session: &mut Session, rect: Rect) {
    let mode = *session.term.lock().mode();
    let Some(text) = session.view.pending_paste.as_deref() else {
        return;
    };
    let lines = input::risky_paste_lines(text, mode).max(2);
    let mut paste = false;
    let mut cancel = false;
    egui::Area::new(id.with("paste"))
        .fixed_pos(pos2(rect.min.x + 12.0, rect.max.y - 58.0))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style())
                .inner_margin(egui::Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(format!("Colar {lines} linhas?"));
                        ui.label(widgets::muted("Aqui cada linha roda como um comando.").small());
                        ui.add_space(8.0);
                        paste = ui.add(widgets::primary_button("Colar (Enter)")).clicked();
                        cancel = ui.button("Cancelar (Esc)").clicked();
                    });
                });
        });
    if paste && let Some(text) = session.view.pending_paste.take() {
        session.term.lock().scroll_display(Scroll::Bottom);
        session.write(input::paste_bytes(&text, mode));
    }
    if cancel {
        session.view.pending_paste = None;
    }
    if paste || cancel {
        session.view.want_focus = true;
    }
}
