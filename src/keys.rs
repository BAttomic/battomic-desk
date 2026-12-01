//! Atalhos do app: as ações, os atalhos padrão, os trocados pelo usuário (`settings.toml`)
//! e o reconhecimento no teclado.

use std::collections::BTreeMap;
use std::fmt;

use eframe::egui::{Event, InputState, Key, Modifiers};

use crate::config::Settings;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Action {
    NewTab,
    CloseTab,
    Reconnect,
    NextTab,
    PrevTab,
    Find,
    ToggleSidebar,
    Fullscreen,
    FontBigger,
    FontSmaller,
    FontReset,
    Transfers,
    SplitRight,
    SplitDown,
    SplitGrid,
    FocusLeft,
    FocusRight,
    FocusUp,
    FocusDown,
    Shortcuts,
}

impl Action {
    pub const ALL: [Action; 20] = [
        Action::NewTab,
        Action::CloseTab,
        Action::Reconnect,
        Action::NextTab,
        Action::PrevTab,
        Action::Find,
        Action::ToggleSidebar,
        Action::Fullscreen,
        Action::FontBigger,
        Action::FontSmaller,
        Action::FontReset,
        Action::Transfers,
        Action::SplitRight,
        Action::SplitDown,
        Action::SplitGrid,
        Action::FocusLeft,
        Action::FocusRight,
        Action::FocusUp,
        Action::FocusDown,
        Action::Shortcuts,
    ];

