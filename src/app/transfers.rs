//! Gaveta de transferências, embaixo da janela: a fila do que vai ser enviado (pedidos dos
//! Claudes e os seus), com origem, destino, prévia e o botão de confirmar. Nada é enviado
//! sem um clique em Enviar.

use std::collections::{BTreeSet, HashSet};
use std::time::{Duration, Instant};

use eframe::egui::{self, Align, Color32, FontId, Layout, Margin, RichText, Sense, pos2, vec2};

use super::{App, JobResult, TabState};
use crate::keys::Action;
use crate::remote;
use crate::theme;
use crate::transfer::{self, Content, Endpoint, Kind, Preview};
use crate::widgets::{self, Icon};

/// Com uma sessão do Claude aberta, a fila do servidor é conferida neste intervalo.
const OUTBOX_EVERY: Duration = Duration::from_secs(20);
/// Espera depois de digitar antes de buscar a prévia.
const INSPECT_DELAY: Duration = Duration::from_millis(700);

pub enum Origin {
    You,
    Claude { host: String, request: String },
}

pub enum Status {
    Waiting,
    Sending(Instant),
    Done(Duration),
    Failed(String),
}

/// Origem e destino de uma prévia: se os campos mudarem, a prévia fica velha.
pub type Key = (Endpoint, String, Endpoint, String);

pub struct Inspected {
    pub preview: Preview,
    /// Caminho que já existe no destino e seria substituído.
    pub target_exists: Option<String>,
    pub image: Option<egui::ColorImage>,
}

enum Inspect {
    Idle,
    Loading(Key),
    Ready {
        key: Key,
        preview: Box<Preview>,
        target_exists: Option<String>,
        image: Option<egui::TextureHandle>,
    },
    Failed(Key, String),
}

pub struct Transfer {
    id: u64,
    from: Endpoint,
    source: String,
    to: Endpoint,
    dest: String,
    note: Option<String>,
    /// Destino sugerido pelo Claude para o PC (só é usado se você clicar em "usar").
    suggested_dest: Option<String>,
    origin: Origin,
    status: Status,
    inspect: Inspect,
    edited_at: Option<Instant>,
    /// Primeiro clique em Enviar num envio que merece atenção: falta confirmar.
    confirming: bool,
    /// Pedido do Claude que não deu para entender.
    invalid: Option<String>,
}

impl Transfer {
    fn key(&self) -> Key {
        (
            self.from.clone(),
            self.source.trim().to_owned(),
            self.to.clone(),
            self.dest.trim().to_owned(),
        )
    }

    fn title(&self) -> String {
        let name = transfer::basename(self.source.trim());
        if name.is_empty() {
            "Nova transferência".to_owned()
        } else {
            name.to_owned()
        }
    }

    fn by_claude(&self) -> bool {
        matches!(self.origin, Origin::Claude { .. })
    }

    fn editable(&self) -> bool {
        matches!(self.status, Status::Waiting | Status::Failed(_)) && self.invalid.is_none()
    }
}

#[derive(Default)]
pub struct Transfers {
    items: Vec<Transfer>,
    selected: Option<u64>,
    pub show: bool,
    next_id: u64,
    /// Pedidos já resolvidos aqui, até sumirem da fila do servidor: (host, arquivo).
    handled: HashSet<(String, String)>,
}

impl Transfers {
    pub fn new(show: bool) -> Self {
        Self {
            show,
            ..Default::default()
        }
    }

    /// Esperando a sua decisão.
    pub fn pending(&self) -> usize {
        self.items
            .iter()
            .filter(|t| matches!(t.status, Status::Waiting))
            .count()
    }

    fn get_mut(&mut self, id: u64) -> Option<&mut Transfer> {
        self.items.iter_mut().find(|t| t.id == id)
    }
}

enum DrawerAction {
    New,
    Select(u64),
    Send(u64),
    Confirm(u64),
    CancelConfirm(u64),
    Reject(u64),
    Remove(u64),
    Retry(u64),
    Refresh(u64),
    OpenFolder(String),
    ClearDone,
    Close,
}

/// Avisos que pedem uma segunda confirmação antes de enviar. `known`: o PC e os servidores
/// dos seus perfis.
fn warnings(t: &Transfer, target_exists: Option<&str>, known: &[Endpoint]) -> Vec<String> {
    let mut out = Vec::new();
    if t.by_claude() && t.from == Endpoint::Local {
        out.push("O Claude pediu um arquivo do SEU computador para mandar ao servidor.".to_owned());
    }
    for side in [&t.from, &t.to] {
        if !known.contains(side) {
            out.push(format!(
                "{} não é um servidor dos seus perfis.",
                side.label()
            ));
        }
    }
    if let Some(reason) = transfer::sensitive_reason(&t.source) {
        out.push(reason.to_owned());
    }
    if let Some(path) = target_exists {
        out.push(format!("Já existe {path} no destino: será substituído."));
    }
    out
}

