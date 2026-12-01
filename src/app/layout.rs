//! Tela dividida: cada aba guarda uma árvore de divisões cujas folhas são terminais
//! (identificados pelo id). Aqui fica só a geometria: dividir, fechar, achar o vizinho numa
//! direção, os divisores arrastáveis e a gravação do layout em texto.

use eframe::egui::{Pos2, Rect, pos2, vec2};

/// Proporção mínima de cada lado de uma divisão.
const MIN_RATIO: f32 = 0.1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Leaf(u64),
    Split {
        /// `true`: lado a lado (divisor vertical); `false`: em cima e embaixo.
        side_by_side: bool,
        /// Fração do primeiro lado (esquerda ou cima).
        ratio: f32,
        a: Box<Node>,
        b: Box<Node>,
    },
}

/// Divisor entre as duas metades de uma divisão: onde fica e qual divisão ele ajusta.
pub struct Divider {
    /// Caminho até a divisão (`false` = primeiro lado, `true` = segundo).
    pub path: Vec<bool>,
    pub side_by_side: bool,
    /// Linha do divisor.
    pub line: Rect,
    /// Área inteira da divisão (para converter o arraste em proporção).
    pub area: Rect,
}

fn halves(rect: Rect, side_by_side: bool, ratio: f32) -> (Rect, Rect) {
    if side_by_side {
        let x = rect.min.x + rect.width() * ratio;
        (
            Rect::from_min_max(rect.min, pos2(x, rect.max.y)),
            Rect::from_min_max(pos2(x, rect.min.y), rect.max),
        )
    } else {
        let y = rect.min.y + rect.height() * ratio;
        (
            Rect::from_min_max(rect.min, pos2(rect.max.x, y)),
            Rect::from_min_max(pos2(rect.min.x, y), rect.max),
        )
    }
}

impl Node {
    pub fn leaves(&self) -> Vec<u64> {
        let mut out = Vec::new();
        self.collect(&mut out);
        out
    }

    fn collect(&self, out: &mut Vec<u64>) {
        match self {
            Node::Leaf(id) => out.push(*id),
            Node::Split { a, b, .. } => {
                a.collect(out);
                b.collect(out);
            }
        }
    }

    pub fn contains(&self, id: u64) -> bool {
        match self {
            Node::Leaf(x) => *x == id,
            Node::Split { a, b, .. } => a.contains(id) || b.contains(id),
        }
    }

    /// Divide a folha `target` ao meio; a nova parte (`new`) fica à direita ou embaixo.
    pub fn split(&mut self, target: u64, new: u64, side_by_side: bool) -> bool {
        match self {
            Node::Leaf(id) if *id == target => {
                *self = Node::Split {
                    side_by_side,
                    ratio: 0.5,
                    a: Box::new(Node::Leaf(target)),
                    b: Box::new(Node::Leaf(new)),
                };
                true
            }
            Node::Leaf(_) => false,
            Node::Split { a, b, .. } => {
                a.split(target, new, side_by_side) || b.split(target, new, side_by_side)
            }
        }
    }

    /// Troca dois terminais de lugar (arrastando a tirinha de um para cima do outro).
    pub fn swap(&mut self, x: u64, y: u64) {
        match self {
            Node::Leaf(id) if *id == x => *id = y,
            Node::Leaf(id) if *id == y => *id = x,
            Node::Leaf(_) => {}
            Node::Split { a, b, .. } => {
                a.swap(x, y);
                b.swap(x, y);
            }
        }
    }

    /// Tira uma folha; o irmão dela ocupa o lugar da divisão. `None` se a árvore esvaziou.
    pub fn remove(self, id: u64) -> Option<Node> {
        match self {
            Node::Leaf(x) if x == id => None,
            Node::Leaf(_) => Some(self),
            Node::Split {
                side_by_side,
                ratio,
                a,
                b,
            } => match (a.remove(id), b.remove(id)) {
                (Some(a), Some(b)) => Some(Node::Split {
                    side_by_side,
                    ratio,
                    a: Box::new(a),
                    b: Box::new(b),
                }),
                (Some(only), None) | (None, Some(only)) => Some(only),
                (None, None) => None,
            },
        }
    }

