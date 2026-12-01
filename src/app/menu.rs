//! Barra de menus no topo da janela (Arquivo, Abas, Exibir, Ajuda), com os avisos do app
//! à direita.

use eframe::egui::{self, Align, Button, Layout, Margin, RichText};

use super::{App, TabState, dialogs};
use crate::keys::Action;
use crate::theme;

pub const REPO_URL: &str = "https://github.com/BAttomic/battomic-desk";

enum MenuAction {
    Run(Action),
    NewProfile { local: bool },
    Import,
    OpenFolder,
    EditFile,
    ToggleHidden,
    Help(dialogs::HelpPage),
    OpenRepo,
    Quit,
}

/// Título de menu com a setinha de lista suspensa.
fn title(text: &str) -> (&str, RichText) {
    (text, RichText::new("▾").color(theme::TEXT_MUTED))
}

/// Item de menu com o atalho à direita. `check`: `Some` reserva a coluna da marca de seleção.
fn item(
    ui: &mut egui::Ui,
    enabled: bool,
    check: Option<bool>,
    label: &str,
    shortcut: String,
) -> bool {
    let button = match check {
        Some(on) => {
            let color = if on {
                theme::TEXT_STRONG
            } else {
                egui::Color32::TRANSPARENT
            };
            Button::new((RichText::new("✓").color(color), label))
        }
        None => Button::new(label),
    };
    ui.add_enabled(
        enabled,
        button.shortcut_text(RichText::new(shortcut).color(theme::TEXT_MUTED)),
    )
    .clicked()
}