fn status_look(t: &Transfer) -> (Color32, bool) {
    match (&t.status, &t.invalid) {
        (_, Some(_)) => (theme::DANGER, true),
        (Status::Waiting, _) => (theme::ACCENT, false),
        (Status::Sending(_), _) => (theme::ACCENT, true),
        (Status::Done(_), _) => (theme::OK, true),
        (Status::Failed(_), _) => (theme::DANGER, true),
    }
}

impl App {
    fn add_transfer(&mut self, mut t: Transfer) -> u64 {
        self.transfers.next_id += 1;
        t.id = self.transfers.next_id;
        let id = t.id;
        self.transfers.items.push(t);
        id
    }

    fn blank_transfer(from: Endpoint, source: String, to: Endpoint, dest: String) -> Transfer {
        Transfer {
            id: 0,
            from,
            source,
            to,
            dest,
            note: None,
            suggested_dest: None,
            origin: Origin::You,
            status: Status::Waiting,
            inspect: Inspect::Idle,
            edited_at: None,
            confirming: false,
            invalid: None,
        }
    }

    /// Servidor do perfil selecionado (ou do primeiro perfil de servidor).
    fn default_host(&self) -> Option<String> {
        self.selected
            .as_deref()
            .and_then(|n| self.store.get(n))
            .filter(|p| !p.local)
            .or_else(|| self.store.profiles.iter().find(|p| !p.local))
            .map(|p| p.host.clone())
    }

    /// Lugares que aparecem na escolha de origem e destino.
    fn endpoints(&self) -> Vec<Endpoint> {
        let mut out = vec![Endpoint::Local];
        for p in self.store.profiles.iter().filter(|p| !p.local) {
            let e = Endpoint::Host(p.host.clone());
            if !out.contains(&e) {
                out.push(e);
            }
        }
        out
    }

    fn new_transfer(&mut self) {
        let host = self.default_host();
        let t = match host {
            Some(h) => Self::blank_transfer(
                Endpoint::Host(h),
                String::new(),
                Endpoint::Local,
                transfer::inbox_dir().display().to_string(),
            ),
            None => Self::blank_transfer(
                Endpoint::Local,
                String::new(),
                Endpoint::Local,
                String::new(),
            ),
        };
        let id = self.add_transfer(t);
        self.transfers.selected = Some(id);
        self.transfers.show = true;
    }

