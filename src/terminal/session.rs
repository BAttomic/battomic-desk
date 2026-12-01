//! Uma sessão de terminal: processo filho num PTY (ConPTY) + estado do `alacritty_terminal`.

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};

use alacritty_terminal::Term;
use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, EventLoopSender, Msg};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::{self, Osc52};
use alacritty_terminal::tty;
use eframe::egui;

use super::palette::Palette;
use super::search::Search;

/// O que executar no terminal.
#[derive(Clone, Debug)]
pub struct Launch {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: Option<PathBuf>,
}

impl Launch {
    pub fn powershell() -> Self {
        Self {
            program: "powershell.exe".into(),
            args: vec!["-NoLogo".into()],
            cwd: std::env::var_os("USERPROFILE").map(PathBuf::from),
        }
    }
}

/// Repassa os eventos do terminal (vindos da thread do PTY) para a interface.
#[derive(Clone)]
pub struct Listener {
    tx: Sender<Event>,
    ctx: egui::Context,
}

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        let _ = self.tx.send(event);
        self.ctx.request_repaint();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridSize {
    pub cols: usize,
    pub rows: usize,
}

impl Dimensions for GridSize {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

/// Estado da interação (mouse, foco) guardado entre frames.
#[derive(Default)]
pub struct ViewState {
    pub wheel_acc: f32,
    pub last_click: Option<(f64, usize, usize)>,
    pub click_count: u8,
    pub selecting: bool,
    pub mouse_button: Option<u8>,
    pub last_mouse_cell: Option<(usize, usize)>,
    pub had_focus: bool,
    pub want_focus: bool,
    pub search: Search,
    /// Colagem de várias linhas esperando confirmação.
    pub pending_paste: Option<String>,
}

pub struct Session {
    pub term: Arc<FairMutex<Term<Listener>>>,
    sender: EventLoopSender,
    events: Receiver<Event>,
    /// Título definido pelo programa (OSC 0/2), ex.: o Claude Code.
    pub program_title: Option<String>,
    /// Mensagem quando o processo terminou.
    pub exited: Option<String>,
    /// Código de saída do processo (o `ssh` devolve 255 quando a conexão cai).
    pub exit_code: Option<i32>,
    /// O programa tocou o sinal sonoro (BEL), por exemplo o Claude ao terminar ou pedir algo.
    pub bell: bool,
    /// Quando a sessão foi aberta.
    pub started: std::time::Instant,
    size: GridSize,
    cell: (u16, u16),
    pub view: ViewState,
}

impl Session {
    pub fn spawn(ctx: &egui::Context, launch: Launch) -> std::io::Result<Self> {
        let size = GridSize {
            cols: 100,
            rows: 30,
        };
        let cell = (8, 16);
        let (tx, events) = mpsc::channel();
        let listener = Listener {
            tx,
            ctx: ctx.clone(),
        };

        let config = term::Config {
            scrolling_history: 10_000,
            osc52: Osc52::OnlyCopy,
            ..Default::default()
        };
        let term = Arc::new(FairMutex::new(Term::new(config, &size, listener.clone())));

        let mut env = HashMap::new();
        env.insert("TERM".to_owned(), "xterm-256color".to_owned());
        env.insert("COLORTERM".to_owned(), "truecolor".to_owned());

        #[allow(clippy::needless_update)]
        let options = tty::Options {
            shell: Some(tty::Shell::new(launch.program.clone(), launch.args.clone())),
            working_directory: launch.cwd.clone(),
            drain_on_exit: true,
            env,
            #[cfg(windows)]
            escape_args: true,
        };
        let pty = tty::new(&options, window_size(size, cell), 0)?;
        let event_loop = EventLoop::new(term.clone(), listener, pty, true, false)?;
        let sender = event_loop.channel();
        event_loop.spawn();

        Ok(Self {
            term,
            sender,
            events,
            program_title: None,
            exited: None,
            exit_code: None,
            bell: false,
            started: std::time::Instant::now(),
            size,
            cell,
            view: ViewState {
                want_focus: true,
                ..Default::default()
            },
        })
    }

    pub fn write(&self, bytes: impl Into<Cow<'static, [u8]>>) {
        let _ = self.sender.send(Msg::Input(bytes.into()));
    }

    /// Mostra texto no terminal como se o programa o tivesse escrito (não vai para o
    /// programa). Usado para devolver o conteúdo salvo da sessão anterior.
    pub fn feed(&self, bytes: &[u8]) {
        let mut parser: alacritty_terminal::vte::ansi::Processor =
            alacritty_terminal::vte::ansi::Processor::new();
        parser.advance(&mut *self.term.lock(), bytes);
    }