impl App {
    pub(super) fn menu_bar(&mut self, ui: &mut egui::Ui) {
        let mut chosen = None;
        let mut pick = |a: MenuAction| chosen = Some(a);
        let keys = &self.keymap;
        let has_tabs = !self.tabs.is_empty();
        let live = self
            .tabs
            .get(self.active)
            .is_some_and(|t| matches!(t.state, TabState::Live(_)));
        let can_reconnect = self.can_reconnect();
        let hidden = self.store.profiles.iter().filter(|p| p.hidden).count();
        let fullscreen = ui.input(|i| i.viewport().fullscreen.unwrap_or(false));
        let pending = self.transfers.pending();
        let show_transfers = self
            .views
            .get(self.active_view)
            .is_some_and(|v| v.transfers);

        let panel = egui::Panel::top("menu")
            .frame(
                egui::Frame::new()
                    .fill(theme::BG_TERM)
                    .inner_margin(Margin {
                        left: 6,
                        right: 12,
                        top: 3,
                        bottom: 3,
                    }),
            )
            .show(ui, |ui| {
                egui::MenuBar::new().ui(ui, |ui| {
                    ui.menu_button(title("Arquivo"), |ui| {
                        if item(ui, true, None, "Novo perfil…", String::new()) {
                            pick(MenuAction::NewProfile { local: false });
                        }
                        if item(ui, true, None, "Novo terminal local…", String::new()) {
                            pick(MenuAction::NewProfile { local: true });
                        }
                        if item(ui, true, None, "Importar hosts do ssh…", String::new()) {
                            pick(MenuAction::Import);
                        }
                        ui.separator();
                        if item(ui, true, None, "Abrir pasta dos perfis", String::new()) {
                            pick(MenuAction::OpenFolder);
                        }
                        if item(ui, true, None, "Editar profiles.toml", String::new()) {
                            pick(MenuAction::EditFile);
                        }
                        ui.separator();
                        if item(ui, true, None, "Sair", "Alt+F4".into()) {
                            pick(MenuAction::Quit);
                        }
                    });

                    ui.menu_button(title("Abas"), |ui| {
                        let run =
                            |ui: &mut egui::Ui, enabled: bool, label: &str, action: Action| {
                                item(ui, enabled, None, label, keys.text(action))
                                    .then_some(MenuAction::Run(action))
                            };
                        let split = self
                            .views
                            .get(self.active_view)
                            .is_some_and(|v| v.root.leaves().len() > 1);
                        let picked = [
                            run(ui, true, "Nova aba", Action::NewTab),
                            run(ui, has_tabs, "Fechar terminal", Action::CloseTab),
                            run(ui, can_reconnect, "Reconectar", Action::Reconnect),
                        ];
                        ui.separator();
                        let picked_split = [
                            run(
                                ui,
                                has_tabs,
                                "Dividir na vertical (lado a lado)",
                                Action::SplitRight,
                            ),
                            run(
                                ui,
                                has_tabs,
                                "Dividir na horizontal (empilhado)",
                                Action::SplitDown,
                            ),
                            run(ui, has_tabs, "Dividir em 4", Action::SplitGrid),
                        ];
                        let focus = [
                            run(ui, split, "Foco à esquerda", Action::FocusLeft),
                            run(ui, split, "Foco à direita", Action::FocusRight),
                            run(ui, split, "Foco acima", Action::FocusUp),
                            run(ui, split, "Foco abaixo", Action::FocusDown),
                        ];
                        ui.separator();
                        let more = self.views.len() > 1;
                        let picked2 = [
                            run(ui, more, "Próxima aba", Action::NextTab),
                            run(ui, more, "Aba anterior", Action::PrevTab),
                        ];
                        ui.separator();
                        let find = run(ui, live, "Buscar no terminal", Action::Find);
                        if let Some(a) = picked
                            .into_iter()
                            .chain(picked_split)
                            .chain(focus)
                            .chain(picked2)
                            .chain([find])
                            .flatten()
                            .next()
                        {
                            pick(a);
                        }
                    });

                    ui.menu_button(title("Exibir"), |ui| {
                        let show_sidebar = self.show_sidebar;
                        if item(
                            ui,
                            true,
                            Some(show_sidebar),
                            "Painel lateral",
                            keys.text(Action::ToggleSidebar),
                        ) {
                            pick(MenuAction::Run(Action::ToggleSidebar));
                        }
                        let label = format!("Perfis ocultos ({hidden})");
                        if item(
                            ui,
                            hidden > 0 || self.show_hidden,
                            Some(self.show_hidden),
                            &label,
                            String::new(),
                        ) {
                            pick(MenuAction::ToggleHidden);
                        }
                        let label = match pending {
                            0 => "Transferências".to_owned(),
                            n => format!("Transferências ({n})"),
                        };
                        if item(
                            ui,
                            true,
                            Some(show_transfers),
                            &label,
                            keys.text(Action::Transfers),
                        ) {
                            pick(MenuAction::Run(Action::Transfers));
                        }
                        if item(
                            ui,
                            true,
                            Some(fullscreen),
                            "Tela cheia",
                            keys.text(Action::Fullscreen),
                        ) {
                            pick(MenuAction::Run(Action::Fullscreen));
                        }
                        ui.separator();
                        let size = self.style.font_size;
                        if item(
                            ui,
                            true,
                            Some(false),
                            "Aumentar a fonte",
                            keys.text(Action::FontBigger),
                        ) {
                            pick(MenuAction::Run(Action::FontBigger));
                        }
                        if item(
                            ui,
                            true,
                            Some(false),
                            "Diminuir a fonte",
                            keys.text(Action::FontSmaller),
                        ) {
                            pick(MenuAction::Run(Action::FontSmaller));
                        }
                        let reset = format!("Tamanho padrão (agora {size:.0})");
                        if item(ui, true, Some(false), &reset, keys.text(Action::FontReset)) {
                            pick(MenuAction::Run(Action::FontReset));
                        }
                    });

                    ui.menu_button(title("Ajuda"), |ui| {
                        if item(
                            ui,
                            true,
                            None,
                            "Atalhos do teclado…",
                            keys.text(Action::Shortcuts),
                        ) {
                            pick(MenuAction::Help(dialogs::HelpPage::Shortcuts));
                        }
                        if item(ui, true, None, "Como funciona…", String::new()) {
                            pick(MenuAction::Help(dialogs::HelpPage::Guide));
                        }
                        ui.separator();
                        if item(ui, true, None, "Página do projeto no GitHub", String::new()) {
                            pick(MenuAction::OpenRepo);
                        }
                        if item(ui, true, None, "Sobre o B_Attomic Desk", String::new()) {
                            pick(MenuAction::Help(dialogs::HelpPage::About));
                        }
                    });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if pending > 0 {
                            let hint = keys.hint("Abrir as transferências", Action::Transfers);
                            if super::transfers::pending_pill(ui, pending)
                                .on_hover_text(hint)
                                .clicked()
                            {
                                pick(MenuAction::Run(Action::Transfers));
                            }
                            ui.add_space(8.0);
                        }
                        if let Some(notice) = &self.notice
                            && notice.at.elapsed().as_secs() < 8
                        {
                            let color = if notice.error {
                                theme::DANGER
                            } else {
                                theme::OK
                            };
                            ui.add(
                                egui::Label::new(RichText::new(&notice.text).color(color))
                                    .truncate(),
                            );
                            ui.ctx()
                                .request_repaint_after(std::time::Duration::from_secs(1));
                        }
                    });
                });
            });
        // Linha de baixo do cabeçalho, como no site.
        let r = panel.response.rect;
        ui.painter().hline(
            r.x_range(),
            r.bottom() - 0.5,
            egui::Stroke::new(1.0, theme::BORDER),
        );

        if let Some(action) = chosen {
            self.menu_action(action);
        }
    }

    fn menu_action(&mut self, action: MenuAction) {
        match action {
            MenuAction::Run(action) => self.run(action),
            MenuAction::NewProfile { local } => {
                self.editor = Some(dialogs::Editor::blank(local, None));
            }
            MenuAction::Import => self.importer = Some(dialogs::Importer::new(None)),
            MenuAction::OpenFolder => {
                let dir = crate::config::app_dir();
                let _ = std::fs::create_dir_all(&dir);
                self.launch("explorer", &dir);
            }
            MenuAction::EditFile => {
                let path = self.store.path().to_path_buf();
                self.launch("notepad", &path);
            }
            MenuAction::ToggleHidden => {
                self.show_hidden = !self.show_hidden;
                self.next_status = std::time::Instant::now();
            }
            MenuAction::Help(page) => self.help = Some(dialogs::Help::new(page)),
            MenuAction::OpenRepo => self.ctx.open_url(egui::OpenUrl::new_tab(REPO_URL)),
            MenuAction::Quit => self.ctx.send_viewport_cmd(egui::ViewportCommand::Close),
        }
    }

    /// Abre um programa do Windows (Explorer, Bloco de Notas) com um caminho.
    fn launch(&mut self, program: &str, path: &std::path::Path) {
        if let Err(e) = std::process::Command::new(program).arg(path).spawn() {
            self.notify(
                format!("Não foi possível abrir {}: {e}", path.display()),
                true,
            );
        }
    }
}
