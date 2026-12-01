//! Aba de transferências.
//!
//! À esquerda, a lista de transferências salvas (com o último envio de cada uma) e, no topo,
//! as que esperam você (pedidos dos Claudes e arquivos novos). À direita, a transferência
//! aberta: arquivos, destinos, um navegador de pastas estilo WinSCP para escolher os dois, a
//! prévia, o envio (sempre com confirmação) e o histórico. Uma transferência salva pode ser
//! enviada de novo quantas vezes quiser.

use std::collections::{BTreeSet, HashSet};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Color32, FontId, Layout, Margin, Rect, RichText, Sense, pos2, vec2,
};

use super::{App, JobResult, TabState};
use crate::remote::{self, Finish};
use crate::theme;
use crate::transfer::{
    self, Content, Endpoint, Entry, Kind, Preview, SavedDest, SavedRun, SavedSource, SavedTransfer,
    SavedTransfers,
};
use crate::widgets::{self, Icon};

/// Com terminais abertos num servidor, a fila de pedidos dele é conferida neste intervalo.
const OUTBOX_EVERY: Duration = Duration::from_secs(20);
/// Com a aba de transferências à vista, a conferência é mais frequente.
const OUTBOX_EVERY_VISIBLE: Duration = Duration::from_secs(8);
/// A fila deste PC (o `bdesk` do terminal local) é lida neste intervalo.
const LOCAL_EVERY: Duration = Duration::from_secs(1);
/// Transferência que recebe o `bdesk arquivo` sem `--para`.
const FROM_TERMINAL: &str = "Do terminal";
const ROW: f32 = 22.0;
const LIST_WIDTH: f32 = 280.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Dest {
    pub to: Endpoint,
    pub path: String,
}

impl Dest {
    fn key(&self) -> (Endpoint, String) {
        (self.to.clone(), self.path.trim().to_owned())
    }

    fn label(&self) -> String {
        let path = self.path.trim();
        if path.is_empty() {
            format!("{}:~", self.to.label())
        } else {
            format!("{}:{path}", self.to.label())
        }
    }

    fn saved(&self) -> SavedDest {
        SavedDest {
            to: transfer::endpoint_text(&self.to),
            path: self.path.clone(),
        }
    }

    fn from_saved(d: &SavedDest) -> Self {
        Self {
            to: transfer::endpoint_from(&d.to),
            path: d.path.clone(),
        }
    }
}

pub enum Origin {
    You,
    /// Pedido de um Claude (o arquivo `.req` continua na fila do servidor até você decidir).
    Claude {
        host: String,
        request: String,
    },
}

pub enum Status {
    Sending(Instant),
    Done(Duration),
    Failed(String),
}

/// Origem e destinos de uma prévia: se mudarem, a prévia fica velha.
pub type Key = (Endpoint, String, Vec<(Endpoint, String)>);

pub struct Inspected {
    pub preview: Preview,
    /// Para cada destino, o caminho que já existe lá e seria substituído.
    pub exists: Vec<Option<String>>,
    pub image: Option<egui::ColorImage>,
}

enum Inspect {
    Idle,
    Loading(Key),
    Ready {
        key: Key,
        preview: Box<Preview>,
        exists: Vec<Option<String>>,
        image: Option<egui::TextureHandle>,
    },
    Failed(Key, String),
}

/// Um arquivo (ou pasta) de uma transferência.
struct File {
    id: u64,
    from: Endpoint,
    source: String,
    inspect: Inspect,
}

impl File {
    fn title(&self) -> String {
        let name = transfer::basename(self.source.trim());
        if name.is_empty() {
            self.source.clone()
        } else {
            name.to_owned()
        }
    }

    fn key(&self, dests: &[Dest]) -> Key {
        (
            self.from.clone(),
            self.source.trim().to_owned(),
            dests.iter().map(Dest::key).collect(),
        )
    }

    fn previewed(&self, dests: &[Dest]) -> bool {
        let key = self.key(dests);
        matches!(&self.inspect, Inspect::Ready { key: k, preview, .. }
            if *k == key && preview.kind != Kind::Missing)
    }
}

/// Um envio (um arquivo para um destino) da rodada atual.
struct Send {
    file: u64,
    dest: Dest,
    status: Status,
    job: u64,
}

struct Transfer {
    id: u64,
    name: String,
    files: Vec<File>,
    dests: Vec<Dest>,
    runs: Vec<SavedRun>,
    sends: Vec<Send>,
    started: Option<Instant>,
    origin: Origin,
    note: Option<String>,
    invalid: Option<String>,
    /// Recebeu arquivos (do bdesk ou do Explorer) desde o último envio.
    fresh: bool,
}

impl Transfer {
    fn new(id: u64, name: String) -> Self {
        Self {
            id,
            name,
            files: Vec::new(),
            dests: Vec::new(),
            runs: Vec::new(),
            sends: Vec::new(),
            started: None,
            origin: Origin::You,
            note: None,
            invalid: None,
            fresh: false,
        }
    }

    fn by_claude(&self) -> bool {
        matches!(self.origin, Origin::Claude { .. })
    }

    fn sending(&self) -> bool {
        self.sends
            .iter()
            .any(|s| matches!(s.status, Status::Sending(_)))
    }

    fn waiting(&self) -> bool {
        self.invalid.is_some() || (self.by_claude() && self.runs.is_empty()) || self.fresh
    }

    /// "Este PC → Prod, Staging".
    fn route(&self) -> String {
        let mut from: Vec<&str> = self.files.iter().map(|f| f.from.label()).collect();
        from.dedup();
        let from = if from.is_empty() {
            "sem arquivos".to_owned()
        } else {
            from.join(", ")
        };
        let to: Vec<&str> = self.dests.iter().map(|d| d.to.label()).collect();
        let to = if to.is_empty() {
            "sem destino".to_owned()
        } else {
            to.join(", ")
        };
        format!("{from} → {to}")
    }

    fn ready(&self) -> bool {
        !self.files.is_empty()
            && !self.dests.is_empty()
            && self.invalid.is_none()
            && self.files.iter().all(|f| f.previewed(&self.dests))
    }

    fn saved(&self) -> SavedTransfer {
        SavedTransfer {
            name: self.name.clone(),
            files: self
                .files
                .iter()
                .map(|f| SavedSource {
                    from: transfer::endpoint_text(&f.from),
                    source: f.source.clone(),
                })
                .collect(),
            dests: self.dests.iter().map(Dest::saved).collect(),
            runs: self.runs.clone(),
        }
    }
}

/// Um dos dois painéis do navegador de pastas.
pub struct Pane {
    endpoint: Endpoint,
    path: String,
    path_edit: String,
    entries: Vec<Entry>,
    error: Option<String>,
    loading: bool,
    loaded: bool,
    selected: BTreeSet<String>,
}

impl Pane {
    fn new(endpoint: Endpoint, path: String) -> Self {
        Self {
            path_edit: path.clone(),
            endpoint,
            path,
            entries: Vec::new(),
            error: None,
            loading: false,
            loaded: false,
            selected: BTreeSet::new(),
        }
    }

    fn here(&self) -> Dest {
        Dest {
            to: self.endpoint.clone(),
            path: self.path.clone(),
        }
    }
}

/// Arquivos arrastados de um painel.
#[derive(Clone)]
struct DragFiles {
    pane: usize,
    names: Vec<String>,
}

pub struct Transfers {
    panes: [Pane; 2],
    list: Vec<Transfer>,
    selected: Option<u64>,
    /// Arquivo escolhido (para a prévia).
    file: Option<u64>,
    next_id: u64,
    /// Pedidos já resolvidos, até sumirem da fila do servidor: (host, arquivo).
    handled: HashSet<(String, String)>,
    confirm: bool,
    rename: Option<String>,
    delete_ask: bool,
    browser: bool,
    last_local: Option<Instant>,
}

impl Transfers {
    pub fn load() -> Self {
        let saved = SavedTransfers::load();
        let pane = |i: usize| match saved.panes.get(i) {
            Some(d) => Pane::new(transfer::endpoint_from(&d.to), d.path.clone()),
            None => Pane::new(Endpoint::Local, String::new()),
        };
        let mut t = Self {
            panes: [pane(0), pane(1)],
            list: Vec::new(),
            selected: None,
            file: None,
            next_id: 0,
            handled: HashSet::new(),
            confirm: false,
            rename: None,
            delete_ask: false,
            browser: true,
            last_local: None,
        };
        for p in &mut t.panes {
            if p.endpoint == Endpoint::Local && p.path.is_empty() {
                p.path = transfer::home_local();
                p.path_edit = p.path.clone();
            }
        }
        for s in saved.transfers {
            let id = t.new_id();
            let mut tr = Transfer::new(id, s.name);
            tr.dests = s.dests.iter().map(Dest::from_saved).collect();
            tr.runs = s.runs;
            for f in s.files {
                let fid = t.new_id();
                tr.files.push(File {
                    id: fid,
                    from: transfer::endpoint_from(&f.from),
                    source: f.source,
                    inspect: Inspect::Idle,
                });
            }
            t.list.push(tr);
        }
        t.selected = t.list.first().map(|x| x.id);
        t
    }

