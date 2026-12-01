//! Fontes. A interface usa as fontes da identidade B_Attomic, embutidas no executável:
//! Inter (texto) e Geist Mono (menus, botões e rótulos). O terminal usa a Cascadia Mono do
//! Windows, que cobre os desenhos de caixa e os símbolos do Claude Code; o itálico do terminal
//! usa a Consolas Itálico (a Cascadia Mono do Windows não tem itálico).

use std::path::Path;
use std::sync::Arc;

use eframe::egui::{self, FontData, FontDefinitions, FontFamily};

const WINDOWS_FONTS: &str = r"C:\Windows\Fonts";

/// Família usada para o texto em itálico no terminal.
pub const MONO_ITALIC: &str = "mono-italic";
/// Mono da interface (rótulos de seção, atalhos, etiquetas).
pub const UI_MONO: &str = "ui-mono";
/// Mono um pouco mais forte, para botões e menus (como os botões do site).
pub const UI_MONO_MEDIUM: &str = "ui-mono-medium";
/// Títulos.
pub const HEADING: &str = "heading";

const EMBEDDED: [(&str, &[u8]); 4] = [
    ("inter", include_bytes!("../assets/fonts/Inter-Regular.ttf")),
    (
        "inter-semibold",
        include_bytes!("../assets/fonts/Inter-SemiBold.ttf"),
    ),
    (
        "geist-mono",
        include_bytes!("../assets/fonts/GeistMono-Regular.ttf"),
    ),
    (
        "geist-mono-medium",
        include_bytes!("../assets/fonts/GeistMono-Medium.ttf"),
    ),
];

fn load(defs: &mut FontDefinitions, name: &str, file: &str) -> bool {
    match std::fs::read(Path::new(WINDOWS_FONTS).join(file)) {
        Ok(bytes) => {
            defs.font_data
                .insert(name.to_owned(), Arc::new(FontData::from_owned(bytes)));
            true
        }
        Err(_) => false,
    }
}

pub fn install(ctx: &egui::Context) {
    let mut defs = FontDefinitions::default();
    for (name, bytes) in EMBEDDED {
        defs.font_data
            .insert(name.to_owned(), Arc::new(FontData::from_static(bytes)));
    }

    // Primeira fonte monoespaçada disponível para o terminal.
    let mono = [
        ("cascadia-mono", "CascadiaMono.ttf"),
        ("consolas", "consola.ttf"),
    ]
    .into_iter()
    .find(|(name, file)| load(&mut defs, name, file))
    .map(|(name, _)| name.to_owned());

    // Para o que as fontes principais não têm: acentos raros (Segoe UI), símbolos do
    // Claude Code (⏺, ✻, ⎿) e emojis.
    let fallbacks: Vec<String> = [
        ("segoe-ui", "segoeui.ttf"),
        ("segoe-symbol", "seguisym.ttf"),
        ("segoe-emoji", "seguiemj.ttf"),
    ]
    .into_iter()
    .filter(|(name, file)| load(&mut defs, name, file))
    .map(|(name, _)| name.to_owned())
    .collect();
    let defaults = defs
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();

    let family = |first: &[&str]| -> Vec<String> {
        let mut list: Vec<String> = first.iter().map(|s| (*s).to_owned()).collect();
        for name in fallbacks.iter().chain(&defaults) {
            if !list.contains(name) {
                list.push(name.clone());
            }
        }
        list
    };

    let terminal: Vec<String> = mono.iter().cloned().collect();
    let terminal_refs: Vec<&str> = terminal.iter().map(String::as_str).collect();
    let mono_list = family(&terminal_refs);
    defs.families
        .insert(FontFamily::Proportional, family(&["inter"]));
    defs.families.insert(
        FontFamily::Name(HEADING.into()),
        family(&["inter-semibold", "inter"]),
    );
    defs.families
        .insert(FontFamily::Name(UI_MONO.into()), family(&["geist-mono"]));
    defs.families.insert(
        FontFamily::Name(UI_MONO_MEDIUM.into()),
        family(&["geist-mono-medium", "geist-mono"]),
    );

    // Itálico primeiro; o que faltar nele vem da lista monoespaçada normal.
    let italic = load(&mut defs, "consolas-italic", "consolai.ttf")
        .then(|| "consolas-italic".to_owned())
        .or_else(|| mono.clone());
    let mut italic_list: Vec<String> = italic.into_iter().collect();
    for name in &mono_list {
        if !italic_list.contains(name) {
            italic_list.push(name.clone());
        }
    }
    defs.families.insert(FontFamily::Monospace, mono_list);
    defs.families
        .insert(FontFamily::Name(MONO_ITALIC.into()), italic_list);

    ctx.set_fonts(defs);
}
