//! O átomo B_Attomic: o "B" no núcleo e três elétrons nas órbitas, igual ao favicon do site.
//!
//! O desenho usa a mesma geometria do SVG (caixa de 32×32). O ícone da janela é rasterizado
//! aqui, sem bibliotecas; dentro do app, órbitas e elétrons são desenhados pelo egui (e
//! giram), e só o "B" vira uma textura.

use std::f32::consts::{PI, TAU};

use eframe::egui::{self, Color32, IconData, Pos2, Rect, Stroke, TextureHandle, pos2, vec2};

/// Contorno do "B" (mesmo `d` do SVG), com dois furos: preenchimento par-ímpar.
const B_PATH: &str = "M9.5 7H17C20 7 21.7 8.8 21.7 11.3C21.7 13 20.8 14.4 19.4 15.1C21.3 15.7 \
     22.5 17.3 22.5 19.4C22.5 22.6 20.4 25 16.9 25H9.5ZM13.1 10V14H16.5C17.7 14 18.4 13.2 18.4 \
     12C18.4 10.8 17.7 10 16.5 10ZM13.1 17V22H16.8C18.3 22 19.1 21.1 19.1 19.5C19.1 17.9 18.3 17 \
     16.8 17Z";

const BG: [u8; 3] = [0x18, 0x18, 0x18];
const ACCENT: [u8; 3] = [0xf7, 0xf4, 0xbe];
const B_FILL: [u8; 3] = [0xf2, 0xf2, 0xf2];

/// Inclinação das três órbitas: ±30° e a vertical.
const ORBITS: [f32; 3] = [PI / 6.0, -PI / 6.0, PI / 2.0];
const PHASES: [f32; 3] = [0.0, TAU / 3.0, 2.0 * TAU / 3.0];
const RX: f32 = 12.5;
const RY: f32 = 4.6;
const ELECTRON_R: f32 = 2.2;
const ORBIT_WIDTH: f32 = 1.3;
const B_OUTLINE: f32 = 1.2;
/// Uma volta dos elétrons, em segundos.
const PERIOD: f32 = 2.4;
/// Ângulo do quadro parado (o mesmo do SVG).
const START: f32 = 206.0 * PI / 180.0;

/// Contornos do "B" já achatados em polígonos (caixa de 32×32).
fn b_contours() -> Vec<Vec<(f32, f32)>> {
    let mut tokens = Vec::new();
    let mut number = String::new();
    for ch in B_PATH.chars() {
        if ch.is_ascii_digit() || ch == '.' || ch == '-' {
            number.push(ch);
            continue;
        }
        if !number.is_empty() {
            tokens.push(Err(number.parse::<f32>().expect("número do caminho")));
            number.clear();
        }
        if ch.is_ascii_alphabetic() {
            tokens.push(Ok(ch));
        }
    }

    let mut contours = Vec::new();
    let mut current: Vec<(f32, f32)> = Vec::new();
    let mut pos = (0.0, 0.0);
    let mut i = 0;
    let num = |i: &mut usize| -> f32 {
        *i += 1;
        match tokens[*i - 1] {
            Err(n) => n,
            Ok(_) => panic!("caminho do B malformado"),
        }
    };
    while i < tokens.len() {
        let Ok(cmd) = tokens[i] else {
            panic!("caminho do B malformado");
        };
        i += 1;
        match cmd {
            'M' => {
                pos = (num(&mut i), num(&mut i));
                current = vec![pos];
            }
            'H' => {
                pos.0 = num(&mut i);
                current.push(pos);
            }
            'V' => {
                pos.1 = num(&mut i);
                current.push(pos);
            }
            'C' => {
                let c1 = (num(&mut i), num(&mut i));
                let c2 = (num(&mut i), num(&mut i));
                let end = (num(&mut i), num(&mut i));
                for s in 1..=12 {
                    let t = s as f32 / 12.0;
                    let u = 1.0 - t;
                    let x = u * u * u * pos.0
                        + 3.0 * u * u * t * c1.0
                        + 3.0 * u * t * t * c2.0
                        + t * t * t * end.0;
                    let y = u * u * u * pos.1
                        + 3.0 * u * u * t * c1.1
                        + 3.0 * u * t * t * c2.1
                        + t * t * t * end.1;
                    current.push((x, y));
                }
                pos = end;
            }
            'Z' => contours.push(std::mem::take(&mut current)),
            other => panic!("comando {other} não suportado no caminho do B"),
        }
    }
    contours
}

