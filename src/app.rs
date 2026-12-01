//! Janela principal: painel lateral (perfis, sessões, skills), abas e terminal.

mod dialogs;
mod menu;
mod sidebar;
mod tabs;
mod transfers;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use eframe::egui::{self, Color32};

use crate::config::{Profile, ProfileStore, SavedState, SavedTab, Settings};
use crate::icon::Logo;
use crate::keys::{self, Keymap};
use crate::remote::{self, HostInfo, Probe};
use crate::skills::{self, LocalSkill};
use crate::ssh_config;
use crate::terminal::{Launch, Palette, Session, TerminalStyle};
use crate::theme;

const STATUS_EVERY: Duration = Duration::from_secs(30);
const PROBE_MAX_AGE: Duration = Duration::from_secs(60);
const RESCAN_EVERY: Duration = Duration::from_secs(5);
/// Uma sessão que ficou de pé por mais que isso estava conectada de verdade:
/// se cair com erro de rede, o app tenta reconectar sozinho.
const ALIVE_FOR_RETRY: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, Default)]
pub enum Reach {
    #[default]
    Unknown,
    Up(Duration),
    Down(String),
}

/// O que o app sabe de cada servidor.
#[derive(Default)]
pub struct HostRuntime {
    pub info: Option<HostInfo>,
    pub reach: Reach,
    checking: bool,
    pub probe: Option<Probe>,
    pub probe_error: Option<String>,
    pub probing: bool,
    probe_at: Option<Instant>,
    probe_due: Option<Instant>,
}

/// Skills marcadas no painel para as próximas sessões de um perfil.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SkillChoice {
    /// Skills locais enviadas para a sessão.
    pub local: BTreeSet<String>,
    /// Skills do servidor desligadas na sessão.
    pub blocked: BTreeSet<String>,
}

impl SkillChoice {
    fn from_profile(profile: &Profile) -> Self {
        let claude = profile.claude.clone().unwrap_or_default();
        Self {
            local: claude.skills.into_iter().collect(),
            blocked: claude.block_skills.into_iter().collect(),
        }
    }
}

#[derive(Clone, Debug)]
pub enum SessionChoice {
    /// Próximo nome livre: `<perfil>-1`, `<perfil>-2`...
    Auto,
    /// Nome dado pelo usuário.
    Named(String),
    /// Sessão que já existe no servidor.
    Existing(String),
}

#[derive(Clone, Debug)]
pub struct OpenRequest {
    pub profile: String,
    pub session: SessionChoice,
    /// Aba que recebe a conexão (reconectar ou aba restaurada).
    pub tab: Option<u64>,
    pub confirmed: bool,
}

enum TabState {
    /// Restaurada da última execução, ainda sem conectar.
    Pending,
    Uploading {
        skills: usize,
    },
    Failed(String),
    Live(Box<Session>),
}

struct PendingLaunch {
    profile: Profile,
    blocked: Vec<String>,
}

struct Tab {
    id: u64,
    /// Nome do perfil que a aba abriu.
    profile: String,
    /// Sessão tmux, nos perfis persistentes.
    session: Option<String>,
    title: String,
    color: Color32,
    state: TabState,
    pending: Option<PendingLaunch>,
    exit_seen: bool,
    /// O programa pediu atenção enquanto a aba não estava à vista.
    attention: bool,
    retry_at: Option<Instant>,
    retries: u32,
}

impl Tab {
    fn new(
        id: u64,
        profile: String,
        session: Option<String>,
        title: String,
        color: Color32,
    ) -> Self {
        Self {
            id,
            profile,
            session,
            title,
            color,
            state: TabState::Pending,
            pending: None,
            exit_seen: false,
            attention: false,
            retry_at: None,
            retries: 0,
        }
    }

    /// A conexão está de pé (o programa não terminou).
    fn is_running(&self) -> bool {
        matches!(&self.state, TabState::Live(s) if s.exited.is_none())
    }

    fn live_mut(&mut self) -> Option<&mut Session> {
        match &mut self.state {
            TabState::Live(s) => Some(s),
            _ => None,
        }
    }
}

