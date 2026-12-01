//! Diálogos: confirmação de produção/root, encerrar sessão, editor de perfil, importar
//! hosts, nome de grupo e ajuda (atalhos, como funciona, sobre).

use std::collections::BTreeSet;

use eframe::egui::{self, Align, Color32, Event, Key, Layout, Modifiers, RichText, vec2};

use super::{App, Dialog, menu::REPO_URL, session_label};
use crate::config::{self, ClaudeOpts, Profile};
use crate::keys::{self, Keymap, Shortcut};
use crate::theme;
use crate::widgets::{self, Icon};

const PERMISSIONS: [(&str, &str); 6] = [
    ("manual", "manual: pede aprovação"),
    ("acceptEdits", "acceptEdits: aceita edições de arquivo"),
    ("plan", "plan: só lê e planeja"),
    ("auto", "auto: decide sozinho, com verificações"),
    ("dontAsk", "dontAsk: nega o que não estiver liberado"),
    ("bypassPermissions", "bypassPermissions: sem verificações"),
];
const MODELS: [&str; 4] = ["opus", "sonnet", "haiku", "fable"];
const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

pub struct Editor {
    /// Nome do perfil sendo editado; `None` para um perfil novo.
    original: Option<String>,
    local: bool,
    name: String,
    host: String,
    group: String,
    cwd: String,
    color: Color32,
    confirm: bool,
    hidden: bool,
    persistent: bool,
    is_claude: bool,
    claude: ClaudeOpts,
    instructions: String,
    error: Option<String>,
    confirm_delete: bool,
}

impl Editor {
    fn from_profile(p: Profile, original: Option<String>) -> Self {
        let claude = p.claude.clone().unwrap_or_default();
        Self {
            original,
            local: p.local,
            name: p.name,
            host: p.host,
            group: p.group.unwrap_or_default(),
            cwd: p.cwd.unwrap_or_default(),
            color: p
                .color
                .as_deref()
                .and_then(theme::parse_color)
                .unwrap_or(theme::ACCENT),
            confirm: p.confirm,
            hidden: p.hidden,
            persistent: p.persistent != Some(false),
            is_claude: p.claude.is_some(),
            instructions: claude.instructions.clone().unwrap_or_default(),
            claude,
            error: None,
            confirm_delete: false,
        }
    }

    /// Editar um perfil que existe.
    pub fn new(profile: Profile) -> Self {
        let name = profile.name.clone();
        Self::from_profile(profile, Some(name))
    }

    /// Perfil novo, vazio.
    pub fn blank(local: bool, group: Option<String>) -> Self {
        Self::from_profile(
            Profile {
                local,
                group,
                ..Default::default()
            },
            None,
        )
    }

    /// Perfil novo a partir de outro.
    pub fn duplicate(profile: Profile) -> Self {
        let name = format!("{} (cópia)", profile.name);
        Self::from_profile(Profile { name, ..profile }, None)
    }

    fn build(&self) -> Profile {
        let trimmed = |s: &str| Some(s.trim().to_owned()).filter(|s| !s.is_empty());
        let local = self.local;
        Profile {
            name: self.name.trim().to_owned(),
            local,
            host: if local {
                String::new()
            } else {
                self.host.trim().to_owned()
            },
            group: if local { None } else { trimmed(&self.group) },
            cwd: trimmed(&self.cwd),
            color: Some(theme::color_hex(self.color)),
            confirm: !local && self.confirm,
            hidden: self.hidden,
            persistent: (!local && !self.persistent && !self.is_claude).then_some(false),
            claude: (!local && self.is_claude).then(|| ClaudeOpts {
                instructions: trimmed(&self.instructions),
                ..self.claude.clone()
            }),
        }
    }
}

enum EditorResult {
    Save,
    Delete,
    Cancel,
}

/// Lista de opções com "padrão" (não passar a opção ao `claude`).
fn option_combo(
    ui: &mut egui::Ui,
    id: &str,
    value: &mut Option<String>,
    default_label: &str,
    options: &[(&str, &str)],
) {
    let current = match value.as_deref() {
        None => default_label.to_owned(),
        Some(v) => options
            .iter()
            .find(|(key, _)| *key == v)
            .map_or_else(|| v.to_owned(), |(_, label)| (*label).to_owned()),
    };
    egui::ComboBox::from_id_salt(id)
        .selected_text(current)
        .width(260.0)
        .show_ui(ui, |ui| {
            ui.selectable_value(value, None, default_label);
            for (key, label) in options {
                ui.selectable_value(value, Some((*key).to_owned()), *label);
            }
            // Valor escrito à mão no arquivo e fora da lista: continua disponível.
            if let Some(v) = value.clone()
                && !options.iter().any(|(key, _)| *key == v)
            {
                ui.selectable_value(value, Some(v.clone()), v);
            }
        });
}

