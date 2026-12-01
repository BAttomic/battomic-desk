//! Painel lateral: perfis (o local no topo, depois os soltos e os grupos) e, abaixo, os
//! detalhes do perfil escolhido (status, sessões no servidor e skills da próxima sessão).

use eframe::egui::{self, Align, FontId, Layout, Margin, Rect, RichText, pos2, vec2};

use super::{App, Dialog, OpenRequest, Reach, SessionChoice, SkillChoice, dialogs, session_label};
use crate::config::{self, Profile};
use crate::remote::{self, RemoteSession};
use crate::theme;
use crate::widgets::{self, Icon};

/// Recuo dos perfis dentro de um grupo.
const GROUP_INDENT: f32 = 14.0;
/// A partir de quantos perfis aparece o campo de filtro.
const FILTER_FROM: usize = 9;

enum Action {
    Select(String),
    Open(OpenRequest),
    Activate(usize),
    Edit(String),
    NewProfile {
        local: bool,
        group: Option<String>,
    },
    Duplicate(String),
    Import(Option<String>),
    Refresh(String),
    AskKill {
        host: String,
        session: String,
    },
    SaveDefaults(String),
    ResetChoice(String),
    ToggleGroup(String),
    MoveToGroup {
        profile: String,
        group: Option<String>,
    },
    AskNewGroup(String),
    AskRenameGroup(String),
    Ungroup(String),
    SetHidden {
        profile: String,
        hidden: bool,
    },
    ShowHidden,
}

fn open(profile: &str, session: SessionChoice) -> Action {
    Action::Open(OpenRequest {
        profile: profile.to_owned(),
        session,
        tab: None,
        confirmed: false,
        place: super::Place::NewTab,
    })
}

/// Cor, preenchimento e texto do status de um servidor.
fn reach_look(reach: &Reach) -> (egui::Color32, bool, String) {
    match reach {
        Reach::Unknown => (theme::TEXT_MUTED, false, "verificando…".into()),
        Reach::Up(latency) => (
            theme::OK,
            true,
            format!("online · {} ms", latency.as_millis()),
        ),
        Reach::Down(why) => (theme::DANGER, true, format!("fora do ar: {why}")),
    }
}

fn claude_summary(profile: &Profile) -> String {
    match &profile.claude {
        _ if profile.local => "PowerShell neste computador".into(),
        Some(c) => {
            let parts: Vec<&str> = [&c.permission, &c.model, &c.effort]
                .into_iter()
                .filter_map(|v| v.as_deref())
                .filter(|v| !v.is_empty())
                .collect();
            if parts.is_empty() {
                "Claude Code em sessão persistente".into()
            } else {
                format!("Claude Code · {}", parts.join(" · "))
            }
        }
        None if profile.is_persistent() => "Shell em sessão persistente (tmux)".into(),
        None => "Shell".into(),
    }
}

fn matches_filter(p: &Profile, filter: &str) -> bool {
    [Some(&p.name), Some(&p.host), p.group.as_ref()]
        .into_iter()
        .flatten()
        .any(|s| s.to_lowercase().contains(filter))
}

