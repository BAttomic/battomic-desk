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

## Como pedir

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
}

/// Pedido deixado por um Claude, já com os lados resolvidos.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub from: Endpoint,
    pub source: String,
    pub to: Endpoint,
    pub dest: Option<String>,
    pub note: Option<String>,
}

/// Lê um pedido encontrado na fila de `host`. "here" é o próprio `host`; "local", o PC.
pub fn parse_request(host: &str, text: &str) -> Result<Request, String> {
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
        "here" | "aqui" => Endpoint::Host(host.to_owned()),
        v if v.eq_ignore_ascii_case("local") || v.eq_ignore_ascii_case("pc") => Endpoint::Local,
        v => Endpoint::Host(v.to_owned()),
    };
    let from = side(file.from.as_deref(), "here");
    let to = side(file.to.as_deref(), "local");
    let source = file.source.trim().to_owned();
    if source.is_empty() {
        return Err("pedido sem `source`".into());
    }
    if from == to {
        return Err("origem e destino são o mesmo lugar".into());
    }
    let clean = |s: Option<String>| s.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
    Ok(Request {
        from,
        source,
        to,
        dest: clean(file.dest),
        note: clean(file.note).map(|n| n.chars().take(500).collect()),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_pedidos_do_claude() {
        let req = parse_request(
            "prod",
            "source = '/srv/app/relatorio.pdf'\nnote = 'relatório do mês'\n",
        )
        .unwrap();
        assert_eq!(req.from, Endpoint::Host("prod".into()));
        assert_eq!(req.to, Endpoint::Local);
        assert_eq!(req.note.as_deref(), Some("relatório do mês"));

        let req = parse_request(
            "prod",
            "from = 'local'\nsource = 'C:\\Users\\a\\x.txt'\nto = 'here'\ndest = '/tmp'\n",
        )
        .unwrap();
        assert_eq!(
            (req.from, req.to),
            (Endpoint::Local, Endpoint::Host("prod".into()))
        );
        assert_eq!(req.source, "C:\\Users\\a\\x.txt");

        let req = parse_request("prod", "source = '/a'\nto = 'staging'\n").unwrap();
        assert_eq!(req.to, Endpoint::Host("staging".into()));

        assert!(parse_request("prod", "to = 'local'\n").is_err());
        assert!(parse_request("prod", "source = '/a'\nto = 'here'\n").is_err());
        assert!(parse_request("prod", "isto não é toml").is_err());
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