    fn new_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    /// Transferências esperando você (pedidos e arquivos novos).
    pub fn pending(&self) -> usize {
        self.list.iter().filter(|t| t.waiting()).count()
    }

    fn save(&self) -> Result<(), String> {
        SavedTransfers {
            panes: self.panes.iter().map(|p| p.here().saved()).collect(),
            transfers: self
                .list
                .iter()
                .filter(|t| !t.by_claude() && t.invalid.is_none())
                .map(Transfer::saved)
                .collect(),
        }
        .save()
        .map_err(|e| e.to_string())
    }

    fn current(&mut self) -> Option<&mut Transfer> {
        let id = self.selected?;
        self.list.iter_mut().find(|t| t.id == id)
    }

    fn by_name(&mut self, name: &str) -> u64 {
        if let Some(t) = self
            .list
            .iter()
            .find(|t| !t.by_claude() && t.name.eq_ignore_ascii_case(name.trim()))
        {
            return t.id;
        }
        let id = self.new_id();
        self.list.push(Transfer::new(id, name.trim().to_owned()));
        id
    }

    fn unique_name(&self, base: &str) -> String {
        let taken = |n: &str| self.list.iter().any(|t| t.name.eq_ignore_ascii_case(n));
        if !taken(base) {
            return base.to_owned();
        }
        (2..)
            .map(|n| format!("{base} ({n})"))
            .find(|n| !taken(n))
            .expect("sempre há um nome livre")
    }

    fn add_file(&mut self, transfer: u64, from: Endpoint, source: String) {
        let fid = self.new_id();
        if let Some(t) = self.list.iter_mut().find(|t| t.id == transfer)
            && !t.files.iter().any(|f| f.from == from && f.source == source)
        {
            t.files.push(File {
                id: fid,
                from,
                source,
                inspect: Inspect::Idle,
            });
            self.file = Some(fid);
        }
    }
}

/// Avisos que aparecem antes de confirmar. `known`: o PC e os servidores dos seus perfis.
fn warnings(t: &Transfer, known: &[Endpoint]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |text: String| {
        if !out.contains(&text) {
            out.push(text);
        }
    };
    for f in &t.files {
        if t.by_claude() && f.from == Endpoint::Local {
            push("O Claude pediu um arquivo do SEU computador para mandar ao servidor.".into());
        }
        if let Some(reason) = transfer::sensitive_reason(&f.source) {
            push(format!("{}: {reason}", f.title()));
        }
        if let Inspect::Ready { exists, .. } = &f.inspect {
            for (dest, exists) in t.dests.iter().zip(exists) {
                if let Some(path) = exists {
                    push(format!(
                        "Em {}, já existe {path}: será substituído.",
                        dest.to.label()
                    ));
                }
            }
        }
    }
    let mut sides: Vec<&Endpoint> = t.files.iter().map(|f| &f.from).collect();
    sides.extend(t.dests.iter().map(|d| &d.to));
    for side in sides {
        if !known.contains(side) {
            push(format!(
                "{} não é um servidor dos seus perfis.",
                side.label()
            ));
        }
    }
    out
}

enum PageAction {
    Select(u64),
    New,
    Duplicate(u64),
    AskDelete,
    Delete(u64),
    CancelDelete,
    StartRename,
    Rename(String),
    CancelRename,
    SelectFile(u64),
    RemoveFile(u64),
    AddDest(Dest),
    RemoveDest(usize),
    Changed,
    AddSelected(usize),
    UseFolder(usize),
    DropBetween { pane: usize, names: Vec<String> },
    Navigate(usize, String),
    SetEndpoint(usize, Endpoint),
    PickEntry(usize, String, bool),
    ToggleBrowser,
    Send,
    ConfirmSend,
    CancelSend,
    Refresh(u64),
    OpenFolder(String),
}

/// Cartão da página: fundo elevado, cantos de 8 px e um rótulo em mono.
fn card<R>(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new()
        .fill(theme::BG_RAISED)
        .stroke(egui::Stroke::new(1.0, theme::BORDER))
        .corner_radius(8.0)
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if !label.is_empty() {
                widgets::section_label(ui, label);
                ui.add_space(6.0);
            }
            add(ui)
        })
        .inner
}

/// Etiqueta arredondada (estado, origem).
fn chip(ui: &mut egui::Ui, text: &str, color: Color32) {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), theme::ui_mono(10.5), color);
    let size = galley.size() + vec2(14.0, 6.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_stroke(
        rect,
        rect.height() / 2.0,
        egui::Stroke::new(1.0, color.gamma_multiply(0.6)),
        egui::StrokeKind::Inside,
    );
    ui.painter()
        .galley(rect.center() - galley.size() / 2.0, galley, color);
}

/// Situação de uma transferência na lista: texto e cor.
fn status_of(t: &Transfer, now: u64) -> (String, Color32) {
    if t.invalid.is_some() {
        return ("pedido inválido".into(), theme::DANGER);
    }
    if t.sending() {
        return ("enviando…".into(), theme::ACCENT);
    }
    if t.by_claude() && t.runs.is_empty() {
        return ("pedido do Claude".into(), theme::ACCENT);
    }
    if t.fresh {
        return ("arquivos novos".into(), theme::ACCENT);
    }
    match t.runs.last() {
        Some(run) if run.failed == 0 => (format!("✓ {}", transfer::ago(run.at, now)), theme::OK),
        Some(run) => (format!("✗ {}", transfer::ago(run.at, now)), theme::DANGER),
        None => ("nunca enviada".into(), theme::TEXT_MUTED),
    }
}

fn send_text(status: &Status) -> (String, Color32) {
    match status {
        Status::Sending(at) => (
            format!("enviando… {} s", at.elapsed().as_secs()),
            theme::ACCENT,
        ),
        Status::Done(took) => (
            format!("enviado em {:.1} s", took.as_secs_f32()).replace('.', ","),
            theme::OK,
        ),
        Status::Failed(e) => (format!("falhou: {e}"), theme::DANGER),
    }
}

impl App {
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

