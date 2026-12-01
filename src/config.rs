//! Perfis (`profiles.toml`) e estado salvo entre execuções (`state.toml`).
//!
//! Os dois ficam em `%APPDATA%\battomic-desk\`, fora do repositório. O arquivo de perfis
//! pode ser editado à mão: o app percebe a mudança e recarrega.

use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};

/// Nome técnico do app (pastas, executável). O nome visível é "B_Attomic Desk".
pub const APP_ID: &str = "battomic-desk";

fn data_root() -> PathBuf {
    if let Some(dir) = std::env::var_os("APPDATA") {
        return PathBuf::from(dir);
    }
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_default();
    home.join(".config")
}

/// Pasta de dados do app.
pub fn app_dir() -> PathBuf {
    data_root().join(APP_ID)
}

pub fn profiles_path() -> PathBuf {
    app_dir().join("profiles.toml")
}

fn state_path() -> PathBuf {
    app_dir().join("state.toml")
}

fn is_false(b: &bool) -> bool {
    !*b
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Profile {
    pub name: String,
    /// Terminal neste computador (PowerShell), sem SSH.
    #[serde(skip_serializing_if = "is_false")]
    pub local: bool,
    /// Alias do `~/.ssh/config` (ou `usuario@ip`). Vazio nos perfis locais.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub host: String,
    /// Grupo do perfil no painel (por exemplo, o cliente dono das VPS).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    /// Cor no formato `#rrggbb`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Pede confirmação antes de abrir.
    #[serde(skip_serializing_if = "is_false")]
    pub confirm: bool,
    /// Fora da lista do painel (continua no arquivo e aparece em "Mostrar perfis ocultos").
    #[serde(skip_serializing_if = "is_false")]
    pub hidden: bool,
    /// Sessão tmux que sobrevive a quedas de conexão e ao fechar o app. Vazio = sim (só
    /// `persistent = false` desliga). Perfis do Claude sempre são persistentes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub persistent: Option<bool>,
    /// Se presente, o perfil abre o Claude Code.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub claude: Option<ClaudeOpts>,
}

impl Profile {
    pub fn is_persistent(&self) -> bool {
        !self.local && (self.persistent != Some(false) || self.claude.is_some())
    }

    /// Perfil de servidor com valores iniciais: produção em vermelho e pedindo confirmação.
    pub fn for_host(host: &str, group: Option<String>, index: usize) -> Self {
        let prod = host.to_lowercase().contains("prod");
        let color = if prod {
            "#e06c75"
        } else {
            DEFAULT_COLORS[index % DEFAULT_COLORS.len()]
        };
        Self {
            name: host.to_owned(),
            host: host.to_owned(),
            group,
            color: Some(color.into()),
            confirm: prod,
            ..Default::default()
        }
    }
}

/// Garante um perfil local (o terminal deste computador), sempre no topo do painel.
fn ensure_local(profiles: &mut Vec<Profile>) {
    if profiles.iter().any(|p| p.local) {
        return;
    }
    let name = ["Local", "Este PC", "Local (PC)"]
        .into_iter()
        .find(|n| !profiles.iter().any(|p| p.name == *n))
        .unwrap_or("Terminal local");
    profiles.insert(
        0,
        Profile {
            name: name.into(),
            local: true,
            color: Some("#b1b1b1".into()),
            ..Default::default()
        },
    );
}

/// Grupos na ordem em que aparecem no arquivo.
pub fn groups(profiles: &[Profile]) -> Vec<String> {
    let mut groups: Vec<String> = Vec::new();
    for g in profiles.iter().filter_map(|p| p.group.as_ref()) {
        if !groups.contains(g) {
            groups.push(g.clone());
        }
    }
    groups
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ClaudeOpts {
    /// `--permission-mode`: manual, acceptEdits, plan, auto, dontAsk, bypassPermissions.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub permission: Option<String>,
    /// `--model`: opus, sonnet, haiku, fable ou o nome completo.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// `--effort`: low, medium, high, xhigh, max.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// `--append-system-prompt`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
    /// Skills locais (`~/.claude/skills`) marcadas por padrão.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub skills: Vec<String>,
    /// Skills do servidor desligadas por padrão.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub block_skills: Vec<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct ProfilesFile {
    #[serde(rename = "profile")]
    profiles: Vec<Profile>,
}

const HEADER: &str = "\
# Perfis do B_Attomic Desk. Pode editar aqui ou pela tela do app: um reflete o outro.
# Ao salvar pela tela, só os valores mudam: seus comentários continuam aqui.
# Exemplo comentado: https://github.com/BAttomic/battomic-desk/blob/main/examples/profiles.example.toml

";

const DEFAULT_COLORS: [&str; 6] = [
    "#61afef", "#98c379", "#c678dd", "#e5c07b", "#56b6c2", "#d19a66",
];

/// Perfis carregados do disco, recarregados quando o arquivo muda.
pub struct ProfileStore {
    pub profiles: Vec<Profile>,
    /// Erro de leitura do arquivo (os perfis anteriores continuam valendo).
    pub error: Option<String>,
    path: PathBuf,
    mtime: Option<SystemTime>,
    last_check: Instant,
}

impl ProfileStore {
    /// Carrega os perfis. Na primeira execução cria o perfil local e um perfil de shell por
    /// host do `~/.ssh/config`.
    pub fn load(ssh_hosts: &[String]) -> Self {
        let path = profiles_path();
        let mut store = Self {
            profiles: Vec::new(),
            error: None,
            path,
            mtime: None,
            last_check: Instant::now(),
        };
        if store.path.exists() {
            store.reload();
        } else {
            store.profiles = ssh_hosts
                .iter()
                .enumerate()
                .map(|(i, host)| Profile::for_host(host, None, i))
                .collect();
            ensure_local(&mut store.profiles);
            if let Err(e) = store.save() {
                store.error = Some(format!(
                    "Não foi possível criar {}: {e}",
                    store.path.display()
                ));
            }
        }
        store
    }

    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    fn file_mtime(&self) -> Option<SystemTime> {
        std::fs::metadata(&self.path)
            .and_then(|m| m.modified())
            .ok()
    }

    fn reload(&mut self) {
        self.mtime = self.file_mtime();
        match std::fs::read_to_string(&self.path) {
            Ok(text) => match parse(&text) {
                Ok(mut profiles) => {
                    // Sem perfil local no arquivo: ele continua no painel e é gravado no
                    // próximo salvamento.
                    ensure_local(&mut profiles);
                    self.profiles = profiles;
                    self.error = None;
                }
                Err(e) => self.error = Some(e),
            },
            Err(e) => self.error = Some(format!("Não foi possível ler o arquivo de perfis: {e}")),
        }
    }

    /// Confere (no máximo uma vez por segundo) se o arquivo mudou. Devolve `true` se recarregou.
    pub fn poll(&mut self) -> bool {
        if self.last_check.elapsed() < Duration::from_secs(1) {
            return false;
        }
        self.last_check = Instant::now();
        let mtime = self.file_mtime();
        if mtime.is_some() && mtime != self.mtime {
            self.reload();
            return true;
        }
        false
    }

    pub fn save(&mut self) -> std::io::Result<()> {
        self.save_renamed(None)
    }

    /// Salva mantendo comentários e formatação do arquivo. `renamed` é (nome antigo, novo)
    /// quando um perfil mudou de nome, para os comentários dele irem junto.
    pub fn save_renamed(&mut self, renamed: Option<(&str, &str)>) -> std::io::Result<()> {
        let file = ProfilesFile {
            profiles: self.profiles.clone(),
        };
        let body = toml::to_string_pretty(&file).map_err(std::io::Error::other)?;
        let current = std::fs::read_to_string(&self.path).ok();
        let text = current
            .as_deref()
            .and_then(|old| merge_toml(old, &body, renamed))
            .filter(|merged| parse(merged).ok().as_ref() == Some(&self.profiles))
            .unwrap_or_else(|| format!("{HEADER}{body}"));
        write_atomic(&self.path, &text)?;
        self.mtime = self.file_mtime();
        self.error = None;
        Ok(())
    }

    pub fn get(&self, name: &str) -> Option<&Profile> {
        self.profiles.iter().find(|p| p.name == name)
    }
}

fn parse(text: &str) -> Result<Vec<Profile>, String> {
    let mut file: ProfilesFile = toml::from_str(text).map_err(|e| e.to_string())?;
    for (i, p) in file.profiles.iter().enumerate() {
        if p.name.trim().is_empty() {
            return Err(format!("o perfil nº {} está sem `name`", i + 1));
        }
        if p.local {
            if !p.host.trim().is_empty() {
                return Err(format!(
                    "o perfil \"{}\" é local (`local = true`) e não usa `host`",
                    p.name
                ));
            }
            if p.claude.is_some() || p.persistent.is_some() {
                return Err(format!(
                    "o perfil \"{}\" é local: ele abre só o PowerShell, sem `claude` nem \
                     `persistent`",
                    p.name
                ));
            }
        } else if p.host.trim().is_empty() {
            return Err(format!("o perfil \"{}\" está sem `host`", p.name));
        }
        if file.profiles[..i].iter().any(|o| o.name == p.name) {
            return Err(format!("há dois perfis chamados \"{}\"", p.name));
        }
    }
    for p in &mut file.profiles {
        p.group = p
            .group
            .take()
            .map(|g| g.trim().to_owned())
            .filter(|g| !g.is_empty() && !p.local);
    }
    Ok(file.profiles)
}

/// Aplica os perfis novos (`new`, TOML gerado) sobre o arquivo atual (`old`), mexendo só no
/// que mudou. Comentários e a ordem das chaves de cada perfil são mantidos.
fn merge_toml(old: &str, new: &str, renamed: Option<(&str, &str)>) -> Option<String> {
    use toml_edit::{ArrayOfTables, DocumentMut, Item, Table};

    let mut doc: DocumentMut = old.parse().ok()?;
    let new_doc: DocumentMut = new.parse().ok()?;
    let name_of = |t: &Table| t.get("name").and_then(Item::as_str).map(str::to_owned);
    let old_profiles: Vec<Table> = doc
        .get("profile")
        .and_then(Item::as_array_of_tables)
        .map(|a| a.iter().cloned().collect())
        .unwrap_or_default();

    let mut result = ArrayOfTables::new();
    if let Some(profiles) = new_doc.get("profile").and_then(Item::as_array_of_tables) {
        for new_table in profiles.iter() {
            let name = name_of(new_table);
            let previous_name = match (renamed, name.as_deref()) {
                (Some((from, to)), Some(n)) if n == to => Some(from.to_owned()),
                _ => name,
            };
            match old_profiles.iter().find(|t| name_of(t) == previous_name) {
                Some(old_table) => {
                    let mut table = old_table.clone();
                    merge_table(&mut table, new_table);
                    result.push(table);
                }
                None => result.push(new_table.clone()),
            }
        }
    }
    // O comentário do topo do arquivo fica no primeiro `[[profile]]`: se outro perfil passou
    // a ser o primeiro (o local, por exemplo), o comentário vai junto para o topo.
    let lead = old_profiles
        .first()
        .map(|t| (name_of(t), t.decor().prefix().cloned()));
    if let Some((old_first, Some(prefix))) = lead
        && result.get(0).map(name_of) != Some(old_first.clone())
    {
        if let Some(moved) = result
            .iter_mut()
            .find(|t| name_of(t) == old_first && old_first.is_some())
        {
            moved.decor_mut().set_prefix("\n");
        }
        if let Some(first) = result.get_mut(0) {
            first.decor_mut().set_prefix(prefix);
        }
    }
    if result.is_empty() {
        doc.remove("profile");
    } else {
        doc.insert("profile", Item::ArrayOfTables(result));
    }
    let mut next = 0;
    renumber(doc.as_table_mut(), &mut next);
    Some(doc.to_string())
}

fn merge_table(old: &mut toml_edit::Table, new: &toml_edit::Table) {
    use toml_edit::Item;

    let stale: Vec<String> = old
        .iter()
        .map(|(k, _)| k.to_owned())
        .filter(|k| !new.contains_key(k))
        .collect();
    for key in stale {
        old.remove(&key);
    }
    for (key, new_item) in new.iter() {
        let same_kind = matches!(
            (old.get(key), new_item),
            (Some(Item::Table(_)), Item::Table(_)) | (Some(Item::Value(_)), Item::Value(_))
        );
        if !same_kind {
            old.insert(key, new_item.clone());
            continue;
        }
        match (old.get_mut(key), new_item) {
            (Some(Item::Table(old_table)), Item::Table(new_table)) => {
                merge_table(old_table, new_table)
            }
            (Some(Item::Value(old_value)), Item::Value(new_value)) => {
                // Compara o valor, não a escrita: 'Prod' e "Prod" são iguais.
                let meaning = |v: &toml_edit::Value| {
                    let mut v = v.clone();
                    v.decor_mut().clear();
                    toml::from_str::<toml::Table>(&format!("v = {v}")).ok()
                };
                let old_meaning = meaning(old_value);
                if old_meaning.is_none() || old_meaning != meaning(new_value) {
                    // Troca o valor, mas mantém o comentário que estava na mesma linha.
                    let decor = old_value.decor().clone();
                    *old_value = new_value.clone();
                    *old_value.decor_mut() = decor;
                }
            }
            _ => {}
        }
    }
}

/// Renumera a posição das tabelas na ordem em que aparecem, para `[profile.claude]`
/// sair logo abaixo do seu `[[profile]]`.
fn renumber(table: &mut toml_edit::Table, next: &mut isize) {
    use toml_edit::Item;

    for (_, item) in table.iter_mut() {
        match item {
            Item::Table(t) => {
                t.set_position(Some(*next));
                *next += 1;
                renumber(t, next);
            }
            Item::ArrayOfTables(array) => {
                for t in array.iter_mut() {
                    t.set_position(Some(*next));
                    *next += 1;
                    renumber(t, next);
                }
            }
            _ => {}
        }
    }
}

fn write_atomic(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

/// Abas abertas na última execução.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedState {
    pub active: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_size: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected: Option<String>,
    #[serde(skip_serializing_if = "is_false")]
    pub hide_sidebar: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub show_hidden: bool,
    /// Aba ativa (cada aba pode ter vários terminais).
    #[serde(skip_serializing_if = "is_zero")]
    pub active_view: usize,
    /// Divisão de cada aba, com os terminais pelo índice em `tab` (ex.: `h(0.500,0,1)`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub layouts: Vec<String>,
    /// Nome dado a cada aba, na mesma ordem de `layouts` (vazio = automático).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tab_names: Vec<String>,
    /// Grupos recolhidos no painel.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub collapsed: Vec<String>,
    #[serde(rename = "tab")]
    pub tabs: Vec<SavedTab>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedTab {
    pub profile: String,
    /// Arquivo com o texto da tela, para terminais que não sobrevivem ao fechar o app
    /// (o local e os shells marcados como não persistentes).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub history: Option<String>,
    /// Nome da sessão tmux, para perfis persistentes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
}

impl SavedState {
    pub fn load() -> Self {
        std::fs::read_to_string(state_path())
            .ok()
            .and_then(|t| toml::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> std::io::Result<()> {
        let body = toml::to_string_pretty(self).map_err(std::io::Error::other)?;
        write_atomic(
            &state_path(),
            &format!(
                "# Abas abertas na última execução do B_Attomic Desk (gerado pelo app).\n\n{body}"
            ),
        )
    }
}

fn settings_path() -> PathBuf {
    app_dir().join("settings.toml")
}

/// Preferências do app (`settings.toml`). Por enquanto, os atalhos de teclado.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Ação → atalho (`"Ctrl+Shift+T"`); texto vazio deixa a ação sem atalho.
    pub keys: std::collections::BTreeMap<String, String>,
}

impl Settings {
    /// Lê o arquivo. Devolve também o erro, se ele existir mas estiver quebrado.
    pub fn load() -> (Self, Option<String>) {
        match std::fs::read_to_string(settings_path()) {
            Ok(text) => match toml::from_str(&text) {
                Ok(settings) => (settings, None),
                Err(e) => (
                    Self::default(),
                    Some(format!("settings.toml com erro: {e}")),
                ),
            },
            Err(_) => (Self::default(), None),
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        let body = toml::to_string_pretty(self).map_err(std::io::Error::other)?;
        write_atomic(
            &settings_path(),
            &format!(
                "# Preferências do B_Attomic Desk. Os atalhos também podem ser trocados em\n\
                 # Ajuda > Atalhos do teclado. Texto vazio deixa a ação sem atalho.\n\n{body}"
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exemplo_do_repositorio_e_valido() {
        let text = include_str!("../examples/profiles.example.toml");
        let profiles = parse(text).expect("exemplo válido");
        assert_eq!(profiles.len(), 4);
        assert!(profiles[0].local && profiles[0].host.is_empty());
        assert!(profiles[1].claude.is_none() && profiles[1].is_persistent());
        let claude = profiles[2].claude.as_ref().expect("perfil do Claude");
        assert_eq!(claude.skills, ["security-audit"]);
        assert!(profiles[3].is_persistent());
        assert_eq!(groups(&profiles), ["Cliente A"]);
    }

    #[test]
    fn perfil_local_e_grupos() {
        // Sem perfil local no arquivo: entra um no topo, sem trocar o nome de ninguém.
        let mut profiles =
            parse("[[profile]]\nname='Local'\nhost='x'\ngroup=' Cliente A '\n").unwrap();
        assert_eq!(profiles[0].group.as_deref(), Some("Cliente A"));
        ensure_local(&mut profiles);
        assert!(profiles[0].local && profiles[0].name == "Este PC");
        assert!(!profiles[0].is_persistent());
        ensure_local(&mut profiles);
        assert_eq!(profiles.len(), 2);

        // O perfil local volta para o arquivo do jeito esperado.
        let text = toml::to_string_pretty(&ProfilesFile {
            profiles: profiles.clone(),
        })
        .unwrap();
        assert!(text.contains("local = true") && !text.contains("host = \"\""));
        assert_eq!(parse(&text).unwrap(), profiles);

        assert!(parse("[[profile]]\nname='a'\nlocal=true\nhost='x'\n").is_err());
        assert!(parse("[[profile]]\nname='a'\nlocal=true\npersistent=true\n").is_err());
        assert!(
            parse("[[profile]]\nname='a'\ngroup=''\nhost='x'\n").unwrap()[0]
                .group
                .is_none()
        );
    }

    #[test]
    fn ida_e_volta_no_toml() {
        let file = ProfilesFile {
            profiles: vec![Profile {
                name: "Teste".into(),
                host: "teste".into(),
                cwd: Some("/srv".into()),
                claude: Some(ClaudeOpts {
                    instructions: Some("linha 1\nlinha \"2\"".into()),
                    ..Default::default()
                }),
                ..Default::default()
            }],
        };
        let text = toml::to_string_pretty(&file).unwrap();
        assert_eq!(parse(&text).unwrap(), file.profiles);
    }

    #[test]
    fn salvar_mantem_comentarios() {
        let old = "# meus perfis

# produção!
[[profile]]
name = 'Prod'  # nome curto
host = 'prod'

# teste
[[profile]]
name = 'Teste'
host = 'teste'
";
        let mut profiles = parse(old).unwrap();
        profiles[0].host = "prod-novo".into();
        profiles[0].claude = Some(ClaudeOpts {
            model: Some("opus".into()),
            ..Default::default()
        });
        profiles[1].name = "Testes".into();
        let body = toml::to_string_pretty(&ProfilesFile {
            profiles: profiles.clone(),
        })
        .unwrap();

        let merged = merge_toml(old, &body, Some(("Teste", "Testes"))).unwrap();
        assert_eq!(parse(&merged).unwrap(), profiles);
        for comment in ["# meus perfis", "# produção!", "# nome curto", "# teste"] {
            assert!(merged.contains(comment), "sumiu {comment:?}:\n{merged}");
        }
        let claude = merged.find("[profile.claude]").unwrap();
        let second = merged.rfind("[[profile]]").unwrap();
        assert!(claude < second, "[profile.claude] fora do lugar:\n{merged}");
    }

    #[test]
    fn perfil_local_novo_entra_abaixo_do_cabecalho() {
        let old = "# cabeçalho do arquivo\n\n[[profile]]\nname = 'Prod'\nhost = 'prod'\n";
        let mut profiles = parse(old).unwrap();
        ensure_local(&mut profiles);
        let body = toml::to_string_pretty(&ProfilesFile {
            profiles: profiles.clone(),
        })
        .unwrap();
        let merged = merge_toml(old, &body, None).unwrap();
        assert_eq!(parse(&merged).unwrap(), profiles);
        let header = merged.find("# cabeçalho").unwrap();
        let local = merged.find("name = \"Local\"").unwrap();
        let prod = merged.find("name = 'Prod'").unwrap();
        assert!(header < local && local < prod, "ordem errada:\n{merged}");
    }

    #[test]
    fn recusa_nomes_repetidos_e_campos_errados() {
        let dup = "[[profile]]\nname='a'\nhost='x'\n[[profile]]\nname='a'\nhost='y'\n";
        assert!(parse(dup).unwrap_err().contains("dois perfis"));
        assert!(parse("[[profile]]\nname='a'\nhost='x'\ncolour='#fff'\n").is_err());
    }
}
