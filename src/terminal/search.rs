//! Busca no terminal (Ctrl+Shift+F), incluindo o histórico de rolagem.
//!
//! O texto é buscado literalmente. Sem letras maiúsculas na busca, ela ignora maiúsculas e
//! minúsculas (o "smart case" do Alacritty).

use alacritty_terminal::Term;
use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Boundary, Column, Direction, Line, Point, Side};
use alacritty_terminal::term::search::{Match, RegexIter, RegexSearch};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SearchStatus {
    #[default]
    Idle,
    Found,
    NotFound,
}

#[derive(Default)]
pub struct Search {
    pub open: bool,
    pub query: String,
    pub status: SearchStatus,
    /// Pede foco para o campo de busca no próximo frame.
    pub want_focus: bool,
    regex: Option<RegexSearch>,
    focused: Option<Match>,
}

/// Escapa os metacaracteres de regex para buscar o texto literalmente.
fn escape(query: &str) -> String {
    let mut out = String::with_capacity(query.len());
    for c in query.chars() {
        if "\\.+*?()|[]{}^$#&-~".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

impl Search {
    pub fn show(&mut self) {
        self.open = true;
        self.want_focus = true;
    }

    pub fn hide(&mut self) {
        self.open = false;
        self.focused = None;
    }

    pub fn focused(&self) -> Option<&Match> {
        self.focused.as_ref()
    }

    /// O texto mudou: busca de novo a partir do fim (o resultado mais recente).
    pub fn update_query<T: EventListener>(&mut self, term: &mut Term<T>) {
        self.focused = None;
        self.regex = None;
        self.status = SearchStatus::Idle;
        if self.query.is_empty() {
            return;
        }
        match RegexSearch::new(&escape(&self.query)) {
            Ok(regex) => self.regex = Some(regex),
            Err(_) => {
                self.status = SearchStatus::NotFound;
                return;
            }
        }
        let bottom = Point::new(
            Line(term.screen_lines() as i32 - 1),
            Column(term.columns().saturating_sub(1)),
        );
        self.goto(term, bottom, Direction::Left);
    }

    /// Vai para o resultado anterior (mais antigo, `older`) ou o seguinte.
    pub fn step<T: EventListener>(&mut self, term: &mut Term<T>, older: bool) {
        let Some(current) = self.focused.clone() else {
            self.update_query(term);
            return;
        };
        let (origin, direction) = if older {
            (
                current.start().sub(term, Boundary::None, 1),
                Direction::Left,
            )
        } else {
            (current.end().add(term, Boundary::None, 1), Direction::Right)
        };
        self.goto(term, origin, direction);
    }

    fn goto<T: EventListener>(&mut self, term: &mut Term<T>, origin: Point, direction: Direction) {
        let Some(regex) = self.regex.as_mut() else {
            return;
        };
        let side = match direction {
            Direction::Left => Side::Right,
            Direction::Right => Side::Left,
        };
        match term.search_next(regex, origin, direction, side, None) {
            Some(found) => {
                term.scroll_to_point(*found.start());
                self.focused = Some(found);
                self.status = SearchStatus::Found;
            }
            None => {
                self.focused = None;
                self.status = SearchStatus::NotFound;
            }
        }
    }

    /// Resultados visíveis na tela, para destacar.
    pub fn visible_matches<T>(&mut self, term: &Term<T>) -> Vec<Match> {
        let Some(regex) = self.regex.as_mut().filter(|_| self.open) else {
            return Vec::new();
        };
        let offset = term.grid().display_offset() as i32;
        let rows = term.screen_lines() as i32;
        let start = Point::new(Line(-offset), Column(0));
        let end = Point::new(
            Line(rows - 1 - offset),
            Column(term.columns().saturating_sub(1)),
        );
        RegexIter::new(start, end, Direction::Right, term, regex)
            .take(500)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapa_metacaracteres() {
        assert_eq!(escape("a.b*(c)"), r"a\.b\*\(c\)");
        assert!(RegexSearch::new(&escape("[x] -> $HOME ~/.ssh {1}")).is_ok());
    }
}
