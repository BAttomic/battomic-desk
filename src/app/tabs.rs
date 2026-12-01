//! Barra de abas e área central (terminal ou o estado da aba).

use eframe::egui::{self, CornerRadius, FontId, Margin, RichText, Sense, pos2, vec2};

use super::{App, TabState};
use crate::keys::{Action, Keymap};
use crate::terminal::{self, ViewAction};
use crate::theme;
use crate::widgets::{self, Icon};

const TAB_HEIGHT: f32 = 32.0;

enum TabAction {
    Activate(usize),
    Close(usize),
    New,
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
                egui::ScrollArea::horizontal()
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            for i in 0..self.tabs.len() {
                                if let Some(a) = self.tab_widget(ui, i) {
                                    action = Some(a);
                                }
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
            Some(TabAction::Activate(i)) => self.activate(i),
            Some(TabAction::Close(i)) => self.close_tab(i),
            Some(TabAction::New) => self.open_selected(),
            None => {}
        }
    }

    fn tab_widget(&self, ui: &mut egui::Ui, i: usize) -> Option<TabAction> {
        let tab = &self.tabs[i];
        let active = i == self.active;
        let font = FontId::proportional(13.0);
        let text_width = ui.fonts_mut(|f| {
            f.layout_no_wrap(tab.title.clone(), font.clone(), theme::TEXT)
                .size()
                .x
        });
        let width = (text_width + 58.0).clamp(110.0, 240.0);
        let (rect, response) = ui.allocate_exact_size(vec2(width, TAB_HEIGHT), Sense::click());

        let close_rect = egui::Rect::from_center_size(
            pos2(rect.max.x - 16.0, rect.center().y),
            vec2(20.0, 20.0),
        );
        let close = ui.interact(
            close_rect,
            ui.scope_id().with(("tab-close", tab.id)),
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
        if tab.attention {
            painter.circle_stroke(dot, 7.0, egui::Stroke::new(1.5, theme::ACCENT));
        }
        let text_color = if tab.attention {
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
            &tab.title,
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

        let mut hint = tab.title.clone();
        if let Some(status) = status {
            hint.push_str(&format!(" ({status})"));
        }
        if let TabState::Live(s) = &tab.state
            && let Some(program) = &s.program_title
        {
            hint.push_str(&format!("\n{program}"));
        }
        if tab.attention {
            hint.push_str("\nPediu atenção (sinal sonoro do terminal).");
        }
        if tab.session.is_some() {
            hint.push_str("\nFechar a aba não encerra a sessão no servidor.");
        }

        let mut close_hint = self.keymap.hint("Fechar aba", Action::CloseTab);
        if tab.session.is_some() {
            close_hint.push_str(". A sessão continua no servidor.");
        }
        if close.on_hover_text(close_hint).clicked() || response.middle_clicked() {
            return Some(TabAction::Close(i));
        }
        if response.on_hover_text(hint).clicked() {
            return Some(TabAction::Activate(i));
        }
        None
    }

    pub(super) fn central(&mut self, ui: &mut egui::Ui) {
        let mut reconnect = false;
        let mut retry_without_skills = false;
        let mut close = false;
        let mut connect = false;
        let modal_open = self.modal_open();
        egui::CentralPanel::no_frame()
            .frame(egui::Frame::new().fill(theme::BG_TERM))
            .show(ui, |ui| {
                let Some(tab) = self.tabs.get_mut(self.active) else {
                    empty_state(ui, &self.keymap, &self.logo);
                    return;
                };
                let has_pending = tab.pending.is_some();
                let title = tab.title.clone();
                match &mut tab.state {
                    TabState::Live(session) => {
                        let action = ui.add_enabled_ui(!modal_open, |ui| {
                            terminal::show(ui, session, &self.palette, &self.style)
                        });
                        reconnect = action.inner == ViewAction::Reconnect;
                    }
                    TabState::Pending => centered(ui, |ui| {
                        ui.label(RichText::new(&title).heading().color(theme::TEXT_STRONG));
                        ui.label(widgets::muted("Aba restaurada da última execução."));
                        ui.add_space(8.0);
                        connect = ui.add(widgets::primary_button("Conectar")).clicked();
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
                            ui.horizontal(|ui| {
                                reconnect =
                                    ui.add(widgets::primary_button("Tentar de novo")).clicked();
                                if has_pending {
                                    retry_without_skills =
                                        ui.button("Abrir sem as skills").clicked();
                                }
                                close = ui.button("Fechar aba").clicked();
                            });
                        });
                    }
                }
            });

        let idx = self.active;
        if reconnect {
            self.reconnect(idx, true);
        } else if retry_without_skills {
            self.open_without_skills(idx);
        } else if close {
            self.close_tab(idx);
        } else if connect {
            self.activate(idx);
        }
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