    /// Arquivos arrastados do Explorer para a janela viram transferências do PC para o
    /// servidor do perfil selecionado.
    pub(super) fn take_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped: Vec<_> = ctx.input(|i| i.raw.dropped_files.clone());
        let paths: Vec<String> = dropped
            .into_iter()
            .map(|f| f.path().display().to_string())
            .filter(|p| !p.is_empty())
            .collect();
        if paths.is_empty() {
            return;
        }
        let host = self.default_host();
        let dest = self
            .selected
            .as_deref()
            .and_then(|n| self.store.get(n))
            .filter(|p| !p.local)
            .and_then(|p| p.cwd.clone())
            .unwrap_or_default();
        let mut last = None;
        for path in paths {
            let to = host.clone().map_or(Endpoint::Local, Endpoint::Host);
            last = Some(self.add_transfer(Self::blank_transfer(
                Endpoint::Local,
                path,
                to,
                dest.clone(),
            )));
        }
        self.transfers.selected = last;
        self.transfers.show = true;
        if host.is_none() {
            self.notify("Crie um perfil de servidor para escolher o destino.", true);
        }
    }

    /// Aviso por cima da janela enquanto arquivos são arrastados sobre ela.
    pub(super) fn drop_overlay(&self, ctx: &egui::Context) {
        if !ctx.input(|i| !i.raw.hovered_files.is_empty()) {
            return;
        }
        let rect = ctx.content_rect();
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::unique("battomic-desk-soltar"),
        ));
        painter.rect_filled(rect, 0.0, Color32::from_black_alpha(170));
        painter.rect_stroke(
            rect.shrink(12.0),
            12.0,
            egui::Stroke::new(1.5, theme::ACCENT),
            egui::StrokeKind::Inside,
        );
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            "Solte para preparar uma transferência",
            FontId::proportional(18.0),
            theme::TEXT_STRONG,
        );
    }

    /// Com sessões do Claude abertas, confere de tempos em tempos a fila de pedidos.
    pub(super) fn watch_outboxes(&mut self) {
        let hosts: BTreeSet<String> = self
            .tabs
            .iter()
            .filter(|t| matches!(&t.state, TabState::Live(s) if s.exited.is_none()))
            .filter_map(|t| self.store.get(&t.profile))
            .filter(|p| p.claude.is_some())
            .map(|p| p.host.clone())
            .collect();
        for host in hosts {
            let rt = self.host_rt(&host);
            let every = if rt.probe_error.is_some() {
                OUTBOX_EVERY * 3
            } else {
                OUTBOX_EVERY
            };
            if !rt.probing && rt.probe_at.is_none_or(|t| t.elapsed() > every) {
                self.probe(&host);
            }
        }
        if !self.tabs.is_empty() {
            self.ctx.request_repaint_after(OUTBOX_EVERY);
        }
    }

    /// Junta os pedidos da fila de um servidor com a lista da gaveta.
    pub(super) fn sync_requests(&mut self, host: &str, requests: &[(String, String)]) {
        let listed: HashSet<&str> = requests.iter().map(|(n, _)| n.as_str()).collect();
        self.transfers
            .handled
            .retain(|(h, n)| h != host || listed.contains(n.as_str()));
        // Pedido que sumiu da fila (o Claude apagou) e ainda esperava: sai da gaveta.
        self.transfers.items.retain(|t| match &t.origin {
            Origin::Claude { host: h, request } if h == host => {
                !matches!(t.status, Status::Waiting) || listed.contains(request.as_str())
            }
            _ => true,
        });

        let mut new = 0;
        for (name, text) in requests {
            let known = self.transfers.items.iter().any(|t| {
                matches!(&t.origin, Origin::Claude { host: h, request } if h == host && request == name)
            });
            let handled = self
                .transfers
                .handled
                .contains(&(host.to_owned(), name.clone()));
            if known || handled || !transfer::safe_request_name(name) {
                continue;
            }
            let origin = Origin::Claude {
                host: host.to_owned(),
                request: name.clone(),
            };
            let mut t = match transfer::parse_request(host, text) {
                Ok(req) => {
                    let dest = match &req.to {
                        Endpoint::Local => transfer::inbox_dir().display().to_string(),
                        Endpoint::Host(_) => req.dest.clone().unwrap_or_default(),
                    };
                    let mut t = Self::blank_transfer(req.from, req.source, req.to.clone(), dest);
                    t.note = req.note;
                    if req.to == Endpoint::Local {
                        t.suggested_dest = req.dest;
                    }
                    t
                }
                Err(e) => {
                    let mut t = Self::blank_transfer(
                        Endpoint::Host(host.to_owned()),
                        name.clone(),
                        Endpoint::Local,
                        String::new(),
                    );
                    t.invalid = Some(e);
                    t
                }
            };
            t.origin = origin;
            self.add_transfer(t);
            new += 1;
        }
        if new > 0 {
            let text = if new == 1 {
                format!("Novo pedido de transferência do Claude em {host}.")
            } else {
                format!("{new} pedidos de transferência do Claude em {host}.")
            };
            self.notify(text, false);
            if self.transfers.selected.is_none() {
                self.transfers.selected = self.transfers.items.last().map(|t| t.id);
            }
            let focused = self.ctx.input(|i| i.viewport().focused).unwrap_or(true);
            if !focused {
                self.ctx
                    .send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
                        egui::UserAttentionType::Informational,
                    ));
            }
        }
    }

    fn inspect(&mut self, id: u64) {
        let Some(t) = self.transfers.get_mut(id) else {
            return;
        };
        let key = t.key();
        if key.1.is_empty() || t.invalid.is_some() {
            return;
        }
        t.inspect = Inspect::Loading(key.clone());
        t.edited_at = None;
        let job_key = key.clone();
        self.spawn_job(move || {
            let (from, source, to, dest) = job_key.clone();
            let image = transfer::is_image_name(&source);
            let preview = match &from {
                Endpoint::Local => transfer::local_preview(&source),
                Endpoint::Host(h) => remote::preview(h, &source, image),
            };
            let result = preview.map(|preview| {
                let name = transfer::basename(&source).to_owned();
                let target_exists = match &to {
                    _ if preview.kind == Kind::Missing => None,
                    Endpoint::Local if dest.is_empty() => None,
                    Endpoint::Local => {
                        let target = transfer::local_target(&dest, &source);
                        target.exists().then(|| target.display().to_string())
                    }
                    Endpoint::Host(h) => remote::target_exists(h, &dest, &name).unwrap_or(None),
                };
                let image = (preview.kind == Kind::File
                    && preview.size <= transfer::IMAGE_PREVIEW
                    && transfer::classify(&preview.head) == Content::Image)
                    .then(|| decode_image(&preview.head))
                    .flatten();
                Inspected {
                    preview,
                    target_exists,
                    image,
                }
            });
            JobResult::Inspected {
                id,
                key: job_key,
                result,
            }
        });
    }

    pub(super) fn inspected(&mut self, id: u64, key: Key, result: Result<Inspected, String>) {
        let ctx = self.ctx.clone();
        let Some(t) = self.transfers.get_mut(id) else {
            return;
        };
        if t.key() != key {
            return;
        }
        t.inspect = match result {
            Ok(found) => Inspect::Ready {
                image: found.image.map(|img| {
                    ctx.load_texture(format!("previa-{id}"), img, egui::TextureOptions::LINEAR)
                }),
                key,
                preview: Box::new(found.preview),
                target_exists: found.target_exists,
            },
            Err(e) => Inspect::Failed(key, e),
        };
    }

    fn send(&mut self, id: u64) {
        let Some(t) = self.transfers.get_mut(id) else {
            return;
        };
        let args = match transfer::scp_args(&t.from, &t.source, &t.to, &t.dest) {
            Ok(args) => args,
            Err(e) => {
                t.status = Status::Failed(e);
                return;
            }
        };
        if t.to == Endpoint::Local {
            let inbox = transfer::inbox_dir();
            if std::path::Path::new(t.dest.trim()) == inbox {
                let _ = std::fs::create_dir_all(&inbox);
            }
            if !std::path::Path::new(t.dest.trim()).is_dir() {
                t.status = Status::Failed("A pasta de destino não existe neste PC.".into());
                return;
            }
        }
        t.status = Status::Sending(Instant::now());
        t.confirming = false;
        self.spawn_job(move || {
            let start = Instant::now();
            let result = remote::scp(&args).map(|()| start.elapsed());
            JobResult::Transferred { id, result }
        });
    }

    pub(super) fn transferred(&mut self, id: u64, result: Result<Duration, String>) {
        let Some(t) = self.transfers.get_mut(id) else {
            return;
        };
        let title = t.title();
        match result {
            Ok(took) => {
                t.status = Status::Done(took);
                if let Origin::Claude { host, request } = &t.origin {
                    let (host, request) = (host.clone(), request.clone());
                    self.finish_request(host, request, true);
                }
                self.notify(format!("{title} enviado."), false);
            }
            Err(e) => {
                t.status = Status::Failed(e);
                self.notify(format!("Não foi possível enviar {title}."), true);
            }
        }
    }

    fn finish_request(&mut self, host: String, request: String, sent: bool) {
        self.transfers
            .handled
            .insert((host.clone(), request.clone()));
        self.spawn_job(move || JobResult::RequestFinished {
            result: remote::finish_request(&host, &request, sent),
        });
    }

    fn reject(&mut self, id: u64) {
        let Some(pos) = self.transfers.items.iter().position(|t| t.id == id) else {
            return;
        };
        let t = self.transfers.items.remove(pos);
        if let Origin::Claude { host, request } = t.origin
            && matches!(t.status, Status::Waiting | Status::Failed(_))
        {
            self.finish_request(host, request, false);
            self.notify("Pedido recusado. O Claude fica sabendo.", false);
        }
        if self.transfers.selected == Some(id) {
            self.transfers.selected = self.transfers.items.last().map(|t| t.id);
        }
    }

    fn apply_drawer(&mut self, action: DrawerAction) {
        match action {
            DrawerAction::New => self.new_transfer(),
            DrawerAction::Select(id) => self.transfers.selected = Some(id),
            DrawerAction::Send(id) => {
                let known = self.endpoints();
                let risky = self
                    .transfers
                    .items
                    .iter()
                    .find(|t| t.id == id)
                    .is_some_and(|t| {
                        let exists = match &t.inspect {
                            Inspect::Ready { target_exists, .. } => target_exists.as_deref(),
                            _ => None,
                        };
                        !warnings(t, exists, &known).is_empty()
                    });
                match self.transfers.get_mut(id) {
                    Some(t) if risky => t.confirming = true,
                    Some(_) => self.send(id),
                    None => {}
                }
            }
            DrawerAction::Confirm(id) => self.send(id),
            DrawerAction::CancelConfirm(id) => {
                if let Some(t) = self.transfers.get_mut(id) {
                    t.confirming = false;
                }
            }
            DrawerAction::Reject(id) | DrawerAction::Remove(id) => self.reject(id),
            DrawerAction::Retry(id) => {
                if let Some(t) = self.transfers.get_mut(id) {
                    t.status = Status::Waiting;
                }
                self.apply_drawer(DrawerAction::Send(id));
            }
            DrawerAction::Refresh(id) => self.inspect(id),
            DrawerAction::OpenFolder(dir) => {
                if let Err(e) = std::process::Command::new("explorer").arg(&dir).spawn() {
                    self.notify(format!("Não foi possível abrir {dir}: {e}"), true);
                }
            }
            DrawerAction::ClearDone => {
                self.transfers
                    .items
                    .retain(|t| !matches!(t.status, Status::Done(_)));
                if self
                    .transfers
                    .selected
                    .is_some_and(|id| !self.transfers.items.iter().any(|t| t.id == id))
                {
                    self.transfers.selected = self.transfers.items.last().map(|t| t.id);
                }
            }
            DrawerAction::Close => self.transfers.show = false,
        }
    }

    pub(super) fn transfers_drawer(&mut self, ui: &mut egui::Ui) {
        // Prévia automática do item escolhido, um pouco depois da última edição.
        if let Some(id) = self.transfers.selected
            && let Some(t) = self.transfers.items.iter().find(|t| t.id == id)
        {
            let stale = match &t.inspect {
                Inspect::Idle => true,
                Inspect::Ready { key, .. } | Inspect::Loading(key) | Inspect::Failed(key, _) => {
                    *key != t.key()
                }
            };
            let calm = t.edited_at.is_none_or(|at| at.elapsed() >= INSPECT_DELAY);
            if stale && t.editable() && !t.source.trim().is_empty() {
                if calm {
                    self.inspect(id);
                } else {
                    self.ctx.request_repaint_after(INSPECT_DELAY);
                }
            }
        }

        let endpoints = self.endpoints();
        let keymap_hint = self.keymap.hint("Fechar", Action::Transfers);
        let mut actions = Vec::new();
        egui::Panel::bottom("transferencias")
            .resizable(true)
            .default_size(300.0)
            .size_range(180.0..=720.0)
            .frame(
                egui::Frame::new()
                    .fill(theme::BG_PANEL)
                    .inner_margin(Margin::symmetric(12, 10)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    widgets::section_label(ui, "transferências");
                    let pending = self.transfers.pending();
                    if pending > 0 {
                        ui.label(
                            RichText::new(format!("{pending} esperando você"))
                                .font(theme::ui_mono(11.0))
                                .color(theme::ACCENT),
                        );
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if widgets::icon_button(ui, Icon::Close, &keymap_hint).clicked() {
                            actions.push(DrawerAction::Close);
                        }
                        if self
                            .transfers
                            .items
                            .iter()
                            .any(|t| matches!(t.status, Status::Done(_)))
                            && ui.button("Limpar concluídas").clicked()
                        {
                            actions.push(DrawerAction::ClearDone);
                        }
                        if ui.button("Nova").clicked() {
                            actions.push(DrawerAction::New);
                        }
                    });
                });
                ui.add_space(6.0);

                if self.transfers.items.is_empty() {
                    ui.add_space(12.0);
                    ui.vertical_centered(|ui| {
                        ui.label(widgets::muted("Nenhuma transferência na fila."));
                        ui.label(
                            widgets::muted(
                                "Arraste arquivos do Explorer para a janela, clique em Nova, \
                                 ou peça a um Claude para propor uma: ele deixa o pedido aqui e \
                                 você confirma.",
                            )
                            .small(),
                        );
                    });
                    return;
                }

                let height = ui.available_height();
                let list_width = (ui.available_width() * 0.36).clamp(220.0, 380.0);
                ui.horizontal_top(|ui| {
                    ui.allocate_ui(vec2(list_width, height), |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("transferencias-lista")
                            .auto_shrink([false, false])
                            .show(ui, |ui| self.transfer_list(ui, &mut actions));
                    });
                    ui.separator();
                    ui.allocate_ui(vec2(ui.available_width(), height), |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("transferencias-detalhe")
                            .auto_shrink([false, false])
                            .show(ui, |ui| self.transfer_detail(ui, &endpoints, &mut actions));
                    });
                });
            });

        for action in actions {
            self.apply_drawer(action);
        }
    }

    fn transfer_list(&self, ui: &mut egui::Ui, actions: &mut Vec<DrawerAction>) {
        ui.spacing_mut().item_spacing.y = 2.0;
        for t in self.transfers.items.iter().rev() {
            let selected = self.transfers.selected == Some(t.id);
            let (rect, response) = widgets::list_row(ui, selected, 40.0);
            let painter = ui.painter();
            let (color, filled) = status_look(t);
            let dot = pos2(rect.min.x + 14.0, rect.min.y + 13.0);
            if matches!(t.status, Status::Sending(_)) {
                let spin = ui.input(|i| i.time) as f32 * 6.0;
                painter.add(egui::Shape::line(
                    (0..=12)
                        .map(|k| {
                            let a = spin + k as f32 / 12.0 * 4.5;
                            dot + vec2(a.cos(), a.sin()) * 4.5
                        })
                        .collect(),
                    egui::Stroke::new(1.5, color),
                ));
                ui.ctx().request_repaint();
            } else {
                widgets::paint_dot(painter, dot, color, filled);
            }
            let right_pad = if t.by_claude() { 64.0 } else { 12.0 };
            widgets::row_text(
                ui,
                egui::Rect::from_min_max(rect.min, pos2(rect.max.x, rect.min.y + 26.0)),
                rect.min.x + 28.0,
                &t.title(),
                if selected {
                    theme::TEXT_STRONG
                } else {
                    theme::TEXT
                },
                FontId::proportional(13.0),
                rect.width() - 28.0 - right_pad,
            );
            let route = format!("{} → {}", t.from.label(), t.to.label());
            widgets::row_text(
                ui,
                egui::Rect::from_min_max(pos2(rect.min.x, rect.min.y + 20.0), rect.max),
                rect.min.x + 28.0,
                &route,
                theme::TEXT_MUTED,
                theme::ui_mono(10.5),
                rect.width() - 40.0,
            );
            if t.by_claude() {
                let tag = egui::Rect::from_min_size(
                    pos2(rect.max.x - 58.0, rect.min.y + 6.0),
                    vec2(50.0, 16.0),
                );
                painter.rect_stroke(
                    tag,
                    8.0,
                    egui::Stroke::new(1.0, theme::BORDER_LIGHT),
                    egui::StrokeKind::Inside,
                );
                painter.text(
                    tag.center(),
                    egui::Align2::CENTER_CENTER,
                    "claude",
                    theme::ui_mono(9.5),
                    theme::TEXT,
                );
            }
            if response.clicked() {
                actions.push(DrawerAction::Select(t.id));
            }
        }
    }

    fn transfer_detail(
        &mut self,
        ui: &mut egui::Ui,
        endpoints: &[Endpoint],
        actions: &mut Vec<DrawerAction>,
    ) {
        let Some(id) = self.transfers.selected else {
            ui.label(widgets::muted("Escolha um item da fila."));
            return;
        };
        let Some(t) = self.transfers.items.iter_mut().find(|t| t.id == id) else {
            ui.label(widgets::muted("Escolha um item da fila."));
            return;
        };

        ui.label(RichText::new(t.title()).heading().color(theme::TEXT_STRONG));
        let origin = match &t.origin {
            Origin::You => "Adicionada por você".to_owned(),
            Origin::Claude { host, .. } => format!("Pedida pelo Claude em {host}"),
        };
        ui.label(widgets::muted(origin).small());
        if let Some(note) = &t.note {
            ui.add_space(4.0);
            egui::Frame::new()
                .fill(theme::BG_RAISED)
                .corner_radius(4.0)
                .inner_margin(Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.label(RichText::new(format!("“{note}”")).color(theme::TEXT));
                });
        }
        if let Some(error) = &t.invalid {
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!("Não deu para entender o pedido: {error}"))
                    .color(theme::DANGER),
            );
            ui.add_space(6.0);
            if ui.button("Recusar pedido").clicked() {
                actions.push(DrawerAction::Reject(id));
            }
            return;
        }

        ui.add_space(8.0);
        let editable = t.editable();
        let mut changed = false;
        ui.add_enabled_ui(editable, |ui| {
            egui::Grid::new(("transferencia", id))
                .num_columns(2)
                .spacing(vec2(12.0, 8.0))
                .min_col_width(44.0)
                .show(ui, |ui| {
                    for (label, side, path, hint) in [
                        (
                            "De",
                            &mut t.from,
                            &mut t.source,
                            "caminho do arquivo ou pasta",
                        ),
                        ("Para", &mut t.to, &mut t.dest, "pasta de destino"),
                    ] {
                        ui.label(widgets::muted(label));
                        ui.horizontal(|ui| {
                            egui::ComboBox::from_id_salt((label, id))
                                .selected_text(side.label().to_owned())
                                .width(150.0)
                                .show_ui(ui, |ui| {
                                    for e in endpoints {
                                        changed |= ui
                                            .selectable_value(side, e.clone(), e.label())
                                            .changed();
                                    }
                                });
                            let hint = match (&*side, label) {
                                (Endpoint::Host(_), "Para") => "pasta no servidor (vazio = home)",
                                (Endpoint::Local, "Para") => "pasta neste PC",
                                _ => hint,
                            };
                            changed |= ui
                                .add(
                                    egui::TextEdit::singleline(path)
                                        .hint_text(hint)
                                        .font(egui::TextStyle::Monospace)
                                        .desired_width(f32::INFINITY),
                                )
                                .changed();
                        });
                        ui.end_row();
                    }
                });
        });
        if let Some(suggested) = t.suggested_dest.clone()
            && editable
            && t.dest.trim() != suggested
        {
            ui.horizontal(|ui| {
                ui.label(widgets::muted(format!("O Claude sugeriu: {suggested}")).small());
                if ui.small_button("usar").clicked() {
                    t.dest = suggested;
                    changed = true;
                }
            });
        }
        if changed {
            t.edited_at = Some(Instant::now());
            t.confirming = false;
            if matches!(t.status, Status::Failed(_)) {
                t.status = Status::Waiting;
            }
        }

        let target_exists = match &t.inspect {
            Inspect::Ready { target_exists, .. } => target_exists.as_deref(),
            _ => None,
        };
        let alerts = warnings(t, target_exists, endpoints);
        if !alerts.is_empty() && editable {
            ui.add_space(6.0);
            for alert in &alerts {
                ui.label(RichText::new(alert).color(theme::WARN));
            }
        }

        ui.add_space(8.0);
        preview_block(ui, t, actions);

        ui.add_space(10.0);
        ui.horizontal(|ui| match &t.status {
            Status::Waiting if t.confirming => {
                if ui.add(widgets::danger_button("Confirmar envio")).clicked() {
                    actions.push(DrawerAction::Confirm(id));
                }
                if ui.button("Voltar").clicked() {
                    actions.push(DrawerAction::CancelConfirm(id));
                }
            }
            Status::Waiting => {
                let ready = transfer::scp_args(&t.from, &t.source, &t.to, &t.dest);
                // Só envia depois de ver a prévia do que está nos campos agora.
                let previewed = matches!(&t.inspect, Inspect::Ready { key, preview, .. }
                    if *key == t.key() && preview.kind != Kind::Missing);
                let response = ui.add_enabled(
                    ready.is_ok() && previewed,
                    widgets::primary_button("Enviar"),
                );
                let response = match (&ready, previewed) {
                    (Err(e), _) => response.on_disabled_hover_text(e),
                    (_, false) => response.on_disabled_hover_text(
                        "Espere a prévia: só dá para enviar depois de ver o que vai.",
                    ),
                    _ => response.on_hover_text("Roda o scp agora, com o que está acima."),
                };
                if response.clicked() {
                    actions.push(DrawerAction::Send(id));
                }
                let label = if t.by_claude() { "Recusar" } else { "Remover" };
                if ui.button(label).clicked() {
                    actions.push(DrawerAction::Reject(id));
                }
            }
            Status::Sending(started) => {
                ui.add(egui::Spinner::new().size(14.0));
                ui.label(format!("Enviando… {} s", started.elapsed().as_secs()));
                ui.ctx().request_repaint_after(Duration::from_millis(500));
            }
            Status::Done(took) => {
                ui.label(
                    RichText::new(
                        format!("Enviado em {:.1} s", took.as_secs_f32()).replace('.', ","),
                    )
                    .color(theme::OK),
                );
                if t.to == Endpoint::Local && ui.button("Abrir pasta").clicked() {
                    actions.push(DrawerAction::OpenFolder(t.dest.trim().to_owned()));
                }
                if ui.button("Tirar da lista").clicked() {
                    actions.push(DrawerAction::Remove(id));
                }
            }
            Status::Failed(error) => {
                ui.vertical(|ui| {
                    ui.label(RichText::new(error).color(theme::DANGER));
                    ui.horizontal(|ui| {
                        if ui.add(widgets::primary_button("Tentar de novo")).clicked() {
                            actions.push(DrawerAction::Retry(id));
                        }
                        let label = if t.by_claude() { "Recusar" } else { "Remover" };
                        if ui.button(label).clicked() {
                            actions.push(DrawerAction::Reject(id));
                        }
                    });
                });
            }
        });
        if t.confirming && !alerts.is_empty() {
            ui.label(widgets::muted("Confira os avisos acima antes de confirmar.").small());
        }
    }
}

