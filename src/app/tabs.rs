//! Barra de abas e área central. Cada aba pode estar dividida em vários terminais: cada
//! parte ganha uma tirinha de título, o foco tem a borda amarela e os divisores se arrastam.

use eframe::egui::{self, CornerRadius, FontId, Margin, Rect, RichText, Sense, pos2, vec2};

use super::{App, TabState};
use crate::keys::{Action, Keymap};
use crate::terminal::{self, ViewAction};
use crate::theme;
use crate::widgets::{self, Icon};

const TAB_HEIGHT: f32 = 32.0;
/// Altura da tirinha de título de cada parte, na tela dividida.
const PANE_HEADER: f32 = 22.0;

enum TabAction {
    Activate(usize),
    Close(usize),
    New,
    ToggleSidebar,
    ToggleTransfers,
    StartRename(usize),
    Rename(u64, Option<String>),
    /// Arrastou a aba `from` para a posição `to` (contada sem ela).
    Move {
        from: usize,
        to: usize,
    },
}

/// Arraste de abas na barra durante um quadro.
#[derive(Default)]
struct TabDrag {
    rects: Vec<Rect>,
    dragging: Option<usize>,
    dropped: Option<usize>,
}

impl TabDrag {
    /// Posição de destino (contada sem a aba arrastada) e onde desenhar a marca de inserção.
    fn target(&self, from: usize, x: f32) -> (usize, f32) {
        let others: Vec<&Rect> = self
            .rects
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != from)
            .map(|(_, r)| r)
            .collect();
        let to = others.iter().filter(|r| r.center().x < x).count();
        let line = match others.get(to) {
            Some(r) => r.min.x - 1.0,
            None => others.last().map_or(x, |r| r.max.x + 1.0),
        };
        (to, line)
    }
}

/// Move um item de `from` para `to` (posição contada depois de tirar o item).
pub(super) fn move_item<T>(items: &mut Vec<T>, from: usize, to: usize) {
    if from < items.len() {
        let item = items.remove(from);
        items.insert(to.min(items.len()), item);
    }
}

/// O que uma parte (um terminal) pediu ao ser desenhada.
enum PaneAction {
    Reconnect,
    WithoutSkills,
    Close,
    Connect,
}