    /// Nome da ação no `settings.toml`.
    pub fn id(self) -> &'static str {
        match self {
            Action::NewTab => "new_tab",
            Action::CloseTab => "close_tab",
            Action::Reconnect => "reconnect",
            Action::NextTab => "next_tab",
            Action::PrevTab => "prev_tab",
            Action::Find => "find",
            Action::ToggleSidebar => "toggle_sidebar",
            Action::Fullscreen => "fullscreen",
            Action::FontBigger => "font_bigger",
            Action::FontSmaller => "font_smaller",
            Action::FontReset => "font_reset",
            Action::Transfers => "transfers",
            Action::SplitRight => "split_right",
            Action::SplitDown => "split_down",
            Action::SplitGrid => "split_grid",
            Action::FocusLeft => "focus_left",
            Action::FocusRight => "focus_right",
            Action::FocusUp => "focus_up",
            Action::FocusDown => "focus_down",
            Action::Shortcuts => "shortcuts",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Action::NewTab => "Nova aba do perfil selecionado",
            Action::CloseTab => "Fechar o terminal (ou a aba)",
            Action::Reconnect => "Reconectar a aba",
            Action::NextTab => "Próxima aba",
            Action::PrevTab => "Aba anterior",
            Action::Find => "Buscar no terminal",
            Action::ToggleSidebar => "Mostrar ou esconder o painel lateral",
            Action::Fullscreen => "Tela cheia",
            Action::FontBigger => "Aumentar a fonte",
            Action::FontSmaller => "Diminuir a fonte",
            Action::FontReset => "Fonte no tamanho padrão",
            Action::Transfers => "Mostrar ou esconder as transferências",
            Action::SplitRight => "Dividir na vertical (novo terminal ao lado)",
            Action::SplitDown => "Dividir na horizontal (novo terminal embaixo)",
            Action::SplitGrid => "Dividir em 4",
            Action::FocusLeft => "Foco no terminal da esquerda",
            Action::FocusRight => "Foco no terminal da direita",
            Action::FocusUp => "Foco no terminal de cima",
            Action::FocusDown => "Foco no terminal de baixo",
            Action::Shortcuts => "Atalhos do teclado",
        }
    }

    pub fn default_shortcut(self) -> Option<Shortcut> {
        let ctrl_shift = |key| Shortcut::new(true, true, key);
        let ctrl = |key| Shortcut::new(true, false, key);
        Some(match self {
            Action::NewTab => ctrl_shift(Key::T),
            Action::CloseTab => ctrl_shift(Key::W),
            Action::Reconnect => ctrl_shift(Key::K),
            Action::NextTab => ctrl(Key::Tab),
            Action::PrevTab => ctrl_shift(Key::Tab),
            Action::Find => ctrl_shift(Key::F),
            Action::ToggleSidebar => ctrl_shift(Key::B),
            Action::Fullscreen => Shortcut::new(false, false, Key::F11),
            Action::FontBigger => ctrl(Key::Equals),
            Action::FontSmaller => ctrl(Key::Minus),
            Action::FontReset => ctrl(Key::Num0),
            Action::Transfers => ctrl_shift(Key::U),
            Action::SplitRight => ctrl_shift(Key::D),
            Action::SplitDown => ctrl_shift(Key::H),
            Action::SplitGrid => ctrl_shift(Key::Q),
            Action::FocusLeft => ctrl_shift(Key::ArrowLeft),
            Action::FocusRight => ctrl_shift(Key::ArrowRight),
            Action::FocusUp => ctrl_shift(Key::ArrowUp),
            Action::FocusDown => ctrl_shift(Key::ArrowDown),
            Action::Shortcuts => Shortcut::new(false, false, Key::F1),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shortcut {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub key: Key,
}

const FUNCTION_KEYS: [Key; 12] = [
    Key::F1,
    Key::F2,
    Key::F3,
    Key::F4,
    Key::F5,
    Key::F6,
    Key::F7,
    Key::F8,
    Key::F9,
    Key::F10,
    Key::F11,
    Key::F12,
];

/// Teclas que, com Ctrl, editam a linha de comando no terminal.
const LINE_EDITING: [Key; 13] = [
    Key::ArrowLeft,
    Key::ArrowRight,
    Key::ArrowUp,
    Key::ArrowDown,
    Key::Home,
    Key::End,
    Key::PageUp,
    Key::PageDown,
    Key::Backspace,
    Key::Delete,
    Key::Insert,
    Key::Enter,
    Key::Space,
];

fn key_text(key: Key) -> &'static str {
    match key {
        Key::Equals => "=",
        Key::Minus => "-",
        Key::Plus => "+",
        Key::Comma => ",",
        Key::Period => ".",
        Key::Slash => "/",
        Key::Backslash => "\\",
        Key::Semicolon => ";",
        Key::Quote => "'",
        Key::Backtick => "`",
        Key::OpenBracket => "[",
        Key::CloseBracket => "]",
        _ => key.name(),
    }
}

fn is_letter(key: Key) -> bool {
    let name = key.name();
    name.len() == 1 && name.as_bytes()[0].is_ascii_uppercase()
}

impl Shortcut {
    pub const fn new(ctrl: bool, shift: bool, key: Key) -> Self {
        Self {
            ctrl,
            shift,
            alt: false,
            key,
        }
    }

    pub fn from_event(key: Key, m: Modifiers) -> Self {
        Self {
            ctrl: m.ctrl || m.command,
            shift: m.shift,
            alt: m.alt,
            key,
        }
    }

    /// Lê `"Ctrl+Shift+T"`, `"Ctrl+="`, `"Ctrl++"`, `"F11"`.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let (mods, key) = match text.strip_suffix("++") {
            Some(rest) => (rest, "+"),
            None => text.rsplit_once('+').unwrap_or(("", text)),
        };
        let (mut ctrl, mut shift, mut alt) = (false, false, false);
        for m in mods.split('+').map(str::trim).filter(|m| !m.is_empty()) {
            match m.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => ctrl = true,
                "shift" => shift = true,
                "alt" => alt = true,
                _ => return None,
            }
        }
        let key = key.trim();
        let key = if key.chars().count() == 1 {
            key.to_ascii_uppercase()
        } else {
            key.to_owned()
        };
        Some(Self {
            ctrl,
            shift,
            alt,
            key: Key::from_name(&key)?,
        })
    }

    /// Mesma tecla e exatamente os mesmos modificadores. `Ctrl+=` também aceita o `+`
    /// (teclado numérico e o Shift do teclado brasileiro).
    fn matches(&self, key: Key, m: &Modifiers) -> bool {
        let same_key = key == self.key || (self.key == Key::Equals && key == Key::Plus);
        let shift_ok = m.shift == self.shift || (self.key == Key::Equals && key == Key::Plus);
        same_key && shift_ok && (m.ctrl || m.command) == self.ctrl && m.alt == self.alt
    }

    /// Por que o atalho não pode ser usado: ele roubaria teclas do terminal ou da digitação.
    pub fn problem(&self) -> Option<&'static str> {
        if FUNCTION_KEYS.contains(&self.key) {
            return None;
        }
        if self.alt {
            return Some(
                "Alt é usado pelo shell (Alt+B, Alt+F) e pelo AltGr do teclado brasileiro. \
                 Use Ctrl+Shift ou uma tecla F.",
            );
        }
        if !self.ctrl {
            return Some(
                "Sem Ctrl, o atalho atrapalharia a digitação. Use Ctrl+Shift ou uma tecla F.",
            );
        }
        if self.key == Key::Escape {
            return Some("Esc fica para o terminal.");
        }
        if self.shift && matches!(self.key, Key::C | Key::V) {
            return Some("Ctrl+Shift+C e Ctrl+Shift+V copiam e colam no terminal.");
        }
        if !self.shift && is_letter(self.key) {
            return Some(
                "Ctrl+letra é dos programas do terminal (Ctrl+C, Ctrl+R, Ctrl+A…). \
                 Use Ctrl+Shift+letra.",
            );
        }
        if !self.shift && LINE_EDITING.contains(&self.key) {
            return Some("Com Ctrl, essa tecla edita a linha no terminal. Use Ctrl+Shift.");
        }
        None
    }
}

