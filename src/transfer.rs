//! Transferências de arquivos entre este PC e as VPS, ou entre duas VPS (passando pelo PC).
//!
//! Nada é enviado sem o usuário confirmar. Os Claudes só deixam pedidos (`*.req`) numa pasta
//! de fila no servidor; o app lê a pasta, mostra cada pedido com origem, destino e prévia, e
//! só roda o `scp` quando o usuário clica em Enviar. Depois, o pedido vira `*.done` com o
//! resultado, para o Claude saber o que aconteceu.

use std::path::{Path, PathBuf};

use serde::Deserialize;

/// Pasta de fila no servidor, relativa ao `$HOME`.
pub const OUTBOX: &str = ".cache/battomic-desk/outbox";
/// Pedidos maiores que isso são ignorados (um pedido é um TOML de poucas linhas).
pub const MAX_REQUEST: usize = 16 * 1024;
/// Prévia de texto: quantos bytes do começo do arquivo.
pub const TEXT_PREVIEW: u64 = 64 * 1024;
/// Prévia de imagem: até este tamanho o arquivo vem inteiro.
pub const IMAGE_PREVIEW: u64 = 6 * 1024 * 1024;
/// Itens listados na prévia de uma pasta.
pub const MAX_ENTRIES: usize = 200;

pub const SKILL_NAME: &str = "propor-transferencia";

/// Skill que vai em toda sessão do Claude aberta pelo app.
pub const SKILL_MD: &str = r#"---
name: propor-transferencia
description: Propõe ao usuário uma transferência de arquivo entre este servidor, o computador dele (PC) e outros servidores. Use quando precisar entregar um arquivo ao usuário (relatório, log, build, backup), trazer um arquivo do PC dele ou copiar entre servidores. Você só propõe; quem confere e envia é o usuário, no B_Attomic Desk.
---

# Propor uma transferência de arquivo

Você não envia arquivos para fora deste servidor. Quando um arquivo precisar ir para o PC do
usuário ou para outro servidor (ou vir de lá), deixe um **pedido**. O usuário vê o pedido no
B_Attomic Desk, confere origem, destino e uma prévia do arquivo, e decide se envia.

## Jeito mais simples: o comando `bdesk`

```sh
bdesk /var/log/app/erro.log /var/log/app/acesso.log
```

Põe os arquivos numa transferência do app; o usuário confere e confirma o envio. Se ele citar
uma transferência salva no app (como "Logs"), ponha os arquivos nela:

```sh
bdesk --para "Logs" /var/log/app/erro.log
```

(Se `bdesk` não estiver no PATH, ele fica em `~/.local/bin/bdesk`.)

## Pedido com destino sugerido

1. Crie a pasta, se faltar: `mkdir -p ~/.cache/battomic-desk/outbox`
2. Escreva um arquivo `~/.cache/battomic-desk/outbox/AAAAMMDD-HHMMSS-nome-curto.req`
   (só letras, números, `-`, `_` e `.`), em TOML:

```toml
source = "/caminho/absoluto/do/arquivo/ou/pasta"   # neste servidor
to = "local"          # "local" = PC do usuário; ou o alias de outro servidor
dest = ""             # opcional: pasta de destino sugerida
note = "Por que enviar, em uma frase."
```

Para pedir um arquivo **do PC do usuário para este servidor** (só se ele pediu isso), use
`from = "local"`, `source` = o caminho no PC que ele informou (entre aspas simples, por causa
das barras do Windows: `source = 'C:\Users\fulano\arquivo.txt'`) e `to = "here"`.

3. Diga ao usuário, em uma frase, que deixou o pedido: o que vai, de onde e para onde.

## Depois

Quando o usuário enviar ou recusar, o arquivo `.req` vira `.done`, com uma linha
`status = "enviado"` ou `status = "recusado"`. Se precisar saber o resultado, leia esse arquivo.

## Regras

- Um pedido por arquivo ou pasta, com caminho absoluto.
- Nunca use scp, rsync, curl, sftp ou outro meio para mandar arquivos para fora deste servidor.
- Nunca peça arquivos do PC do usuário por conta própria, nem caminhos com chaves, senhas ou
  tokens (`.ssh`, `.env`, credenciais).
- Não apague nem edite pedidos que não são seus.
"#;

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Endpoint {
    /// Este computador.
    Local,
    /// Um servidor (alias do `~/.ssh/config`).
    Host(String),
}