    /// Área de cada folha dentro de `rect`.
    pub fn rects(&self, rect: Rect) -> Vec<(u64, Rect)> {
        let mut out = Vec::new();
        self.place(rect, &mut out);
        out
    }

    fn place(&self, rect: Rect, out: &mut Vec<(u64, Rect)>) {
        match self {
            Node::Leaf(id) => out.push((*id, rect)),
            Node::Split {
                side_by_side,
                ratio,
                a,
                b,
            } => {
                let (ra, rb) = halves(rect, *side_by_side, *ratio);
                a.place(ra, out);
                b.place(rb, out);
            }
        }
    }

    pub fn dividers(&self, rect: Rect) -> Vec<Divider> {
        let mut out = Vec::new();
        self.find_dividers(rect, &mut Vec::new(), &mut out);
        out
    }

    fn find_dividers(&self, rect: Rect, path: &mut Vec<bool>, out: &mut Vec<Divider>) {
        if let Node::Split {
            side_by_side,
            ratio,
            a,
            b,
        } = self
        {
            let (ra, rb) = halves(rect, *side_by_side, *ratio);
            let line = if *side_by_side {
                Rect::from_min_max(pos2(ra.max.x, rect.min.y), pos2(ra.max.x, rect.max.y))
            } else {
                Rect::from_min_max(pos2(rect.min.x, ra.max.y), pos2(rect.max.x, ra.max.y))
            };
            out.push(Divider {
                path: path.clone(),
                side_by_side: *side_by_side,
                line,
                area: rect,
            });
            path.push(false);
            a.find_dividers(ra, path, out);
            path.pop();
            path.push(true);
            b.find_dividers(rb, path, out);
            path.pop();
        }
    }

    /// Quantas partes ficam enfileiradas na direção da divisão (um terminal dividido na
    /// outra direção conta como uma).
    fn weight(&self, side_by_side: bool) -> f32 {
        match self {
            Node::Split {
                side_by_side: s,
                a,
                b,
                ..
            } if *s == side_by_side => a.weight(side_by_side) + b.weight(side_by_side),
            _ => 1.0,
        }
    }

    /// Distribui o espaço por igual: três terminais empilhados ficam com um terço cada.
    pub fn equalize(&mut self) {
        if let Node::Split {
            side_by_side,
            ratio,
            a,
            b,
        } = self
        {
            let (wa, wb) = (a.weight(*side_by_side), b.weight(*side_by_side));
            *ratio = wa / (wa + wb);
            a.equalize();
            b.equalize();
        }
    }

    /// Ajusta a proporção da divisão no fim de `path` (arrastando o divisor).
    pub fn set_ratio(&mut self, path: &[bool], ratio: f32) {
        match (self, path.split_first()) {
            (Node::Split { ratio: r, .. }, None) => {
                *r = ratio.clamp(MIN_RATIO, 1.0 - MIN_RATIO);
            }
            (Node::Split { a, b, .. }, Some((second, rest))) => {
                if *second {
                    b.set_ratio(rest, ratio)
                } else {
                    a.set_ratio(rest, ratio)
                }
            }
            _ => {}
        }
    }