impl fmt::Display for Shortcut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.ctrl {
            f.write_str("Ctrl+")?;
        }
        if self.shift {
            f.write_str("Shift+")?;
        }
        if self.alt {
            f.write_str("Alt+")?;
        }
        f.write_str(key_text(self.key))
    }
}

/// Atalho de cada ação (`None` = sem atalho).
#[derive(Clone, Debug, PartialEq)]
pub struct Keymap {
    keys: BTreeMap<Action, Option<Shortcut>>,
}

impl Default for Keymap {
    fn default() -> Self {
        Self {
            keys: Action::ALL
                .into_iter()
                .map(|a| (a, a.default_shortcut()))
                .collect(),
        }
    }
}

impl Keymap {
    /// Atalhos do `settings.toml` por cima dos padrões. Devolve também os avisos de
    /// atalhos que não deu para usar (esses ficam no padrão).
    pub fn from_settings(settings: &Settings) -> (Self, Vec<String>) {
        let mut map = Self::default();
        let mut warnings = Vec::new();
        let mut explicit = Vec::new();
        for action in Action::ALL {
            let Some(text) = settings.keys.get(action.id()) else {
                continue;
            };
            if text.trim().is_empty() {
                map.keys.insert(action, None);
                continue;
            }
            match Shortcut::parse(text) {
                Some(sc) if sc.problem().is_none() => {
                    map.keys.insert(action, Some(sc));
                    explicit.push(action);
                }
                _ => warnings.push(format!(
                    "O atalho \"{text}\" de {} não foi aceito; ficou o padrão.",
                    action.id()
                )),
            }
        }
        // Atalho repetido: o que veio do arquivo ganha do padrão; entre dois do arquivo,
        // ganha o primeiro. Quem perde fica sem atalho.
        for action in Action::ALL {
            let Some(sc) = map.get(action) else {
                continue;
            };
            let rivals: Vec<Action> = Action::ALL
                .into_iter()
                .filter(|a| map.get(*a) == Some(sc))
                .collect();
            if rivals.len() < 2 {
                continue;
            }
            let winner = rivals
                .iter()
                .copied()
                .find(|a| explicit.contains(a))
                .unwrap_or(rivals[0]);
            for loser in rivals.into_iter().filter(|a| *a != winner) {
                if explicit.contains(&loser) {
                    warnings.push(format!(
                        "{sc} estava em {} e em {}; ficou só em {}.",
                        winner.id(),
                        loser.id(),
                        winner.id()
                    ));
                }
                map.keys.insert(loser, None);
            }
        }
        (map, warnings)
    }

    pub fn to_settings(&self) -> BTreeMap<String, String> {
        self.keys
            .iter()
            .map(|(a, sc)| {
                (
                    a.id().to_owned(),
                    sc.map(|s| s.to_string()).unwrap_or_default(),
                )
            })
            .collect()
    }

    pub fn get(&self, action: Action) -> Option<Shortcut> {
        self.keys.get(&action).copied().flatten()
    }

    /// Texto do atalho para menus e dicas ("" se a ação não tem atalho).
    pub fn text(&self, action: Action) -> String {
        self.get(action).map(|s| s.to_string()).unwrap_or_default()
    }

    /// Dica com o atalho entre parênteses, se houver.
    pub fn hint(&self, text: &str, action: Action) -> String {
        match self.get(action) {
            Some(sc) => format!("{text} ({sc})"),
            None => text.to_owned(),
        }
    }

    pub fn set(&mut self, action: Action, shortcut: Option<Shortcut>) {
        self.keys.insert(action, shortcut);
    }