    /// Abre (ou mostra) a aba de transferências.
    pub(super) fn open_transfers(&mut self) {
        let v = match self.views.iter().position(|v| v.transfers) {
            Some(v) => v,
            None => {
                let id = self.new_id();
                self.views.push(super::View {
                    id,
                    root: super::Node::Leaf(0),
                    focus: 0,
                    transfers: true,
                    name: None,
                });
                self.views.len() - 1
            }
        };
        self.active_view = v;
        self.sync_active();
        // Na primeira vez, o painel da direita começa no servidor do perfil selecionado.
        let right = &self.transfers.panes[1];
        if !right.loaded
            && right.endpoint == Endpoint::Local
            && let Some(host) = self.default_host()
        {
            self.transfers.panes[1] = Pane::new(Endpoint::Host(host), String::new());
        }
        for host in self.hosts_with_terminals() {
            self.probe(&host);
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

    fn hosts_with_terminals(&self) -> BTreeSet<String> {
        self.tabs
            .iter()
            .filter(|t| matches!(&t.state, TabState::Live(s) if s.exited.is_none()))
            .filter_map(|t| self.store.get(&t.profile))
            .filter(|p| !p.local)
            .map(|p| p.host.clone())
            .collect()
    }

    fn transfers_visible(&self) -> bool {
        self.views
            .get(self.active_view)
            .is_some_and(|v| v.transfers)
    }

    fn save_transfers(&mut self) {
        if let Err(e) = self.transfers.save() {
            self.notify(
                format!("Não foi possível salvar as transferências: {e}"),
                true,
            );
        }
    }

    // ---- Navegador ----

    /// Abre uma pasta num painel (no PC na hora; no servidor, em segundo plano).
    fn navigate(&mut self, pane: usize, path: String) {
        let p = &mut self.transfers.panes[pane];
        p.loaded = true;
        p.selected.clear();
        match p.endpoint.clone() {
            Endpoint::Local => {
                match transfer::list_local(&path) {
                    Ok((cwd, entries)) => {
                        p.path = cwd;
                        p.entries = entries;
                        p.error = None;
                    }
                    Err(e) => p.error = Some(e),
                }
                p.path_edit = p.path.clone();
                self.save_transfers();
            }
            Endpoint::Host(host) => {
                p.loading = true;
                p.error = None;
                self.spawn_job(move || {
                    let result = remote::list_dir(&host, &path);
                    JobResult::Listed { pane, host, result }
                });
            }
        }
    }

    pub(super) fn listed(
        &mut self,
        pane: usize,
        host: String,
        result: Result<(String, Vec<Entry>), String>,
    ) {
        let p = &mut self.transfers.panes[pane];
        if p.endpoint != Endpoint::Host(host) {
            return;
        }
        p.loading = false;
        match result {
            Ok((cwd, entries)) => {
                p.path = cwd;
                p.path_edit = p.path.clone();
                p.entries = entries;
                p.error = None;
            }
            Err(e) => p.error = Some(e),
        }
        self.save_transfers();
    }

    /// Garante uma transferência aberta (sua) para receber arquivos; cria uma se preciso.
    fn ensure_selected(&mut self) -> u64 {
        if let Some(id) = self.transfers.selected
            && self
                .transfers
                .list
                .iter()
                .any(|t| t.id == id && !t.by_claude())
        {
            return id;
        }
        let name = self.transfers.unique_name("Nova transferência");
        let id = self.transfers.by_name(&name);
        self.transfers.selected = Some(id);
        id
    }

    fn add_pane_files(&mut self, pane: usize, names: Vec<String>) {
        let id = self.ensure_selected();
        let p = &self.transfers.panes[pane];
        let (from, dir) = (p.endpoint.clone(), p.path.clone());
        for name in names {
            let source = transfer::join(&dir, &name, &from);
            self.transfers.add_file(id, from.clone(), source);
        }
        self.transfers.confirm = false;
        self.save_transfers();
    }

    fn add_dest(&mut self, dest: Dest) {
        self.ensure_selected();
        if let Some(t) = self.transfers.current()
            && !t.dests.iter().any(|d| d.key() == dest.key())
        {
            t.dests.push(dest);
        }
        self.transfers.confirm = false;
        self.save_transfers();
    }

    /// Arquivos arrastados do Explorer entram na transferência aberta (ou numa nova).
    pub(super) fn take_dropped_files(&mut self, ctx: &egui::Context) {
        let paths: Vec<String> = ctx
            .input(|i| i.raw.dropped_files.clone())
            .into_iter()
            .map(|f| f.path().display().to_string())
            .filter(|p| !p.is_empty())
            .collect();
        if paths.is_empty() {
            return;
        }
        let id = self.ensure_selected();
        for path in paths {
            self.transfers.add_file(id, Endpoint::Local, path);
        }
        if let Some(t) = self.transfers.current() {
            t.fresh = true;
        }
        self.save_transfers();
        self.open_transfers();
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
            "Solte para pôr na transferência aberta",
            FontId::proportional(18.0),
            theme::TEXT_STRONG,
        );
    }

    // ---- Pedidos (bdesk e Claudes) ----

    /// Confere de tempos em tempos as filas dos servidores com terminal aberto.
    pub(super) fn watch_outboxes(&mut self) {
        let every = if self.transfers_visible() {
            OUTBOX_EVERY_VISIBLE
        } else {
            OUTBOX_EVERY
        };
        for host in self.hosts_with_terminals() {
            let rt = self.host_rt(&host);
            let wait = if rt.probe_error.is_some() {
                every * 3
            } else {
                every
            };
            if !rt.probing && rt.probe_at.is_none_or(|t| t.elapsed() > wait) {
                self.probe(&host);
            }
        }
        if !self.tabs.is_empty() {
            self.ctx.request_repaint_after(every);
        }
    }

    /// Lê a fila deste PC (o `bdesk` do terminal local).
    pub(super) fn poll_local_outbox(&mut self) {
        if self
            .transfers
            .last_local
            .is_some_and(|t| t.elapsed() < LOCAL_EVERY)
        {
            return;
        }
        self.transfers.last_local = Some(Instant::now());
        self.ctx.request_repaint_after(LOCAL_EVERY);
        let requests = transfer::take_local_requests();
        if !requests.is_empty() {
            self.add_requests(&Endpoint::Local, &requests);
        }
    }

    /// Junta os pedidos da fila de um servidor com as transferências.
    pub(super) fn sync_requests(&mut self, host: &str, requests: &[(String, String)]) {
        let listed: HashSet<&str> = requests.iter().map(|(n, _)| n.as_str()).collect();
        self.transfers
            .handled
            .retain(|(h, n)| h != host || listed.contains(n.as_str()));
        // Pedido do Claude que sumiu da fila (ele apagou) e ainda esperava: sai da lista.
        self.transfers.list.retain(|t| match &t.origin {
            Origin::Claude { host: h, request } if h == host => {
                !t.runs.is_empty() || t.sending() || listed.contains(request.as_str())
            }
            _ => true,
        });
        let known = |name: &String| {
            self.transfers.list.iter().any(|t| {
                matches!(&t.origin, Origin::Claude { host: h, request } if h == host && request == name)
            })
        };
        let fresh: Vec<(String, String)> = requests
            .iter()
            .filter(|(name, _)| {
                transfer::safe_request_name(name)
                    && !self
                        .transfers
                        .handled
                        .contains(&(host.to_owned(), name.clone()))
                    && !known(name)
            })
            .cloned()
            .collect();
        if !fresh.is_empty() {
            self.add_requests(&Endpoint::Host(host.to_owned()), &fresh);
        }
    }

    /// Põe pedidos novos nas transferências. Os do `bdesk` entram na transferência com o nome
    /// pedido (e o pedido é marcado como recebido); os do Claude viram uma transferência
    /// própria, esperando a sua aprovação.
    fn add_requests(&mut self, here: &Endpoint, requests: &[(String, String)]) {
        let mut added = 0;
        for (name, text) in requests {
            let remote_host = match here {
                Endpoint::Host(h) => Some(h.clone()),
                Endpoint::Local => None,
            };
            match transfer::parse_request(here, text) {
                Ok(req) if req.by_command || remote_host.is_none() => {
                    let target = req.transfer.clone().unwrap_or_else(|| FROM_TERMINAL.into());
                    let id = self.transfers.by_name(&target);
                    self.transfers.add_file(id, req.from, req.source);
                    if let Some(t) = self.transfers.list.iter_mut().find(|t| t.id == id) {
                        t.fresh = true;
                    }
                    if let Some(host) = remote_host {
                        self.finish_request(host, name.clone(), Finish::Queued);
                    }
                }
                Ok(req) => {
                    let id = self.transfers.new_id();
                    let title = transfer::basename(&req.source).to_owned();
                    let mut t = Transfer::new(id, format!("Pedido do Claude · {title}"));
                    let path = match (&req.to, req.dest.clone()) {
                        (Endpoint::Local, _) => transfer::inbox_dir().display().to_string(),
                        (_, dest) => dest.unwrap_or_default(),
                    };
                    t.dests.push(Dest { to: req.to, path });
                    let fid = self.transfers.new_id();
                    t.files.push(File {
                        id: fid,
                        from: req.from,
                        source: req.source,
                        inspect: Inspect::Idle,
                    });
                    t.note = req.note;
                    t.origin = Origin::Claude {
                        host: remote_host.clone().unwrap_or_default(),
                        request: name.clone(),
                    };
                    self.transfers.list.insert(0, t);
                }
                Err(e) => {
                    let id = self.transfers.new_id();
                    let mut t = Transfer::new(id, format!("Pedido inválido · {name}"));
                    t.invalid = Some(e);
                    t.origin = Origin::Claude {
                        host: remote_host.clone().unwrap_or_default(),
                        request: name.clone(),
                    };
                    self.transfers.list.insert(0, t);
                }
            }
            added += 1;
        }
        self.save_transfers();
        if added > 0 {
            let text = if added == 1 {
                format!("Novo arquivo para transferir, vindo de {}.", here.label())
            } else {
                format!(
                    "{added} arquivos para transferir, vindos de {}.",
                    here.label()
                )
            };
            self.notify(text, false);
            let focused = self.ctx.input(|i| i.viewport().focused).unwrap_or(true);
            if !focused {
                self.ctx
                    .send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
                        egui::UserAttentionType::Informational,
                    ));
            }
        }
    }

    fn finish_request(&mut self, host: String, request: String, how: Finish) {
        self.transfers
            .handled
            .insert((host.clone(), request.clone()));
        self.spawn_job(move || JobResult::RequestFinished {
            result: remote::finish_request(&host, &request, how),
        });
    }

    // ---- Prévia e envio ----

    fn inspect(&mut self, file_id: u64) {
        let Some(t) = self
            .transfers
            .list
            .iter_mut()
            .find(|t| t.files.iter().any(|f| f.id == file_id))
        else {
            return;
        };
        let dests = t.dests.clone();
        let Some(file) = t.files.iter_mut().find(|f| f.id == file_id) else {
            return;
        };
        if file.source.trim().is_empty() {
            return;
        }
        let key = file.key(&dests);
        file.inspect = Inspect::Loading(key.clone());
        let job_key = key.clone();
        self.spawn_job(move || {
            let (from, source, dests) = job_key.clone();
            let image = transfer::is_image_name(&source);
            let preview = match &from {
                Endpoint::Local => transfer::local_preview(&source),
                Endpoint::Host(h) => remote::preview(h, &source, image),
            };
            let result = preview.map(|preview| {
                let name = transfer::basename(&source).to_owned();
                let exists = dests
                    .iter()
                    .map(|(to, dest)| match to {
                        _ if preview.kind == Kind::Missing => None,
                        Endpoint::Local if dest.is_empty() => None,
                        Endpoint::Local => {
                            let target = transfer::local_target(dest, &source);
                            target.exists().then(|| target.display().to_string())
                        }
                        Endpoint::Host(h) => remote::target_exists(h, dest, &name).unwrap_or(None),
                    })
                    .collect();
                let image = (preview.kind == Kind::File
                    && preview.size <= transfer::IMAGE_PREVIEW
                    && transfer::classify(&preview.head) == Content::Image)
                    .then(|| decode_image(&preview.head))
                    .flatten();
                Inspected {
                    preview,
                    exists,
                    image,
                }
            });
            JobResult::Inspected {
                id: file_id,
                key: job_key,
                result,
            }
        });
    }

    pub(super) fn inspected(&mut self, id: u64, key: Key, result: Result<Inspected, String>) {
        let ctx = self.ctx.clone();
        let Some(t) = self
            .transfers
            .list
            .iter_mut()
            .find(|t| t.files.iter().any(|f| f.id == id))
        else {
            return;
        };
        let dests = t.dests.clone();
        let Some(file) = t.files.iter_mut().find(|f| f.id == id) else {
            return;
        };
        if file.key(&dests) != key {
            return;
        }
        file.inspect = match result {
            Ok(found) => Inspect::Ready {
                image: found.image.map(|img| {
                    ctx.load_texture(format!("previa-{id}"), img, egui::TextureOptions::LINEAR)
                }),
                key,
                preview: Box::new(found.preview),
                exists: found.exists,
            },
            Err(e) => Inspect::Failed(key, e),
        };
    }

    /// Prévias que faltam (ou ficaram velhas) na transferência aberta.
    fn inspect_stale(&mut self) {
        let Some(t) = self.transfers.current() else {
            return;
        };
        if t.sending() || t.invalid.is_some() {
            return;
        }
        let dests = t.dests.clone();
        let stale: Vec<u64> = t
            .files
            .iter()
            .filter(|f| {
                let key = f.key(&dests);
                match &f.inspect {
                    Inspect::Idle => true,
                    Inspect::Loading(k) | Inspect::Failed(k, _) | Inspect::Ready { key: k, .. } => {
                        *k != key
                    }
                }
            })
            .map(|f| f.id)
            .collect();
        for id in stale {
            self.inspect(id);
        }
    }

    /// Envia todos os arquivos da transferência aberta para todos os destinos.
    fn start_sends(&mut self) {
        let mut next = self.transfers.next_id;
        let mut jobs = Vec::new();
        let Some(t) = self.transfers.current() else {
            return;
        };
        t.sends.clear();
        t.started = Some(Instant::now());
        for file in &t.files {
            for dest in &t.dests {
                next += 1;
                let status =
                    match transfer::scp_args(&file.from, &file.source, &dest.to, &dest.path) {
                        Ok(args) => {
                            if dest.to == Endpoint::Local {
                                let _ = std::fs::create_dir_all(dest.path.trim());
                            }
                            jobs.push((next, args));
                            Status::Sending(Instant::now())
                        }
                        Err(e) => Status::Failed(e),
                    };
                t.sends.push(Send {
                    file: file.id,
                    dest: dest.clone(),
                    status,
                    job: next,
                });
            }
        }
        let id = t.id;
        self.transfers.next_id = next;
        let none_running = jobs.is_empty();
        for (job, args) in jobs {
            self.spawn_job(move || {
                let start = Instant::now();
                let result = remote::scp(&args).map(|()| start.elapsed());
                JobResult::Transferred { id: job, result }
            });
        }
        if none_running {
            self.finish_run(id);
        }
    }

    pub(super) fn transferred(&mut self, job: u64, result: Result<Duration, String>) {
        let Some(t) = self
            .transfers
            .list
            .iter_mut()
            .find(|t| t.sends.iter().any(|s| s.job == job))
        else {
            return;
        };
        if let Some(send) = t.sends.iter_mut().find(|s| s.job == job) {
            send.status = match &result {
                Ok(took) => Status::Done(*took),
                Err(e) => Status::Failed(e.clone()),
            };
        }
        let (id, done) = (t.id, !t.sending());
        if done {
            self.finish_run(id);
        }
    }

    /// Fecha a rodada de envios: grava no histórico e avisa.
    fn finish_run(&mut self, id: u64) {
        let Some(t) = self.transfers.list.iter_mut().find(|t| t.id == id) else {
            return;
        };
        let ok = t
            .sends
            .iter()
            .filter(|s| matches!(s.status, Status::Done(_)))
            .count();
        let failed = t.sends.len() - ok;
        let seconds = t.started.map_or(0.0, |s| s.elapsed().as_secs_f32());
        t.runs.push(SavedRun {
            at: transfer::now_secs(),
            ok,
            failed,
            seconds,
        });
        t.fresh = false;
        let name = t.name.clone();
        let claude = match &t.origin {
            Origin::Claude { host, request } if failed == 0 => {
                Some((host.clone(), request.clone()))
            }
            _ => None,
        };
        if let Some((host, request)) = claude {
            self.finish_request(host, request, Finish::Sent);
        }
        if failed == 0 {
            self.notify(format!("\"{name}\" enviada."), false);
        } else {
            self.notify(
                format!("\"{name}\": {failed} de {} envio(s) falharam.", ok + failed),
                true,
            );
        }
        self.save_transfers();
        for pane in 0..2 {
            if self.transfers.panes[pane].loaded {
                let path = self.transfers.panes[pane].path.clone();
                self.navigate(pane, path);
            }
        }
    }

    fn delete_transfer(&mut self, id: u64) {
        let Some(pos) = self.transfers.list.iter().position(|t| t.id == id) else {
            return;
        };
        let t = self.transfers.list.remove(pos);
        if let Origin::Claude { host, request } = t.origin
            && t.runs.is_empty()
        {
            self.finish_request(host, request, Finish::Rejected);
            self.notify("Pedido recusado. O Claude fica sabendo.", false);
        }
        self.transfers.selected = self.transfers.list.first().map(|t| t.id);
        self.transfers.delete_ask = false;
        self.transfers.file = None;
        self.save_transfers();
    }

    fn apply_page(&mut self, action: PageAction) {
        let tr = &mut self.transfers;
        match action {
            PageAction::Select(id) => {
                tr.selected = Some(id);
                tr.file = None;
                tr.confirm = false;
                tr.rename = None;
                tr.delete_ask = false;
            }
            PageAction::New => {
                let name = tr.unique_name("Nova transferência");
                let id = tr.by_name(&name);
                tr.selected = Some(id);
                tr.rename = Some(name);
                tr.browser = true;
                tr.file = None;
                tr.confirm = false;
                self.save_transfers();
            }
            PageAction::Duplicate(id) => {
                let Some(src) = tr.list.iter().find(|t| t.id == id) else {
                    return;
                };
                let name = tr.unique_name(&format!("{} (cópia)", src.name));
                let files: Vec<(Endpoint, String)> = src
                    .files
                    .iter()
                    .map(|f| (f.from.clone(), f.source.clone()))
                    .collect();
                let dests = src.dests.clone();
                let new = tr.by_name(&name);
                for (from, source) in files {
                    tr.add_file(new, from, source);
                }
                if let Some(t) = tr.list.iter_mut().find(|t| t.id == new) {
                    t.dests = dests;
                }
                tr.selected = Some(new);
                self.save_transfers();
            }
            PageAction::AskDelete => tr.delete_ask = true,
            PageAction::CancelDelete => tr.delete_ask = false,
            PageAction::Delete(id) => self.delete_transfer(id),
            PageAction::StartRename => {
                tr.rename = tr.current().map(|t| t.name.clone());
            }
            PageAction::Rename(name) => {
                let name = name.trim().to_owned();
                let id = tr.selected;
                let clash = tr
                    .list
                    .iter()
                    .any(|t| Some(t.id) != id && t.name.eq_ignore_ascii_case(&name));
                if name.is_empty() || clash {
                    self.notify("Use um nome que ainda não existe.", true);
                    return;
                }
                if let Some(t) = tr.current() {
                    t.name = name;
                }
                tr.rename = None;
                self.save_transfers();
            }
            PageAction::CancelRename => tr.rename = None,
            PageAction::SelectFile(id) => tr.file = Some(id),
            PageAction::RemoveFile(id) => {
                if let Some(t) = tr.current() {
                    t.files.retain(|f| f.id != id);
                }
                tr.confirm = false;
                self.save_transfers();
            }
            PageAction::AddDest(dest) => self.add_dest(dest),
            PageAction::RemoveDest(i) => {
                if let Some(t) = tr.current()
                    && i < t.dests.len()
                {
                    t.dests.remove(i);
                }
                tr.confirm = false;
                self.save_transfers();
            }
            PageAction::Changed => {
                tr.confirm = false;
                self.save_transfers();
            }
            PageAction::AddSelected(pane) => {
                let names: Vec<String> = tr.panes[pane].selected.iter().cloned().collect();
                self.add_pane_files(pane, names);
            }
            PageAction::UseFolder(pane) => {
                let dest = tr.panes[pane].here();
                self.add_dest(dest);
            }
            PageAction::DropBetween { pane, names } => {
                let dest = tr.panes[1 - pane].here();
                self.add_pane_files(pane, names);
                self.add_dest(dest);
            }
            PageAction::Navigate(pane, path) => self.navigate(pane, path),
            PageAction::SetEndpoint(pane, endpoint) => {
                let path = match endpoint {
                    Endpoint::Local => transfer::home_local(),
                    Endpoint::Host(_) => String::new(),
                };
                tr.panes[pane] = Pane::new(endpoint, path.clone());
                self.navigate(pane, path);
            }
            PageAction::PickEntry(pane, name, add) => {
                let sel = &mut tr.panes[pane].selected;
                if !add {
                    sel.clear();
                    sel.insert(name);
                } else if !sel.remove(&name) {
                    sel.insert(name);
                }
            }
            PageAction::ToggleBrowser => tr.browser = !tr.browser,
            PageAction::Send => tr.confirm = true,
            PageAction::CancelSend => tr.confirm = false,
            PageAction::ConfirmSend => {
                tr.confirm = false;
                self.start_sends();
            }
            PageAction::Refresh(id) => self.inspect(id),
            PageAction::OpenFolder(dir) => {
                if let Err(e) = std::process::Command::new("explorer").arg(&dir).spawn() {
                    self.notify(format!("Não foi possível abrir {dir}: {e}"), true);
                }
            }
        }
    }

    // ---- Tela ----

    /// A aba de transferências: a lista à esquerda, a transferência aberta à direita.
    pub(super) fn transfers_page(&mut self, ui: &mut egui::Ui) {
        if self.transfers.browser {
            for pane in 0..2 {
                let p = &self.transfers.panes[pane];
                if !p.loaded && !p.loading {
                    let path = p.path.clone();
                    self.navigate(pane, path);
                }
            }
        }
        self.inspect_stale();
        let endpoints = self.endpoints();
        let mut actions = Vec::new();

        let area = ui.available_rect_before_wrap();
        let list = Rect::from_min_size(
            area.min,
            vec2(LIST_WIDTH.min(area.width() * 0.4), area.height()),
        );
        let main = Rect::from_min_max(pos2(list.max.x, area.min.y), area.max);

        ui.painter().rect_filled(list, 0.0, theme::BG_PANEL);
        ui.painter().vline(
            list.max.x,
            list.y_range(),
            egui::Stroke::new(1.0, theme::BORDER),
        );
        ui.scope_builder(egui::UiBuilder::new().max_rect(list.shrink(12.0)), |ui| {
            self.transfer_list(ui, &mut actions);
        });
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(main.shrink2(vec2(20.0, 16.0))),
            |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("transferencia")
                    .auto_shrink([false, false])
                    .show(ui, |ui| self.transfer_view(ui, &endpoints, &mut actions));
            },
        );
        ui.advance_cursor_after_rect(area);
        for action in actions {
            self.apply_page(action);
        }
    }

    fn transfer_list(&self, ui: &mut egui::Ui, actions: &mut Vec<PageAction>) {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Transferências")
                    .heading()
                    .color(theme::TEXT_STRONG),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add(widgets::primary_button("+ Nova")).clicked() {
                    actions.push(PageAction::New);
                }
            });
        });
        ui.add_space(10.0);
        let now = transfer::now_secs();
        egui::ScrollArea::vertical()
            .id_salt("lista-transferencias")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let waiting: Vec<&Transfer> =
                    self.transfers.list.iter().filter(|t| t.waiting()).collect();
                let saved: Vec<&Transfer> = self
                    .transfers
                    .list
                    .iter()
                    .filter(|t| !t.waiting())
                    .collect();
                ui.spacing_mut().item_spacing.y = 2.0;
                if !waiting.is_empty() {
                    widgets::section_label(ui, "esperando você");
                    ui.add_space(4.0);
                    for t in waiting {
                        self.transfer_row(ui, t, now, actions);
                    }
                    ui.add_space(14.0);
                }
                widgets::section_label(ui, "salvas");
                ui.add_space(4.0);
                if saved.is_empty() {
                    ui.label(
                        widgets::muted(
                            "Nenhuma ainda. Crie uma em + Nova: dê um nome, escolha os arquivos \
                             e para onde vão. Ela fica salva para enviar de novo quando quiser.",
                        )
                        .small(),
                    );
                }
                for t in saved {
                    self.transfer_row(ui, t, now, actions);
                }
            });
    }

    fn transfer_row(
        &self,
        ui: &mut egui::Ui,
        t: &Transfer,
        now: u64,
        actions: &mut Vec<PageAction>,
    ) {
        let selected = self.transfers.selected == Some(t.id);
        let (rect, response) = widgets::list_row(ui, selected, 52.0);
        widgets::row_text(
            ui,
            Rect::from_min_max(rect.min, pos2(rect.max.x, rect.min.y + 28.0)),
            rect.min.x + 12.0,
            &t.name,
            if selected {
                theme::TEXT_STRONG
            } else {
                theme::TEXT
            },
            FontId::proportional(13.5),
            rect.width() - 24.0,
        );
        let (status, color) = status_of(t, now);
        let status_w = ui
            .painter()
            .layout_no_wrap(status.clone(), theme::ui_mono(10.5), color)
            .size()
            .x;
        widgets::row_text(
            ui,
            Rect::from_min_max(pos2(rect.min.x, rect.min.y + 24.0), rect.max),
            rect.min.x + 12.0,
            &t.route(),
            theme::TEXT_MUTED,
            theme::ui_mono(10.5),
            rect.width() - 34.0 - status_w,
        );
        ui.painter().text(
            pos2(rect.max.x - 10.0, rect.min.y + 38.0),
            egui::Align2::RIGHT_CENTER,
            status,
            theme::ui_mono(10.5),
            color,
        );
        if response.clicked() {
            actions.push(PageAction::Select(t.id));
        }
        response.context_menu(|ui| {
            if ui.button("Abrir").clicked() {
                actions.push(PageAction::Select(t.id));
            }
            if !t.by_claude() {
                if ui.button("Renomear").clicked() {
                    actions.push(PageAction::Select(t.id));
                    actions.push(PageAction::StartRename);
                }
                if ui.button("Duplicar").clicked() {
                    actions.push(PageAction::Duplicate(t.id));
                }
            }
            let label = if t.by_claude() && t.runs.is_empty() {
                "Recusar pedido"
            } else {
                "Excluir…"
            };
            if ui
                .button(RichText::new(label).color(theme::DANGER))
                .clicked()
            {
                actions.push(PageAction::Select(t.id));
                actions.push(PageAction::AskDelete);
            }
        });
    }

    fn transfer_view(
        &mut self,
        ui: &mut egui::Ui,
        endpoints: &[Endpoint],
        actions: &mut Vec<PageAction>,
    ) {
        let Some(id) = self.transfers.selected else {
            ui.add_space(ui.available_height() * 0.25);
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new("Nenhuma transferência aberta")
                        .heading()
                        .color(theme::TEXT_STRONG),
                );
                ui.label(widgets::muted(
                    "Uma transferência junta arquivos e destinos com um nome, para enviar agora \
                     e de novo depois.",
                ));
                ui.add_space(10.0);
                if ui
                    .add(widgets::primary_button("Criar transferência"))
                    .clicked()
                {
                    actions.push(PageAction::New);
                }
            });
            return;
        };
        let rename = self.transfers.rename.clone();
        let delete_ask = self.transfers.delete_ask;
        let confirm = self.transfers.confirm;
        let browser = self.transfers.browser;
        let selected_file = self.transfers.file;
        let panes: Vec<Dest> = self.transfers.panes.iter().map(Pane::here).collect();
        let now = transfer::now_secs();
        let Some(pos) = self.transfers.list.iter().position(|t| t.id == id) else {
            return;
        };

        {
            let t = &mut self.transfers.list[pos];
            let renaming = transfer_header(ui, t, rename, delete_ask, now, actions);
            if confirm {
                ui.add_space(12.0);
                confirm_card(ui, t, endpoints, actions);
            }
            ui.add_space(14.0);
            let locked = t.sending() || t.by_claude();
            ui.columns(2, |cols| {
                files_card(&mut cols[0], t, selected_file, locked, actions);
                dests_card(&mut cols[1], t, id, &panes, endpoints, locked, actions);
            });
            if let Some(fid) = selected_file
                && let Some(f) = t.files.iter().find(|f| f.id == fid)
            {
                ui.add_space(12.0);
                preview_block(ui, f, actions);
            }
            if !t.runs.is_empty() {
                ui.add_space(12.0);
                history_card(ui, t, now);
            }
            if renaming.is_some() {
                self.transfers.rename = renaming;
            }
        }

        // Navegador.
        if self.transfers.list[pos].by_claude() {
            return;
        }
        ui.add_space(16.0);
        ui.horizontal(|ui| {
            widgets::section_label(ui, "navegador");
            let label = if browser { "esconder" } else { "mostrar" };
            if ui.link(RichText::new(label).small()).clicked() {
                actions.push(PageAction::ToggleBrowser);
            }
        });
        if browser {
            ui.label(
                widgets::muted(
                    "Escolha arquivos de um lado e a pasta de destino do outro. Arrastar de um \
                     painel para o outro faz as duas coisas de uma vez.",
                )
                .small(),
            );
            ui.add_space(6.0);
            let width = ui.available_width();
            let height = 340.0;
            let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
            let gap = 12.0;
            let pane_w = (width - gap) / 2.0;
            let left = Rect::from_min_size(rect.min, vec2(pane_w, height));
            let right =
                Rect::from_min_size(pos2(left.max.x + gap, rect.min.y), vec2(pane_w, height));
            for (pane, r) in [(0, left), (1, right)] {
                ui.scope_builder(egui::UiBuilder::new().max_rect(r), |ui| {
                    self.folder_pane(ui, pane, r, endpoints, actions);
                });
            }
        }
    }
}