/// Quadro da prévia: tipo, tamanho, data e o conteúdo (texto, imagem ou itens da pasta).
fn preview_block(ui: &mut egui::Ui, t: &Transfer, actions: &mut Vec<DrawerAction>) {
    egui::Frame::new()
        .fill(theme::BG_TERM)
        .stroke(egui::Stroke::new(1.0, theme::BORDER))
        .corner_radius(8.0)
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                widgets::section_label(ui, "prévia");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !matches!(t.inspect, Inspect::Loading(_))
                        && !t.source.trim().is_empty()
                        && widgets::icon_button(ui, Icon::Refresh, "Atualizar a prévia").clicked()
                    {
                        actions.push(DrawerAction::Refresh(t.id));
                    }
                });
            });
            match &t.inspect {
                Inspect::Idle if t.source.trim().is_empty() => {
                    ui.label(widgets::muted("Informe o caminho de origem."));
                }
                Inspect::Idle | Inspect::Loading(_) => {
                    ui.horizontal(|ui| {
                        ui.add(egui::Spinner::new().size(14.0));
                        ui.label(widgets::muted("Lendo a origem…"));
                    });
                }
                Inspect::Failed(_, e) => {
                    ui.label(
                        RichText::new(format!("Não foi possível ler a origem: {e}"))
                            .color(theme::DANGER),
                    );
                }
                Inspect::Ready {
                    preview,
                    image,
                    key,
                    ..
                } => {
                    if *key != t.key() {
                        ui.label(widgets::muted(
                            "Os campos mudaram; a prévia vai ser atualizada.",
                        ));
                    }
                    preview_content(ui, preview, image.as_ref());
                }
            }
        });
}