impl Endpoint {
    pub fn label(&self) -> &str {
        match self {
            Endpoint::Local => "Este PC",
            Endpoint::Host(h) => h,
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct RequestFile {
    from: Option<String>,
    source: String,
    to: Option<String>,
    dest: Option<String>,
    note: Option<String>,
    transfer: Option<String>,
    by: Option<String>,
}

/// Pedido da fila (de um Claude ou do comando `bdesk`), já com os lados resolvidos.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub from: Endpoint,
    pub source: String,
    pub to: Endpoint,
    pub dest: Option<String>,
    pub note: Option<String>,
    /// Transferência salva em que o arquivo entra (os destinos vêm dela).
    pub transfer: Option<String>,
    /// Veio do comando `bdesk` (digitado por alguém), e não de um pedido avulso do Claude.
    pub by_command: bool,
}

/// Lê um pedido encontrado na fila de `here` (um servidor, ou este PC). "here" é o próprio
/// lugar da fila; "local", o PC.
pub fn parse_request(here: &Endpoint, text: &str) -> Result<Request, String> {
    let file: RequestFile = toml::from_str(text).map_err(|e| {
        let first = e.to_string();
        let first = first.lines().next().unwrap_or("").trim().to_owned();
        format!("pedido mal escrito: {first}")
    })?;
    let side = |value: Option<&str>, default: &str| match value
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .unwrap_or(default)
    {
        "here" | "aqui" => here.clone(),
        v if v.eq_ignore_ascii_case("local") || v.eq_ignore_ascii_case("pc") => Endpoint::Local,
        v => Endpoint::Host(v.to_owned()),
    };
    let clean = |s: Option<String>| s.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
    let transfer = clean(file.transfer).map(|t| t.chars().take(80).collect::<String>());
    let from = side(file.from.as_deref(), "here");
    let to = side(file.to.as_deref(), "local");
    let source = file.source.trim().to_owned();
    if source.is_empty() {
        return Err("pedido sem `source`".into());
    }
    if transfer.is_none() && from == to {
        return Err("origem e destino são o mesmo lugar".into());
    }
    Ok(Request {
        from,
        source,
        to,
        dest: clean(file.dest),
        note: clean(file.note).map(|n| n.chars().take(500).collect()),
        transfer,
        by_command: file.by.as_deref() == Some("bdesk"),
    })
}

/// Nome de arquivo de pedido aceito: sem barras, sem espaços, terminando em `.req`.
pub fn safe_request_name(name: &str) -> bool {
    name.len() <= 120
        && name.ends_with(".req")
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// Último pedaço de um caminho (aceita `/` e `\`).
pub fn basename(path: &str) -> &str {
    let trimmed = path.trim_end_matches(['/', '\\']);
    trimmed
        .rsplit(['/', '\\'])
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(trimmed)
}

/// Pasta padrão para o que chega no PC: `Downloads\B_Attomic Desk`.
pub fn inbox_dir() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_default()
        .join("Downloads")
        .join("B_Attomic Desk")
}

/// Problema num caminho antes de montar o comando.
fn check_path(path: &str, remote: bool) -> Result<(), String> {
    if path.chars().any(char::is_control) {
        return Err("o caminho tem caracteres de controle".into());
    }
    if path.starts_with('-') {
        return Err("o caminho não pode começar com \"-\"".into());
    }
    if remote && path.contains('`') {
        return Err("o caminho no servidor não pode ter crase".into());
    }
    Ok(())
}

/// Argumentos do `scp` para a transferência. Entre dois servidores, os dados passam pelo PC
/// (`-3`), então um servidor não precisa ter acesso ao outro.
pub fn scp_args(
    from: &Endpoint,
    source: &str,
    to: &Endpoint,
    dest: &str,
) -> Result<Vec<String>, String> {
    let source = source.trim();
    let dest = dest.trim();
    if source.is_empty() {
        return Err("Informe o caminho de origem.".into());
    }
    if from == to {
        return Err("Origem e destino são o mesmo lugar.".into());
    }
    check_path(source, matches!(from, Endpoint::Host(_)))?;
    check_path(dest, matches!(to, Endpoint::Host(_)))?;
    if *to == Endpoint::Local && dest.is_empty() {
        return Err("Informe a pasta de destino neste PC.".into());
    }

    let mut args: Vec<String> = ["-r", "-p", "-o", "BatchMode=yes", "-o", "ConnectTimeout=10"]
        .map(String::from)
        .to_vec();
    if matches!((from, to), (Endpoint::Host(_), Endpoint::Host(_))) {
        args.push("-3".into());
    }
    let spec = |side: &Endpoint, path: &str| match side {
        Endpoint::Local => path.to_owned(),
        Endpoint::Host(h) => format!("{h}:{path}"),
    };
    args.push(spec(from, source));
    args.push(spec(to, dest));
    Ok(args)
}

/// Por que um envio merece atenção extra (mostrado antes de confirmar).
pub fn sensitive_reason(path: &str) -> Option<&'static str> {
    let p = path.to_lowercase().replace('\\', "/");
    const SECRETS: [&str; 16] = [
        "/.ssh",
        "id_rsa",
        "id_ed25519",
        "id_ecdsa",
        "/.env",
        ".pem",
        ".pfx",
        ".p12",
        ".kdbx",
        "/.aws",
        "/.kube",
        ".git-credentials",
        "credential",
        "password",
        "senha",
        "token",
    ];
    if SECRETS.iter().any(|s| p.contains(s)) {
        return Some("O caminho parece ter chaves, senhas ou tokens.");
    }
    if p.contains("/appdata/") {
        return Some("O caminho está dentro do AppData (dados de programas do Windows).");
    }
    None
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Dir,
    Missing,
}

/// O que dá para mostrar de um arquivo ou pasta antes de enviar.
#[derive(Clone, Debug, PartialEq)]
pub struct Preview {
    pub kind: Kind,
    /// Bytes (numa pasta, o total aproximado).
    pub size: u64,
    pub modified: Option<String>,
    /// Começo do arquivo (ou ele inteiro, se for imagem pequena).
    pub head: Vec<u8>,
    /// Itens de uma pasta (caminhos relativos), até `MAX_ENTRIES`.
    pub entries: Vec<String>,
    /// Total de itens da pasta.
    pub total_entries: usize,
}

impl Preview {
    fn missing() -> Self {
        Self {
            kind: Kind::Missing,
            size: 0,
            modified: None,
            head: Vec::new(),
            entries: Vec::new(),
            total_entries: 0,
        }
    }
}

/// Como mostrar o começo de um arquivo.
#[derive(Debug, PartialEq)]
pub enum Content {
    Text(String),
    Image,
    Binary,
}

pub fn is_image_name(path: &str) -> bool {
    let p = path.to_lowercase();
    [".png", ".jpg", ".jpeg", ".gif", ".webp", ".bmp"]
        .iter()
        .any(|ext| p.ends_with(ext))
}

pub fn classify(head: &[u8]) -> Content {
    let image = head.starts_with(b"\x89PNG")
        || head.starts_with(&[0xff, 0xd8, 0xff])
        || head.starts_with(b"GIF8")
        || (head.len() > 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WEBP")
        || head.starts_with(b"BM");
    if image {
        return Content::Image;
    }
    let sample = &head[..head.len().min(8192)];
    if sample.contains(&0) {
        return Content::Binary;
    }
    // Corta um caractere UTF-8 que tenha ficado pela metade no fim do trecho.
    let text = match std::str::from_utf8(head) {
        Ok(t) => t.to_owned(),
        Err(e) if e.error_len().is_none() => {
            String::from_utf8_lossy(&head[..e.valid_up_to()]).into_owned()
        }
        Err(_) => {
            let lossy = String::from_utf8_lossy(head);
            if lossy.matches('\u{fffd}').count() > lossy.len() / 20 {
                return Content::Binary;
            }
            lossy.into_owned()
        }
    };
    Content::Text(text)
}

/// Tamanho legível: 1,2 MB.
pub fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit]).replace('.', ",")
    }
}