/// Cabeçalho da transferência aberta. Devolve o texto do nome, se estiver sendo editado.
fn transfer_header(
    ui: &mut egui::Ui,
    t: &Transfer,
    rename: Option<String>,
    delete_ask: bool,
    now: u64,
    actions: &mut Vec<PageAction>,
) -> Option<String> {
    let mut editing = None;
    ui.horizontal(|ui| {
        match rename {
            Some(mut text) => {
                let edit = ui.add(
                    egui::TextEdit::singleline(&mut text)
                        .font(egui::TextStyle::Heading)
                        .desired_width(340.0),
                );
                edit.request_focus();
                if edit.lost_focus() {
                    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        actions.push(PageAction::CancelRename);
                    } else {
                        actions.push(PageAction::Rename(text.clone()));
                    }
                }
                editing = Some(text);
            }
            None => {
                let title = ui.add(
                    egui::Label::new(
                        RichText::new(&t.name)
                            .size(20.0)
                            .family(egui::FontFamily::Name(crate::fonts::HEADING.into()))
                            .color(theme::TEXT_STRONG),
                    )
                    .sense(Sense::click()),
                );
                if !t.by_claude()
                    && title
                        .on_hover_text("Dois cliques para renomear")
                        .double_clicked()
                {
                    actions.push(PageAction::StartRename);
                }
            }
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let label = if t.by_claude() && t.runs.is_empty() {
                "Recusar"
            } else {
                "Excluir"
            };
            if ui
                .button(RichText::new(label).color(theme::DANGER))
                .clicked()
            {
                actions.push(PageAction::AskDelete);
            }
            if !t.by_claude() && ui.button("Duplicar").clicked() {
                actions.push(PageAction::Duplicate(t.id));
            }
            let send_label = if t.runs.is_empty() {
                "Enviar"
            } else {
                "Enviar de novo"
            };
            let response = ui.add_enabled(
                t.ready() && !t.sending(),
                widgets::primary_button(send_label),
            );
            let response = if t.files.is_empty() || t.dests.is_empty() {
                response.on_disabled_hover_text("Escolha ao menos um arquivo e um destino.")
            } else if t.sending() {
                response.on_disabled_hover_text("Enviando agora…")
            } else {
                response.on_disabled_hover_text(
                    "Espere as prévias: só dá para enviar depois de ver o que vai.",
                )
            };
            if response.clicked() {
                actions.push(PageAction::Send);
            }
        });
    });
    ui.add_space(2.0);
    ui.horizontal(|ui| {
        let (status, color) = status_of(t, now);
        chip(ui, &status, color);
        if let Origin::Claude { host, .. } = &t.origin {
            chip(ui, &format!("pedido do Claude em {host}"), theme::TEXT);
        }
        ui.label(widgets::muted(t.route()).small());
    });
    if let Some(note) = &t.note {
        ui.add_space(6.0);
        ui.label(RichText::new(format!("“{note}”")).color(theme::TEXT));
    }
    if let Some(error) = &t.invalid {
        ui.add_space(6.0);
        ui.label(
            RichText::new(format!("Não deu para entender o pedido: {error}")).color(theme::DANGER),
        );
    }
    if delete_ask {
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let text = if t.by_claude() && t.runs.is_empty() {
                "Recusar o pedido? O Claude fica sabendo."
            } else {
                "Excluir esta transferência e o histórico dela?"
            };
            ui.label(RichText::new(text).color(theme::DANGER));
            if ui.add(widgets::danger_button("Sim")).clicked() {
                actions.push(PageAction::Delete(t.id));
            }
            if ui.button("Não").clicked() {
                actions.push(PageAction::CancelDelete);
            }
        });
    }
    editing
}