    /// Parte vizinha de `from` na direção dada (a mais próxima que esteja daquele lado).
    pub fn neighbor(&self, from: u64, dir: Dir) -> Option<u64> {
        let unit = Rect::from_min_size(Pos2::ZERO, vec2(1.0, 1.0));
        let rects = self.rects(unit);
        let (_, here) = rects.iter().find(|(id, _)| *id == from)?;
        let c = here.center();
        rects
            .iter()
            .filter(|(id, _)| *id != from)
            .filter(|(_, r)| match dir {
                Dir::Left => r.max.x <= here.min.x + 1e-4,
                Dir::Right => r.min.x >= here.max.x - 1e-4,
                Dir::Up => r.max.y <= here.min.y + 1e-4,
                Dir::Down => r.min.y >= here.max.y - 1e-4,
            })
            .min_by(|(_, x), (_, y)| {
                let d = |r: &Rect| {
                    let p = r.center();
                    // Prefere quem está alinhado com a parte atual.
                    match dir {
                        Dir::Left | Dir::Right => (p.x - c.x).abs() + 2.0 * (p.y - c.y).abs(),
                        Dir::Up | Dir::Down => (p.y - c.y).abs() + 2.0 * (p.x - c.x).abs(),
                    }
                };
                d(x).total_cmp(&d(y))
            })
            .map(|(id, _)| *id)
    }

    /// Layout em texto, com as folhas trocadas por `index(id)`: `h(0.5,0,v(0.5,1,2))`.
    pub fn encode(&self, index: &impl Fn(u64) -> Option<usize>) -> Option<String> {
        Some(match self {
            Node::Leaf(id) => index(*id)?.to_string(),
            Node::Split {
                side_by_side,
                ratio,
                a,
                b,
            } => format!(
                "{}({:.3},{},{})",
                if *side_by_side { 'h' } else { 'v' },
                ratio,
                a.encode(index)?,
                b.encode(index)?
            ),
        })
    }

    /// Lê o texto de `encode`, trocando cada índice pelo id (`id(índice)`).
    pub fn decode(text: &str, id: &impl Fn(usize) -> Option<u64>) -> Option<Node> {
        let (node, rest) = Self::parse(text.trim(), id)?;
        rest.is_empty().then_some(node)
    }

    fn parse<'a>(text: &'a str, id: &impl Fn(usize) -> Option<u64>) -> Option<(Node, &'a str)> {
        let side_by_side = match text.as_bytes().first()? {
            b'h' => true,
            b'v' => false,
            _ => {
                let end = text
                    .find(|c: char| !c.is_ascii_digit())
                    .unwrap_or(text.len());
                let index: usize = text[..end].parse().ok()?;
                return Some((Node::Leaf(id(index)?), &text[end..]));
            }
        };
        let rest = text[1..].strip_prefix('(')?;
        let comma = rest.find(',')?;
        let ratio: f32 = rest[..comma].parse().ok()?;
        let (a, rest) = Self::parse(&rest[comma + 1..], id)?;
        let (b, rest) = Self::parse(rest.strip_prefix(',')?, id)?;
        let rest = rest.strip_prefix(')')?;
        Some((
            Node::Split {
                side_by_side,
                ratio: ratio.clamp(MIN_RATIO, 1.0 - MIN_RATIO),
                a: Box::new(a),
                b: Box::new(b),
            },
            rest,
        ))
    }
}

/// Uma aba: o layout dos terminais e qual deles tem o foco.
pub struct View {
    pub id: u64,
    pub root: Node,
    pub focus: u64,
    /// A aba de transferências (não tem terminais).
    pub transfers: bool,
    /// Nome dado pelo usuário (ex.: "Loja Online"). Sem nome, a aba mostra o terminal em foco.
    pub name: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 1 | 2 em cima, 3 | 4 embaixo (o "dividir em 4").
    fn grid() -> Node {
        let mut n = Node::Leaf(1);
        assert!(n.split(1, 2, true));
        assert!(n.split(1, 3, false));
        assert!(n.split(2, 4, false));
        n
    }