impl App {
    pub(super) fn tab_bar(&mut self, ui: &mut egui::Ui) {
        let mut action = None;
        egui::Panel::top("tabs")
            .exact_size(TAB_HEIGHT + 6.0)
            .frame(
                egui::Frame::new()
                    .fill(theme::BG_PANEL)
                    .inner_margin(Margin {
                        left: 6,
                        right: 6,
                        top: 6,
                        bottom: 0,
                    }),
            )
            .show(ui, |ui| {
                // Botão das transferências, sempre à vista no canto direito.
                let right = Rect::from_min_max(
                    pos2(ui.max_rect().max.x - 170.0, ui.max_rect().min.y),
                    pos2(ui.max_rect().max.x, ui.max_rect().min.y + TAB_HEIGHT),
                );
                let pending = self.transfers.pending();
                let label = match pending {
                    0 => "⇅ Transferências".to_owned(),
                    n => format!("⇅ Transferências ({n})"),
                };
                let text = if pending > 0 {
                    RichText::new(label).color(theme::ACCENT)
                } else {
                    RichText::new(label)
                };
                let hint = self
                    .keymap
                    .hint("Arquivos entre este PC e as VPS", Action::Transfers);
                let button = ui
                    .put(
                        Rect::from_min_max(
                            pos2(right.max.x - 160.0, right.center().y - 12.0),
                            pos2(right.max.x, right.center().y + 12.0),
                        ),
                        egui::Button::selectable(
                            self.views
                                .get(self.active_view)
                                .is_some_and(|v| v.transfers),
                            text,
                        ),
                    )
                    .on_hover_text(hint);
                if button.clicked() {
                    action = Some(TabAction::ToggleTransfers);
                }
                let mut tabs_rect = ui.max_rect();
                tabs_rect.max.x = right.min.x - 6.0;
                let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(tabs_rect));
                let ui = &mut ui;
                egui::ScrollArea::horizontal()
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            let label = if self.show_sidebar {
                                "Esconder o painel lateral"
                            } else {
                                "Mostrar o painel lateral"
                            };
                            let hint = self.keymap.hint(label, Action::ToggleSidebar);
                            let (rect, _) =
                                ui.allocate_exact_size(vec2(28.0, TAB_HEIGHT), Sense::hover());
                            let button = ui.put(
                                Rect::from_center_size(rect.center(), vec2(24.0, 24.0)),
                                |ui: &mut egui::Ui| widgets::icon_button(ui, Icon::Menu, &hint),
                            );
                            if button.clicked() {
                                action = Some(TabAction::ToggleSidebar);
                            }
                            ui.add_space(4.0);
                            let mut drag = TabDrag::default();
                            for v in 0..self.views.len() {
                                let view_id = self.views[v].id;
                                if let Some((id, text, focus)) = &mut self.renaming
                                    && *id == view_id
                                {
                                    let edit = ui.add(
                                        egui::TextEdit::singleline(text)
                                            .hint_text("nome da aba")
                                            .desired_width(160.0),
                                    );
                                    if std::mem::take(focus) {
                                        edit.request_focus();
                                    }
                                    drag.rects.push(edit.rect);
                                    if edit.lost_focus() {
                                        let cancel = ui.input(|i| i.key_pressed(egui::Key::Escape));
                                        let name = text.trim().to_owned();
                                        action = Some(if cancel {
                                            TabAction::Rename(view_id, None)
                                        } else {
                                            TabAction::Rename(view_id, Some(name))
                                        });
                                    }
                                    continue;
                                }
                                if let Some(a) = self.tab_widget(ui, v, &mut drag) {
                                    action = Some(a);
                                }
                            }
                            let pointer = ui.input(|i| i.pointer.interact_pos());
                            if let (Some(from), Some(p)) = (drag.dragging, pointer) {
                                let (_, x) = drag.target(from, p.x);
                                let y = drag.rects[from].y_range();
                                ui.painter()
                                    .vline(x, y, egui::Stroke::new(2.0, theme::ACCENT));
                                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                            }
                            if let (Some(from), Some(p)) = (drag.dropped, pointer) {
                                let (to, _) = drag.target(from, p.x);
                                action = Some(TabAction::Move { from, to });
                            }
                            ui.add_space(4.0);
                            let hint = self
                                .keymap
                                .hint("Nova aba do perfil selecionado", Action::NewTab);
                            if widgets::icon_button(ui, Icon::Plus, &hint).clicked() {
                                action = Some(TabAction::New);
                            }
                        });
                    });
            });

        match action {
            Some(TabAction::Activate(v)) if self.views.get(v).is_some_and(|x| x.transfers) => {
                self.active_view = v;
                self.sync_active();
            }
            Some(TabAction::Close(v)) if self.views.get(v).is_some_and(|x| x.transfers) => {
                self.views.remove(v);
                if v < self.active_view {
                    self.active_view -= 1;
                }
                self.sync_active();
            }
            Some(TabAction::Activate(v)) => {
                if let Some(idx) = self.views.get(v).and_then(|v| self.tab_index(v.focus)) {
                    self.activate(idx);
                }
            }
            Some(TabAction::Close(v)) => self.close_view(v),
            Some(TabAction::New) => self.open_selected(),
            Some(TabAction::ToggleSidebar) => self.show_sidebar = !self.show_sidebar,
            Some(TabAction::ToggleTransfers) => self.open_transfers(),
            Some(TabAction::StartRename(v)) => {
                if let Some(view) = self.views.get(v) {
                    let current = view.name.clone().unwrap_or_default();
                    self.renaming = Some((view.id, current, true));
                }
            }
            Some(TabAction::Rename(id, name)) => {
                self.renaming = None;
                if let Some(name) = name
                    && let Some(view) = self.views.iter_mut().find(|v| v.id == id)
                {
                    view.name = Some(name).filter(|n| !n.is_empty());
                }
            }
            Some(TabAction::Move { from, to }) => {
                let active = self.views.get(self.active_view).map(|v| v.id);
                move_item(&mut self.views, from, to);
                if let Some(pos) = active.and_then(|id| self.views.iter().position(|v| v.id == id))
                {
                    self.active_view = pos;
                }
            }
            None => {}
        }
    }

    /// Uma aba na barra: mostra o terminal com foco e quantos terminais ela tem.
    fn tab_widget(&self, ui: &mut egui::Ui, v: usize, drag: &mut TabDrag) -> Option<TabAction> {
        let view = &self.views[v];
        if view.transfers {
            return self.transfers_tab_widget(ui, v, drag);
        }
        let panes: Vec<&super::Tab> = view
            .root
            .leaves()
            .into_iter()
            .filter_map(|id| self.tabs.iter().find(|t| t.id == id))
            .collect();
        let tab = panes
            .iter()
            .find(|t| t.id == view.focus)
            .or(panes.first())?;
        let active = v == self.active_view;
        let attention = panes.iter().any(|t| t.attention);
        let title = match (&view.name, panes.len()) {
            (Some(name), 1) => name.clone(),
            (Some(name), n) => format!("{name}  ·{n}"),
            (None, 1) => tab.title.clone(),
            (None, n) => format!("{}  +{}", tab.title, n - 1),
        };

        let font = FontId::proportional(13.0);
        let text_width = ui.fonts_mut(|f| {
            f.layout_no_wrap(title.clone(), font.clone(), theme::TEXT)
                .size()
                .x
        });
        let width = (text_width + 58.0).clamp(110.0, 260.0);
        let (rect, response) =
            ui.allocate_exact_size(vec2(width, TAB_HEIGHT), Sense::click_and_drag());
        drag.rects.push(rect);
        if response.dragged() {
            drag.dragging = Some(v);
        }
        if response.drag_stopped() {
            drag.dropped = Some(v);
        }

        let close_rect = egui::Rect::from_center_size(
            pos2(rect.max.x - 16.0, rect.center().y),
            vec2(20.0, 20.0),
        );
        let close = ui.interact(
            close_rect,
            ui.scope_id().with(("tab-close", view.id)),
            Sense::click(),
        );

        let painter = ui.painter();
        let fill = if active {
            theme::BG_TERM
        } else if response.hovered() || close.hovered() {
            theme::BG_HOVER
        } else {
            egui::Color32::TRANSPARENT
        };
        let radius = CornerRadius {
            nw: 6,
            ne: 6,
            sw: 0,
            se: 0,
        };
        painter.rect_filled(rect, radius, fill);

        let (dot_filled, status) = match &tab.state {
            TabState::Live(s) if s.exited.is_some() => (false, Some("encerrada")),
            TabState::Live(_) => (true, None),
            TabState::Pending => (false, Some("não conectada")),
            TabState::Uploading { .. } => (false, Some("enviando skills")),
            TabState::Failed(_) => (false, Some("falhou")),
        };
        let dot = pos2(rect.min.x + 14.0, rect.center().y);
        widgets::paint_dot(painter, dot, tab.color, dot_filled);
        if attention {
            painter.circle_stroke(dot, 7.0, egui::Stroke::new(1.5, theme::ACCENT));
        }
        let text_color = if attention {
            theme::ACCENT
        } else if active && dot_filled {
            theme::TEXT_STRONG
        } else if active {
            theme::TEXT
        } else {
            theme::TEXT_MUTED
        };
        widgets::row_text(
            ui,
            rect,
            rect.min.x + 26.0,
            &title,
            text_color,
            font,
            rect.width() - 26.0 - 32.0,
        );

        if active || response.hovered() || close.hovered() {
            if close.hovered() {
                painter.rect_filled(close_rect, 4.0, theme::BG_RAISED);
            }
            let color = if close.hovered() {
                theme::TEXT_STRONG
            } else {
                theme::TEXT_MUTED
            };
            widgets::paint_icon(painter, close_rect.shrink(6.0), Icon::Close, color);
        }

        let mut hint = String::new();
        for pane in &panes {
            if !hint.is_empty() {
                hint.push('\n');
            }
            hint.push_str(&pane.title);
        }
        if let Some(status) = status {
            hint.push_str(&format!(" ({status})"));
        }
        if let TabState::Live(s) = &tab.state
            && let Some(program) = &s.program_title
            && panes.len() == 1
        {
            hint.push_str(&format!("\n{program}"));
        }
        if attention {
            hint.push_str("\nPediu atenção (sinal sonoro do terminal).");
        }
        let persistent = panes.iter().any(|t| t.session.is_some());
        if persistent {
            hint.push_str("\nFechar a aba não encerra as sessões no servidor.");
        }
        hint.push_str("\nArraste para mudar a ordem.");

        let mut close_hint = if panes.len() > 1 {
            format!("Fechar a aba e os {} terminais dela", panes.len())
        } else {
            "Fechar aba".to_owned()
        };
        if persistent {
            close_hint.push_str(". As sessões continuam no servidor.");
        }
        if close.on_hover_text(close_hint).clicked() || response.middle_clicked() {
            return Some(TabAction::Close(v));
        }
        if response.double_clicked() {
            return Some(TabAction::StartRename(v));
        }
        let mut menu = None;
        response.context_menu(|ui| {
            if ui.button("Renomear aba…").clicked() {
                menu = Some(TabAction::StartRename(v));
            }
            if ui.button("Fechar aba").clicked() {
                menu = Some(TabAction::Close(v));
            }
        });
        if menu.is_some() {
            return menu;
        }
        let hint = format!(
            "{hint}
Dois cliques para dar um nome à aba."
        );
        if response.on_hover_text(hint).clicked() {
            return Some(TabAction::Activate(v));
        }
        None
    }

    /// A aba "Transferências" na barra.
    fn transfers_tab_widget(
        &self,
        ui: &mut egui::Ui,
        v: usize,
        drag: &mut TabDrag,
    ) -> Option<TabAction> {
        let active = v == self.active_view;
        let pending = self.transfers.pending();
        let title = match pending {
            0 => "⇅ Transferências".to_owned(),
            n => format!("⇅ Transferências ({n})"),
        };
        let (rect, response) =
            ui.allocate_exact_size(vec2(170.0, TAB_HEIGHT), Sense::click_and_drag());
        drag.rects.push(rect);
        if response.dragged() {
            drag.dragging = Some(v);
        }
        if response.drag_stopped() {
            drag.dropped = Some(v);
        }
        let close_rect =
            Rect::from_center_size(pos2(rect.max.x - 16.0, rect.center().y), vec2(20.0, 20.0));
        let close = ui.interact(
            close_rect,
            ui.scope_id().with(("tab-close", self.views[v].id)),
            Sense::click(),
        );
        let painter = ui.painter();
        let fill = if active {
            theme::BG_TERM
        } else if response.hovered() || close.hovered() {
            theme::BG_HOVER
        } else {
            egui::Color32::TRANSPARENT
        };
        painter.rect_filled(
            rect,
            CornerRadius {
                nw: 6,
                ne: 6,
                sw: 0,
                se: 0,
            },
            fill,
        );
        let color = if pending > 0 {
            theme::ACCENT
        } else if active {
            theme::TEXT_STRONG
        } else {
            theme::TEXT_MUTED
        };
        widgets::row_text(
            ui,
            rect,
            rect.min.x + 12.0,
            &title,
            color,
            FontId::proportional(13.0),
            rect.width() - 12.0 - 32.0,
        );
        if active || response.hovered() || close.hovered() {
            widgets::paint_icon(
                ui.painter(),
                close_rect.shrink(6.0),
                Icon::Close,
                if close.hovered() {
                    theme::TEXT_STRONG
                } else {
                    theme::TEXT_MUTED
                },
            );
        }
        if close
            .on_hover_text("Fechar a aba (as transferências ficam salvas)")
            .clicked()
            || response.middle_clicked()
        {
            return Some(TabAction::Close(v));
        }
        if response
            .on_hover_text("Transferências de arquivos. Arraste para mudar a ordem.")
            .clicked()
        {
            return Some(TabAction::Activate(v));
        }
        None
    }

    pub(super) fn central(&mut self, ui: &mut egui::Ui) {
        let modal_open = self.modal_open();
        let mut actions: Vec<(u64, PaneAction)> = Vec::new();
        let mut ratios: Vec<(Vec<bool>, f32)> = Vec::new();
        let mut focus_to: Option<u64> = None;
        let mut swap: Option<(u64, u64)> = None;

        egui::CentralPanel::no_frame()
            .frame(egui::Frame::new().fill(theme::BG_TERM))
            .show(ui, |ui| {
                if self
                    .views
                    .get(self.active_view)
                    .is_some_and(|v| v.transfers)
                {
                    self.transfers_page(ui);
                    return;
                }
                let Some(view) = self.views.get(self.active_view) else {
                    empty_state(ui, &self.keymap, &self.logo);
                    return;
                };
                let area = ui.available_rect_before_wrap();
                let rects = view.root.rects(area);
                let dividers = view.root.dividers(area);
                let multi = rects.len() > 1;
                let focus = view.focus;
                let view_id = view.id;
                let mut outers: Vec<(u64, Rect)> = Vec::new();
                let mut dragging: Option<u64> = None;
                let mut dropped: Option<u64> = None;

                for (pane, rect) in rects {
                    let Some(idx) = self.tab_index(pane) else {
                        continue;
                    };
                    let focused = pane == focus;
                    let outer = if multi { rect.shrink(1.0) } else { rect };
                    outers.push((pane, outer));
                    let pressed = ui.input(|i| {
                        i.pointer.any_pressed()
                            && i.pointer.interact_pos().is_some_and(|p| outer.contains(p))
                    });
                    if pressed && !focused && !modal_open {
                        focus_to = Some(pane);
                    }

                    let mut body = outer;
                    if multi {
                        let header =
                            Rect::from_min_size(outer.min, vec2(outer.width(), PANE_HEADER));
                        body.min.y += PANE_HEADER;
                        let (close, grip) = self.pane_header(ui, idx, header, focused);
                        if close {
                            actions.push((pane, PaneAction::Close));
                        }
                        if grip.dragged() {
                            dragging = Some(pane);
                        }
                        if grip.drag_stopped() {
                            dropped = Some(pane);
                        }
                    }
                    let action = ui
                        .scope_builder(
                            egui::UiBuilder::new()
                                .id_salt(("terminal-parte", pane))
                                .max_rect(body),
                            |ui| {
                                ui.set_clip_rect(body);
                                self.pane_ui(ui, idx, modal_open)
                            },
                        )
                        .inner;
                    if let Some(a) = action {
                        actions.push((pane, a));
                    }
                    if multi {
                        let color = if focused {
                            theme::ACCENT.gamma_multiply(0.6)
                        } else {
                            theme::BORDER
                        };
                        ui.painter().rect_stroke(
                            outer,
                            0.0,
                            egui::Stroke::new(1.0, color),
                            egui::StrokeKind::Inside,
                        );
                    }
                }

                // Tirinha arrastada para cima de outra parte: as duas trocam de lugar.
                let pointer = ui.input(|i| i.pointer.interact_pos());
                let under = |from: u64| {
                    pointer.and_then(|p| {
                        outers
                            .iter()
                            .find(|(id, r)| *id != from && r.contains(p))
                            .copied()
                    })
                };
                if let Some(from) = dragging {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                    if let Some((_, r)) = under(from) {
                        ui.painter()
                            .rect_filled(r, 0.0, theme::ACCENT.gamma_multiply(0.12));
                        ui.painter().rect_stroke(
                            r,
                            0.0,
                            egui::Stroke::new(2.0, theme::ACCENT),
                            egui::StrokeKind::Inside,
                        );
                    }
                }
                if let Some(from) = dropped
                    && let Some((to, _)) = under(from)
                {
                    swap = Some((from, to));
                }

                // Divisores: arrastar muda a proporção da divisão.
                for d in dividers {
                    let hit = d.line.expand2(if d.side_by_side {
                        vec2(3.0, 0.0)
                    } else {
                        vec2(0.0, 3.0)
                    });
                    let id = ui.scope_id().with(("divisor", view_id, d.path.clone()));
                    let response = ui.interact(hit, id, Sense::drag());
                    if response.hovered() || response.dragged() {
                        ui.ctx().set_cursor_icon(if d.side_by_side {
                            egui::CursorIcon::ResizeHorizontal
                        } else {
                            egui::CursorIcon::ResizeVertical
                        });
                        ui.painter()
                            .rect_filled(d.line.expand(1.0), 0.0, theme::ACCENT);
                    }
                    if response.dragged()
                        && let Some(p) = response.interact_pointer_pos()
                    {
                        let ratio = if d.side_by_side {
                            (p.x - d.area.min.x) / d.area.width()
                        } else {
                            (p.y - d.area.min.y) / d.area.height()
                        };
                        ratios.push((d.path, ratio));
                    }
                }
            });

        if let Some(view) = self.views.get_mut(self.active_view) {
            for (path, ratio) in ratios {
                view.root.set_ratio(&path, ratio);
            }
            if let Some((a, b)) = swap {
                view.root.swap(a, b);
            }
        }
        if let Some(idx) = focus_to.and_then(|id| self.tab_index(id)) {
            self.activate(idx);
        }
        for (pane, action) in actions {
            let Some(idx) = self.tab_index(pane) else {
                continue;
            };
            match action {
                PaneAction::Reconnect => self.reconnect(idx, true),
                PaneAction::WithoutSkills => self.open_without_skills(idx),
                PaneAction::Close => self.close_tab(idx),
                PaneAction::Connect => self.activate(idx),
            }
        }
    }

    /// Tirinha de título de uma parte. Devolve se o X foi clicado e a resposta da tirinha
    /// (para arrastar a parte para outro lugar).
    fn pane_header(
        &self,
        ui: &mut egui::Ui,
        idx: usize,
        rect: Rect,
        focused: bool,
    ) -> (bool, egui::Response) {
        let tab = &self.tabs[idx];
        let grip = ui.interact(
            rect,
            ui.scope_id().with(("titulo-parte", tab.id)),
            Sense::click_and_drag(),
        );
        if grip.hovered() && !grip.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        }
        let painter = ui.painter();
        painter.rect_filled(
            rect,
            0.0,
            if focused {
                theme::BG_HOVER
            } else {
                theme::BG_PANEL
            },
        );
        let live = matches!(&tab.state, TabState::Live(s) if s.exited.is_none());
        widgets::paint_dot(
            painter,
            pos2(rect.min.x + 12.0, rect.center().y),
            tab.color,
            live,
        );
        widgets::row_text(
            ui,
            rect,
            rect.min.x + 22.0,
            &tab.title,
            if focused {
                theme::TEXT_STRONG
            } else {
                theme::TEXT_MUTED
            },
            theme::ui_mono(11.0),
            rect.width() - 22.0 - 28.0,
        );
        let close_rect =
            Rect::from_center_size(pos2(rect.max.x - 12.0, rect.center().y), vec2(18.0, 18.0));
        let close = ui.interact(
            close_rect,
            ui.scope_id().with(("fechar-parte", tab.id)),
            Sense::click(),
        );
        if close.hovered() {
            ui.painter().rect_filled(close_rect, 4.0, theme::BG_RAISED);
        }
        widgets::paint_icon(
            ui.painter(),
            close_rect.shrink(5.0),
            Icon::Close,
            if close.hovered() {
                theme::TEXT_STRONG
            } else {
                theme::TEXT_MUTED
            },
        );
        let hint = self.keymap.hint("Fechar este terminal", Action::CloseTab);
        let closed = close.on_hover_text(hint).clicked();
        let grip = grip.on_hover_text("Arraste para cima de outra parte para trocar de lugar.");
        (closed, grip)
    }

    /// Conteúdo de uma parte: o terminal, ou o estado dele (restaurado, enviando, falhou).
    fn pane_ui(&mut self, ui: &mut egui::Ui, idx: usize, modal_open: bool) -> Option<PaneAction> {
        let tab = &mut self.tabs[idx];
        let has_pending = tab.pending.is_some();
        let title = tab.title.clone();
        let mut action = None;
        match &mut tab.state {
            TabState::Live(session) => {
                let shown = ui.add_enabled_ui(!modal_open, |ui| {
                    terminal::show(ui, session, &self.palette, &self.style)
                });
                if shown.inner == ViewAction::Reconnect {
                    action = Some(PaneAction::Reconnect);
                }
            }
            TabState::Pending => centered(ui, |ui| {
                ui.label(RichText::new(&title).heading().color(theme::TEXT_STRONG));
                ui.label(widgets::muted("Restaurada da última execução."));
                ui.add_space(8.0);
                if ui.add(widgets::primary_button("Conectar")).clicked() {
                    action = Some(PaneAction::Connect);
                }
            }),
            TabState::Uploading { skills } => {
                let skills = *skills;
                centered(ui, |ui| {
                    ui.add(egui::Spinner::new().size(20.0));
                    ui.add_space(6.0);
                    ui.label(match skills {
                        0 => "Preparando a sessão do Claude…".to_owned(),
                        1 => "Enviando 1 skill para o servidor…".to_owned(),
                        n => format!("Enviando {n} skills para o servidor…"),
                    });
                    ui.label(widgets::muted(&title));
                });
            }
            TabState::Failed(message) => {
                let message = message.clone();
                centered(ui, |ui| {
                    ui.label(RichText::new(&title).heading().color(theme::TEXT_STRONG));
                    ui.add_space(4.0);
                    ui.label(RichText::new(message).color(theme::DANGER));
                    ui.add_space(10.0);
                    ui.horizontal_wrapped(|ui| {
                        if ui.add(widgets::primary_button("Tentar de novo")).clicked() {
                            action = Some(PaneAction::Reconnect);
                        }
                        if has_pending && ui.button("Abrir sem as skills").clicked() {
                            action = Some(PaneAction::WithoutSkills);
                        }
                        if ui.button("Fechar").clicked() {
                            action = Some(PaneAction::Close);
                        }
                    });
                });
            }
        }
        action
    }
}