impl App {
    fn folder_pane(
        &mut self,
        ui: &mut egui::Ui,
        pane: usize,
        rect: Rect,
        endpoints: &[Endpoint],
        actions: &mut Vec<PageAction>,
    ) {
        ui.painter().rect_filled(rect, 8.0, theme::BG_PANEL);
        ui.painter().rect_stroke(
            rect,
            8.0,
            egui::Stroke::new(1.0, theme::BORDER),
            egui::StrokeKind::Inside,
        );
        let inner = rect.shrink(8.0);
        let p = &mut self.transfers.panes[pane];
        ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
            ui.horizontal(|ui| {
                let mut endpoint = p.endpoint.clone();
                if endpoint_combo(ui, ("painel", pane), &mut endpoint, endpoints)
                    && endpoint != p.endpoint
                {
                    actions.push(PageAction::SetEndpoint(pane, endpoint));
                }
                if widgets::icon_button(ui, Icon::ChevronUp, "Pasta de cima").clicked()
                    && let Some(up) = transfer::parent(&p.path, &p.endpoint)
                {
                    actions.push(PageAction::Navigate(pane, up));
                }
                if widgets::icon_button(ui, Icon::Refresh, "Atualizar").clicked() {
                    actions.push(PageAction::Navigate(pane, p.path.clone()));
                }
            });
            let response = ui.add(
                egui::TextEdit::singleline(&mut p.path_edit)
                    .font(egui::TextStyle::Monospace)
                    .hint_text("caminho da pasta (Enter abre)")
                    .desired_width(f32::INFINITY),
            );
            if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                actions.push(PageAction::Navigate(pane, p.path_edit.clone()));
            }
            ui.add_space(4.0);
            let footer_h = 28.0;
            let list_rect = Rect::from_min_max(
                ui.cursor().min,
                pos2(inner.max.x, inner.max.y - footer_h - 4.0),
            );
            let drop = ui.interact(
                list_rect,
                ui.scope_id().with(("soltar", pane)),
                Sense::hover(),
            );
            if drop
                .dnd_hover_payload::<DragFiles>()
                .is_some_and(|d| d.pane != pane)
            {
                ui.painter().rect_stroke(
                    list_rect,
                    6.0,
                    egui::Stroke::new(2.0, theme::ACCENT),
                    egui::StrokeKind::Inside,
                );
            }
            if let Some(d) = drop.dnd_release_payload::<DragFiles>()
                && d.pane != pane
            {
                actions.push(PageAction::DropBetween {
                    pane: d.pane,
                    names: d.names.clone(),
                });
            }
            ui.scope_builder(egui::UiBuilder::new().max_rect(list_rect), |ui| {
                if p.loading {
                    ui.horizontal(|ui| {
                        ui.add(egui::Spinner::new().size(14.0));
                        ui.label(widgets::muted("Abrindo…"));
                    });
                }
                if let Some(e) = &p.error {
                    ui.label(RichText::new(e).color(theme::DANGER));
                }
                egui::ScrollArea::vertical()
                    .id_salt(("lista", pane))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        for entry in &p.entries {
                            folder_row(ui, pane, p, entry, actions);
                        }
                        if p.entries.is_empty() && !p.loading && p.error.is_none() {
                            ui.label(widgets::muted("Pasta vazia."));
                        }
                    });
            });
            let footer = Rect::from_min_max(pos2(inner.min.x, inner.max.y - footer_h), inner.max);
            ui.scope_builder(egui::UiBuilder::new().max_rect(footer), |ui| {
                ui.horizontal(|ui| {
                    let n = p.selected.len();
                    let label = match n {
                        0 => "+ Adicionar selecionados".to_owned(),
                        1 => "+ Adicionar 1 arquivo".to_owned(),
                        n => format!("+ Adicionar {n} arquivos"),
                    };
                    if ui
                        .add_enabled(n > 0, egui::Button::new(label))
                        .on_disabled_hover_text("Clique num arquivo (Ctrl+clique para vários)")
                        .clicked()
                    {
                        actions.push(PageAction::AddSelected(pane));
                    }
                    if ui
                        .button("+ Esta pasta como destino")
                        .on_hover_text(p.here().label())
                        .clicked()
                    {
                        actions.push(PageAction::UseFolder(pane));
                    }
                });
            });
        });
    }
}