/// Campo de grupo com a lista dos grupos que já existem.
fn group_field(ui: &mut egui::Ui, value: &mut String, groups: &[String], width: f32) {
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(value)
                .hint_text("sem grupo")
                .desired_width(width),
        );
        ui.add_enabled_ui(!groups.is_empty(), |ui| {
            ui.menu_button("Grupos", |ui| {
                for g in groups {
                    if ui.button(g).clicked() {
                        *value = g.clone();
                    }
                }
            });
        });
    });
}

/// Importa hosts do `~/.ssh/config` que ainda não têm perfil.
pub struct Importer {
    group: String,
    chosen: BTreeSet<String>,
    claude: bool,
    started: bool,
}

impl Importer {
    pub fn new(group: Option<String>) -> Self {
        Self {
            group: group.unwrap_or_default(),
            chosen: BTreeSet::new(),
            claude: false,
            started: false,
        }
    }
}

enum PromptKind {
    NewGroup { profile: String },
    RenameGroup { old: String },
}

/// Pede um nome de grupo (novo grupo para um perfil, ou renomear).
pub struct Prompt {
    kind: PromptKind,
    value: String,
    focus: bool,
}

impl Prompt {
    pub fn new_group(profile: String) -> Self {
        Self {
            kind: PromptKind::NewGroup { profile },
            value: String::new(),
            focus: true,
        }
    }