enum JobResult {
    Status {
        host: String,
        info: Option<HostInfo>,
        reach: Reach,
    },
    Probe {
        host: String,
        result: Result<Probe, String>,
    },
    Uploaded {
        tab: u64,
        result: Result<String, String>,
    },
    Killed {
        host: String,
        session: String,
        result: Result<(), String>,
    },
    Inspected {
        id: u64,
        key: transfers::Key,
        result: Result<transfers::Inspected, String>,
    },
    Transferred {
        id: u64,
        result: Result<Duration, String>,
    },
    RequestFinished {
        result: Result<(), String>,
    },
}

enum Dialog {
    ConfirmOpen {
        request: OpenRequest,
        reason: String,
    },
    ConfirmKill {
        host: String,
        session: String,
    },
}

struct Notice {
    text: String,
    error: bool,
    at: Instant,
}

pub struct App {
    ctx: egui::Context,
    logo: Logo,
    store: ProfileStore,
    ssh_hosts: Vec<String>,
    local_skills: Vec<LocalSkill>,
    selected: Option<String>,
    keymap: Keymap,
    show_sidebar: bool,
    /// Mostra no painel os perfis marcados como ocultos.
    show_hidden: bool,
    /// Grupos recolhidos no painel.
    collapsed: BTreeSet<String>,
    profile_filter: String,
    transfers: transfers::Transfers,
    tabs: Vec<Tab>,
    active: usize,
    next_id: u64,
    palette: Palette,
    style: TerminalStyle,
    hosts: HashMap<String, HostRuntime>,
    choices: HashMap<String, SkillChoice>,
    new_session: String,
    dialog: Option<Dialog>,
    editor: Option<dialogs::Editor>,
    importer: Option<dialogs::Importer>,
    prompt: Option<dialogs::Prompt>,
    help: Option<dialogs::Help>,
    notice: Option<Notice>,
    tx: Sender<JobResult>,
    rx: Receiver<JobResult>,
    saved: SavedState,
    next_status: Instant,
    next_rescan: Instant,
    first_frame: bool,
    window_title: String,
}

fn unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Nome curto da sessão, sem o prefixo do perfil.
pub fn session_label<'a>(profile: &str, session: &'a str) -> &'a str {
    let prefix = format!("{}-", remote::slug(profile));
    session.strip_prefix(&prefix).unwrap_or(session)
}

fn tab_title(profile: &Profile, session: Option<&str>) -> String {
    match session {
        Some(s) => format!("{} · {}", profile.name, session_label(&profile.name, s)),
        None => profile.name.clone(),
    }
}