    #[test]
    fn divide_e_fecha() {
        let n = grid();
        assert_eq!(n.leaves(), [1, 3, 2, 4]);
        let unit = Rect::from_min_size(Pos2::ZERO, vec2(100.0, 100.0));
        let rects = n.rects(unit);
        let r4 = rects.iter().find(|(id, _)| *id == 4).unwrap().1;
        assert_eq!((r4.min, r4.max), (pos2(50.0, 50.0), pos2(100.0, 100.0)));
        assert_eq!(n.dividers(unit).len(), 3);

        let n = n.remove(3).unwrap();
        assert_eq!(n.leaves(), [1, 2, 4]);
        let n = n.remove(2).unwrap().remove(4).unwrap();
        assert_eq!(n, Node::Leaf(1));
        assert!(n.remove(1).is_none());
    }

    #[test]
    fn troca_dois_terminais_de_lugar() {
        let mut n = grid();
        n.swap(1, 4);
        assert_eq!(n.leaves(), [4, 3, 2, 1]);
        n.swap(4, 99);
        assert_eq!(n.leaves(), [99, 3, 2, 1]);
    }

    /// Move a aba `from` para a posição `to` (contada sem ela), como no arrastar das abas.
    #[test]
    fn reordena_abas() {
        let mut abas = vec!["Prod", "Test", "Local"];
        super::super::tabs::move_item(&mut abas, 2, 0);
        assert_eq!(abas, ["Local", "Prod", "Test"]);
        super::super::tabs::move_item(&mut abas, 0, 2);
        assert_eq!(abas, ["Prod", "Test", "Local"]);
    }

    #[test]
    fn tres_empilhados_ficam_iguais() {
        // Monitor vertical: um terminal, dividido embaixo duas vezes.
        let mut n = Node::Leaf(1);
        n.split(1, 2, false);
        n.split(2, 3, false);
        n.equalize();
        let area = Rect::from_min_size(Pos2::ZERO, vec2(100.0, 300.0));
        let heights: Vec<f32> = n.rects(area).iter().map(|(_, r)| r.height()).collect();
        for h in heights {
            assert!((h - 100.0).abs() < 0.01, "{h}");
        }
        // A grade 2×2 continua em quatro quartos.
        let mut g = grid();
        g.equalize();
        for (_, r) in g.rects(area) {
            assert!((r.width() - 50.0).abs() < 0.01 && (r.height() - 150.0).abs() < 0.01);
        }
    }

    #[test]
    fn vizinhos_por_direcao() {
        let n = grid();
        assert_eq!(n.neighbor(1, Dir::Right), Some(2));
        assert_eq!(n.neighbor(1, Dir::Down), Some(3));
        assert_eq!(n.neighbor(4, Dir::Left), Some(3));
        assert_eq!(n.neighbor(4, Dir::Up), Some(2));
        assert_eq!(n.neighbor(1, Dir::Left), None);
        assert_eq!(n.neighbor(3, Dir::Down), None);
    }

    #[test]
    fn proporcao_pelo_divisor() {
        let mut n = grid();
        n.set_ratio(&[], 0.7);
        n.set_ratio(&[true], 0.02);
        match &n {
            Node::Split { ratio, b, .. } => {
                assert!((ratio - 0.7).abs() < 1e-6);
                assert!(
                    matches!(**b, Node::Split { ratio, .. } if (ratio - MIN_RATIO).abs() < 1e-6)
                );
            }
            _ => panic!("devia ser divisão"),
        }
    }

    #[test]
    fn grava_e_le_o_layout() {
        let n = grid();
        // Índices na lista de terminais: id 1 → 0, 2 → 1, 3 → 2, 4 → 3.
        let text = n.encode(&|id| Some(id as usize - 1)).unwrap();
        assert_eq!(text, "h(0.500,v(0.500,0,2),v(0.500,1,3))");
        let back = Node::decode(&text, &|i| Some(i as u64 + 1)).unwrap();
        assert_eq!(back, n);
        assert!(Node::decode("h(0.5,0)", &|i| Some(i as u64)).is_none());
        assert!(Node::decode("h(0.5,0,9)", &|i| (i < 2).then_some(i as u64)).is_none());
        assert_eq!(Node::decode("3", &|i| Some(i as u64)), Some(Node::Leaf(3)));
    }
}