    pub fn rename_group(old: String) -> Self {
        Self {
            value: old.clone(),
            kind: PromptKind::RenameGroup { old },
            focus: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HelpPage {
    Shortcuts,
    Guide,
    About,
}

pub struct Help {
    page: HelpPage,
    /// Ação esperando o novo atalho.
    capturing: Option<keys::Action>,
    error: Option<String>,
}

impl Help {
    pub fn new(page: HelpPage) -> Self {
        Self {
            page,
            capturing: None,
            error: None,
        }
    }
}

/// Atalhos do terminal, que não mudam.
const TERMINAL_KEYS: [(&str, &str); 10] = [
    (
        "Ctrl+C",
        "Copia a seleção; sem seleção, interrompe o programa",
    ),
    ("Ctrl+Shift+C", "Copia a seleção"),
    ("Ctrl+V · Shift+Insert", "Cola"),
    ("Botão direito", "Copia, se houver seleção; senão, cola"),
    (
        "Shift + arrastar",
        "Seleciona mesmo dentro do tmux ou do vim",
    ),
    ("Shift+PageUp / PageDown", "Rola o histórico"),
    ("Enter", "Na aba encerrada, reconecta"),
    (
        "Enter / Shift+Enter",
        "Na busca: resultado mais antigo / mais recente",
    ),
    ("Esc", "Fecha a busca; cancela uma colagem de várias linhas"),
    ("Botão do meio na aba", "Fecha a aba"),
];

const GUIDE: [(&str, &str); 9] = [
    (
        "Perfis",
        "Cada perfil é um jeito de abrir um terminal: num servidor (um alias do seu \
         ~/.ssh/config) ou neste computador. Dois cliques abrem uma aba; o botão direito tem \
         editar, duplicar, mover para grupo e ocultar.",
    ),
    (
        "Grupos",
        "Junte os perfis de um cliente ou projeto, como as VPS de uma empresa. Use \"Mover para \
         grupo\" no perfil, ou Arquivo > Importar hosts do ssh para criar vários de uma vez já \
         no grupo. Clique no grupo para recolher; o botão direito renomeia ou desfaz.",
    ),
    (
        "Perfis ocultos",
        "Saem da lista, mas continuam no arquivo. Exibir > Perfis ocultos mostra de novo, e o \
         filtro encontra também os ocultos.",
    ),
    (
        "Sessões persistentes",
        "Os terminais de servidor rodam num tmux invisível (a não ser que o perfil desligue). \
         Se a conexão cair, o app reconecta sozinho. Fechar a aba não encerra a sessão: ela \
         fica no painel para você voltar. Para encerrar de vez, use o botão direito na sessão.",
    ),
    (
        "Claude e skills",
        "Cada perfil do Claude tem modo de permissão, modelo, esforço e instruções. As skills \
         marcadas no painel vão só para a próxima sessão, e as do servidor podem ser desligadas.",
    ),
    (
        "Tela dividida",
        "Ctrl+Shift+D divide na vertical (lado a lado) e Ctrl+Shift+H na horizontal (empilhado), \
         abrindo o perfil selecionado no painel. As partes se dividem por igual: três empilhadas \
         ficam com um terço cada. Ctrl+Shift+Q divide em 4. Clique numa parte ou use Ctrl+Shift+setas para \
         trocar o foco, e arraste os divisores para mudar o tamanho. Ctrl+Shift+W fecha só a \
         parte em foco; o X da aba fecha todas. O layout volta quando você reabre o app. Dois \
         cliques numa aba (ou botão direito > Renomear) dão um nome a ela, como o projeto \
         daquele conjunto de terminais.",
    ),
    (
        "Transferências",
        "A aba ⇅ Transferências guarda uma lista de transferências: cada uma tem nome, \
         arquivos, um ou mais destinos e o histórico de envios, e pode ser enviada de novo \
         quando quiser. Crie em + Nova; renomeie com dois cliques no nome; duplique ou exclua \
         pelos botões ou pelo botão direito na lista. Para escolher arquivos e pastas, use o \
         navegador de dois painéis (estilo WinSCP), arraste do Explorer, ou rode num terminal \
         bdesk arquivo (vai para \"Do terminal\") ou bdesk --para \"Nome\" arquivo. Os \
         pedidos dos Claudes aparecem em \"esperando você\"; nada sai sem Confirmar envio.",
    ),
    (
        "Produção",
        "Perfis marcados e entradas como root pedem confirmação antes de abrir.",
    ),
    (
        "Arquivos",
        "Perfis em profiles.toml, atalhos em settings.toml e abas em state.toml, todos em \
         %APPDATA%\\battomic-desk (Arquivo > Abrir pasta dos perfis). Dá para editar à mão: o app \
         percebe a mudança.",
    ),
];

impl App {
    pub(super) fn dialogs(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.confirm_dialog(&ctx);
        self.editor_dialog(&ctx);
        self.importer_dialog(&ctx);
        self.prompt_dialog(&ctx);
        self.help_dialog(&ctx);
    }

    fn confirm_dialog(&mut self, ctx: &egui::Context) {
        let Some(dialog) = &self.dialog else {
            return;
        };
        let (title, body, ok_label) = match dialog {
            Dialog::ConfirmOpen { request, reason } => (
                format!("Abrir {}?", request.profile),
                reason.clone(),
                "Abrir",
            ),
            Dialog::ConfirmKill { session, .. } => (
                format!("Encerrar a sessão {}?", session),
                "O que roda nela (por exemplo, o Claude) será fechado no servidor. \
                 Isso não pode ser desfeito."
                    .to_owned(),
                "Encerrar sessão",
            ),
        };

        let mut ok = false;
        let mut cancel = false;
        let modal = egui::Modal::new(egui::Id::unique("battomic-desk-confirmar")).show(ctx, |ui| {
            ui.set_width(380.0);
            ui.label(RichText::new(title).heading().color(theme::TEXT_STRONG));
            ui.add_space(6.0);
            ui.label(body);
            ui.add_space(14.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ok = ui.add(widgets::danger_button(ok_label)).clicked();
                cancel = ui.button("Cancelar").clicked();
            });
        });
        if cancel || modal.should_close() {
            self.dialog = None;
        } else if ok {
            match self.dialog.take() {
                Some(Dialog::ConfirmOpen { mut request, .. }) => {
                    request.confirmed = true;
                    self.request_open(request);
                }
                Some(Dialog::ConfirmKill { host, session }) => self.kill_session(host, session),
                None => {}
            }
        }
    }

    fn editor_dialog(&mut self, ctx: &egui::Context) {
        let Some(editor) = self.editor.as_mut() else {
            return;
        };
        let mut result = None;
        let max_height = ctx.content_rect().height() * 0.8;
        let ssh_hosts = &self.ssh_hosts;
        let local_skills = &self.local_skills;
        let groups = config::groups(&self.store.profiles);
        // O último perfil local não pode ser excluído (dá para ocultá-lo).
        let only_local = editor.local
            && editor.original.is_some()
            && self.store.profiles.iter().filter(|p| p.local).count() <= 1;

        let modal = egui::Modal::new(egui::Id::unique("battomic-desk-editor")).show(ctx, |ui| {
            ui.set_width(520.0);
            let heading = match (&editor.original, editor.local) {
                (Some(_), _) => "Editar perfil",
                (None, true) => "Novo terminal local",
                (None, false) => "Novo perfil",
            };
            ui.label(RichText::new(heading).heading().color(theme::TEXT_STRONG));
            ui.add_space(8.0);

            egui::ScrollArea::vertical()
                .max_height(max_height - 120.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    egui::Grid::new("editor-grid")
                        .num_columns(2)
                        .spacing(vec2(14.0, 10.0))
                        .min_col_width(96.0)
                        .show(ui, |ui| {
                            ui.label(widgets::muted("Onde"));
                            ui.horizontal(|ui| {
                                ui.radio_value(&mut editor.local, false, "Num servidor (SSH)");
                                ui.radio_value(&mut editor.local, true, "Neste computador");
                            });
                            ui.end_row();

                            ui.label(widgets::muted("Nome"));
                            ui.add(
                                egui::TextEdit::singleline(&mut editor.name)
                                    .hint_text(if editor.local {
                                        "ex.: Local · projetos"
                                    } else {
                                        "ex.: Prod · Claude"
                                    })
                                    .desired_width(300.0),
                            );
                            ui.end_row();

                            if !editor.local {
                                ui.label(widgets::muted("Servidor"));
                                ui.horizontal(|ui| {
                                    ui.add(
                                        egui::TextEdit::singleline(&mut editor.host)
                                            .hint_text("alias do ssh ou usuario@ip")
                                            .desired_width(200.0),
                                    );
                                    ui.menu_button("Hosts do ssh", |ui| {
                                        if ssh_hosts.is_empty() {
                                            ui.label(widgets::muted(
                                                "Nenhum host no ~/.ssh/config",
                                            ));
                                        }
                                        for host in ssh_hosts {
                                            if ui.button(host).clicked() {
                                                editor.host = host.clone();
                                            }
                                        }
                                    });
                                });
                                ui.end_row();

                                ui.label(widgets::muted("Grupo"));
                                group_field(ui, &mut editor.group, &groups, 200.0);
                                ui.end_row();
                            }

                            ui.label(widgets::muted("Pasta inicial"));
                            ui.add(
                                egui::TextEdit::singleline(&mut editor.cwd)
                                    .hint_text(if editor.local {
                                        "vazio = sua pasta de usuário (ex.: C:\\Projetos)"
                                    } else {
                                        "vazio = pasta do usuário no servidor"
                                    })
                                    .desired_width(300.0),
                            );
                            ui.end_row();

                            ui.label(widgets::muted("Cor"));
                            egui::color_picker::color_edit_button_srgba(
                                ui,
                                &mut editor.color,
                                egui::color_picker::Alpha::Opaque,
                            );
                            ui.end_row();

                            if !editor.local {
                                ui.label(widgets::muted("Abrir"));
                                ui.horizontal(|ui| {
                                    ui.radio_value(&mut editor.is_claude, false, "Shell");
                                    ui.radio_value(&mut editor.is_claude, true, "Claude Code");
                                });
                                ui.end_row();

                                ui.label(widgets::muted("Sessão"));
                                ui.vertical(|ui| {
                                    if editor.is_claude {
                                        let mut always = true;
                                        ui.add_enabled(
                                            false,
                                            egui::Checkbox::new(&mut always, "Persistente (tmux)"),
                                        );
                                        ui.label(
                                            widgets::muted(
                                                "Sessões do Claude são sempre persistentes.",
                                            )
                                            .small(),
                                        );
                                    } else {
                                        ui.checkbox(&mut editor.persistent, "Persistente (tmux)");
                                        ui.label(
                                            widgets::muted(
                                                "Continua rodando no servidor se a conexão cair \
                                                 ou se você fechar o app.",
                                            )
                                            .small(),
                                        );
                                    }
                                });
                                ui.end_row();

                                ui.label(widgets::muted("Segurança"));
                                ui.vertical(|ui| {
                                    ui.checkbox(&mut editor.confirm, "Pedir confirmação ao abrir");
                                    ui.label(
                                        widgets::muted("Entrar como root sempre pede confirmação.")
                                            .small(),
                                    );
                                });
                                ui.end_row();
                            }

                            ui.label(widgets::muted("Lista"));
                            ui.vertical(|ui| {
                                ui.checkbox(&mut editor.hidden, "Ocultar da lista do painel");
                                ui.label(
                                    widgets::muted(
                                        "Continua salvo. Exibir > Perfis ocultos mostra de novo.",
                                    )
                                    .small(),
                                );
                            });
                            ui.end_row();

                            if !editor.local && editor.is_claude {
                                ui.label(widgets::muted("Permissão"));
                                option_combo(
                                    ui,
                                    "permissao",
                                    &mut editor.claude.permission,
                                    "Padrão da conta",
                                    &PERMISSIONS,
                                );
                                ui.end_row();

                                let models: Vec<(&str, &str)> =
                                    MODELS.iter().map(|m| (*m, *m)).collect();
                                ui.label(widgets::muted("Modelo"));
                                option_combo(
                                    ui,
                                    "modelo",
                                    &mut editor.claude.model,
                                    "Padrão da conta",
                                    &models,
                                );
                                ui.end_row();

                                let efforts: Vec<(&str, &str)> =
                                    EFFORTS.iter().map(|e| (*e, *e)).collect();
                                ui.label(widgets::muted("Esforço"));
                                option_combo(
                                    ui,
                                    "esforco",
                                    &mut editor.claude.effort,
                                    "Padrão da conta",
                                    &efforts,
                                );
                                ui.end_row();

                                ui.label(widgets::muted("Instruções"));
                                ui.add(
                                    egui::TextEdit::multiline(&mut editor.instructions)
                                        .hint_text(
                                            "Somadas ao prompt do Claude. Ex.: Isto é produção; \
                                             não reinicie serviços sem perguntar.",
                                        )
                                        .desired_rows(3)
                                        .desired_width(300.0),
                                );
                                ui.end_row();

                                ui.label(widgets::muted("Skills padrão"));
                                ui.vertical(|ui| {
                                    if local_skills.is_empty() {
                                        ui.label(
                                            widgets::muted("Nenhuma skill em ~/.claude/skills.")
                                                .small(),
                                        );
                                    }
                                    for skill in local_skills {
                                        let mut on = editor.claude.skills.contains(&skill.name);
                                        if ui.checkbox(&mut on, &skill.name).changed() {
                                            if on {
                                                editor.claude.skills.push(skill.name.clone());
                                            } else {
                                                editor.claude.skills.retain(|s| *s != skill.name);
                                            }
                                        }
                                    }
                                    if !editor.claude.block_skills.is_empty() {
                                        ui.label(
                                            widgets::muted(format!(
                                                "Desligadas do servidor: {}",
                                                editor.claude.block_skills.join(", ")
                                            ))
                                            .small(),
                                        );
                                    }
                                });
                                ui.end_row();
                            }
                        });
                });

            if let Some(error) = &editor.error {
                ui.add_space(6.0);
                ui.label(RichText::new(error).color(theme::DANGER));
            }
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if editor.original.is_some() {
                    if only_local {
                        ui.add_enabled(false, egui::Button::new("Excluir perfil"))
                            .on_disabled_hover_text(
                                "O app sempre tem um perfil local. Dá para ocultá-lo.",
                            );
                    } else if editor.confirm_delete {
                        ui.label(RichText::new("Excluir este perfil?").color(theme::DANGER));
                        if ui.add(widgets::danger_button("Excluir")).clicked() {
                            result = Some(EditorResult::Delete);
                        }
                        if ui.button("Não").clicked() {
                            editor.confirm_delete = false;
                        }
                    } else if ui
                        .button(RichText::new("Excluir perfil").color(theme::DANGER))
                        .clicked()
                    {
                        editor.confirm_delete = true;
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add(widgets::primary_button("Salvar")).clicked() {
                        result = Some(EditorResult::Save);
                    }
                    if ui.button("Cancelar").clicked() {
                        result = Some(EditorResult::Cancel);
                    }
                });
            });
        });
        if result.is_none() && modal.should_close() {
            result = Some(EditorResult::Cancel);
        }