fn segment_distance(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (abx, aby) = (b.0 - a.0, b.1 - a.1);
    let (apx, apy) = (p.0 - a.0, p.1 - a.1);
    let len = abx * abx + aby * aby;
    let t = if len > 0.0 {
        ((apx * abx + apy * aby) / len).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (dx, dy) = (apx - abx * t, apy - aby * t);
    (dx * dx + dy * dy).sqrt()
}

/// O "B" pronto para consulta: dentro (par-ímpar) e distância até a borda.
struct Glyph {
    contours: Vec<Vec<(f32, f32)>>,
}

impl Glyph {
    fn new() -> Self {
        Self {
            contours: b_contours(),
        }
    }

    fn inside(&self, p: (f32, f32)) -> bool {
        let mut inside = false;
        for c in &self.contours {
            for k in 0..c.len() {
                let (a, b) = (c[k], c[(k + 1) % c.len()]);
                if (a.1 > p.1) != (b.1 > p.1) && p.0 < a.0 + (p.1 - a.1) / (b.1 - a.1) * (b.0 - a.0)
                {
                    inside = !inside;
                }
            }
        }
        inside
    }

    fn distance(&self, p: (f32, f32)) -> f32 {
        let mut best = f32::MAX;
        for c in &self.contours {
            for k in 0..c.len() {
                best = best.min(segment_distance(p, c[k], c[(k + 1) % c.len()]));
            }
        }
        best
    }

    /// Cor do "B" num ponto: preenchimento, contorno escuro por fora, ou nada.
    fn sample(&self, p: (f32, f32)) -> Option<[u8; 3]> {
        if !(8.5..=23.5).contains(&p.0) || !(6.0..=26.0).contains(&p.1) {
            return None;
        }
        if self.inside(p) {
            Some(B_FILL)
        } else if self.distance(p) <= B_OUTLINE / 2.0 {
            Some(BG)
        } else {
            None
        }
    }
}

/// Posição (na caixa de 32×32) e se está na frente do "B", para cada elétron.
fn electrons(theta: f32) -> [((f32, f32), bool); 3] {
    std::array::from_fn(|k| {
        let r = ORBITS[k];
        let a = theta + PHASES[k];
        let (x, y) = (RX * a.cos(), RY * a.sin());
        (
            (
                16.0 + x * r.cos() - y * r.sin(),
                16.0 + x * r.sin() + y * r.cos(),
            ),
            a.sin() > 0.0,
        )
    })
}

/// Distância aproximada até a elipse de uma órbita (no referencial da órbita).
fn orbit_distance(p: (f32, f32), r: f32) -> f32 {
    let (dx, dy) = (p.0 - 16.0, p.1 - 16.0);
    let (x, y) = (dx * r.cos() + dy * r.sin(), -dx * r.sin() + dy * r.cos());
    let k = ((x / RX).powi(2) + (y / RY).powi(2)).sqrt();
    if k == 0.0 {
        return RY;
    }
    // Ponto da elipse na mesma direção, e a distância a ele corrigida pelo gradiente.
    let f = k - 1.0;
    let gx = 2.0 * x / (RX * RX);
    let gy = 2.0 * y / (RY * RY);
    let g = (gx * gx + gy * gy).sqrt() / (2.0 * k).max(1e-3);
    (f / g.max(1e-3)).abs()
}

fn blend(dst: [f32; 3], src: [u8; 3], alpha: f32) -> [f32; 3] {
    std::array::from_fn(|i| dst[i] * (1.0 - alpha) + src[i] as f32 * alpha)
}

/// Ícone da janela: o átomo parado sobre o quadrado escuro de cantos arredondados.
pub fn app_icon() -> IconData {
    IconData {
        rgba: render(64),
        width: 64,
        height: 64,
    }
}

/// O logo em PNG (`size`×`size`), para o README e afins.
pub fn png(size: u32) -> Result<Vec<u8>, String> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::write_buffer_with_format(
        &mut out,
        &render(size as usize),
        size,
        size,
        image::ExtendedColorType::Rgba8,
        image::ImageFormat::Png,
    )
    .map_err(|e| e.to_string())?;
    Ok(out.into_inner())
}