/// Uma linha de pasta ou arquivo no navegador.
fn folder_row(
    ui: &mut egui::Ui,
    pane: usize,
    p: &Pane,
    entry: &Entry,
    actions: &mut Vec<PageAction>,
) {
    let selected = p.selected.contains(&entry.name);
    let (row, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click_and_drag());
    let fill = if selected {
        theme::BG_HOVER
    } else if response.hovered() {
        theme::BG_RAISED
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(row, 3.0, fill);
    if selected {
        let bar = Rect::from_center_size(pos2(row.min.x + 1.0, row.center().y), vec2(2.0, 12.0));
        ui.painter().rect_filled(bar, 0.0, theme::ACCENT);
    }
    let icon = if entry.dir { "📁" } else { "📄" };
    ui.painter().text(
        pos2(row.min.x + 8.0, row.center().y),
        egui::Align2::LEFT_CENTER,
        icon,
        FontId::proportional(12.0),
        theme::TEXT_MUTED,
    );
    widgets::row_text(
        ui,
        row,
        row.min.x + 28.0,
        &entry.name,
        if selected {
            theme::TEXT_STRONG
        } else {
            theme::TEXT
        },
        FontId::proportional(13.0),
        row.width() - 28.0 - 80.0,
    );
    if !entry.dir {
        ui.painter().text(
            pos2(row.max.x - 6.0, row.center().y),
            egui::Align2::RIGHT_CENTER,
            transfer::human_size(entry.size),
            theme::ui_mono(10.5),
            theme::TEXT_MUTED,
        );
    }
    let response = response.on_hover_text(entry.modified.clone().unwrap_or_default());
    if response.double_clicked() && entry.dir {
        actions.push(PageAction::Navigate(
            pane,
            transfer::join(&p.path, &entry.name, &p.endpoint),
        ));
    } else if response.clicked() {
        let add = ui.input(|i| i.modifiers.ctrl);
        actions.push(PageAction::PickEntry(pane, entry.name.clone(), add));
    }
    if response.drag_started() {
        let names = if selected {
            p.selected.iter().cloned().collect()
        } else {
            vec![entry.name.clone()]
        };
        response.dnd_set_drag_payload(DragFiles { pane, names });
    }
    if response.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    }
}