        match result {
            Some(EditorResult::Cancel) => self.editor = None,
            Some(EditorResult::Save) => match self.save_editor() {
                Ok(()) => self.editor = None,
                Err(e) => {
                    if let Some(editor) = self.editor.as_mut() {
                        editor.error = Some(e);
                    }
                }
            },
            Some(EditorResult::Delete) => self.delete_profile(),
            None => {}
        }
    }

    fn save_editor(&mut self) -> Result<(), String> {
        let editor = self.editor.as_ref().ok_or("nada para salvar")?;
        let profile = editor.build();
        if profile.name.is_empty() {
            return Err("Dê um nome ao perfil.".into());
        }
        if !profile.local && profile.host.is_empty() {
            return Err("Informe o servidor: um alias do ~/.ssh/config ou usuario@ip.".into());
        }
        let original = editor.original.clone();
        if original.as_deref() != Some(profile.name.as_str())
            && self.store.get(&profile.name).is_some()
        {
            return Err("Já existe um perfil com esse nome.".into());
        }
        let was_last_local = original.as_deref().is_some_and(|o| {
            self.store.get(o).is_some_and(|p| p.local)
                && self.store.profiles.iter().filter(|p| p.local).count() == 1
        });
        if was_last_local && !profile.local {
            return Err(
                "Este é o único perfil local. Crie outro terminal local antes de trocá-lo para \
                 servidor."
                    .into(),
            );
        }

        let previous = self.store.profiles.clone();
        match original
            .as_deref()
            .and_then(|o| self.store.profiles.iter().position(|p| p.name == o))
        {
            Some(i) => self.store.profiles[i] = profile.clone(),
            None => self.store.profiles.push(profile.clone()),
        }
        let renamed = original.as_deref().map(|o| (o, profile.name.as_str()));
        if let Err(e) = self.store.save_renamed(renamed) {
            self.store.profiles = previous;
            return Err(format!("Não foi possível salvar o arquivo de perfis: {e}"));
        }

        if let Some(old) = original.filter(|o| *o != profile.name) {
            for tab in &mut self.tabs {
                if tab.profile == old {
                    tab.profile = profile.name.clone();
                    tab.title = match tab.session.as_deref() {
                        Some(s) => format!("{} · {}", profile.name, session_label(&old, s)),
                        None => profile.name.clone(),
                    };
                }
            }
            self.choices.remove(&old);
        }
        if let Some(g) = &profile.group {
            self.collapsed.remove(g);
        }
        self.choices.remove(&profile.name);
        self.selected = Some(profile.name.clone());
        self.after_profiles_changed();
        self.notify(format!("Perfil \"{}\" salvo.", profile.name), false);
        Ok(())
    }

    fn delete_profile(&mut self) {
        let Some(name) = self.editor.as_ref().and_then(|e| e.original.clone()) else {
            self.editor = None;
            return;
        };
        let previous = self.store.profiles.clone();
        self.store.profiles.retain(|p| p.name != name);
        match self.store.save() {
            Ok(()) => {
                self.editor = None;
                self.after_profiles_changed();
                self.notify(format!("Perfil \"{name}\" excluído."), false);
            }
            Err(e) => {
                self.store.profiles = previous;
                if let Some(editor) = self.editor.as_mut() {
                    editor.error =
                        Some(format!("Não foi possível salvar o arquivo de perfis: {e}"));
                }
            }
        }
    }

    fn importer_dialog(&mut self, ctx: &egui::Context) {
        let Some(importer) = self.importer.as_mut() else {
            return;
        };
        let available: Vec<String> = self
            .ssh_hosts
            .iter()
            .filter(|h| !self.store.profiles.iter().any(|p| p.host == **h))
            .cloned()
            .collect();
        if !importer.started {
            importer.started = true;
            importer.chosen = available.iter().cloned().collect();
        }
        importer.chosen.retain(|h| available.contains(h));
        let groups = config::groups(&self.store.profiles);

        let mut add = false;
        let mut cancel = false;
        let modal = egui::Modal::new(egui::Id::unique("battomic-desk-importar")).show(ctx, |ui| {
            ui.set_width(440.0);
            ui.label(
                RichText::new("Importar hosts do ssh")
                    .heading()
                    .color(theme::TEXT_STRONG),
            );
            ui.add_space(4.0);
            ui.label(widgets::muted(
                "Cria um perfil para cada host do ~/.ssh/config que ainda não tem perfil.",
            ));
            ui.add_space(10.0);

            if available.is_empty() {
                ui.label("Todos os hosts do ~/.ssh/config já têm perfil.");
                ui.label(
                    widgets::muted(
                        "Acrescente as VPS novas lá (Host, HostName, User) e elas aparecem aqui \
                         em poucos segundos.",
                    )
                    .small(),
                );
                ui.add_space(12.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    cancel = ui.button("Fechar").clicked();
                });
                return;
            }

            ui.horizontal(|ui| {
                ui.label(widgets::muted(format!(
                    "{} hosts sem perfil",
                    available.len()
                )));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.link("nenhum").clicked() {
                        importer.chosen.clear();
                    }
                    ui.label(widgets::muted("·"));
                    if ui.link("todos").clicked() {
                        importer.chosen = available.iter().cloned().collect();
                    }
                });
            });
            egui::Frame::new()
                .fill(theme::BG_TERM)
                .corner_radius(4.0)
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .max_height(240.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            for host in &available {
                                let mut on = importer.chosen.contains(host);
                                if ui.checkbox(&mut on, host).changed() {
                                    if on {
                                        importer.chosen.insert(host.clone());
                                    } else {
                                        importer.chosen.remove(host);
                                    }
                                }
                            }
                        });
                });
            ui.add_space(10.0);
            egui::Grid::new("importar-grid")
                .num_columns(2)
                .spacing(vec2(14.0, 10.0))
                .min_col_width(70.0)
                .show(ui, |ui| {
                    ui.label(widgets::muted("Grupo"));
                    group_field(ui, &mut importer.group, &groups, 220.0);
                    ui.end_row();
                    ui.label(widgets::muted("Abrir"));
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut importer.claude, false, "Shell");
                        ui.radio_value(&mut importer.claude, true, "Claude Code");
                    });
                    ui.end_row();
                });
            ui.label(
                widgets::muted(
                    "Hosts com \"prod\" no nome ficam vermelhos e pedem confirmação. Dá para \
                     ajustar cada perfil depois.",
                )
                .small(),
            );
            ui.add_space(12.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let n = importer.chosen.len();
                let label = match n {
                    1 => "Adicionar 1 perfil".to_owned(),
                    n => format!("Adicionar {n} perfis"),
                };
                add = ui
                    .add_enabled(n > 0, widgets::primary_button(&label))
                    .clicked();
                cancel = ui.button("Cancelar").clicked();
            });
        });
        if cancel || (!add && modal.should_close()) {
            self.importer = None;
            return;
        }
        if !add {
            return;
        }

        let Some(importer) = self.importer.take() else {
            return;
        };
        let group = Some(importer.group.trim().to_owned()).filter(|g| !g.is_empty());
        let previous = self.store.profiles.clone();
        let mut first = None;
        let start = self.store.profiles.len();
        for (i, host) in available
            .iter()
            .filter(|h| importer.chosen.contains(*h))
            .enumerate()
        {
            let mut profile = Profile::for_host(host, group.clone(), start + i);
            let base = profile.name.clone();
            let mut n = 2;
            while self.store.get(&profile.name).is_some() {
                profile.name = format!("{base} ({n})");
                n += 1;
            }
            if importer.claude {
                profile.claude = Some(ClaudeOpts::default());
            }
            first.get_or_insert_with(|| profile.name.clone());
            self.store.profiles.push(profile);
        }
        let count = self.store.profiles.len() - start;
        if let Some(g) = &group {
            self.collapsed.remove(g);
        }
        let done = match (&group, count) {
            (Some(g), 1) => format!("1 perfil adicionado ao grupo {g}."),
            (Some(g), n) => format!("{n} perfis adicionados ao grupo {g}."),
            (None, 1) => "1 perfil adicionado.".to_owned(),
            (None, n) => format!("{n} perfis adicionados."),
        };
        self.save_profiles(previous, done);
        if first.as_ref().is_some_and(|f| self.store.get(f).is_some()) {
            self.selected = first;
        }
    }

    fn prompt_dialog(&mut self, ctx: &egui::Context) {
        let Some(prompt) = self.prompt.as_mut() else {
            return;
        };
        let groups = config::groups(&self.store.profiles);
        let (title, hint, ok_label) = match &prompt.kind {
            PromptKind::NewGroup { profile } => (
                format!("Novo grupo para \"{profile}\""),
                "ex.: Cliente A",
                "Criar grupo",
            ),
            PromptKind::RenameGroup { old } => {
                (format!("Renomear o grupo {old}"), "novo nome", "Renomear")
            }
        };

        let mut ok = false;
        let mut cancel = false;
        let modal = egui::Modal::new(egui::Id::unique("battomic-desk-grupo")).show(ctx, |ui| {
            ui.set_width(360.0);
            ui.label(RichText::new(title).heading().color(theme::TEXT_STRONG));
            ui.add_space(8.0);
            let edit = ui.add(
                egui::TextEdit::singleline(&mut prompt.value)
                    .hint_text(hint)
                    .desired_width(f32::INFINITY),
            );
            if std::mem::take(&mut prompt.focus) {
                edit.request_focus();
            }
            if edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                ok = true;
            }
            if let PromptKind::RenameGroup { old } = &prompt.kind
                && groups.iter().any(|g| g == prompt.value.trim() && g != old)
            {
                ui.label(
                    widgets::muted("Já existe um grupo com esse nome: os dois vão se juntar.")
                        .small(),
                );
            }
            ui.add_space(12.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let valid = !prompt.value.trim().is_empty();
                ok |= ui
                    .add_enabled(valid, widgets::primary_button(ok_label))
                    .clicked();
                cancel = ui.button("Cancelar").clicked();
            });
        });
        if cancel || (!ok && modal.should_close()) {
            self.prompt = None;
            return;
        }
        if !ok {
            return;
        }
        let Some(prompt) = self.prompt.take() else {
            return;
        };
        let name = prompt.value.trim().to_owned();
        if name.is_empty() {
            self.prompt = Some(prompt);
            return;
        }
        let previous = self.store.profiles.clone();
        match prompt.kind {
            PromptKind::NewGroup { profile } => {
                if let Some(p) = self.store.profiles.iter_mut().find(|p| p.name == profile) {
                    p.group = Some(name.clone());
                }
                self.collapsed.remove(&name);
                self.save_profiles(
                    previous,
                    format!("\"{profile}\" agora está no grupo {name}."),
                );
            }
            PromptKind::RenameGroup { old } => {
                if old == name {
                    return;
                }
                for p in &mut self.store.profiles {
                    if p.group.as_deref() == Some(old.as_str()) {
                        p.group = Some(name.clone());
                    }
                }
                if self.collapsed.remove(&old) {
                    self.collapsed.insert(name.clone());
                }
                self.save_profiles(previous, format!("Grupo {old} agora se chama {name}."));
            }
        }
    }

    fn help_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut help) = self.help.take() else {
            return;
        };
        let mut keymap = self.keymap.clone();
        let mut close = false;
        let max_height = ctx.content_rect().height() * 0.8;

        let modal = egui::Modal::new(egui::Id::unique("battomic-desk-ajuda")).show(ctx, |ui| {
            ui.set_width(600.0);
            if let Some(action) = help.capturing {
                capture_shortcut(ui, &mut help, &mut keymap, action);
            }
            ui.horizontal(|ui| {
                for (page, label) in [
                    (HelpPage::Shortcuts, "Atalhos"),
                    (HelpPage::Guide, "Como funciona"),
                    (HelpPage::About, "Sobre"),
                ] {
                    if ui.selectable_label(help.page == page, label).clicked() {
                        help.page = page;
                        help.capturing = None;
                        help.error = None;
                    }
                }
            });
            ui.separator();
            egui::ScrollArea::vertical()
                .max_height(max_height - 110.0)
                .auto_shrink([false, true])
                .show(ui, |ui| match help.page {
                    HelpPage::Shortcuts => shortcuts_page(ui, &mut help, &mut keymap),
                    HelpPage::Guide => guide_page(ui),
                    HelpPage::About => about_page(ui, &self.logo),
                });
            ui.add_space(10.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                close = ui.button("Fechar").clicked();
            });
        });
        // Esc durante a captura cancela a captura (tratado lá), não fecha a janela.
        if close || (help.capturing.is_none() && modal.should_close()) {
            help.capturing = None;
        } else {
            self.help = Some(help);
        }
        if keymap != self.keymap {
            self.keymap = keymap;
            self.save_keymap();
        }
    }
}