/// Conteúdo centralizado na área do terminal (estados que não são o terminal em si).
fn centered(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    let height = ui.available_height();
    ui.vertical_centered(|ui| {
        ui.add_space((height * 0.32).max(24.0));
        ui.set_max_width(520.0);
        add(ui);
    });
}

fn empty_state(ui: &mut egui::Ui, keymap: &Keymap, logo: &crate::icon::Logo) {
    centered(ui, |ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(84.0, 84.0), Sense::hover());
        logo.paint(ui.painter(), rect, Some(ui.input(|i| i.time)));
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(33));
        ui.add_space(10.0);
        ui.label(
            RichText::new("Nenhuma aba aberta")
                .heading()
                .color(theme::TEXT_STRONG),
        );
        ui.add_space(2.0);
        ui.label(widgets::muted(
            "Escolha um perfil à esquerda e clique em Abrir, ou dê dois cliques nele.",
        ));
        ui.add_space(18.0);
        let mut shortcuts: Vec<(String, &str)> = [
            Action::NewTab,
            Action::CloseTab,
            Action::NextTab,
            Action::Find,
            Action::ToggleSidebar,
            Action::Shortcuts,
        ]
        .into_iter()
        .filter_map(|a| keymap.get(a).map(|sc| (sc.to_string(), a.label())))
        .collect();
        shortcuts.push((
            "Ctrl+C".into(),
            "Copiar a seleção (sem seleção, interrompe)",
        ));
        shortcuts.push(("Ctrl+V · botão direito".into(), "Colar"));
        egui::Grid::new("atalhos")
            .num_columns(2)
            .spacing(vec2(18.0, 6.0))
            .show(ui, |ui| {
                for (keys, what) in shortcuts {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(keys).monospace().color(theme::TEXT));
                    });
                    ui.label(widgets::muted(what));
                    ui.end_row();
                }
            });
    });
}