/// O ícone em RGBA, `size`×`size`.
fn render(size: usize) -> Vec<u8> {
    const SS: usize = 3;
    let glyph = Glyph::new();
    let es = electrons(START);
    let scale = 32.0 / size as f32;
    let mut rgba = Vec::with_capacity(size * size * 4);

    for py in 0..size {
        for px in 0..size {
            let mut color = [0.0f32; 3];
            let mut coverage = 0.0;
            for sy in 0..SS {
                for sx in 0..SS {
                    let p = (
                        (px as f32 + (sx as f32 + 0.5) / SS as f32) * scale,
                        (py as f32 + (sy as f32 + 0.5) / SS as f32) * scale,
                    );
                    // Quadrado de 32×32 com cantos de raio 7.
                    let q = ((p.0 - 16.0).abs() - 9.0, (p.1 - 16.0).abs() - 9.0);
                    let outside = (q.0.max(0.0).powi(2) + q.1.max(0.0).powi(2)).sqrt();
                    if outside + q.0.max(q.1).min(0.0) > 7.0 {
                        continue;
                    }
                    let mut c = BG.map(f32::from);
                    for r in ORBITS {
                        if orbit_distance(p, r) <= ORBIT_WIDTH / 2.0 {
                            c = blend(c, ACCENT, 0.5);
                        }
                    }
                    let on_electron = |front: bool| {
                        es.iter()
                            .any(|(e, f)| *f == front && (p.0 - e.0).hypot(p.1 - e.1) <= ELECTRON_R)
                    };
                    if on_electron(false) {
                        c = ACCENT.map(f32::from);
                    }
                    if let Some(b) = glyph.sample(p) {
                        c = b.map(f32::from);
                    }
                    if on_electron(true) {
                        c = ACCENT.map(f32::from);
                    }
                    for i in 0..3 {
                        color[i] += c[i];
                    }
                    coverage += 1.0;
                }
            }
            let n = (SS * SS) as f32;
            if coverage > 0.0 {
                rgba.extend(color.map(|v| (v / coverage).round() as u8));
                rgba.push((coverage / n * 255.0).round() as u8);
            } else {
                rgba.extend([0, 0, 0, 0]);
            }
        }
    }
    rgba
}