fn preview_content(ui: &mut egui::Ui, p: &Preview, image: Option<&egui::TextureHandle>) {
    let when = p
        .modified
        .as_deref()
        .map(|m| format!(" · modificado {m}"))
        .unwrap_or_default();
    match p.kind {
        Kind::Missing => {
            ui.label(RichText::new("Não encontrado na origem.").color(theme::DANGER));
        }
        Kind::Dir => {
            ui.label(
                RichText::new(format!(
                    "pasta · {} itens · {}{when}",
                    p.total_entries,
                    transfer::human_size(p.size)
                ))
                .font(theme::ui_mono(11.0))
                .color(theme::TEXT_MUTED),
            );
            ui.add_space(4.0);
            for entry in &p.entries {
                ui.label(RichText::new(entry).monospace().color(theme::TEXT));
            }
            if p.total_entries > p.entries.len() {
                ui.label(
                    widgets::muted(format!("… e mais {}", p.total_entries - p.entries.len()))
                        .small(),
                );
            }
        }
        Kind::File => {
            let content = transfer::classify(&p.head);
            let kind = match content {
                Content::Text(_) => "texto",
                Content::Image => "imagem",
                Content::Binary => "binário",
            };
            ui.label(
                RichText::new(format!(
                    "arquivo · {kind} · {}{when}",
                    transfer::human_size(p.size)
                ))
                .font(theme::ui_mono(11.0))
                .color(theme::TEXT_MUTED),
            );
            ui.add_space(4.0);
            match content {
                Content::Text(text) => {
                    let lines: Vec<&str> = text.lines().take(400).collect();
                    let mut shown = lines.join("\n");
                    if p.size > p.head.len() as u64 || text.lines().count() > 400 {
                        shown.push_str("\n…");
                    }
                    egui::ScrollArea::both()
                        .id_salt("previa-texto")
                        .max_height(320.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(shown).monospace().color(theme::TEXT),
                                )
                                .wrap_mode(egui::TextWrapMode::Extend),
                            );
                        });
                }
                Content::Image => match image {
                    Some(texture) => {
                        let size = texture.size_vec2();
                        let max = vec2(ui.available_width().min(640.0), 360.0);
                        let scale = (max.x / size.x).min(max.y / size.y).min(1.0);
                        ui.add(egui::Image::new(texture).fit_to_exact_size(size * scale));
                    }
                    None => {
                        ui.label(widgets::muted("Imagem grande demais para a prévia."));
                    }
                },
                Content::Binary => {
                    ui.label(widgets::muted("Arquivo binário: sem prévia de conteúdo."));
                }
            }
        }
    }
}