fn confirm_card(
    ui: &mut egui::Ui,
    t: &Transfer,
    known: &[Endpoint],
    actions: &mut Vec<PageAction>,
) {
    let alerts = warnings(t, known);
    egui::Frame::new()
        .fill(theme::BG_RAISED)
        .stroke(egui::Stroke::new(1.0, theme::ACCENT.gamma_multiply(0.6)))
        .corner_radius(8.0)
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new("Confirmar o envio")
                    .strong()
                    .color(theme::TEXT_STRONG),
            );
            ui.label(
                widgets::muted(format!(
                    "{} arquivo(s) para {} destino(s):",
                    t.files.len(),
                    t.dests.len()
                ))
                .small(),
            );
            ui.add_space(4.0);
            for f in &t.files {
                for d in &t.dests {
                    ui.label(
                        RichText::new(format!(
                            "{}:{}  →  {}",
                            f.from.label(),
                            f.source.trim(),
                            d.label()
                        ))
                        .monospace()
                        .color(theme::TEXT),
                    );
                }
            }
            for alert in &alerts {
                ui.label(RichText::new(alert).color(theme::WARN));
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let button = if alerts.is_empty() {
                    ui.add(widgets::primary_button("Confirmar envio"))
                } else {
                    ui.add(widgets::danger_button("Confirmar mesmo assim"))
                };
                if button.clicked() {
                    actions.push(PageAction::ConfirmSend);
                }
                if ui.button("Voltar").clicked() {
                    actions.push(PageAction::CancelSend);
                }
            });
        });
}

fn files_card(
    ui: &mut egui::Ui,
    t: &Transfer,
    selected_file: Option<u64>,
    locked: bool,
    actions: &mut Vec<PageAction>,
) {
    card(ui, "de onde · arquivos", |ui| {
        if t.files.is_empty() {
            ui.label(
                widgets::muted(
                    "Nenhum arquivo. Escolha no navegador abaixo, arraste do Explorer ou use \
                     bdesk no terminal.",
                )
                .small(),
            );
        }
        ui.spacing_mut().item_spacing.y = 2.0;
        for f in &t.files {
            let selected = selected_file == Some(f.id);
            let (rect, response) = widgets::list_row(ui, selected, 38.0);
            let states: Vec<&Status> = t
                .sends
                .iter()
                .filter(|s| s.file == f.id)
                .map(|s| &s.status)
                .collect();
            let (color, filled) = if states.iter().any(|s| matches!(s, Status::Failed(_))) {
                (theme::DANGER, true)
            } else if !states.is_empty() && states.iter().all(|s| matches!(s, Status::Done(_))) {
                (theme::OK, true)
            } else if states.iter().any(|s| matches!(s, Status::Sending(_))) {
                (theme::ACCENT, true)
            } else {
                (theme::TEXT_MUTED, false)
            };
            widgets::paint_dot(
                ui.painter(),
                pos2(rect.min.x + 12.0, rect.min.y + 13.0),
                color,
                filled,
            );
            widgets::row_text(
                ui,
                Rect::from_min_max(rect.min, pos2(rect.max.x, rect.min.y + 26.0)),
                rect.min.x + 24.0,
                &f.title(),
                if selected {
                    theme::TEXT_STRONG
                } else {
                    theme::TEXT
                },
                FontId::proportional(13.0),
                rect.width() - 56.0,
            );
            widgets::row_text(
                ui,
                Rect::from_min_max(pos2(rect.min.x, rect.min.y + 18.0), rect.max),
                rect.min.x + 24.0,
                &format!("{}:{}", f.from.label(), f.source.trim()),
                theme::TEXT_MUTED,
                theme::ui_mono(10.0),
                rect.width() - 56.0,
            );
            let mut removed = false;
            if !locked {
                let x = Rect::from_center_size(
                    pos2(rect.max.x - 14.0, rect.center().y),
                    vec2(18.0, 18.0),
                );
                let r = ui.interact(
                    x,
                    ui.scope_id().with(("tirar-arquivo", f.id)),
                    Sense::click(),
                );
                widgets::paint_icon(
                    ui.painter(),
                    x.shrink(5.0),
                    Icon::Close,
                    if r.hovered() {
                        theme::TEXT_STRONG
                    } else {
                        theme::TEXT_MUTED
                    },
                );
                if r.on_hover_text("Tirar este arquivo").clicked() {
                    actions.push(PageAction::RemoveFile(f.id));
                    removed = true;
                }
            }
            if !removed && response.on_hover_text("Ver a prévia").clicked() {
                actions.push(PageAction::SelectFile(f.id));
            }
        }
    });
}