/// Lê a próxima tecla para o atalho de `action`.
fn capture_shortcut(ui: &mut egui::Ui, help: &mut Help, keymap: &mut Keymap, action: keys::Action) {
    let pressed = ui.input_mut(|i| {
        if i.consume_key(Modifiers::NONE, Key::Escape) {
            return Err(());
        }
        let mut found = None;
        i.events.retain(|e| match e {
            Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } if found.is_none() => {
                found = Some(Shortcut::from_event(*key, *modifiers));
                false
            }
            Event::Key { .. } | Event::Text(_) => false,
            _ => true,
        });
        Ok(found)
    });
    match pressed {
        Err(()) => {
            help.capturing = None;
            help.error = None;
        }
        Ok(None) => {}
        Ok(Some(sc)) => {
            if let Some(problem) = sc.problem() {
                help.error = Some(format!("{sc}: {problem}"));
            } else if let Some(owner) = keymap.owner(sc).filter(|o| *o != action) {
                help.error = Some(format!(
                    "{sc} já é o atalho de \"{}\". Tire de lá primeiro.",
                    owner.label()
                ));
            } else {
                keymap.set(action, Some(sc));
                help.capturing = None;
                help.error = None;
            }
        }
    }
}

fn shortcuts_page(ui: &mut egui::Ui, help: &mut Help, keymap: &mut Keymap) {
    ui.add_space(4.0);
    widgets::section_label(ui, "DO APP");
    ui.label(
        widgets::muted("Clique num atalho para trocar. Ficam guardados no settings.toml.").small(),
    );
    ui.label(
        widgets::muted(
            "Se um atalho abrir outra coisa, algum programa (o software da AMD ou da NVIDIA, um \
             gravador de tela) pegou a tecla antes: troque o atalho aqui.",
        )
        .small(),
    );
    ui.add_space(6.0);
    egui::Grid::new("atalhos-app")
        .num_columns(3)
        .spacing(vec2(12.0, 6.0))
        .min_col_width(60.0)
        .show(ui, |ui| {
            for action in keys::Action::ALL {
                ui.label(action.label());
                let capturing = help.capturing == Some(action);
                let text = if capturing {
                    RichText::new("Pressione o atalho… (Esc cancela)").color(theme::ACCENT)
                } else {
                    match keymap.get(action) {
                        Some(sc) => RichText::new(sc.to_string())
                            .monospace()
                            .color(theme::TEXT_STRONG),
                        None => widgets::muted("sem atalho"),
                    }
                };
                let button = egui::Button::new(text).min_size(vec2(150.0, 0.0));
                if ui
                    .add(button)
                    .on_hover_text("Clique e pressione as teclas novas")
                    .clicked()
                {
                    help.capturing = Some(action);
                    help.error = None;
                }
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    if !keymap.is_default(action)
                        && widgets::icon_button(ui, Icon::Refresh, "Voltar ao padrão").clicked()
                    {
                        let default = action.default_shortcut();
                        // O padrão pode estar com outra ação agora: ela perde o atalho.
                        if let Some(owner) = default.and_then(|d| keymap.owner(d)) {
                            keymap.set(owner, None);
                        }
                        keymap.set(action, default);
                        help.capturing = None;
                    }
                    if keymap.get(action).is_some()
                        && widgets::icon_button(ui, Icon::Close, "Deixar sem atalho").clicked()
                    {
                        keymap.set(action, None);
                        help.capturing = None;
                    }
                });
                ui.end_row();
            }
        });
    if let Some(error) = &help.error {
        ui.add_space(4.0);
        ui.label(RichText::new(error).color(theme::DANGER));
    }
    if *keymap != Keymap::default() {
        ui.add_space(4.0);
        if ui.button("Restaurar todos os atalhos").clicked() {
            *keymap = Keymap::default();
            help.capturing = None;
            help.error = None;
        }
    }

    ui.add_space(14.0);
    widgets::section_label(ui, "NO TERMINAL (FIXOS)");
    ui.add_space(6.0);
    egui::Grid::new("atalhos-terminal")
        .num_columns(2)
        .spacing(vec2(18.0, 6.0))
        .show(ui, |ui| {
            for (keys, what) in TERMINAL_KEYS {
                ui.label(RichText::new(keys).monospace().color(theme::TEXT));
                ui.label(widgets::muted(what));
                ui.end_row();
            }
        });
}