    /// Texto do histórico e da tela, sem cores, com no máximo `max_lines` linhas (as últimas).
    pub fn text(&self, max_lines: usize) -> String {
        use alacritty_terminal::index::{Column, Line, Point};
        let term = self.term.lock();
        let history = term.grid().history_size() as i32;
        let (rows, cols) = (term.screen_lines() as i32, term.columns());
        if cols == 0 || rows == 0 {
            return String::new();
        }
        let text = term.bounds_to_string(
            Point::new(Line(-history), Column(0)),
            Point::new(Line(rows - 1), Column(cols - 1)),
        );
        let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
        let end = lines
            .iter()
            .rposition(|l| !l.is_empty())
            .map_or(0, |i| i + 1);
        let start = end.saturating_sub(max_lines);
        lines[start..end].join("\n")
    }

    pub fn resize(&mut self, cols: usize, rows: usize, cell_w: f32, cell_h: f32) {
        let size = GridSize {
            cols: cols.max(2),
            rows: rows.max(1),
        };
        let cell = (cell_w.round() as u16, cell_h.round() as u16);
        if size == self.size && cell == self.cell {
            return;
        }
        self.size = size;
        self.cell = cell;
        self.term.lock().resize(size);
        let _ = self.sender.send(Msg::Resize(window_size(size, cell)));
    }

    /// Processa os eventos pendentes do terminal. Chamado a cada frame, para todas as abas.
    pub fn pump(&mut self, ctx: &egui::Context, palette: &Palette) {
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::PtyWrite(text) => self.write(text.into_bytes()),
                Event::Title(title) => self.program_title = Some(title),
                Event::ResetTitle => self.program_title = None,
                // OSC 52: o programa remoto copiou algo (ex.: seleção no tmux).
                Event::ClipboardStore(_, text) => ctx.copy_text(text),
                // Leitura da área de transferência pelo programa remoto: negada por segurança.
                Event::ClipboardLoad(..) => {}
                Event::ColorRequest(index, format) => {
                    let rgb = palette.by_index(index, self.term.lock().colors());
                    self.write(format(rgb).into_bytes());
                }
                Event::TextAreaSizeRequest(format) => {
                    self.write(format(window_size(self.size, self.cell)).into_bytes());
                }
                Event::ChildExit(status) => {
                    self.exit_code = status.code();
                    self.exited = Some(match status.code() {
                        Some(0) => "Sessão encerrada.".to_owned(),
                        Some(code) => format!("Sessão encerrada (código {code})."),
                        None => "Sessão encerrada.".to_owned(),
                    });
                }
                Event::Exit => {
                    self.exited
                        .get_or_insert_with(|| "Sessão encerrada.".to_owned());
                }
                Event::Bell => self.bell = true,
                _ => {}
            }
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.sender.send(Msg::Shutdown);
    }
}

fn window_size(size: GridSize, cell: (u16, u16)) -> WindowSize {
    WindowSize {
        num_lines: size.rows as u16,
        num_cols: size.cols as u16,
        cell_width: cell.0,
        cell_height: cell.1,
    }
}

#[cfg(all(test, windows))]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    fn screen_text(term: &Term<Listener>) -> String {
        term.grid()
            .display_iter()
            .map(|indexed| indexed.cell.c)
            .collect()
    }

    /// Roda um comando real no ConPTY e confere que a saída chega na grade do terminal.
    #[test]
    fn saida_do_conpty_chega_no_terminal() {
        let ctx = egui::Context::default();
        let launch = Launch {
            program: "cmd.exe".into(),
            args: vec!["/c".into(), "echo battomic-desk-ok".into()],
            cwd: None,
        };
        let mut session = Session::spawn(&ctx, launch).expect("abrir ConPTY");
        let palette = Palette::default();
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            session.pump(&ctx, &palette);
            let text = screen_text(&session.term.lock());
            if text.contains("battomic-desk-ok") {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "a saída não apareceu no terminal: {:?}",
                text.trim()
            );
            std::thread::sleep(Duration::from_millis(50));
        }

        // Conteúdo devolvido da sessão anterior aparece e é lido de volta.
        session.feed("linha antiga 1\r\nlinha antiga 2\r\n".as_bytes());
        let text = session.text(1000);
        assert!(
            text.contains("linha antiga 1") && text.contains("linha antiga 2"),
            "{text}"
        );
        assert_eq!(session.text(1).lines().count(), 1);
    }
}