fn dests_card(
    ui: &mut egui::Ui,
    t: &mut Transfer,
    id: u64,
    panes: &[Dest],
    endpoints: &[Endpoint],
    locked: bool,
    actions: &mut Vec<PageAction>,
) {
    card(ui, "para onde · destinos", |ui| {
        if t.dests.is_empty() {
            ui.label(
                widgets::muted(
                    "Nenhum destino. Abra a pasta no navegador abaixo e use \"esta pasta como \
                     destino\", ou use os botões aqui.",
                )
                .small(),
            );
        }
        let mut remove = None;
        let mut changed = false;
        for (d, dest) in t.dests.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.add_enabled_ui(!locked, |ui| {
                    changed |= endpoint_combo(ui, ("destino", id, d), &mut dest.to, endpoints);
                    let width = (ui.available_width() - 30.0).max(80.0);
                    changed |= ui
                        .add(
                            egui::TextEdit::singleline(&mut dest.path)
                                .font(egui::TextStyle::Monospace)
                                .hint_text("pasta (vazio = home)")
                                .desired_width(width),
                        )
                        .changed();
                    if widgets::icon_button(ui, Icon::Close, "Tirar este destino").clicked() {
                        remove = Some(d);
                    }
                });
            });
        }
        if changed {
            actions.push(PageAction::Changed);
        }
        if let Some(d) = remove {
            actions.push(PageAction::RemoveDest(d));
        }
        if !locked {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                for (side, dest) in ["esquerda", "direita"].iter().zip(panes) {
                    if ui
                        .small_button(format!("+ pasta da {side}"))
                        .on_hover_text(dest.label())
                        .clicked()
                    {
                        actions.push(PageAction::AddDest(dest.clone()));
                    }
                }
            });
        }
        if !t.sends.is_empty() {
            ui.add_space(8.0);
            widgets::section_label(ui, "último envio");
            for s in &t.sends {
                let file = t
                    .files
                    .iter()
                    .find(|f| f.id == s.file)
                    .map(File::title)
                    .unwrap_or_default();
                if matches!(s.status, Status::Sending(_)) {
                    ui.ctx().request_repaint_after(Duration::from_millis(500));
                }
                let (text, color) = send_text(&s.status);
                ui.label(
                    RichText::new(format!("{file} → {}: {text}", s.dest.label()))
                        .small()
                        .color(color),
                );
            }
            if let Some(s) = t
                .sends
                .iter()
                .find(|s| s.dest.to == Endpoint::Local && matches!(s.status, Status::Done(_)))
                && ui.small_button("Abrir a pasta de destino").clicked()
            {
                actions.push(PageAction::OpenFolder(s.dest.path.trim().to_owned()));
            }
        }
    });
}

fn history_card(ui: &mut egui::Ui, t: &Transfer, now: u64) {
    card(ui, "histórico", |ui| {
        for run in t.runs.iter().rev().take(20) {
            ui.horizontal(|ui| {
                let (mark, color) = if run.failed == 0 {
                    ("✓", theme::OK)
                } else {
                    ("✗", theme::DANGER)
                };
                ui.label(RichText::new(mark).color(color));
                ui.label(RichText::new(transfer::ago(run.at, now)).color(theme::TEXT));
                let mut text = format!("{} cópia(s) enviada(s)", run.ok);
                if run.failed > 0 {
                    text.push_str(&format!(", {} falharam", run.failed));
                }
                text.push_str(&format!(" · {:.1} s", run.seconds).replace('.', ","));
                ui.label(widgets::muted(text).small());
            });
        }
    });
}

/// Escolha de lugar (Este PC ou um servidor). Devolve `true` se mudou.
fn endpoint_combo(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    value: &mut Endpoint,
    endpoints: &[Endpoint],
) -> bool {
    let mut changed = false;
    egui::ComboBox::from_id_salt(id)
        .selected_text(value.label().to_owned())
        .width(130.0)
        .show_ui(ui, |ui| {
            for e in endpoints {
                changed |= ui.selectable_value(value, e.clone(), e.label()).changed();
            }
        });
    changed
}

/// Cartão da prévia: tipo, tamanho, data e o conteúdo (texto, imagem ou itens da pasta).
fn preview_block(ui: &mut egui::Ui, file: &File, actions: &mut Vec<PageAction>) {
    egui::Frame::new()
        .fill(theme::BG_TERM)
        .stroke(egui::Stroke::new(1.0, theme::BORDER))
        .corner_radius(8.0)
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                widgets::section_label(ui, &format!("prévia · {}", file.title()));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !matches!(file.inspect, Inspect::Loading(_))
                        && widgets::icon_button(ui, Icon::Refresh, "Atualizar a prévia").clicked()
                    {
                        actions.push(PageAction::Refresh(file.id));
                    }
                });
            });
            ui.label(
                RichText::new(format!("{}:{}", file.from.label(), file.source.trim()))
                    .monospace()
                    .color(theme::TEXT_MUTED),
            );
            ui.add_space(4.0);
            match &file.inspect {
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
                Inspect::Ready { preview, image, .. } => {
                    preview_content(ui, preview, image.as_ref())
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
                        .max_height(280.0)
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
                        let max = vec2(ui.available_width().min(640.0), 320.0);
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

/// Botão na barra de menus quando há transferências esperando você.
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

    fn file(id: u64, from: Endpoint, source: &str) -> File {
        File {
            id,
            from,
            source: source.into(),
            inspect: Inspect::Idle,
        }
    }

    #[test]
    fn avisos_antes_de_enviar() {
        let prod = Endpoint::Host("prod".into());
        let known = [Endpoint::Local, prod.clone()];
        let mut mine = Transfer::new(1, "Logs".into());
        mine.files.push(file(2, prod.clone(), "/srv/a.log"));
        mine.dests.push(Dest {
            to: Endpoint::Local,
            path: r"C:\x".into(),
        });
        assert!(warnings(&mine, &known).is_empty());

        // O Claude pedindo um arquivo do PC, com cara de segredo, para um servidor estranho.
        let mut asked = Transfer::new(3, "Pedido".into());
        asked.origin = Origin::Claude {
            host: "prod".into(),
            request: "1-a.req".into(),
        };
        asked
            .files
            .push(file(4, Endpoint::Local, r"C:\Users\a\.ssh\id_ed25519"));
        asked.dests.push(Dest {
            to: Endpoint::Host("estranho.example".into()),
            path: "/tmp".into(),
        });
        assert_eq!(warnings(&asked, &known).len(), 3);
    }

    #[test]
    fn situacao_e_caminho_na_lista() {
        let mut t = Transfer::new(1, "Backup".into());
        assert_eq!(t.route(), "sem arquivos → sem destino");
        t.files.push(file(2, Endpoint::Host("prod".into()), "/a"));
        t.dests.push(Dest {
            to: Endpoint::Local,
            path: String::new(),
        });
        t.dests.push(Dest {
            to: Endpoint::Host("staging".into()),
            path: "/srv".into(),
        });
        assert_eq!(t.route(), "prod → Este PC, staging");
        assert_eq!(status_of(&t, 10_000).0, "nunca enviada");
        t.runs.push(SavedRun {
            at: 10_000 - 7200,
            ok: 2,
            failed: 0,
            seconds: 1.0,
        });
        assert_eq!(status_of(&t, 10_000).0, "✓ há 2 h");
        assert!(!t.waiting());
        t.fresh = true;
        assert!(t.waiting());
    }
}