/// Prévia de um caminho deste PC.
pub fn local_preview(path: &str) -> Result<Preview, String> {
    let path = Path::new(path.trim());
    let Ok(meta) = std::fs::metadata(path) else {
        return Ok(Preview::missing());
    };
    let modified = meta.modified().ok().map(format_time);
    if meta.is_dir() {
        let mut entries = Vec::new();
        let mut total = 0usize;
        let mut size = 0u64;
        walk(path, path, 0, &mut entries, &mut total, &mut size);
        return Ok(Preview {
            kind: Kind::Dir,
            size,
            modified,
            head: Vec::new(),
            entries,
            total_entries: total,
        });
    }
    let limit = if is_image_name(&path.to_string_lossy()) && meta.len() <= IMAGE_PREVIEW {
        IMAGE_PREVIEW
    } else {
        TEXT_PREVIEW
    };
    let mut head = Vec::new();
    use std::io::Read;
    std::fs::File::open(path)
        .and_then(|f| f.take(limit).read_to_end(&mut head))
        .map_err(|e| format!("não foi possível ler: {e}"))?;
    Ok(Preview {
        kind: Kind::File,
        size: meta.len(),
        modified,
        head,
        entries: Vec::new(),
        total_entries: 0,
    })
}

fn walk(
    root: &Path,
    dir: &Path,
    depth: usize,
    entries: &mut Vec<String>,
    total: &mut usize,
    size: &mut u64,
) {
    if *total > 20_000 {
        return;
    }
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    let mut items: Vec<_> = read.flatten().collect();
    items.sort_by_key(|e| e.file_name());
    for entry in items {
        *total += 1;
        let path = entry.path();
        let meta = entry.metadata().ok();
        if entries.len() < MAX_ENTRIES && depth < 3 {
            let rel = path.strip_prefix(root).unwrap_or(&path);
            let mut text = rel.to_string_lossy().replace('\\', "/");
            if meta.as_ref().is_some_and(|m| m.is_dir()) {
                text.push('/');
            }
            entries.push(text);
        }
        match meta {
            Some(m) if m.is_dir() => walk(root, &path, depth + 1, entries, total, size),
            Some(m) => *size += m.len(),
            None => {}
        }
    }
}

fn format_time(t: std::time::SystemTime) -> String {
    let secs = t
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    // Data civil (UTC) sem dependências: algoritmo de Howard Hinnant.
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02} UTC",
        rem / 3600,
        rem % 3600 / 60
    )
}