/// Decodifica a imagem da prévia (em segundo plano), reduzida para no máximo 1024 px.
fn decode_image(bytes: &[u8]) -> Option<egui::ColorImage> {
    let img = image::load_from_memory(bytes)
        .ok()?
        .thumbnail(1024, 1024)
        .to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    Some(egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw()))
}

/// Botão na barra de menus quando há transferências esperando decisão.
pub(super) fn pending_pill(ui: &mut egui::Ui, pending: usize) -> egui::Response {
    let text = if pending == 1 {
        "1 transferência".to_owned()
    } else {
        format!("{pending} transferências")
    };
    let font = theme::ui_mono(11.0);
    let galley = ui.painter().layout_no_wrap(text, font, theme::ON_ACCENT);
    let size = galley.size() + vec2(20.0, 8.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let fill = if response.hovered() {
        theme::TEXT_STRONG
    } else {
        theme::ACCENT
    };
    ui.painter().rect_filled(rect, rect.height() / 2.0, fill);
    ui.painter().galley(
        rect.center() - galley.size() / 2.0,
        galley,
        theme::ON_ACCENT,
    );
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn avisos_antes_de_enviar() {
        let prod = Endpoint::Host("prod".into());
        let known = [Endpoint::Local, prod.clone()];

        let mine = App::blank_transfer(
            prod.clone(),
            "/srv/a.log".into(),
            Endpoint::Local,
            r"C:\x".into(),
        );
        assert!(warnings(&mine, None, &known).is_empty());
        assert_eq!(warnings(&mine, Some(r"C:\x\a.log"), &known).len(), 1);

        // O Claude pedindo um arquivo do PC, com cara de segredo, para um servidor estranho.
        let mut asked = App::blank_transfer(
            Endpoint::Local,
            r"C:\Users\a\.ssh\id_ed25519".into(),
            Endpoint::Host("estranho.example".into()),
            "/tmp".into(),
        );
        asked.origin = Origin::Claude {
            host: "prod".into(),
            request: "1-a.req".into(),
        };
        assert_eq!(warnings(&asked, None, &known).len(), 3);
    }
}
