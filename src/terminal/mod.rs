//! Emulador de terminal embutido: PTY (ConPTY) + `alacritty_terminal` + desenho no egui.

mod input;
mod palette;
mod search;
mod session;
mod view;

pub use palette::Palette;
pub use session::{Launch, Session};
pub use view::{TerminalStyle, ViewAction, show};