/// Onde o arquivo vai parar num destino local, para avisar se já existe algo lá.
pub fn local_target(dest: &str, source: &str) -> PathBuf {
    let dest = Path::new(dest.trim());
    if dest.is_dir() {
        dest.join(basename(source))
    } else {
        dest.to_path_buf()
    }
}

/// Comando `bdesk` instalado nos servidores (em `~/.local/bin`): põe arquivos na fila de
/// transferências do app. Só escreve pedidos; quem envia é o usuário, no app.
pub const BDESK_SH: &str = r#"#!/bin/sh
# bdesk: põe arquivos na fila de transferências do B_Attomic Desk. Quem envia é você, no app.
#   bdesk arquivo...                     (entra na transferência "Do terminal")
#   bdesk --para "Nome" arquivo...       (entra na transferência "Nome"; cria se não existir)
t=
if [ "$1" = "--para" ] || [ "$1" = "-p" ]; then t=$2; shift 2; fi
if [ $# -lt 1 ]; then
  echo 'uso: bdesk [--para "<transferência>"] <arquivo ou pasta>...' >&2
  exit 2
fi
case $t in *"'"*) echo "bdesk: o nome da transferência não pode ter aspas simples" >&2; exit 2;; esac
ob="$HOME/.cache/battomic-desk/outbox"
mkdir -p "$ob" || exit 1
for f in "$@"; do
  case $f in /*) p=$f;; *) p=$PWD/$f;; esac
  if [ ! -e "$p" ]; then echo "bdesk: $f não existe" >&2; continue; fi
  case $p in *"'"*) echo "bdesk: caminho com aspas simples não é aceito: $p" >&2; continue;; esac
  b=$(basename "$p" | tr -c 'A-Za-z0-9._-' '_' | cut -c1-40)
  n="$(date +%Y%m%d-%H%M%S)-$$-$b.req"
  {
    printf "source = '%s'\nby = 'bdesk'\n" "$p"
    [ -n "$t" ] && printf "transfer = '%s'\n" "$t"
  } > "$ob/$n.tmp" && mv "$ob/$n.tmp" "$ob/$n"
  if [ -n "$t" ]; then echo "bdesk: $p -> \"$t\" (confira e envie no B_Attomic Desk)"
  else echo "bdesk: $p -> \"Do terminal\" (confira e envie no B_Attomic Desk)"; fi
done
"#;

fn outbox_dir_local() -> PathBuf {
    crate::config::app_dir().join("outbox")
}

/// Comando `bdesk` no terminal local (PowerShell): grava os pedidos na fila deste PC, que o
/// app lê a cada segundo. É carregado quando o app abre um terminal local.
pub const BDESK_PS1: &str = r#"function bdesk {
  $t = ''
  $rest = @($args)
  if ($rest.Count -ge 2 -and ($rest[0] -eq '--para' -or $rest[0] -eq '-p')) { $t = [string]$rest[1]; $rest = @($rest | Select-Object -Skip 2) }
  if ($rest.Count -lt 1) { Write-Host 'uso: bdesk [--para "<transferência>"] <arquivo ou pasta>...'; return }
  if ($t.Contains("'")) { Write-Host 'bdesk: o nome da transferência não pode ter aspas simples'; return }
  $ob = Join-Path $env:APPDATA 'battomic-desk\outbox'
  [IO.Directory]::CreateDirectory($ob) | Out-Null
  $i = 0
  foreach ($a in $rest) {
    $p = (Resolve-Path -LiteralPath $a -ErrorAction SilentlyContinue).ProviderPath
    if (-not $p) { Write-Host "bdesk: $a não existe"; continue }
    if ($p.Contains("'")) { Write-Host "bdesk: caminho com aspas simples não é aceito: $p"; continue }
    $n = '{0}-{1}.req' -f (Get-Date -Format 'yyyyMMddHHmmssfff'), $i; $i++
    $txt = "from = 'local'`nsource = '$p'`nby = 'bdesk'`n"
    if ($t) { $txt += "transfer = '$t'`n" }
    [IO.File]::WriteAllText((Join-Path $ob "$n.tmp"), $txt)
    Move-Item -LiteralPath (Join-Path $ob "$n.tmp") -Destination (Join-Path $ob $n)
    if ($t) { Write-Host "bdesk: $p -> `"$t`" (confira e envie no B_Attomic Desk)" }
    else { Write-Host "bdesk: $p -> `"Do terminal`" (confira e envie no B_Attomic Desk)" }
  }
}
"#;

/// Argumentos do PowerShell que carregam o `bdesk` e deixam o terminal aberto. Com
/// `history`, o PowerShell mostra (e apaga) esse arquivo com o texto da sessão anterior: o
/// próprio PowerShell imprime, porque ele limpa a tela ao abrir.
pub fn powershell_args(history: Option<&Path>) -> Vec<String> {
    let mut script = BDESK_PS1.to_owned();
    if let Some(path) = history {
        let p = path.display().to_string().replace('\'', "''");
        script.push_str(&format!(
            "if (Test-Path -LiteralPath '{p}') {{\n\
             Get-Content -LiteralPath '{p}' -Raw -Encoding UTF8 | Write-Host -NoNewline\n\
             Write-Host ''\n\
             Write-Host '── sessão anterior, salva quando o app fechou ──' -ForegroundColor DarkGray\n\
             Remove-Item -LiteralPath '{p}' -ErrorAction SilentlyContinue\n\
             }}\n"
        ));
    }
    let utf16: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    vec![
        "-NoLogo".into(),
        "-NoExit".into(),
        "-EncodedCommand".into(),
        crate::remote::base64(&utf16),
    ]
}

/// Lê (e apaga) os pedidos da fila deste PC.
pub fn take_local_requests() -> Vec<(String, String)> {
    let Ok(read) = std::fs::read_dir(outbox_dir_local()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in read.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.ends_with(".req") {
            continue;
        }
        if let Ok(text) = std::fs::read_to_string(entry.path()) {
            out.push((name, text));
        }
        let _ = std::fs::remove_file(entry.path());
    }
    out.sort();
    out
}

/// Um item de uma pasta, num dos painéis.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    pub dir: bool,
    pub size: u64,
    pub modified: Option<String>,
}

fn sort_entries(entries: &mut [Entry]) {
    entries.sort_by(|a, b| {
        b.dir
            .cmp(&a.dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
}

/// Pasta inicial de um painel deste PC.
pub fn home_local() -> String {
    std::env::var("USERPROFILE").unwrap_or_else(|_| "C:\\".into())
}

/// Pasta acima de `path` (`None` na raiz).
pub fn parent(path: &str, endpoint: &Endpoint) -> Option<String> {
    let trimmed = path.trim_end_matches(['/', '\\']);
    match endpoint {
        Endpoint::Local => Path::new(trimmed)
            .parent()
            .map(|p| p.display().to_string())
            .filter(|p| !p.is_empty())
            .map(|p| {
                if p.ends_with(':') {
                    format!("{p}\\")
                } else {
                    p
                }
            }),
        Endpoint::Host(_) => {
            if trimmed.is_empty() || trimmed == "/" {
                return None;
            }
            let up = trimmed.rsplit_once('/').map(|(a, _)| a).unwrap_or("");
            Some(if up.is_empty() { "/".into() } else { up.into() })
        }
    }
}

/// Junta uma pasta e um nome do jeito de cada lado.
pub fn join(dir: &str, name: &str, endpoint: &Endpoint) -> String {
    match endpoint {
        Endpoint::Local => Path::new(dir).join(name).display().to_string(),
        Endpoint::Host(_) => {
            if dir.ends_with('/') {
                format!("{dir}{name}")
            } else {
                format!("{dir}/{name}")
            }
        }
    }
}

/// Itens de uma pasta deste PC.
pub fn list_local(path: &str) -> Result<(String, Vec<Entry>), String> {
    let dir = Path::new(path.trim());
    let read = std::fs::read_dir(dir).map_err(|e| format!("não foi possível abrir {path}: {e}"))?;
    let mut entries: Vec<Entry> = read
        .flatten()
        .filter_map(|e| {
            let meta = e.metadata().ok()?;
            Some(Entry {
                name: e.file_name().to_string_lossy().into_owned(),
                dir: meta.is_dir(),
                size: if meta.is_dir() { 0 } else { meta.len() },
                modified: meta.modified().ok().map(format_time),
            })
        })
        .collect();
    sort_entries(&mut entries);
    let cwd = std::fs::canonicalize(dir)
        .map(|p| {
            p.display()
                .to_string()
                .trim_start_matches(r"\\?\")
                .to_owned()
        })
        .unwrap_or_else(|_| path.to_owned());
    Ok((cwd, entries))
}

/// Lê a saída do script de listagem do servidor: `@cwd <pasta>` e uma linha por item,
/// `tipo<TAB>tamanho<TAB>data<TAB>nome`.
pub fn parse_listing(out: &str) -> Option<(String, Vec<Entry>)> {
    let mut cwd = None;
    let mut entries = Vec::new();
    let mut ended = false;
    for line in out.lines() {
        if let Some(rest) = line.strip_prefix("@cwd ") {
            cwd = Some(rest.to_owned());
            continue;
        }
        if line == "@end" {
            ended = true;
            continue;
        }
        let mut parts = line.splitn(4, '\t');
        let (Some(kind), Some(size), Some(date), Some(name)) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        entries.push(Entry {
            name: name.to_owned(),
            dir: kind == "d",
            size: size.parse().unwrap_or(0),
            modified: Some(date.chars().take(16).collect()),
        });
    }
    sort_entries(&mut entries);
    (ended).then(|| (cwd.unwrap_or_default(), entries))
}

/// Um destino salvo: "local" ou o alias do servidor, e a pasta.
#[derive(Clone, Debug, PartialEq, serde::Serialize, Deserialize)]
pub struct SavedDest {
    pub to: String,
    #[serde(default)]
    pub path: String,
}

/// Um arquivo (ou pasta) de uma transferência salva.
#[derive(Clone, Debug, PartialEq, serde::Serialize, Deserialize)]
pub struct SavedSource {
    pub from: String,
    pub source: String,
}

/// Um envio já feito (o histórico de uma transferência).
#[derive(Clone, Debug, PartialEq, serde::Serialize, Deserialize)]
pub struct SavedRun {
    /// Quando terminou (segundos desde 1970).
    pub at: u64,
    pub ok: usize,
    #[serde(default)]
    pub failed: usize,
    #[serde(default)]
    pub seconds: f32,
}

/// Uma transferência salva: nome, arquivos, destinos e o histórico de envios.
#[derive(Clone, Debug, PartialEq, serde::Serialize, Deserialize)]
pub struct SavedTransfer {
    pub name: String,
    #[serde(default, rename = "file", skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<SavedSource>,
    #[serde(default, rename = "dest", skip_serializing_if = "Vec::is_empty")]
    pub dests: Vec<SavedDest>,
    #[serde(default, rename = "run", skip_serializing_if = "Vec::is_empty")]
    pub runs: Vec<SavedRun>,
}

/// Tudo o que a aba de transferências guarda (`transfers.toml`).
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, Deserialize)]
pub struct SavedTransfers {
    /// Onde cada painel do navegador estava.
    #[serde(default, rename = "pane", skip_serializing_if = "Vec::is_empty")]
    pub panes: Vec<SavedDest>,
    #[serde(default, rename = "transfer", skip_serializing_if = "Vec::is_empty")]
    pub transfers: Vec<SavedTransfer>,
}

/// "agora", "há 5 min", "há 2 h", "há 3 dias".
pub fn ago(at: u64, now: u64) -> String {
    let secs = now.saturating_sub(at);
    match secs {
        0..=59 => "agora".into(),
        60..=3599 => format!("há {} min", secs / 60),
        3600..=86_399 => format!("há {} h", secs / 3600),
        86_400..=172_799 => "ontem".into(),
        _ => format!("há {} dias", secs / 86_400),
    }
}

pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn saved_path() -> PathBuf {
    crate::config::app_dir().join("transfers.toml")
}

pub fn endpoint_from(text: &str) -> Endpoint {
    if text.eq_ignore_ascii_case("local") {
        Endpoint::Local
    } else {
        Endpoint::Host(text.to_owned())
    }
}

pub fn endpoint_text(e: &Endpoint) -> String {
    match e {
        Endpoint::Local => "local".into(),
        Endpoint::Host(h) => h.clone(),
    }
}

impl SavedTransfers {
    pub fn load() -> Self {
        std::fs::read_to_string(saved_path())
            .ok()
            .and_then(|t| toml::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> std::io::Result<()> {
        let body = toml::to_string_pretty(self).map_err(std::io::Error::other)?;
        let path = saved_path();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(
            path,
            format!(
                "# Transferências salvas do B_Attomic Desk: arquivos, destinos e o histórico de envios.\n\n{body}"
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_pedidos_do_claude() {
        let prod = Endpoint::Host("prod".into());
        let req = parse_request(
            &prod,
            "source = '/srv/app/relatorio.pdf'\nnote = 'relatório do mês'\n",
        )
        .unwrap();
        assert_eq!(req.from, Endpoint::Host("prod".into()));
        assert_eq!(req.to, Endpoint::Local);
        assert_eq!(req.note.as_deref(), Some("relatório do mês"));

        let req = parse_request(
            &prod,
            "from = 'local'\nsource = 'C:\\Users\\a\\x.txt'\nto = 'here'\ndest = '/tmp'\n",
        )
        .unwrap();
        assert_eq!(
            (req.from, req.to),
            (Endpoint::Local, Endpoint::Host("prod".into()))
        );
        assert_eq!(req.source, "C:\\Users\\a\\x.txt");

        let req = parse_request(&prod, "source = '/a'\nto = 'staging'\n").unwrap();
        assert_eq!(req.to, Endpoint::Host("staging".into()));

        assert!(parse_request(&prod, "to = 'local'\n").is_err());
        assert!(parse_request(&prod, "source = '/a'\nto = 'here'\n").is_err());
        assert!(parse_request(&prod, "isto não é toml").is_err());
        // Do comando bdesk: entra numa transferência salva, origem neste lugar.
        let req = parse_request(
            &prod,
            "source = '/a'
transfer = 'Logs'
by = 'bdesk'
",
        )
        .unwrap();
        assert_eq!(req.transfer.as_deref(), Some("Logs"));
        assert!(req.by_command && req.from == prod);
        let local = parse_request(
            &Endpoint::Local,
            "source = 'C:/x'
transfer = 'Logs'
",
        )
        .unwrap();
        assert_eq!(local.from, Endpoint::Local);
    }

    #[test]
    fn bdesk_tem_sintaxe_valida_e_grava_pedido() {
        let Some(sh) = [
            "C:/Program Files/Git/bin/sh.exe",
            "C:/Program Files/Git/usr/bin/sh.exe",
            "/bin/sh",
        ]
        .into_iter()
        .find(|p| std::path::Path::new(p).exists()) else {
            return;
        };
        let home = std::env::temp_dir().join(format!("battomic-desk-bdesk-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join("a.txt"), "x").unwrap();
        let script = home.join("bdesk");
        std::fs::write(&script, BDESK_SH).unwrap();
        let home_sh = home.to_string_lossy().replace('\\', "/");
        let out = std::process::Command::new(sh)
            .args([
                &script.to_string_lossy().replace('\\', "/"),
                "--para",
                "Logs do mês",
                "a.txt",
            ])
            .current_dir(&home)
            .env("HOME", &home_sh)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let outbox = home.join(OUTBOX);
        let req = std::fs::read_dir(&outbox)
            .unwrap()
            .flatten()
            .next()
            .unwrap();
        let name = req.file_name().to_string_lossy().into_owned();
        assert!(safe_request_name(&name), "{name}");
        let parsed = parse_request(
            &Endpoint::Host("prod".into()),
            &std::fs::read_to_string(req.path()).unwrap(),
        )
        .unwrap();
        assert_eq!(parsed.transfer.as_deref(), Some("Logs do mês"));
        assert!(parsed.by_command && parsed.source.ends_with("/a.txt"));
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn bdesk_do_powershell_grava_pedido() {
        let appdata = std::env::temp_dir().join(format!("battomic-desk-ps-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&appdata);
        std::fs::create_dir_all(&appdata).unwrap();
        let file = appdata.join("relatório.txt");
        std::fs::write(&file, "x").unwrap();
        let script = format!(
            "{BDESK_PS1}
bdesk --para 'Logs do mês' '{}'
",
            file.display()
        );
        let utf16: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let out = std::process::Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-EncodedCommand",
                &crate::remote::base64(&utf16),
            ])
            .env("APPDATA", &appdata)
            .output();
        let Ok(out) = out else {
            return;
        };
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let req = std::fs::read_dir(appdata.join("battomic-desk").join("outbox"))
            .unwrap()
            .flatten()
            .next()
            .expect("pedido gravado");
        let text = std::fs::read_to_string(req.path()).unwrap();
        let parsed = parse_request(&Endpoint::Local, &text).unwrap();
        assert_eq!(parsed.transfer.as_deref(), Some("Logs do mês"));
        assert_eq!(parsed.from, Endpoint::Local);
        assert!(
            parsed.source.ends_with("relatório.txt") && parsed.by_command,
            "{text}"
        );
        let _ = std::fs::remove_dir_all(&appdata);
    }

    #[test]
    fn powershell_mostra_a_sessao_anterior() {
        let file =
            std::env::temp_dir().join(format!("battomic-desk-hist-{}.txt", std::process::id()));
        std::fs::write(&file, "PS C:\\x> git pull\nAlready up to date.\n").unwrap();
        let mut args = powershell_args(Some(&file));
        args.retain(|a| a != "-NoExit");
        args.insert(0, "-NoProfile".into());
        let Ok(out) = std::process::Command::new("powershell.exe")
            .args(&args)
            .output()
        else {
            return;
        };
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(text.contains("Already up to date."), "{text}");
        assert!(
            text.contains("sessão anterior") || text.contains("sess"),
            "{text}"
        );
        assert!(!file.exists(), "o arquivo deveria ser apagado");
    }

    #[test]
    fn transferencias_salvas_ida_e_volta() {
        let saved = SavedTransfers {
            panes: vec![SavedDest {
                to: "local".into(),
                path: r"C:\Users\a".into(),
            }],
            transfers: vec![SavedTransfer {
                name: "Backup dos logs".into(),
                files: vec![SavedSource {
                    from: "prod".into(),
                    source: "/var/log/a".into(),
                }],
                dests: vec![
                    SavedDest {
                        to: "local".into(),
                        path: r"C:\Down".into(),
                    },
                    SavedDest {
                        to: "staging".into(),
                        path: "/srv".into(),
                    },
                ],
                runs: vec![SavedRun {
                    at: 1_764_510_000,
                    ok: 2,
                    failed: 0,
                    seconds: 1.5,
                }],
            }],
        };
        let text = toml::to_string_pretty(&saved).unwrap();
        assert_eq!(toml::from_str::<SavedTransfers>(&text).unwrap(), saved);
        assert_eq!(endpoint_from("local"), Endpoint::Local);
        assert_eq!(endpoint_text(&Endpoint::Host("x".into())), "x");
        assert_eq!(ago(100, 130), "agora");
        assert_eq!(ago(0, 7200), "há 2 h");
        assert_eq!(ago(0, 3 * 86_400), "há 3 dias");
    }

    #[test]
    fn navegacao_de_pastas() {
        let prod = Endpoint::Host("prod".into());
        assert_eq!(parent("/srv/app", &prod).as_deref(), Some("/srv"));
        assert_eq!(parent("/srv", &prod).as_deref(), Some("/"));
        assert_eq!(parent("/", &prod), None);
        assert_eq!(join("/srv", "a.log", &prod), "/srv/a.log");
        assert_eq!(join("/", "a.log", &prod), "/a.log");
        assert_eq!(
            parent(r"C:\Users\a", &Endpoint::Local).as_deref(),
            Some(r"C:\Users")
        );
        assert_eq!(
            parent(r"C:\Users", &Endpoint::Local).as_deref(),
            Some(r"C:\")
        );

        let out = "@cwd /srv\nf\t12\t2026-12-01 10:00:00.0\tb.txt\nd\t4096\t2026-12-01 09:00\tapp\n@end\n";
        let (cwd, entries) = parse_listing(out).unwrap();
        assert_eq!(cwd, "/srv");
        assert_eq!(entries[0].name, "app");
        assert!(entries[0].dir && !entries[1].dir && entries[1].size == 12);
        assert!(parse_listing("@cwd /x\n").is_none());

        let dir = std::env::temp_dir().join(format!("battomic-desk-ls-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("a.txt"), "olá").unwrap();
        let (_, local) = list_local(&dir.to_string_lossy()).unwrap();
        assert_eq!(
            local.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
            ["sub", "a.txt"]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn nomes_de_pedido_seguros() {
        assert!(safe_request_name("20261130-120000-log.req"));
        for bad in [
            "../x.req", "a b.req", ".req", "x.txt", "a/b.req", "$(x).req",
        ] {
            assert!(!safe_request_name(bad), "{bad}");
        }
    }

    #[test]
    fn monta_o_scp() {
        let prod = Endpoint::Host("prod".into());
        let stg = Endpoint::Host("staging".into());
        let args = scp_args(&prod, "/srv/a.log", &Endpoint::Local, "C:\\Down").unwrap();
        assert_eq!(&args[args.len() - 2..], ["prod:/srv/a.log", "C:\\Down"]);
        assert!(!args.contains(&"-3".to_owned()));

        let args = scp_args(&prod, "/srv/a", &stg, "").unwrap();
        assert!(args.contains(&"-3".to_owned()));
        assert_eq!(args.last().unwrap(), "staging:");

        assert!(scp_args(&prod, "/a", &prod, "/b").is_err());
        assert!(scp_args(&prod, "", &Endpoint::Local, "C:\\x").is_err());
        assert!(scp_args(&prod, "/a", &Endpoint::Local, "").is_err());
        assert!(scp_args(&prod, "-oProxyCommand=x", &Endpoint::Local, "C:\\x").is_err());
        assert!(scp_args(&prod, "/a`id`", &Endpoint::Local, "C:\\x").is_err());
    }

    #[test]
    fn reconhece_conteudo() {
        assert_eq!(classify(b"\x89PNG\r\n\x1a\n...."), Content::Image);
        assert_eq!(classify(b"ol\xc3\xa1\n"), Content::Text("olá\n".into()));
        // Caractere cortado no fim do trecho não vira lixo.
        assert_eq!(classify(b"ol\xc3"), Content::Text("ol".into()));
        assert_eq!(classify(b"\x00\x01\x02"), Content::Binary);
    }

    #[test]
    fn utilidades() {
        assert_eq!(basename("/srv/app/log.txt"), "log.txt");
        assert_eq!(basename("C:\\Users\\a\\pasta\\"), "pasta");
        assert_eq!(human_size(512), "512 B");
        assert_eq!(human_size(1536), "1,5 KB");
        assert!(sensitive_reason("/home/u/.ssh/id_rsa").is_some());
        assert!(sensitive_reason("C:\\Users\\a\\AppData\\Roaming\\x").is_some());
        assert!(sensitive_reason("/srv/app/relatorio.pdf").is_none());
        assert_eq!(
            format_time(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_764_510_000)),
            "2025-11-30 13:40 UTC"
        );
    }

    #[test]
    fn previa_local_de_pasta_e_arquivo() {
        let dir = std::env::temp_dir().join(format!("battomic-desk-prev-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("a.txt"), "olá").unwrap();
        std::fs::write(dir.join("sub").join("b.txt"), "12345").unwrap();

        let p = local_preview(&dir.to_string_lossy()).unwrap();
        assert_eq!(p.kind, Kind::Dir);
        assert_eq!(p.total_entries, 3);
        assert_eq!(p.size, 4 + 5);
        assert_eq!(p.entries, ["a.txt", "sub/", "sub/b.txt"]);

        let f = local_preview(&dir.join("a.txt").to_string_lossy()).unwrap();
        assert_eq!((f.kind, f.head.as_slice()), (Kind::File, "olá".as_bytes()));
        assert_eq!(
            local_preview("C:\\nao\\existe\\x").unwrap().kind,
            Kind::Missing
        );
        assert_eq!(
            local_target(&dir.to_string_lossy(), "/srv/a.txt"),
            dir.join("a.txt")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