impl App {
    pub(super) fn sidebar(&mut self, ui: &mut egui::Ui) {
        if let Some(p) = self
            .selected
            .as_deref()
            .and_then(|n| self.store.get(n))
            .filter(|p| p.is_persistent())
            .cloned()
        {
            self.ensure_probe(&p.host);
        }

        let mut actions = Vec::new();
        egui::Panel::left("sidebar")
            .resizable(true)
            .default_size(272.0)
            .size_range(220.0..=440.0)
            .frame(
                egui::Frame::new()
                    .fill(theme::BG_PANEL)
                    .inner_margin(Margin::symmetric(10, 10)),
            )
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        self.profile_list(ui, &mut actions);
                        if let Some(profile) = self
                            .selected
                            .as_deref()
                            .and_then(|n| self.store.get(n))
                            .cloned()
                        {
                            ui.add_space(10.0);
                            ui.separator();
                            self.profile_details(ui, &profile, &mut actions);
                        }
                    });
            });

        for action in actions {
            self.apply(action);
        }
    }

    fn apply(&mut self, action: Action) {
        match action {
            Action::Select(name) => self.selected = Some(name),
            Action::Open(request) => self.request_open(request),
            Action::Activate(idx) => self.activate(idx),
            Action::Edit(name) => {
                if let Some(profile) = self.store.get(&name).cloned() {
                    self.editor = Some(dialogs::Editor::new(profile));
                }
            }
            Action::NewProfile { local, group } => {
                self.editor = Some(dialogs::Editor::blank(local, group));
            }
            Action::Duplicate(name) => {
                if let Some(profile) = self.store.get(&name).cloned() {
                    self.editor = Some(dialogs::Editor::duplicate(profile));
                }
            }
            Action::Import(group) => self.importer = Some(dialogs::Importer::new(group)),
            Action::Refresh(host) => {
                self.host_rt(&host).probe_error = None;
                self.probe(&host);
            }
            Action::AskKill { host, session } => {
                self.dialog = Some(Dialog::ConfirmKill { host, session });
            }
            Action::SaveDefaults(name) => {
                let Some(choice) = self.choices.get(&name).cloned() else {
                    return;
                };
                let previous = self.store.profiles.clone();
                if let Some(p) = self.store.profiles.iter_mut().find(|p| p.name == name)
                    && let Some(claude) = p.claude.as_mut()
                {
                    claude.skills = choice.local.into_iter().collect();
                    claude.block_skills = choice.blocked.into_iter().collect();
                }
                self.save_profiles(previous, "Skills salvas como padrão do perfil.");
            }
            Action::ResetChoice(name) => {
                self.choices.remove(&name);
            }
            Action::ToggleGroup(group) => {
                if !self.collapsed.remove(&group) {
                    self.collapsed.insert(group);
                }
            }
            Action::MoveToGroup { profile, group } => {
                let previous = self.store.profiles.clone();
                if let Some(p) = self.store.profiles.iter_mut().find(|p| p.name == profile) {
                    p.group = group.clone();
                }
                if let Some(g) = &group {
                    self.collapsed.remove(g);
                }
                let done = match group {
                    Some(g) => format!("\"{profile}\" agora está no grupo {g}."),
                    None => format!("\"{profile}\" saiu do grupo."),
                };
                self.save_profiles(previous, done);
            }
            Action::AskNewGroup(profile) => self.prompt = Some(dialogs::Prompt::new_group(profile)),
            Action::AskRenameGroup(group) => {
                self.prompt = Some(dialogs::Prompt::rename_group(group));
            }
            Action::Ungroup(group) => {
                let previous = self.store.profiles.clone();
                for p in &mut self.store.profiles {
                    if p.group.as_deref() == Some(group.as_str()) {
                        p.group = None;
                    }
                }
                self.save_profiles(
                    previous,
                    format!("Grupo {group} desfeito. Os perfis continuam na lista."),
                );
            }
            Action::SetHidden { profile, hidden } => {
                let previous = self.store.profiles.clone();
                if let Some(p) = self.store.profiles.iter_mut().find(|p| p.name == profile) {
                    p.hidden = hidden;
                }
                let done = if hidden {
                    format!("\"{profile}\" oculto. Exibir > Perfis ocultos mostra de novo.")
                } else {
                    format!("\"{profile}\" voltou para a lista.")
                };
                self.save_profiles(previous, done);
                if hidden && !self.show_hidden && self.selected.as_deref() == Some(profile.as_str())
                {
                    self.selected = self.first_profile();
                }
            }
            Action::ShowHidden => {
                self.show_hidden = !self.show_hidden;
                self.next_status = std::time::Instant::now();
            }
        }
    }

    fn profile_list(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Perfis").strong().color(theme::TEXT_STRONG));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let plus = widgets::icon_button(ui, Icon::Plus, "Novo perfil ou importar hosts");
                egui::Popup::menu(&plus).show(|ui| {
                    if ui.button("Novo perfil de servidor…").clicked() {
                        actions.push(Action::NewProfile {
                            local: false,
                            group: None,
                        });
                    }
                    if ui.button("Novo terminal local…").clicked() {
                        actions.push(Action::NewProfile {
                            local: true,
                            group: None,
                        });
                    }
                    if ui.button("Importar hosts do ssh…").clicked() {
                        actions.push(Action::Import(None));
                    }
                });
            });
        });

        if let Some(error) = &self.store.error {
            egui::Frame::new()
                .fill(theme::DANGER_BG)
                .corner_radius(4.0)
                .inner_margin(Margin::same(8))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new("O arquivo de perfis tem um erro")
                            .strong()
                            .color(theme::DANGER),
                    );
                    ui.label(RichText::new(error).small().color(theme::TEXT));
                    ui.label(
                        RichText::new("Os perfis anteriores continuam valendo até você corrigir.")
                            .small()
                            .color(theme::TEXT_MUTED),
                    );
                });
            ui.add_space(4.0);
        }

        if self.store.profiles.len() >= FILTER_FROM || !self.profile_filter.is_empty() {
            let edit = ui.add(
                egui::TextEdit::singleline(&mut self.profile_filter)
                    .hint_text("Filtrar por nome, host ou grupo")
                    .desired_width(f32::INFINITY),
            );
            if edit.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.profile_filter.clear();
            }
            ui.add_space(2.0);
        }

        let filter = self.profile_filter.trim().to_lowercase();
        let profiles = &self.store.profiles;
        let visible = |p: &&Profile| !p.hidden;
        ui.spacing_mut().item_spacing.y = 2.0;

        if !filter.is_empty() {
            // Filtrando: lista corrida, incluindo os ocultos.
            let found: Vec<&Profile> = profiles
                .iter()
                .filter(|p| matches_filter(p, &filter))
                .collect();
            if found.is_empty() {
                ui.label(widgets::muted("Nenhum perfil encontrado.").small());
            }
            for p in found {
                self.profile_row(ui, p, 0.0, actions);
            }
        } else {
            for p in profiles.iter().filter(|p| p.local).filter(visible) {
                self.profile_row(ui, p, 0.0, actions);
            }
            for p in profiles
                .iter()
                .filter(|p| !p.local && p.group.is_none())
                .filter(visible)
            {
                self.profile_row(ui, p, 0.0, actions);
            }
            for group in config::groups(profiles) {
                let members: Vec<&Profile> = profiles
                    .iter()
                    .filter(|p| p.group.as_deref() == Some(group.as_str()))
                    .filter(visible)
                    .collect();
                if members.is_empty() {
                    continue;
                }
                let collapsed = self.collapsed.contains(&group);
                self.group_header(ui, &group, &members, collapsed, actions);
                if !collapsed {
                    for p in members {
                        self.profile_row(ui, p, GROUP_INDENT, actions);
                    }
                }
            }
            let hidden: Vec<&Profile> = profiles.iter().filter(|p| p.hidden).collect();
            if !hidden.is_empty() {
                // Divisória: ──── ocultos (N) ──── 👁. Clicar mostra ou esconde a lista abaixo.
                ui.add_space(8.0);
                let (rect, response) = widgets::list_row(ui, false, 22.0);
                let painter = ui.painter();
                let label = format!("ocultos ({})", hidden.len());
                let galley = painter.layout_no_wrap(label, theme::ui_mono(11.0), theme::TEXT_MUTED);
                let eye = Rect::from_center_size(
                    pos2(rect.max.x - 14.0, rect.center().y),
                    vec2(14.0, 14.0),
                );
                let text_pos = pos2(
                    rect.center().x - galley.size().x / 2.0 - 10.0,
                    rect.center().y - galley.size().y / 2.0,
                );
                let line = egui::Stroke::new(1.0, theme::BORDER_LIGHT);
                painter.hline(rect.min.x + 4.0..=text_pos.x - 8.0, rect.center().y, line);
                painter.hline(
                    text_pos.x + galley.size().x + 8.0..=eye.min.x - 8.0,
                    rect.center().y,
                    line,
                );
                painter.galley(text_pos, galley, theme::TEXT_MUTED);
                let icon = if self.show_hidden {
                    Icon::EyeOff
                } else {
                    Icon::Eye
                };
                let color = if response.hovered() {
                    theme::TEXT_STRONG
                } else {
                    theme::TEXT_MUTED
                };
                widgets::paint_icon(painter, eye, icon, color);
                let hint = if self.show_hidden {
                    "Esconder os perfis ocultos"
                } else {
                    "Mostrar os perfis ocultos (continuam salvos no arquivo)"
                };
                if response.on_hover_text(hint).clicked() {
                    actions.push(Action::ShowHidden);
                }
                if self.show_hidden {
                    for p in hidden {
                        self.profile_row(ui, p, 0.0, actions);
                    }
                }
            }
        }
        ui.spacing_mut().item_spacing.y = 6.0;
    }

    fn group_header(
        &self,
        ui: &mut egui::Ui,
        group: &str,
        members: &[&Profile],
        collapsed: bool,
        actions: &mut Vec<Action>,
    ) {
        ui.add_space(6.0);
        let (rect, response) = widgets::list_row(ui, false, 24.0);
        let painter = ui.painter();
        let chevron = if collapsed {
            Icon::ChevronRight
        } else {
            Icon::ChevronDown
        };
        widgets::paint_icon(
            painter,
            Rect::from_center_size(pos2(rect.min.x + 11.0, rect.center().y), vec2(9.0, 9.0)),
            chevron,
            theme::TEXT_MUTED,
        );
        widgets::row_text(
            ui,
            rect,
            rect.min.x + 24.0,
            group,
            theme::TEXT,
            FontId::proportional(13.0),
            rect.width() - 24.0 - 56.0,
        );

        let down = members.iter().any(|p| {
            self.hosts
                .get(&p.host)
                .is_some_and(|h| matches!(h.reach, Reach::Down(_)))
        });
        let count = members.len().to_string();
        let count_x = rect.max.x - 10.0;
        painter.text(
            pos2(count_x, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            &count,
            FontId::proportional(12.0),
            theme::TEXT_MUTED,
        );
        if down {
            let width = 8.0 * count.len() as f32;
            widgets::paint_dot(
                painter,
                pos2(count_x - width - 10.0, rect.center().y),
                theme::DANGER,
                true,
            );
        }

        if response.clicked() {
            actions.push(Action::ToggleGroup(group.to_owned()));
        }
        response.context_menu(|ui| {
            if ui.button("Novo perfil neste grupo…").clicked() {
                actions.push(Action::NewProfile {
                    local: false,
                    group: Some(group.to_owned()),
                });
            }
            if ui
                .button("Importar hosts do ssh para este grupo…")
                .clicked()
            {
                actions.push(Action::Import(Some(group.to_owned())));
            }
            ui.separator();
            if ui.button("Renomear grupo…").clicked() {
                actions.push(Action::AskRenameGroup(group.to_owned()));
            }
            if ui
                .button("Desfazer grupo")
                .on_hover_text("Os perfis continuam na lista, fora de grupo.")
                .clicked()
            {
                actions.push(Action::Ungroup(group.to_owned()));
            }
        });
        let state = if collapsed { "expandir" } else { "recolher" };
        let mut hint = format!("{} perfis · clique para {state}", members.len());
        if down {
            hint.push_str("\nHá servidor fora do ar neste grupo.");
        }
        response.on_hover_text(hint);
    }

    fn profile_row(
        &self,
        ui: &mut egui::Ui,
        profile: &Profile,
        indent: f32,
        actions: &mut Vec<Action>,
    ) {
        let selected = self.selected.as_deref() == Some(profile.name.as_str());
        let (rect, response) = widgets::list_row(ui, selected, 30.0);
        let painter = ui.painter();
        let color = theme::profile_color(profile.color.as_deref());
        let left = rect.min.x + indent;
        widgets::paint_dot(painter, pos2(left + 12.0, rect.center().y), color, true);

        let status_text = if profile.local {
            "este computador".to_owned()
        } else {
            let reach = self
                .hosts
                .get(&profile.host)
                .map(|h| h.reach.clone())
                .unwrap_or_default();
            let (status_color, filled, text) = reach_look(&reach);
            widgets::paint_dot(
                painter,
                pos2(rect.max.x - 12.0, rect.center().y),
                status_color,
                filled,
            );
            format!("{} · {text}", profile.host)
        };
        let text_color = if profile.hidden {
            theme::TEXT_MUTED
        } else if selected {
            theme::TEXT_STRONG
        } else {
            theme::TEXT
        };
        widgets::row_text(
            ui,
            rect,
            left + 24.0,
            &profile.name,
            text_color,
            FontId::proportional(13.5),
            rect.max.x - left - 24.0 - 28.0,
        );

        if response.double_clicked() {
            actions.push(open(&profile.name, SessionChoice::Auto));
        } else if response.clicked() {
            actions.push(Action::Select(profile.name.clone()));
        }
        response.context_menu(|ui| {
            if ui.button("Abrir").clicked() {
                actions.push(open(&profile.name, SessionChoice::Auto));
            }
            if ui.button("Editar perfil…").clicked() {
                actions.push(Action::Edit(profile.name.clone()));
            }
            if ui.button("Duplicar…").clicked() {
                actions.push(Action::Duplicate(profile.name.clone()));
            }
            if !profile.local {
                ui.menu_button("Mover para grupo", |ui| {
                    for g in config::groups(&self.store.profiles) {
                        if profile.group.as_deref() != Some(g.as_str()) && ui.button(&g).clicked() {
                            actions.push(Action::MoveToGroup {
                                profile: profile.name.clone(),
                                group: Some(g),
                            });
                        }
                    }
                    if profile.group.is_some() && ui.button("Sem grupo").clicked() {
                        actions.push(Action::MoveToGroup {
                            profile: profile.name.clone(),
                            group: None,
                        });
                    }
                    ui.separator();
                    if ui.button("Novo grupo…").clicked() {
                        actions.push(Action::AskNewGroup(profile.name.clone()));
                    }
                });
            }
            ui.separator();
            let (label, hidden) = if profile.hidden {
                ("Mostrar na lista", false)
            } else {
                ("Ocultar da lista", true)
            };
            if ui
                .button(label)
                .on_hover_text("O perfil continua salvo no arquivo.")
                .clicked()
            {
                actions.push(Action::SetHidden {
                    profile: profile.name.clone(),
                    hidden,
                });
            }
        });
        let mut hint = status_text;
        if profile.hidden {
            hint.push_str("\nOculto: só aparece com Exibir > Perfis ocultos.");
        }
        response.on_hover_text(hint);
    }

    fn profile_details(&mut self, ui: &mut egui::Ui, p: &Profile, actions: &mut Vec<Action>) {
        let color = theme::profile_color(p.color.as_deref());
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            widgets::dot(ui, color, true);
            ui.label(RichText::new(&p.name).heading().color(theme::TEXT_STRONG));
        });
        let cwd = p.cwd.as_deref().filter(|c| !c.is_empty());
        let location = match (p.local, cwd) {
            (true, Some(cwd)) => cwd.to_owned(),
            (true, None) => "Pasta do usuário".to_owned(),
            (false, Some(cwd)) => format!("{} · {cwd}", p.host),
            (false, None) => p.host.clone(),
        };
        ui.label(RichText::new(location).monospace().color(theme::TEXT_MUTED));

        if !p.local {
            let rt = self.hosts.get(&p.host);
            let reach = rt.map(|h| h.reach.clone()).unwrap_or_default();
            let (status_color, _, status_text) = reach_look(&reach);
            ui.label(RichText::new(status_text).small().color(status_color));
        }
        ui.label(widgets::muted(claude_summary(p)).small());
        if !p.local
            && self
                .hosts
                .get(&p.host)
                .and_then(|h| h.info.as_ref())
                .is_some_and(|i| i.user == "root")
        {
            ui.label(RichText::new("Entra como root").small().color(theme::WARN));
        }
        if p.hidden {
            ui.label(widgets::muted("Oculto da lista").small());
        }

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let label = if p.local {
                "Abrir terminal"
            } else if p.claude.is_some() {
                "Abrir Claude"
            } else if p.is_persistent() {
                "Nova sessão"
            } else {
                "Abrir shell"
            };
            let hint = self
                .keymap
                .hint("Abre numa aba nova", crate::keys::Action::NewTab);
            if ui
                .add(widgets::primary_button(label))
                .on_hover_text(format!("{hint}. Dois cliques no perfil também abrem."))
                .clicked()
            {
                actions.push(open(&p.name, SessionChoice::Auto));
            }
            if ui.button("Editar").clicked() {
                actions.push(Action::Edit(p.name.clone()));
            }
        });

        if p.is_persistent() {
            self.sessions_section(ui, p, actions);
        }
        if p.claude.is_some() {
            self.skills_section(ui, p, actions);
        }
    }

    /// Sessões do app neste servidor que pertencem ao perfil (ou a nenhum outro perfil).
    fn sessions_for<'a>(&self, p: &Profile, all: &'a [RemoteSession]) -> Vec<&'a RemoteSession> {
        let prefixes: Vec<(String, bool)> = self
            .store
            .profiles
            .iter()
            .filter(|o| o.host == p.host && o.is_persistent())
            .map(|o| (format!("{}-", remote::slug(&o.name)), o.name == p.name))
            .collect();
        all.iter()
            .filter(|s| {
                // O prefixo mais longo decide o dono ("prod-claude-1" é de "Prod Claude", não de "Prod").
                let owner = prefixes
                    .iter()
                    .filter(|(prefix, _)| s.name.starts_with(prefix.as_str()))
                    .max_by_key(|(prefix, _)| prefix.len());
                owner.is_none_or(|(_, mine)| *mine)
            })
            .collect()
    }

    fn sessions_section(&mut self, ui: &mut egui::Ui, p: &Profile, actions: &mut Vec<Action>) {
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            widgets::section_label(ui, "SESSÕES NO SERVIDOR");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.hosts.get(&p.host).is_some_and(|h| h.probing) {
                    ui.add(egui::Spinner::new().size(14.0));
                } else if widgets::icon_button(ui, Icon::Refresh, "Atualizar lista").clicked() {
                    actions.push(Action::Refresh(p.host.clone()));
                }
            });
        });

        let rt = self.hosts.get(&p.host);
        match (
            rt.and_then(|h| h.probe.as_ref()),
            rt.and_then(|h| h.probe_error.as_ref()),
        ) {
            (_, Some(error)) => {
                ui.label(
                    RichText::new(format!("Não foi possível listar: {error}"))
                        .small()
                        .color(theme::DANGER),
                );
                ui.label(
                    widgets::muted(
                        "A lista usa ssh sem digitar senha. Se a sua chave tem senha, \
                         carregue-a no ssh-agent.",
                    )
                    .small(),
                );
            }
            (None, None) => {
                ui.label(widgets::muted("Carregando…").small());
            }
            (Some(probe), None) => {
                let sessions = self.sessions_for(p, &probe.sessions);
                if sessions.is_empty() {
                    ui.label(
                        widgets::muted("Nenhuma sessão aberta. As que você abrir aparecem aqui.")
                            .small(),
                    );
                }
                ui.spacing_mut().item_spacing.y = 2.0;
                for s in sessions {
                    let open_here = self.tabs.iter().position(|t| {
                        t.session.as_deref() == Some(s.name.as_str())
                            && self.store.get(&t.profile).is_some_and(|o| o.host == p.host)
                    });
                    let (rect, response) = widgets::list_row(ui, false, 26.0);
                    let label = session_label(&p.name, &s.name);
                    widgets::row_text(
                        ui,
                        rect,
                        rect.min.x + 10.0,
                        label,
                        theme::TEXT,
                        FontId::proportional(13.0),
                        rect.width() - 100.0,
                    );
                    let badge = if open_here.is_some() {
                        Some(("aberta aqui", theme::ACCENT))
                    } else if s.attached > 0 {
                        Some(("em uso", theme::WARN))
                    } else {
                        None
                    };
                    if let Some((text, color)) = badge {
                        ui.painter().text(
                            pos2(rect.max.x - 10.0, rect.center().y),
                            egui::Align2::RIGHT_CENTER,
                            text,
                            FontId::proportional(11.5),
                            color,
                        );
                    }
                    if response.clicked() {
                        actions.push(match open_here {
                            Some(idx) => Action::Activate(idx),
                            None => open(&p.name, SessionChoice::Existing(s.name.clone())),
                        });
                    }
                    response.context_menu(|ui| {
                        if ui.button("Conectar").clicked() {
                            actions.push(open(&p.name, SessionChoice::Existing(s.name.clone())));
                            ui.close();
                        }
                        if ui.button("Encerrar sessão…").clicked() {
                            actions.push(Action::AskKill {
                                host: p.host.clone(),
                                session: s.name.clone(),
                            });
                            ui.close();
                        }
                    });
                    let hint = if s.attached > 0 && open_here.is_none() {
                        "Conectada em outro lugar. Clique para entrar também; botão direito para encerrar."
                    } else {
                        "Clique para conectar; botão direito para encerrar."
                    };
                    response.on_hover_text(hint);
                }
                ui.spacing_mut().item_spacing.y = 6.0;
            }
        }

        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 70.0).max(80.0);
            let edit = ui.add(
                egui::TextEdit::singleline(&mut self.new_session)
                    .hint_text("nome da nova sessão")
                    .desired_width(width),
            );
            let name = self.new_session.trim().to_owned();
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let create = ui
                .add_enabled(!name.is_empty(), egui::Button::new("Criar"))
                .on_hover_text("Abre uma sessão com esse nome (ou entra nela, se já existir)")
                .clicked();
            if (create || enter) && !name.is_empty() {
                actions.push(open(&p.name, SessionChoice::Named(name)));
                self.new_session.clear();
            }
        });
    }

    fn skills_section(&mut self, ui: &mut egui::Ui, p: &Profile, actions: &mut Vec<Action>) {
        ui.add_space(14.0);
        widgets::section_label(ui, "SKILLS DA PRÓXIMA SESSÃO");
        let defaults = SkillChoice::from_profile(p);
        let choice = self
            .choices
            .entry(p.name.clone())
            .or_insert_with(|| defaults.clone());

        ui.label(widgets::muted("Do seu PC (enviadas só para a sessão)").small());
        if self.local_skills.is_empty() {
            ui.label(widgets::muted("Nenhuma skill em ~/.claude/skills.").small());
        }
        for skill in &self.local_skills {
            let mut on = choice.local.contains(&skill.name);
            let mut response = ui.checkbox(&mut on, &skill.name);
            if !skill.description.is_empty() {
                response = response.on_hover_text(&skill.description);
            }
            if response.changed() {
                if on {
                    choice.local.insert(skill.name.clone());
                } else {
                    choice.local.remove(&skill.name);
                }
            }
        }

        ui.add_space(4.0);
        ui.label(widgets::muted("Do servidor (desmarque para desligar)").small());
        let rt = self.hosts.get(&p.host);
        match (
            rt.and_then(|h| h.probe.as_ref()),
            rt.is_some_and(|h| h.probe_error.is_some()),
        ) {
            (_, true) => {
                ui.label(widgets::muted("Não foi possível ler as skills do servidor.").small());
            }
            (None, false) => {
                ui.label(widgets::muted("Carregando…").small());
            }
            (Some(probe), false) => {
                if probe.skills.is_empty() {
                    ui.label(widgets::muted("Nenhuma skill instalada no servidor.").small());
                }
                for skill in &probe.skills {
                    let mut on = !choice.blocked.contains(skill);
                    if ui.checkbox(&mut on, skill).changed() {
                        if on {
                            choice.blocked.remove(skill);
                        } else {
                            choice.blocked.insert(skill.clone());
                        }
                    }
                }
            }
        }

        if *choice != defaults {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui
                    .small_button("Salvar como padrão")
                    .on_hover_text("Grava estas marcações no perfil")
                    .clicked()
                {
                    actions.push(Action::SaveDefaults(p.name.clone()));
                }
                if ui
                    .small_button("Restaurar")
                    .on_hover_text("Volta para as skills padrão do perfil")
                    .clicked()
                {
                    actions.push(Action::ResetChoice(p.name.clone()));
                }
            });
        }
        ui.label(
            widgets::muted(
                "Valem para sessões novas. Uma sessão que já existe continua com as skills \
                 com que começou.",
            )
            .small(),
        );
    }
}