/// Arquivo `.ico` do Windows (16 a 256 px), para atalhos e para o instalador.
pub fn ico() -> Vec<u8> {
    const SIZES: [usize; 5] = [16, 32, 48, 64, 256];
    let images: Vec<Vec<u8>> = SIZES
        .iter()
        .map(|&size| {
            let rgba = render(size);
            let mask_row = size.div_ceil(32) * 4;
            let mut bmp = Vec::new();
            for v in [40u32, size as u32, 2 * size as u32] {
                bmp.extend(v.to_le_bytes());
            }
            bmp.extend(1u16.to_le_bytes());
            bmp.extend(32u16.to_le_bytes());
            bmp.extend([0u8; 24]);
            // Linhas de baixo para cima, em BGRA.
            for y in (0..size).rev() {
                for x in 0..size {
                    let i = (y * size + x) * 4;
                    bmp.extend([rgba[i + 2], rgba[i + 1], rgba[i], rgba[i + 3]]);
                }
            }
            bmp.extend(std::iter::repeat_n(0u8, mask_row * size));
            bmp
        })
        .collect();

    let mut out = Vec::new();
    out.extend([0u8, 0, 1, 0]);
    out.extend((SIZES.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * SIZES.len();
    for (size, image) in SIZES.iter().zip(&images) {
        let side = if *size >= 256 { 0 } else { *size as u8 };
        out.extend([side, side, 0, 0]);
        out.extend(1u16.to_le_bytes());
        out.extend(32u16.to_le_bytes());
        out.extend((image.len() as u32).to_le_bytes());
        out.extend((offset as u32).to_le_bytes());
        offset += image.len();
    }
    for image in images {
        out.extend(image);
    }
    out
}

/// O "B" (com o contorno escuro) numa imagem quadrada que cobre a caixa de 32×32 inteira.
fn b_image(size: usize) -> egui::ColorImage {
    const SS: usize = 2;
    let glyph = Glyph::new();
    let scale = 32.0 / size as f32;
    let mut pixels = Vec::with_capacity(size * size);
    for py in 0..size {
        for px in 0..size {
            let mut color = [0.0f32; 3];
            let mut hits = 0.0;
            for sy in 0..SS {
                for sx in 0..SS {
                    let p = (
                        (px as f32 + (sx as f32 + 0.5) / SS as f32) * scale,
                        (py as f32 + (sy as f32 + 0.5) / SS as f32) * scale,
                    );
                    if let Some(c) = glyph.sample(p) {
                        for i in 0..3 {
                            color[i] += c[i] as f32;
                        }
                        hits += 1.0;
                    }
                }
            }
            let alpha = hits / (SS * SS) as f32;
            pixels.push(if hits > 0.0 {
                let [r, g, b] = color.map(|v| (v / hits).round() as u8);
                Color32::from_rgba_unmultiplied(r, g, b, (alpha * 255.0).round() as u8)
            } else {
                Color32::TRANSPARENT
            });
        }
    }
    egui::ColorImage::new([size, size], pixels)
}

/// Logo desenhado dentro do app. Guarda a textura do "B".
pub struct Logo {
    b: TextureHandle,
}

impl Logo {
    pub fn new(ctx: &egui::Context) -> Self {
        Self {
            b: ctx.load_texture("battomic-b", b_image(128), egui::TextureOptions::LINEAR),
        }
    }

    /// Desenha o átomo em `rect` (quadrado). `time`: segundos de animação (`None` = parado).
    pub fn paint(&self, painter: &egui::Painter, rect: Rect, time: Option<f64>) {
        let scale = rect.width() / 32.0;
        let at = |x: f32, y: f32| -> Pos2 { rect.min + vec2(x * scale, y * scale) };
        let accent = Color32::from_rgb(ACCENT[0], ACCENT[1], ACCENT[2]);
        let orbit = Stroke::new((ORBIT_WIDTH * scale).max(1.0), accent.gamma_multiply(0.5));
        for r in ORBITS {
            let points: Vec<Pos2> = (0..=64)
                .map(|i| {
                    let a = i as f32 / 64.0 * TAU;
                    let (x, y) = (RX * a.cos(), RY * a.sin());
                    at(
                        16.0 + x * r.cos() - y * r.sin(),
                        16.0 + x * r.sin() + y * r.cos(),
                    )
                })
                .collect();
            painter.add(egui::Shape::line(points, orbit));
        }
        let theta = START + time.map_or(0.0, |t| (t as f32 / PERIOD).fract() * TAU);
        let es = electrons(theta);
        let dot = |front: bool| {
            for ((x, y), f) in es {
                if f == front {
                    painter.circle_filled(at(x, y), ELECTRON_R * scale, accent);
                }
            }
        };
        dot(false);
        painter.image(
            self.b.id(),
            rect,
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            Color32::WHITE,
        );
        dot(true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn b_tem_tres_contornos_e_furos() {
        let glyph = Glyph::new();
        assert_eq!(glyph.contours.len(), 3);
        // Haste do B (cheia), furo de cima, furo de baixo e fora.
        assert!(glyph.inside((11.0, 16.0)));
        assert!(!glyph.inside((15.0, 12.0)));
        assert!(!glyph.inside((15.0, 19.5)));
        assert!(!glyph.inside((5.0, 5.0)));
    }

    #[test]
    fn icone_tem_fundo_e_cantos_transparentes() {
        let icon = app_icon();
        assert_eq!(icon.rgba.len(), 64 * 64 * 4);
        assert_eq!(icon.rgba[3], 0, "canto deveria ser transparente");
        let center = (32 * 64 + 22) * 4;
        assert_eq!(icon.rgba[center + 3], 255);
    }

    #[test]
    fn ico_tem_os_cinco_tamanhos() {
        let ico = ico();
        assert_eq!(&ico[..6], &[0, 0, 1, 0, 5, 0]);
        let last = 6 + 16 * 4;
        assert_eq!(ico[last], 0, "256 px é gravado como 0");
        let offset = u32::from_le_bytes(ico[last + 12..last + 16].try_into().unwrap()) as usize;
        let len = u32::from_le_bytes(ico[last + 8..last + 12].try_into().unwrap()) as usize;
        assert_eq!(offset + len, ico.len());
    }
}