/// Pasta inicial de um perfil local: a do perfil ou a pasta do usuário.
fn local_cwd(profile: &Profile) -> Result<Option<PathBuf>, String> {
    match profile
        .cwd
        .as_deref()
        .map(str::trim)
        .filter(|c| !c.is_empty())
    {
        None => Ok(std::env::var_os("USERPROFILE").map(PathBuf::from)),
        Some(cwd) => {
            let path = match cwd.strip_prefix('~') {
                Some(rest) => std::env::var_os("USERPROFILE")
                    .map(PathBuf::from)
                    .unwrap_or_default()
                    .join(rest.trim_start_matches(['/', '\\'])),
                None => PathBuf::from(cwd),
            };
            if path.is_dir() {
                Ok(Some(path))
            } else {
                Err(format!("A pasta {cwd} não existe neste computador."))
            }
        }
    }
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let ctx = cc.egui_ctx.clone();
        crate::fonts::install(&ctx);
        theme::apply(&ctx);

        let ssh_hosts = ssh_config::hosts();
        let store = ProfileStore::load(&ssh_hosts);
        let saved = SavedState::load();
        let (settings, settings_error) = Settings::load();
        let (keymap, key_warnings) = Keymap::from_settings(&settings);
        let (tx, rx) = mpsc::channel();
        let mut app = Self {
            logo: Logo::new(&ctx),
            ctx,
            store,
            ssh_hosts,
            local_skills: skills::local_skills(),
            selected: None,
            keymap,
            show_sidebar: !saved.hide_sidebar,
            show_hidden: saved.show_hidden,
            collapsed: saved.collapsed.iter().cloned().collect(),
            profile_filter: String::new(),
            transfers: transfers::Transfers::new(saved.show_transfers),
            tabs: Vec::new(),
            active: 0,
            next_id: 1,
            palette: Palette::default(),
            style: TerminalStyle::default(),
            hosts: HashMap::new(),
            choices: HashMap::new(),
            new_session: String::new(),
            dialog: None,
            editor: None,
            importer: None,
            prompt: None,
            help: None,
            notice: None,
            tx,
            rx,
            saved: SavedState::default(),
            next_status: Instant::now(),
            next_rescan: Instant::now() + RESCAN_EVERY,
            first_frame: true,
            window_title: String::new(),
        };
        if let Some(size) = saved.font_size {
            app.style.font_size = size.clamp(9.0, 28.0);
        }
        app.selected = saved
            .selected
            .clone()
            .filter(|n| app.store.get(n).is_some())
            .or_else(|| app.first_profile());
        for tab in &saved.tabs {
            app.restore_tab(tab);
        }
        app.active = saved.active.min(app.tabs.len().saturating_sub(1));
        app.saved = saved;
        if let Some(problem) = settings_error.or_else(|| key_warnings.into_iter().next()) {
            app.notify(problem, true);
        }
        #[cfg(debug_assertions)]
        app.demo();
        app
    }

    /// Primeiro perfil do painel: o local, se houver.
    fn first_profile(&self) -> Option<String> {
        let profiles = &self.store.profiles;
        profiles
            .iter()
            .find(|p| p.local)
            .or(profiles.first())
            .map(|p| p.name.clone())
    }

    /// Algum diálogo aberto: atalhos e terminal ficam parados.
    fn modal_open(&self) -> bool {
        self.dialog.is_some()
            || self.editor.is_some()
            || self.importer.is_some()
            || self.prompt.is_some()
            || self.help.is_some()
    }

    /// Grava os atalhos no `settings.toml`.
    fn save_keymap(&mut self) {
        let settings = Settings {
            keys: self.keymap.to_settings(),
        };
        if let Err(e) = settings.save() {
            self.notify(format!("Não foi possível salvar os atalhos: {e}"), true);
        }
    }

    /// Só na build de desenvolvimento: `BATTOMIC_DESK_DEMO` abre uma tela na inicialização,
    /// para conferir o visual sem clicar (editor, confirmar, busca, vazio).
    #[cfg(debug_assertions)]
    fn demo(&mut self) {
        let selected = self
            .selected
            .as_deref()
            .and_then(|n| self.store.get(n))
            .cloned();
        match std::env::var("BATTOMIC_DESK_DEMO").as_deref() {
            Ok("editor") => {
                self.editor = Some(match selected {
                    Some(p) => dialogs::Editor::new(p),
                    None => dialogs::Editor::blank(false, None),
                })
            }
            Ok("confirmar") => {
                if let Some(p) = selected {
                    self.dialog = Some(Dialog::ConfirmOpen {
                        request: OpenRequest {
                            profile: p.name,
                            session: SessionChoice::Auto,
                            tab: None,
                            confirmed: false,
                        },
                        reason: "Este perfil está marcado para pedir confirmação antes de abrir."
                            .into(),
                    });
                }
            }
            Ok("busca") => {
                self.tabs.clear();
                if let Some(local) = self.store.profiles.iter().find(|p| p.local).cloned() {
                    self.open_now(&local, &SessionChoice::Auto, None);
                }
                if let Some(s) = self.tabs.last_mut().and_then(Tab::live_mut) {
                    s.view.search.query = "PS".into();
                    s.view.search.show();
                    let term = s.term.clone();
                    s.view.search.update_query(&mut term.lock());
                }
            }
            Ok("vazio") => self.tabs.clear(),
            Ok("ajuda") => self.help = Some(dialogs::Help::new(dialogs::HelpPage::Shortcuts)),
            Ok("importar") => self.importer = Some(dialogs::Importer::new(None)),
            _ => {}
        }
    }

    fn new_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    fn notify(&mut self, text: impl Into<String>, error: bool) {
        self.notice = Some(Notice {
            text: text.into(),
            error,
            at: Instant::now(),
        });
    }

    fn spawn_job(&self, job: impl FnOnce() -> JobResult + Send + 'static) {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(job());
            ctx.request_repaint();
        });
    }

    fn host_rt(&mut self, host: &str) -> &mut HostRuntime {
        self.hosts.entry(host.to_owned()).or_default()
    }

    fn choice(&mut self, profile: &Profile) -> &mut SkillChoice {
        self.choices
            .entry(profile.name.clone())
            .or_insert_with(|| SkillChoice::from_profile(profile))
    }

    fn tab_index(&self, id: u64) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    fn restore_tab(&mut self, saved: &SavedTab) {
        let id = self.new_id();
        let (title, color, state) = match self.store.get(&saved.profile) {
            Some(p) => (
                tab_title(p, saved.session.as_deref()),
                theme::profile_color(p.color.as_deref()),
                TabState::Pending,
            ),
            None => (
                saved.profile.clone(),
                theme::profile_color(None),
                TabState::Failed(format!("O perfil \"{}\" não existe mais.", saved.profile)),
            ),
        };
        let mut tab = Tab::new(
            id,
            saved.profile.clone(),
            saved.session.clone(),
            title,
            color,
        );
        tab.state = state;
        self.tabs.push(tab);
    }

    // ---- Abrir sessões ----

    /// Motivo para pedir confirmação antes de abrir o perfil (produção ou root).
    fn confirm_reason(&mut self, profile: &Profile) -> Option<String> {
        if profile.confirm {
            return Some("Este perfil está marcado para pedir confirmação antes de abrir.".into());
        }
        if profile.local {
            return None;
        }
        if self.host_rt(&profile.host).info.is_none() {
            let info = remote::resolve(&profile.host);
            self.host_rt(&profile.host).info = info;
        }
        let root = self
            .host_rt(&profile.host)
            .info
            .as_ref()
            .is_some_and(|i| i.user == "root");
        root.then(|| format!("Você vai entrar como root em {}.", profile.host))
    }

    pub fn request_open(&mut self, request: OpenRequest) {
        let Some(profile) = self.store.get(&request.profile).cloned() else {
            self.notify(
                format!("O perfil \"{}\" não existe mais.", request.profile),
                true,
            );
            return;
        };
        if !request.confirmed
            && let Some(reason) = self.confirm_reason(&profile)
        {
            self.dialog = Some(Dialog::ConfirmOpen { request, reason });
            return;
        }
        self.open_now(&profile, &request.session, request.tab);
    }

    fn session_name(&self, profile: &Profile, choice: &SessionChoice) -> String {
        let prefix = remote::slug(&profile.name);
        match choice {
            SessionChoice::Existing(name) => name.clone(),
            SessionChoice::Named(label) => format!("{prefix}-{}", remote::slug(label)),
            SessionChoice::Auto => {
                let mut used: HashSet<&str> = self
                    .tabs
                    .iter()
                    .filter_map(|t| t.session.as_deref())
                    .collect();
                if let Some(probe) = self.hosts.get(&profile.host).and_then(|h| h.probe.as_ref()) {
                    used.extend(probe.sessions.iter().map(|s| s.name.as_str()));
                }
                (1..)
                    .map(|n| format!("{prefix}-{n}"))
                    .find(|n| !used.contains(n.as_str()))
                    .expect("sempre há um número livre")
            }
        }
    }

    fn remote_session_exists(&self, host: &str, session: &str) -> bool {
        self.hosts
            .get(host)
            .and_then(|h| h.probe.as_ref())
            .is_some_and(|p| p.sessions.iter().any(|s| s.name == session))
    }

    fn open_now(&mut self, profile: &Profile, choice: &SessionChoice, tab: Option<u64>) {
        let session = profile
            .is_persistent()
            .then(|| self.session_name(profile, choice));
        let title = tab_title(profile, session.as_deref());
        let color = theme::profile_color(profile.color.as_deref());

        let idx = match tab.and_then(|id| self.tab_index(id)) {
            Some(i) => {
                let t = &mut self.tabs[i];
                t.profile = profile.name.clone();
                t.session = session.clone();
                t.title = title;
                t.color = color;
                i
            }
            None => {
                let id = self.new_id();
                let tab = Tab::new(id, profile.name.clone(), session.clone(), title, color);
                self.tabs.push(tab);
                self.tabs.len() - 1
            }
        };
        self.active = idx;

        let choice = self.choice(profile).clone();
        let is_claude = profile.claude.is_some();
        let blocked: Vec<String> = if is_claude {
            choice.blocked.iter().cloned().collect()
        } else {
            Vec::new()
        };
        if session.is_some() {
            self.host_rt(&profile.host).probe_due = Some(Instant::now() + Duration::from_secs(5));
        }

        // Sessão que já existe no servidor: o comando é ignorado, então não há o que enviar.
        let exists = session
            .as_deref()
            .is_some_and(|s| self.remote_session_exists(&profile.host, s));
        let wanted: Vec<LocalSkill> = if is_claude && !exists {
            self.local_skills
                .iter()
                .filter(|s| choice.local.contains(&s.name))
                .cloned()
                .collect()
        } else {
            Vec::new()
        };

        // Toda sessão nova do Claude leva o plugin: no mínimo a skill de propor transferências.
        match session.filter(|_| is_claude && !exists) {
            None => self.spawn_live(idx, profile, None, &blocked),
            Some(session) => {
                let dir = format!("{session}-{}", unix_secs());
                let tab = &mut self.tabs[idx];
                tab.state = TabState::Uploading {
                    skills: wanted.len(),
                };
                tab.pending = Some(PendingLaunch {
                    profile: profile.clone(),
                    blocked,
                });
                let id = tab.id;
                let host = profile.host.clone();
                self.spawn_job(move || {
                    let builtin = [(crate::transfer::SKILL_NAME, crate::transfer::SKILL_MD)];
                    let result = skills::bundle(&wanted, &builtin)
                        .and_then(|tar| remote::upload_plugin(&host, &dir, &tar))
                        .map(|()| dir);
                    JobResult::Uploaded { tab: id, result }
                });
            }
        }
    }

    fn spawn_live(
        &mut self,
        idx: usize,
        profile: &Profile,
        plugin: Option<&str>,
        blocked: &[String],
    ) {
        let ctx = self.ctx.clone();
        let tab = &mut self.tabs[idx];
        let launch = if profile.local {
            local_cwd(profile).map(|cwd| Launch {
                cwd,
                ..Launch::powershell()
            })
        } else {
            let script = remote::profile_script(profile, tab.session.as_deref(), plugin, blocked);
            Ok(Launch {
                program: remote::ssh_program().to_owned(),
                args: remote::interactive_args(&profile.host, &script),
                cwd: None,
            })
        };
        tab.pending = None;
        tab.retry_at = None;
        tab.exit_seen = false;
        tab.state = match launch.and_then(|l| {
            Session::spawn(&ctx, l).map_err(|e| format!("Não foi possível abrir o terminal: {e}"))
        }) {
            Ok(session) => TabState::Live(Box::new(session)),
            Err(e) => TabState::Failed(e),
        };
    }

    /// Abre a sessão que estava esperando o envio das skills, sem as skills.
    fn open_without_skills(&mut self, idx: usize) {
        let pending = self.tabs[idx].pending.take();
        let profile = pending
            .as_ref()
            .map(|p| p.profile.clone())
            .or_else(|| self.store.get(&self.tabs[idx].profile).cloned());
        if let Some(profile) = profile {
            let blocked = pending.map(|p| p.blocked).unwrap_or_default();
            self.spawn_live(idx, &profile, None, &blocked);
        }
    }

    /// Abre uma aba do perfil selecionado no painel.
    fn open_selected(&mut self) {
        match self.selected.clone() {
            Some(profile) => self.request_open(OpenRequest {
                profile,
                session: SessionChoice::Auto,
                tab: None,
                confirmed: false,
            }),
            None => self.notify("Escolha um perfil no painel à esquerda.", true),
        }
    }

    /// Reconecta a aba (Enter na aba encerrada, botão "Tentar de novo" ou reconexão automática).
    fn reconnect(&mut self, idx: usize, manual: bool) {
        let Some(tab) = self.tabs.get_mut(idx) else {
            return;
        };
        if manual {
            tab.retries = 0;
        }
        tab.retry_at = None;
        let request = OpenRequest {
            profile: tab.profile.clone(),
            session: tab
                .session
                .clone()
                .map_or(SessionChoice::Auto, SessionChoice::Existing),
            tab: Some(tab.id),
            confirmed: true,
        };
        self.request_open(request);
    }

    /// Ativa uma aba. Abas restauradas conectam ao serem abertas (pedindo confirmação se preciso).
    fn activate(&mut self, idx: usize) {
        if idx >= self.tabs.len() {
            return;
        }
        self.active = idx;
        let tab = &mut self.tabs[idx];
        tab.attention = false;
        if let Some(s) = tab.live_mut() {
            s.view.want_focus = true;
        }
        if matches!(tab.state, TabState::Pending) {
            let request = OpenRequest {
                profile: tab.profile.clone(),
                session: tab
                    .session
                    .clone()
                    .map_or(SessionChoice::Auto, SessionChoice::Existing),
                tab: Some(tab.id),
                confirmed: false,
            };
            self.request_open(request);
        }
    }

    fn close_tab(&mut self, idx: usize) {
        if idx >= self.tabs.len() {
            return;
        }
        let tab = self.tabs.remove(idx);
        if tab.session.is_some()
            && let Some(host) = self.store.get(&tab.profile).map(|p| p.host.clone())
        {
            self.host_rt(&host).probe_due = Some(Instant::now() + Duration::from_secs(1));
        }
        if self.active > idx || self.active >= self.tabs.len() {
            self.active = self.active.saturating_sub(1);
        }
        if let Some(s) = self.tabs.get_mut(self.active).and_then(Tab::live_mut) {
            s.view.want_focus = true;
        }
    }

    fn kill_session(&mut self, host: String, session: String) {
        self.spawn_job(move || {
            let result = remote::kill_session(&host, &session);
            JobResult::Killed {
                host,
                session,
                result,
            }
        });
    }

    // ---- Servidores ----

    fn probe(&mut self, host: &str) {
        let rt = self.host_rt(host);
        if rt.probing {
            return;
        }
        rt.probing = true;
        rt.probe_due = None;
        let host = host.to_owned();
        self.spawn_job(move || {
            let result = remote::probe(&host);
            JobResult::Probe { host, result }
        });
    }

    /// Lista sessões e skills do servidor se o dado estiver velho.
    fn ensure_probe(&mut self, host: &str) {
        let rt = self.host_rt(host);
        let stale = rt.probe_at.is_none_or(|t| t.elapsed() > PROBE_MAX_AGE);
        if stale && !rt.probing && rt.probe_error.is_none() {
            self.probe(host);
        }
    }

    /// Relê as skills de `~/.claude/skills` e os hosts do `~/.ssh/config`,
    /// para uma skill ou host novo aparecer sem reiniciar o app.
    fn rescan_local(&mut self) {
        if Instant::now() < self.next_rescan {
            return;
        }
        self.next_rescan = Instant::now() + RESCAN_EVERY;
        self.local_skills = skills::local_skills();
        self.ssh_hosts = ssh_config::hosts();
        self.ctx.request_repaint_after(RESCAN_EVERY);
    }

    fn status_round(&mut self) {
        if Instant::now() < self.next_status {
            return;
        }
        self.next_status = Instant::now() + STATUS_EVERY;
        let in_tabs: HashSet<&str> = self.tabs.iter().map(|t| t.profile.as_str()).collect();
        let hosts: BTreeSet<String> = self
            .store
            .profiles
            .iter()
            .filter(|p| !p.local)
            .filter(|p| !p.hidden || self.show_hidden || in_tabs.contains(p.name.as_str()))
            .map(|p| p.host.clone())
            .collect();
        for host in hosts {
            let rt = self.host_rt(&host);
            if rt.checking {
                continue;
            }
            rt.checking = true;
            let info = rt.info.clone();
            self.spawn_job(move || {
                let info = info.or_else(|| remote::resolve(&host));
                let reach = match &info {
                    Some(i) => match remote::check_reachable(i) {
                        Ok(latency) => Reach::Up(latency),
                        Err(e) => Reach::Down(e),
                    },
                    None => Reach::Down("host não encontrado".into()),
                };
                JobResult::Status { host, info, reach }
            });
        }
        self.ctx.request_repaint_after(STATUS_EVERY);
    }

    fn handle_jobs(&mut self) {
        while let Ok(result) = self.rx.try_recv() {
            match result {
                JobResult::Status { host, info, reach } => {
                    let rt = self.host_rt(&host);
                    rt.checking = false;
                    if info.is_some() {
                        rt.info = info;
                    }
                    rt.reach = reach;
                }
                JobResult::Probe { host, result } => {
                    let rt = self.host_rt(&host);
                    rt.probing = false;
                    rt.probe_at = Some(Instant::now());
                    match result {
                        Ok(probe) => {
                            let requests = probe.requests.clone();
                            rt.probe = Some(probe);
                            rt.probe_error = None;
                            self.sync_requests(&host, &requests);
                        }
                        Err(e) => rt.probe_error = Some(e),
                    }
                }
                JobResult::Inspected { id, key, result } => self.inspected(id, key, result),
                JobResult::Transferred { id, result } => self.transferred(id, result),
                JobResult::RequestFinished { result } => {
                    if let Err(e) = result {
                        self.notify(
                            format!("Não foi possível marcar o pedido no servidor: {e}"),
                            true,
                        );
                    }
                }
                JobResult::Uploaded { tab, result } => {
                    let Some(idx) = self.tab_index(tab) else {
                        continue;
                    };
                    match result {
                        Ok(dir) => {
                            if let Some(p) = self.tabs[idx].pending.take() {
                                self.spawn_live(idx, &p.profile, Some(&dir), &p.blocked);
                            }
                        }
                        Err(e) => {
                            self.tabs[idx].state =
                                TabState::Failed(format!("Não foi possível enviar as skills: {e}"));
                        }
                    }
                }
                JobResult::Killed {
                    host,
                    session,
                    result,
                } => {
                    match result {
                        Ok(()) => self.notify(format!("Sessão {session} encerrada."), false),
                        Err(e) => {
                            self.notify(format!("Não foi possível encerrar {session}: {e}"), true)
                        }
                    }
                    self.probe(&host);
                }
            }
        }
    }

    /// Reconexão automática de sessões persistentes quando a conexão cai.
    fn auto_reconnect(&mut self) {
        let now = Instant::now();
        let mut due = Vec::new();
        for (i, tab) in self.tabs.iter_mut().enumerate() {
            let persistent = tab.session.is_some();
            let TabState::Live(session) = &mut tab.state else {
                continue;
            };
            if session.exited.is_none() {
                if tab.retries > 0 && session.started.elapsed() > Duration::from_secs(30) {
                    tab.retries = 0;
                }
                continue;
            }
            if !tab.exit_seen {
                tab.exit_seen = true;
                let dropped = session.exit_code == Some(255);
                let was_up = session.started.elapsed() > ALIVE_FOR_RETRY || tab.retries > 0;
                if persistent && dropped && was_up {
                    tab.retries += 1;
                    let wait = [2, 5, 10, 20, 30][(tab.retries as usize - 1).min(4)];
                    tab.retry_at = Some(now + Duration::from_secs(wait));
                }
            }
            if let Some(at) = tab.retry_at {
                if now >= at {
                    due.push(i);
                } else {
                    let secs = (at - now).as_secs() + 1;
                    session.exited = Some(format!(
                        "Conexão perdida. Reconectando em {secs} s (tentativa {}).",
                        tab.retries
                    ));
                    self.ctx.request_repaint_after(Duration::from_millis(500));
                }
            }
        }
        for i in due {
            self.reconnect(i, false);
        }
    }

    fn save_state(&mut self) {
        let mut state = SavedState {
            active: self.active,
            font_size: Some(self.style.font_size),
            selected: self.selected.clone(),
            hide_sidebar: !self.show_sidebar,
            show_hidden: self.show_hidden,
            show_transfers: self.transfers.show,
            collapsed: self.collapsed.iter().cloned().collect(),
            tabs: Vec::new(),
        };
        for tab in &self.tabs {
            state.tabs.push(SavedTab {
                profile: tab.profile.clone(),
                session: tab.session.clone(),
            });
        }
        if state != self.saved {
            if let Err(e) = state.save() {
                self.notify(format!("Não foi possível salvar as abas: {e}"), true);
            }
            self.saved = state;
        }
    }

    /// Perfis renomeados ou apagados: atualiza abas, seleção e marcações de skills.
    fn after_profiles_changed(&mut self) {
        if let Some(sel) = &self.selected
            && self.store.get(sel).is_none()
        {
            self.selected = self.first_profile();
        }
        let names: HashSet<String> = self.store.profiles.iter().map(|p| p.name.clone()).collect();
        self.choices.retain(|name, _| names.contains(name));
        let groups = crate::config::groups(&self.store.profiles);
        self.collapsed.retain(|g| groups.contains(g));
        for tab in &mut self.tabs {
            if let Some(p) = self.store.get(&tab.profile) {
                tab.color = theme::profile_color(p.color.as_deref());
            }
        }
        self.next_status = Instant::now();
    }

    /// Grava os perfis e avisa o resultado. Em caso de erro, volta à lista anterior.
    fn save_profiles(&mut self, previous: Vec<Profile>, done: impl Into<String>) {
        match self.store.save() {
            Ok(()) => {
                self.after_profiles_changed();
                self.notify(done, false);
            }
            Err(e) => {
                self.store.profiles = previous;
                self.notify(format!("Não foi possível salvar os perfis: {e}"), true);
            }
        }
    }

    /// Uma aba pode reconectar sem perder nada: já caiu, ou volta para a mesma sessão tmux.
    fn can_reconnect(&self) -> bool {
        self.tabs.get(self.active).is_some_and(|t| {
            !matches!(t.state, TabState::Uploading { .. })
                && (t.session.is_some() || !t.is_running())
        })
    }

    /// Executa uma ação do teclado ou do menu.
    fn run(&mut self, action: keys::Action) {
        use keys::Action as A;
        match action {
            A::NewTab => self.open_selected(),
            A::CloseTab => {
                if !self.tabs.is_empty() {
                    self.close_tab(self.active);
                }
            }
            A::Reconnect => {
                if self.can_reconnect() {
                    self.reconnect(self.active, true);
                }
            }
            A::NextTab | A::PrevTab => {
                let n = self.tabs.len();
                if n > 0 {
                    let idx = if action == A::NextTab {
                        (self.active + 1) % n
                    } else {
                        (self.active + n - 1) % n
                    };
                    self.activate(idx);
                }
            }
            A::Find => {
                if let Some(s) = self.tabs.get_mut(self.active).and_then(Tab::live_mut) {
                    s.view.search.show();
                }
            }
            A::ToggleSidebar => self.show_sidebar = !self.show_sidebar,
            A::Fullscreen => {
                let full = self.ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
                self.ctx
                    .send_viewport_cmd(egui::ViewportCommand::Fullscreen(!full));
            }
            A::FontBigger => self.style.font_size = (self.style.font_size + 1.0).min(28.0),
            A::FontSmaller => self.style.font_size = (self.style.font_size - 1.0).max(9.0),
            A::FontReset => self.style.font_size = TerminalStyle::default().font_size,
            A::Transfers => self.transfers.show = !self.transfers.show,
            A::Shortcuts => self.help = Some(dialogs::Help::new(dialogs::HelpPage::Shortcuts)),
        }
    }

    fn handle_shortcuts(&mut self) {
        let keymap = &self.keymap;
        let fired = self.ctx.input_mut(|i| keymap.take_pressed(i));
        for action in fired {
            self.run(action);
        }
    }

    fn update_window_title(&mut self) {
        let title = match self.tabs.get(self.active) {
            Some(tab) => format!("{} — B_Attomic Desk", tab.title),
            None => "B_Attomic Desk".to_owned(),
        };
        if title != self.window_title {
            self.ctx
                .send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.window_title = title;
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = self.ctx.clone();
        let window_focused = ctx.input(|i| i.viewport().focused).unwrap_or(true);
        let mut flash = false;
        for (i, tab) in self.tabs.iter_mut().enumerate() {
            let Some(s) = tab.live_mut() else {
                continue;
            };
            s.pump(&ctx, &self.palette);
            if std::mem::take(&mut s.bell) {
                if i != self.active {
                    tab.attention = true;
                }
                flash |= !window_focused;
            }
        }
        if flash {
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
                egui::UserAttentionType::Informational,
            ));
        }
        if self.store.poll() {
            self.after_profiles_changed();
        }
        self.handle_jobs();
        self.watch_outboxes();
        self.take_dropped_files(&ctx);
        self.status_round();
        self.rescan_local();
        self.auto_reconnect();

        let due: Vec<String> = self
            .hosts
            .iter()
            .filter(|(_, rt)| rt.probe_due.is_some_and(|t| Instant::now() >= t))
            .map(|(h, _)| h.clone())
            .collect();
        for host in due {
            self.probe(&host);
        }
        if self.hosts.values().any(|rt| rt.probe_due.is_some()) {
            ctx.request_repaint_after(Duration::from_millis(500));
        }

        if self.first_frame {
            self.first_frame = false;
            self.activate(self.active);
        }
        if !self.modal_open() {
            self.handle_shortcuts();
        }

        self.menu_bar(ui);
        if self.show_sidebar {
            self.sidebar(ui);
        }
        self.tab_bar(ui);
        if self.transfers.show {
            self.transfers_drawer(ui);
        }
        self.central(ui);
        self.dialogs(ui);
        self.drop_overlay(&ctx);

        self.save_state();
        self.update_window_title();
    }
}