    /// Ação que já usa este atalho.
    pub fn owner(&self, shortcut: Shortcut) -> Option<Action> {
        self.keys
            .iter()
            .find(|(_, s)| **s == Some(shortcut))
            .map(|(a, _)| *a)
    }

    pub fn is_default(&self, action: Action) -> bool {
        self.get(action) == action.default_shortcut()
    }

    /// Ações acionadas pelas teclas deste quadro. As teclas usadas não chegam ao terminal.
    pub fn take_pressed(&self, input: &mut InputState) -> Vec<Action> {
        let mut fired = Vec::new();
        input.events.retain(|event| {
            let Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } = event
            else {
                return true;
            };
            let hit = self.keys.iter().find_map(|(action, sc)| {
                sc.filter(|s| s.matches(*key, modifiers)).map(|_| *action)
            });
            match hit {
                Some(action) => {
                    fired.push(action);
                    false
                }
                None => true,
            }
        });
        fired
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_e_escreve_atalhos() {
        for text in [
            "Ctrl+Shift+T",
            "Ctrl+=",
            "Ctrl+-",
            "Ctrl+0",
            "Ctrl+Tab",
            "F11",
            "Ctrl++",
        ] {
            let sc = Shortcut::parse(text).unwrap_or_else(|| panic!("não leu {text}"));
            assert_eq!(sc.to_string(), text);
        }
        assert_eq!(
            Shortcut::parse(" ctrl + shift + t "),
            Some(Shortcut::new(true, true, Key::T))
        );
        assert_eq!(
            Shortcut::parse("Ctrl+Equals").map(|s| s.key),
            Some(Key::Equals)
        );
        assert!(Shortcut::parse("Hyper+T").is_none());
        assert!(Shortcut::parse("Ctrl+Nada").is_none());
    }

    #[test]
    fn recusa_atalhos_que_atrapalham_o_terminal() {
        let bad = [
            "Ctrl+C",
            "Ctrl+R",
            "Ctrl+Shift+C",
            "Ctrl+Shift+V",
            "T",
            "Shift+T",
            "Alt+B",
            "Ctrl+Left",
        ];
        for text in bad {
            assert!(Shortcut::parse(text).unwrap().problem().is_some(), "{text}");
        }
        for text in [
            "Ctrl+Shift+T",
            "Ctrl+Tab",
            "Ctrl+=",
            "F1",
            "Shift+F5",
            "Ctrl+Shift+Left",
        ] {
            assert!(Shortcut::parse(text).unwrap().problem().is_none(), "{text}");
        }
    }

    #[test]
    fn mapa_usa_o_arquivo_por_cima_do_padrao() {
        let mut settings = Settings::default();
        settings
            .keys
            .insert("new_tab".into(), "Ctrl+Shift+N".into());
        settings.keys.insert("find".into(), String::new());
        settings.keys.insert("close_tab".into(), "Ctrl+W".into());
        settings
            .keys
            .insert("reconnect".into(), "Ctrl+Shift+T".into());
        let (map, warnings) = Keymap::from_settings(&settings);
        assert_eq!(map.text(Action::NewTab), "Ctrl+Shift+N");
        assert_eq!(map.get(Action::Find), None);
        assert_eq!(map.text(Action::CloseTab), "Ctrl+Shift+W");
        assert_eq!(map.text(Action::Reconnect), "Ctrl+Shift+T");
        assert_eq!(warnings.len(), 1, "{warnings:?}");

        let again = Settings {
            keys: map.to_settings(),
        };
        assert_eq!(Keymap::from_settings(&again).0, map);

        // Pegar o atalho padrão de outra ação deixa a outra sem atalho.
        let mut settings = Settings::default();
        settings
            .keys
            .insert("reconnect".into(), "Ctrl+Shift+T".into());
        let (map, warnings) = Keymap::from_settings(&settings);
        assert_eq!(map.text(Action::Reconnect), "Ctrl+Shift+T");
        assert_eq!(map.get(Action::NewTab), None);
        assert!(warnings.is_empty());
    }

    #[test]
    fn mais_do_teclado_numerico_aumenta_a_fonte() {
        let sc = Action::FontBigger.default_shortcut().unwrap();
        let ctrl = Modifiers::CTRL;
        assert!(sc.matches(Key::Equals, &ctrl));
        assert!(sc.matches(Key::Plus, &ctrl));
        assert!(sc.matches(Key::Plus, &(ctrl | Modifiers::SHIFT)));
        assert!(!sc.matches(Key::Equals, &(ctrl | Modifiers::ALT)));
    }
}