fn guide_page(ui: &mut egui::Ui) {
    for (title, body) in GUIDE {
        ui.add_space(8.0);
        ui.label(RichText::new(title).strong().color(theme::TEXT_STRONG));
        ui.label(body);
    }
}

fn about_page(ui: &mut egui::Ui, logo: &crate::icon::Logo) {
    ui.add_space(12.0);
    let (rect, _) = ui.allocate_exact_size(vec2(72.0, 72.0), egui::Sense::hover());
    logo.paint(ui.painter(), rect, Some(ui.input(|i| i.time)));
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_millis(33));
    ui.add_space(8.0);
    ui.label(
        RichText::new(format!("B_Attomic Desk {}", env!("CARGO_PKG_VERSION")))
            .heading()
            .color(theme::TEXT_STRONG),
    );
    ui.label("Terminais SSH e sessões do Claude Code para as suas VPS, num app nativo.");
    ui.add_space(8.0);
    ui.hyperlink_to("Página do projeto no GitHub", REPO_URL);
    ui.add_space(8.0);
    ui.label(widgets::muted("Feito em Rust, com egui e alacritty_terminal.").small());
    ui.label(
        widgets::muted(format!(
            "Seus dados ficam em {}",
            config::app_dir().display()
        ))
        .small(),
    );
}
