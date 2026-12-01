//! Comandos executados nas VPS via `ssh`.
//!
//! Todo script remoto viaja codificado em base64 dentro de um único argumento sem aspas
//! internas (`set -f;IFS=;eval $(echo ...|base64 -d)`). Assim nada se perde entre as
//! regras de aspas do Windows, do `ssh.exe` (que pode ser o do Git, em MSYS) e do shell remoto.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::Duration;

use crate::config::{ClaudeOpts, Profile};
use crate::transfer;

/// Socket próprio do tmux, para não misturar com outro tmux do usuário.
pub const TMUX_SOCKET: &str = "battomic-desk";

/// Caminho do `ssh` usado pelo app: o primeiro `ssh.exe` do PATH, como no terminal do usuário.
pub fn ssh_program() -> &'static str {
    static SSH: OnceLock<String> = OnceLock::new();
    SSH.get_or_init(|| {
        let exe = if cfg!(windows) { "ssh.exe" } else { "ssh" };
        std::env::var_os("PATH")
            .and_then(|path| {
                std::env::split_paths(&path)
                    .map(|dir| dir.join(exe))
                    .find(|p| p.is_file())
            })
            .map(|p: PathBuf| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| "ssh".into())
    })
}

/// Aspas simples do shell POSIX: qualquer texto vira um único argumento literal.
pub fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// Nome seguro para tmux e pastas: letras minúsculas, dígitos e hífen.
pub fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        let c = match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' | 'Á' | 'À' | 'Â' | 'Ã' => 'a',
            'é' | 'ê' | 'è' | 'É' | 'Ê' => 'e',
            'í' | 'Í' => 'i',
            'ó' | 'ô' | 'õ' | 'ö' | 'Ó' | 'Ô' | 'Õ' => 'o',
            'ú' | 'ü' | 'Ú' => 'u',
            'ç' | 'Ç' => 'c',
            c => c,
        };
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-');
    if out.is_empty() {
        "sessao".into()
    } else {
        out.chars().take(40).collect()
    }
}

pub(crate) fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(T[(n >> (18 - 6 * i)) as usize & 63] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Decodifica base64 (o que o `base64` do servidor escreve). Ignora espaços e quebras.
fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let value = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        } as u32)
    };
    let clean: Vec<u8> = text
        .bytes()
        .filter(|c| !c.is_ascii_whitespace() && *c != b'=')
        .collect();
    let mut out = Vec::with_capacity(clean.len() * 3 / 4);
    for chunk in clean.chunks(4) {
        if chunk.len() == 1 {
            return None;
        }
        let mut n = 0u32;
        for (i, c) in chunk.iter().enumerate() {
            n |= value(*c)? << (18 - 6 * i);
        }
        for i in 0..chunk.len() - 1 {
            out.push((n >> (16 - 8 * i)) as u8);
        }
    }
    Some(out)
}

/// Linha de sh que põe um caminho do servidor na variável `var`, expandindo `~` e
/// usando o `$HOME` quando o caminho está vazio.
fn path_var(var: &str, path: &str) -> String {
    let path = path.trim();
    if path.is_empty() {
        return format!("{var}=\"$HOME\"\n");
    }
    format!(
        "{var}={}\ncase \"${var}\" in \"~\") {var}=\"$HOME\";; \"~/\"*) {var}=\"$HOME/${{{var}#??}}\";; esac\n",
        quote(path)
    )
}

/// Empacota um script sh num único argumento seguro para o `ssh`.
pub fn wrap(script: &str) -> String {
    format!(
        "set -f;IFS=;eval $(echo {}|base64 -d)",
        base64(script.as_bytes())
    )
}

/// Desfaz o `set -f; IFS=` do invólucro.
const PRELUDE: &str = "unset IFS; set +f\n";

/// Shell simples: entra na pasta do perfil e abre um shell de login.
/// Instala (ou atualiza) o comando `bdesk` em `~/.local/bin`, sem barulho.
fn install_bdesk() -> String {
    format!(
        "b=\"$HOME/.local/bin/bdesk\"; mkdir -p \"$HOME/.local/bin\" 2>/dev/null\n\
         cat > \"$b.tmp\" 2>/dev/null <<'BDESKEOF'\n{}BDESKEOF\n\
         if cmp -s \"$b.tmp\" \"$b\" 2>/dev/null; then rm -f \"$b.tmp\"; \
         else mv -f \"$b.tmp\" \"$b\" 2>/dev/null && chmod +x \"$b\"; fi\n\
         case \":$PATH:\" in *\":$HOME/.local/bin:\"*) ;; *) export PATH=\"$HOME/.local/bin:$PATH\";; esac\n",
        transfer::BDESK_SH
    )
}

pub fn shell_script(cwd: Option<&str>) -> String {
    let mut s = String::from(PRELUDE);
    s.push_str(&install_bdesk());
    s.push_str("export COLORTERM=truecolor\n");
    if let Some(cwd) = cwd.filter(|c| !c.trim().is_empty()) {
        let q = quote(cwd);
        s.push_str(&format!(
            "cd {q} 2>/dev/null || printf '[B_Attomic Desk] pasta %s não encontrada\\n' {q}\n"
        ));
    }
    s.push_str("exec \"${SHELL:-/bin/sh}\" -l\n");
    s
}

/// Config do tmux "invisível": sem barra, sem prefixo, mouse e área de transferência ligados.
const TMUX_CONF: &str = r#"set -g default-terminal "$t"
set -as terminal-features ',xterm-256color:RGB'
set -g status off
set -g prefix None
set -g prefix2 None
set -g mouse on
set -g set-clipboard on
set -g escape-time 50
set -g history-limit 50000
set -g focus-events on
set -g set-titles on
set -g set-titles-string '#T'
setw -g aggressive-resize on
set-environment -g COLORTERM truecolor
"#;

/// Abre (ou reconecta) uma sessão tmux nomeada. `command` só vale quando a sessão é criada.
pub fn tmux_script(session: &str, cwd: Option<&str>, command: Option<&str>) -> String {
    let mut s = String::from(PRELUDE);
    s.push_str(&install_bdesk());
    s.push_str(
        "if ! command -v tmux >/dev/null 2>&1; then \
         echo '[B_Attomic Desk] o tmux não está instalado neste servidor.'; exit 127; fi\n",
    );
    s.push_str("d=\"$HOME/.config/battomic-desk\"; mkdir -p \"$d\"; c=\"$d/tmux.conf\"\n");
    s.push_str("t=tmux-256color; infocmp $t >/dev/null 2>&1 || t=screen-256color\n");
    s.push_str("cat > \"$c\" <<VPSDECK\n");
    s.push_str(TMUX_CONF);
    s.push_str("VPSDECK\n");
    s.push_str(&format!(
        "tmux -L {TMUX_SOCKET} source-file \"$c\" >/dev/null 2>&1\n"
    ));
    // Respostas automáticas do terminal (ex.: a do console do Windows à pergunta "que terminal
    // é você?") que chegaram antes do tmux viram lixo no shell (`61;6;7…c: command not
    // found`). Descarta o que estiver pendente na entrada antes de abrir o tmux.
    s.push_str(
        "if [ -t 0 ]; then o=$(stty -g 2>/dev/null); stty -icanon -echo min 0 time 2 2>/dev/null; \
         cat >/dev/null 2>&1; [ -n \"$o\" ] && stty \"$o\" 2>/dev/null; fi\n",
    );
    let mut cmd = format!(
        "exec tmux -L {TMUX_SOCKET} -f \"$c\" new-session -A -s {}",
        quote(session)
    );
    if let Some(cwd) = cwd.filter(|c| !c.trim().is_empty()) {
        cmd.push_str(&format!(" -c {}", quote(cwd)));
    }
    if let Some(command) = command {
        cmd.push(' ');
        cmd.push_str(&quote(command));
    }
    s.push_str(&cmd);
    s.push('\n');
    s
}

/// Pasta remota (relativa ao `$HOME`) com o plugin de skills de uma sessão.
pub fn plugin_dir(dir_name: &str) -> String {
    format!(".cache/battomic-desk/plugins/{dir_name}")
}

/// Linha de comando do Claude, executada dentro do tmux por um shell de login
/// (para o PATH incluir `~/.local/bin`, onde o instalador do Claude Code fica).
pub fn claude_command(
    opts: &ClaudeOpts,
    label: &str,
    plugin: Option<&str>,
    blocked: &[String],
) -> String {
    let mut line = format!("claude -n {}", quote(label));
    let mut flag = |name: &str, value: &Option<String>| {
        if let Some(v) = value.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
            line.push_str(&format!(" {name} {}", quote(v)));
        }
    };
    flag("--permission-mode", &opts.permission);
    flag("--model", &opts.model);
    flag("--effort", &opts.effort);
    flag("--append-system-prompt", &opts.instructions);
    if let Some(dir) = plugin {
        line.push_str(&format!(" --plugin-dir \"$HOME/{}\"", plugin_dir(dir)));
    }
    if !blocked.is_empty() {
        let rules: Vec<String> = blocked.iter().map(|s| format!("Skill({s})")).collect();
        line.push_str(&format!(" --disallowedTools {}", quote(&rules.join(","))));
    }

    let mut after = String::from("s=$?");
    if let Some(dir) = plugin {
        after.push_str(&format!("; rm -rf \"$HOME/{}\"", plugin_dir(dir)));
    }
    after.push_str(
        "; if [ $s -ne 0 ]; then printf '\\n[B_Attomic Desk] o claude terminou com código %s. \
         Enter fecha a sessão.' $s; read _; fi",
    );
    let inner = format!("{line}; {after}");
    format!("exec \"${{SHELL:-/bin/sh}}\" -lic {}", quote(&inner))
}

/// Argumentos do `ssh` para abrir um terminal interativo com um script remoto.
pub fn interactive_args(host: &str, script: &str) -> Vec<String> {
    vec![
        "-t".into(),
        "-o".into(),
        "ServerAliveInterval=10".into(),
        host.into(),
        wrap(script),
    ]
}

/// Script remoto e título para abrir um perfil.
pub fn profile_script(
    profile: &Profile,
    session: Option<&str>,
    plugin: Option<&str>,
    blocked: &[String],
) -> String {
    let cwd = profile.cwd.as_deref();
    match session {
        None => shell_script(cwd),
        Some(name) => {
            let command = profile
                .claude
                .as_ref()
                .map(|opts| claude_command(opts, name, plugin, blocked));
            tmux_script(name, cwd, command.as_deref())
        }
    }
}

// ---- Comandos em segundo plano (sem terminal) ----

fn background(host: &str, script: &str) -> Command {
    let mut cmd = Command::new(ssh_program());
    cmd.args([
        "-o",
        "BatchMode=yes",
        "-o",
        "ConnectTimeout=8",
        "-T",
        host,
        &wrap(script),
    ]);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    no_window(&mut cmd);
    cmd
}

/// Evita que cada `ssh` em segundo plano abra uma janela de console.
pub fn no_window(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = cmd;
}

fn run(mut cmd: Command, input: Option<&[u8]>) -> Result<String, String> {
    if input.is_some() {
        cmd.stdin(Stdio::piped());
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("não foi possível rodar o ssh: {e}"))?;
    if let (Some(data), Some(mut stdin)) = (input, child.stdin.take()) {
        stdin
            .write_all(data)
            .map_err(|e| format!("falha ao enviar dados: {e}"))?;
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("falha no ssh: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        let err = unescape_ssh(&String::from_utf8_lossy(&out.stderr));
        let err = err.trim().lines().last().unwrap_or("").trim();
        Err(if err.is_empty() {
            format!("o ssh terminou com código {:?}", out.status.code())
        } else {
            err.to_owned()
        })
    }
}

/// O `ssh` escreve bytes fora do ASCII como `\343`; converte de volta (UTF-8, ou Latin-1,
/// que é como o Windows em português escreve "não" nas mensagens de erro).
fn unescape_ssh(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let octal = bytes
            .get(i + 1..i + 4)
            .filter(|d| bytes[i] == b'\\' && d.iter().all(|c| (b'0'..=b'7').contains(c)));
        match octal {
            Some(d) => {
                let value = d.iter().fold(0u32, |acc, c| acc * 8 + u32::from(c - b'0'));
                out.push(value as u8);
                i += 4;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    match String::from_utf8(out) {
        Ok(s) => s,
        Err(e) => e.into_bytes().into_iter().map(char::from).collect(),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RemoteSession {
    pub name: String,
    /// Quantos clientes estão conectados (ex.: em outra aba ou outro PC).
    pub attached: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Probe {
    pub sessions: Vec<RemoteSession>,
    /// Skills instaladas no servidor (`~/.claude/skills`).
    pub skills: Vec<String>,
    /// Pedidos de transferência deixados pelos Claudes: (nome do arquivo, conteúdo).
    pub requests: Vec<(String, String)>,
}

/// Lista as sessões tmux do app e as skills do servidor numa só conexão.
pub fn probe(host: &str) -> Result<Probe, String> {
    let out = run(background(host, &probe_script()), None)?;
    parse_probe(&out).ok_or_else(|| "resposta inesperada do servidor".into())
}

/// Lista sessões, skills e pedidos de transferência. De quebra, apaga pacotes de skills que
/// sobraram (com mais de 10 minutos, para não pegar um envio em andamento, e cuja sessão não
/// existe mais) e pedidos já resolvidos há mais de uma semana.
fn probe_script() -> String {
    let outbox = transfer::OUTBOX;
    let max = transfer::MAX_REQUEST;
    format!(
        "{PRELUDE}echo @sessions\n\
         tmux -L {TMUX_SOCKET} ls -F '#{{session_name}}|#{{session_attached}}' 2>/dev/null\n\
         echo @skills\n\
         for d in \"$HOME\"/.claude/skills/*/; do [ -f \"${{d}}SKILL.md\" ] && basename \"$d\"; done\n\
         echo @requests\n\
         ob=\"$HOME/{outbox}\"\n\
         if [ -d \"$ob\" ]; then\n\
         for f in \"$ob\"/*.req; do [ -f \"$f\" ] || continue\n\
         [ \"$(wc -c < \"$f\")\" -le {max} ] || continue\n\
         printf '%s %s\\n' \"${{f##*/}}\" \"$(base64 < \"$f\" | tr -d '\\n')\"\n\
         done | head -n 50\n\
         find \"$ob\" -maxdepth 1 -name '*.done' -mtime +7 -exec rm -f {{}} + 2>/dev/null\n\
         fi\n\
         echo @end\n\
         pd=\"$HOME/.cache/battomic-desk/plugins\"\n\
         if [ -d \"$pd\" ]; then\n\
         find \"$pd\" -mindepth 1 -maxdepth 1 -type d -mmin +10 2>/dev/null | while read -r p; do\n\
         n=${{p##*/}}; s=${{n%-*}}\n\
         tmux -L {TMUX_SOCKET} has-session -t \"=$s\" 2>/dev/null || rm -rf \"$p\"\n\
         done\n\
         fi\n"
    )
}

fn parse_probe(out: &str) -> Option<Probe> {
    let mut probe = Probe::default();
    let mut section = "";
    let mut ended = false;
    for line in out.lines().map(str::trim) {
        match line {
            "@sessions" | "@skills" | "@requests" => section = line,
            "@end" => ended = true,
            "" => {}
            _ if section == "@sessions" => {
                let (name, attached) = line.rsplit_once('|').unwrap_or((line, "0"));
                probe.sessions.push(RemoteSession {
                    name: name.to_owned(),
                    attached: attached.parse().unwrap_or(0),
                });
            }
            _ if section == "@skills" => probe.skills.push(line.to_owned()),
            _ if section == "@requests" => {
                if let Some((name, data)) = line.split_once(' ')
                    && let Some(bytes) = base64_decode(data)
                {
                    let text = String::from_utf8_lossy(&bytes).into_owned();
                    probe.requests.push((name.to_owned(), text));
                }
            }
            _ => {}
        }
    }
    ended.then_some(probe)
}

/// Envia o pacote de skills (tar) para a pasta do plugin da sessão.
pub fn upload_plugin(host: &str, dir_name: &str, tar: &[u8]) -> Result<(), String> {
    let dir = plugin_dir(dir_name);
    let script =
        format!("{PRELUDE}d=\"$HOME/{dir}\"; rm -rf \"$d\"; mkdir -p \"$d\" && tar -x -C \"$d\"\n");
    run(background(host, &script), Some(tar)).map(|_| ())
}

/// Encerra uma sessão tmux e apaga os plugins dela.
pub fn kill_session(host: &str, session: &str) -> Result<(), String> {
    let mut script = format!(
        "{PRELUDE}tmux -L {TMUX_SOCKET} kill-session -t {} 2>/dev/null\n",
        quote(&format!("={session}"))
    );
    // Só apaga plugins de nomes criados pelo app (sem caracteres especiais).
    if session
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        script.push_str(&format!("rm -rf \"$HOME\"/{}-*\n", plugin_dir(session)));
    }
    run(background(host, &script), None).map(|_| ())
}

/// Script que descreve um caminho do servidor para a prévia (tipo, tamanho, data, começo do
/// arquivo em base64 ou os itens da pasta).
fn preview_script(path: &str, image: bool) -> String {
    let text = transfer::TEXT_PREVIEW;
    let full = transfer::IMAGE_PREVIEW;
    let max = transfer::MAX_ENTRIES;
    format!(
        "{PRELUDE}{var}\
         if [ -d \"$p\" ]; then\n\
         echo @kind dir\n\
         du -sk \"$p\" 2>/dev/null | awk '{{print \"@sizek \" $1}}'\n\
         date -r \"$p\" '+@mtime %Y-%m-%d %H:%M' 2>/dev/null\n\
         echo \"@count $(find \"$p\" -mindepth 1 2>/dev/null | head -n 20001 | wc -l)\"\n\
         (cd \"$p\" && find . -mindepth 1 -maxdepth 3 2>/dev/null | LC_ALL=C sort | head -n {max}) |\n\
         while IFS= read -r e; do e=${{e#./}}; if [ -d \"$p/$e\" ]; then echo \"@entry $e/\"; else echo \"@entry $e\"; fi; done\n\
         elif [ -e \"$p\" ]; then\n\
         echo @kind file\n\
         s=$(wc -c < \"$p\" | tr -d ' '); echo \"@size $s\"\n\
         date -r \"$p\" '+@mtime %Y-%m-%d %H:%M' 2>/dev/null\n\
         n={text}; if [ {image} = 1 ] && [ \"$s\" -le {full} ]; then n=$s; fi\n\
         printf '@head '; head -c \"$n\" \"$p\" | base64 | tr -d '\\n'; echo\n\
         else\n\
         echo @kind missing\n\
         fi\n\
         echo @end\n",
        var = path_var("p", path),
        image = u8::from(image),
    )
}

fn parse_preview(out: &str) -> Option<transfer::Preview> {
    let mut preview = transfer::Preview {
        kind: transfer::Kind::Missing,
        size: 0,
        modified: None,
        head: Vec::new(),
        entries: Vec::new(),
        total_entries: 0,
    };
    let mut ended = false;
    for line in out.lines() {
        let (tag, rest) = line.split_once(' ').unwrap_or((line, ""));
        match tag {
            "@kind" => {
                preview.kind = match rest.trim() {
                    "dir" => transfer::Kind::Dir,
                    "file" => transfer::Kind::File,
                    _ => transfer::Kind::Missing,
                }
            }
            "@size" => preview.size = rest.trim().parse().unwrap_or(0),
            "@sizek" => preview.size = rest.trim().parse::<u64>().unwrap_or(0) * 1024,
            "@mtime" => preview.modified = Some(rest.trim().to_owned()),
            "@count" => preview.total_entries = rest.trim().parse().unwrap_or(0),
            "@entry" => preview.entries.push(rest.to_owned()),
            "@head" => preview.head = base64_decode(rest)?,
            "@end" => ended = true,
            _ => {}
        }
    }
    ended.then_some(preview)
}

/// Prévia de um arquivo ou pasta do servidor.
pub fn preview(host: &str, path: &str, image: bool) -> Result<transfer::Preview, String> {
    let out = run(background(host, &preview_script(path, image)), None)?;
    parse_preview(&out).ok_or_else(|| "resposta inesperada do servidor".into())
}

/// Script que lista uma pasta do servidor: `@cwd <pasta>` e uma linha por item
/// (`tipo<TAB>tamanho<TAB>data<TAB>nome`). Vazio = a pasta do usuário.
fn list_script(path: &str) -> String {
    format!(
        "{PRELUDE}{var}\
         cd \"$p\" 2>/dev/null || {{ echo \"não foi possível abrir $p\" >&2; exit 1; }}\n\
         printf '@cwd %s\\n' \"$(pwd)\"\n\
         find . -mindepth 1 -maxdepth 1 -printf '%y\\t%s\\t%TY-%Tm-%Td %TH:%TM\\t%f\\n' 2>/dev/null | head -n 5000\n\
         echo @end\n",
        var = path_var("p", path),
    )
}

/// Itens de uma pasta do servidor.
pub fn list_dir(host: &str, path: &str) -> Result<(String, Vec<transfer::Entry>), String> {
    let out = run(background(host, &list_script(path)), None)?;
    transfer::parse_listing(&out).ok_or_else(|| "resposta inesperada do servidor".into())
}

/// Caminho que já existe no destino (no servidor) e seria substituído, se houver.
pub fn target_exists(host: &str, dest: &str, name: &str) -> Result<Option<String>, String> {
    let script = format!(
        "{PRELUDE}{}n={}\n\
         if [ -d \"$d\" ]; then t=\"$d/$n\"; else t=\"$d\"; fi\n\
         [ -e \"$t\" ] && printf '@exists %s\\n' \"$t\"\n\
         echo @end\n",
        path_var("d", dest),
        quote(name)
    );
    let out = run(background(host, &script), None)?;
    Ok(out
        .lines()
        .find_map(|l| l.strip_prefix("@exists "))
        .map(str::to_owned))
}

/// Como um pedido da fila foi resolvido.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Finish {
    Sent,
    Rejected,
    /// Entrou numa transferência salva (o envio fica para quando o usuário confirmar).
    Queued,
}

/// Marca um pedido de transferência como resolvido: o `.req` vira `.done` com o status.
pub fn finish_request(host: &str, request: &str, how: Finish) -> Result<(), String> {
    let script = finish_script(request, how)?;
    run(background(host, &script), None).map(|_| ())
}

fn finish_script(request: &str, how: Finish) -> Result<String, String> {
    if !transfer::safe_request_name(request) {
        return Err("nome de pedido inválido".into());
    }
    let status = match how {
        Finish::Sent => "enviado",
        Finish::Rejected => "recusado",
        Finish::Queued => "na-fila",
    };
    Ok(format!(
        "{PRELUDE}f=\"$HOME/{}/{request}\"\n\
         if [ -f \"$f\" ]; then\n\
         {{ cat \"$f\"; printf '\\nstatus = \"{status}\"\\nhandled_at = \"%s\"\\n' \"$(date '+%Y-%m-%d %H:%M:%S')\"; }} > \"${{f%.req}}.done\" && rm -f \"$f\"\n\
         fi\n",
        transfer::OUTBOX
    ))
}

/// O `scp` do OpenSSH do Windows (9.x, que usa SFTP e não passa os caminhos por um shell);
/// se não houver, o que estiver ao lado do `ssh` em uso.
fn scp_program() -> PathBuf {
    let windows = PathBuf::from(r"C:\Windows\System32\OpenSSH\scp.exe");
    if windows.is_file() {
        return windows;
    }
    let exe = if cfg!(windows) { "scp.exe" } else { "scp" };
    PathBuf::from(ssh_program())
        .parent()
        .map(|dir| dir.join(exe))
        .filter(|p| p.is_file())
        .unwrap_or_else(|| PathBuf::from(exe))
}

/// Roda o `scp` com os argumentos de `transfer::scp_args`.
pub fn scp(args: &[String]) -> Result<(), String> {
    let mut cmd = Command::new(scp_program());
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    no_window(&mut cmd);
    run(cmd, None).map(|_| ())
}

/// Dados de conexão resolvidos pelo `ssh -G` (sem conectar).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostInfo {
    pub hostname: String,
    pub port: u16,
    pub user: String,
}

pub fn resolve(host: &str) -> Option<HostInfo> {
    let mut cmd = Command::new(ssh_program());
    cmd.args(["-G", host])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    no_window(&mut cmd);
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    parse_ssh_g(&String::from_utf8_lossy(&out.stdout))
}

fn parse_ssh_g(text: &str) -> Option<HostInfo> {
    let mut info = HostInfo {
        hostname: String::new(),
        port: 22,
        user: String::new(),
    };
    for line in text.lines() {
        let Some((key, value)) = line.trim().split_once(' ') else {
            continue;
        };
        match key {
            "hostname" => info.hostname = value.trim().to_owned(),
            "port" => info.port = value.trim().parse().unwrap_or(22),
            "user" => info.user = value.trim().to_owned(),
            _ => {}
        }
    }
    (!info.hostname.is_empty()).then_some(info)
}

/// Testa se a porta SSH responde (sem autenticar). Devolve a latência da conexão TCP.
pub fn check_reachable(info: &HostInfo) -> Result<Duration, String> {
    use std::net::{TcpStream, ToSocketAddrs};
    let addrs = (info.hostname.as_str(), info.port)
        .to_socket_addrs()
        .map_err(|_| "nome não resolvido".to_owned())?;
    let mut last = "sem endereço".to_owned();
    for addr in addrs {
        let start = std::time::Instant::now();
        match TcpStream::connect_timeout(&addr, Duration::from_secs(4)) {
            Ok(_) => return Ok(start.elapsed()),
            Err(e) if e.kind() == std::io::ErrorKind::TimedOut => last = "sem resposta".into(),
            Err(_) => last = "conexão recusada".into(),
        }
    }
    Err(last)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_confere() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64("ação".as_bytes()), "YcOnw6Nv");
    }

    #[test]
    fn wrapper_sem_aspas() {
        let w = wrap("echo 'oi' \"$HOME\" `x` \\ \n");
        assert!(!w.contains('"') && !w.contains('\'') && !w.contains('\\'));
    }

    #[test]
    fn desfaz_escapes_do_ssh() {
        assert_eq!(
            unescape_ssh(r"Este host n\343o \351 conhecido."),
            "Este host não é conhecido."
        );
        assert_eq!(unescape_ssh(r"a\303\247\303\243o"), "ação");
        assert_eq!(unescape_ssh(r"C:\Users\x"), r"C:\Users\x");
    }

    #[test]
    fn aspas_posix() {
        assert_eq!(quote("a b"), "'a b'");
        assert_eq!(quote("it's"), r"'it'\''s'");
    }

    #[test]
    fn slugs() {
        assert_eq!(slug("Prod · Claude"), "prod-claude");
        assert_eq!(slug("Produção 2"), "producao-2");
        assert_eq!(slug("***"), "sessao");
    }

    #[test]
    fn le_probe() {
        let out = "motd\n@sessions\nprod-1|1\nprod-2|0\n@skills\nsecurity-audit\n@end\n";
        let p = parse_probe(out).unwrap();
        assert_eq!(p.sessions.len(), 2);
        assert_eq!(p.sessions[0].attached, 1);
        assert_eq!(p.skills, ["security-audit"]);
        assert!(parse_probe("@sessions\n").is_none());

        let pedido = "source = '/srv/a.log'\n";
        let out = format!(
            "@sessions\n@skills\n@requests\n1-a.req {}\n@end\n",
            base64(pedido.as_bytes())
        );
        let p = parse_probe(&out).unwrap();
        assert_eq!(p.requests, [("1-a.req".to_owned(), pedido.to_owned())]);
    }

    #[test]
    fn base64_ida_e_volta() {
        for data in [
            &b""[..],
            b"a",
            b"ab",
            b"abc",
            "olá, mundo\n".as_bytes(),
            &[0, 255, 7],
        ] {
            assert_eq!(base64_decode(&base64(data)).unwrap(), data);
        }
        assert_eq!(base64_decode("b2zD\noQ==").unwrap(), "olá".as_bytes());
        assert!(base64_decode("a!b=").is_none());
    }

    /// Prévia, "já existe" e o fim de um pedido, rodando os scripts num `sh` de verdade.
    #[test]
    fn scripts_de_transferencia_funcionam() {
        let Some(sh) = find_sh() else {
            eprintln!("sh não encontrado; teste pulado");
            return;
        };
        let home = std::env::temp_dir().join(format!("battomic-desk-xfer-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join("pasta/sub")).unwrap();
        std::fs::write(home.join("pasta/a.txt"), "olá\n").unwrap();
        std::fs::write(home.join("pasta/sub/b.txt"), "x").unwrap();
        let outbox = home.join(transfer::OUTBOX);
        std::fs::create_dir_all(&outbox).unwrap();
        std::fs::write(outbox.join("1-a.req"), "source = '/x'\n").unwrap();
        let home_sh = home.to_string_lossy().replace('\\', "/");
        let run_sh = |script: &str| -> String {
            let out = Command::new(&sh)
                .args(["-c", script])
                .env("HOME", &home_sh)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{}\n{script}",
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8_lossy(&out.stdout).into_owned()
        };

        let file = parse_preview(&run_sh(&preview_script("~/pasta/a.txt", false))).unwrap();
        assert_eq!(file.kind, transfer::Kind::File);
        assert_eq!((file.size, file.head.as_slice()), (5, "olá\n".as_bytes()));
        let dir = parse_preview(&run_sh(&preview_script("~/pasta", false))).unwrap();
        assert_eq!(dir.kind, transfer::Kind::Dir);
        assert_eq!(dir.total_entries, 3);
        assert_eq!(dir.entries, ["a.txt", "sub/", "sub/b.txt"]);
        let (cwd, listed) = transfer::parse_listing(&run_sh(&list_script("~/pasta"))).unwrap();
        assert!(cwd.ends_with("/pasta"), "{cwd}");
        let names: Vec<&str> = listed.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["sub", "a.txt"]);
        assert!(listed[0].dir && listed[1].size == 5);
        let none = parse_preview(&run_sh(&preview_script("~/nada", false))).unwrap();
        assert_eq!(none.kind, transfer::Kind::Missing);

        let exists = |dest: &str, name: &str| {
            let script = format!(
                "{PRELUDE}{}n={}\nif [ -d \"$d\" ]; then t=\"$d/$n\"; else t=\"$d\"; fi\n\
                 [ -e \"$t\" ] && printf '@exists %s\\n' \"$t\"\necho @end\n",
                path_var("d", dest),
                quote(name)
            );
            run_sh(&script).contains("@exists")
        };
        assert!(exists("~/pasta", "a.txt"));
        assert!(!exists("~/pasta", "c.txt"));
        assert!(exists("", "pasta"));

        let probe = parse_probe(&run_sh(&probe_script())).unwrap();
        assert_eq!(
            probe.requests,
            [("1-a.req".to_owned(), "source = '/x'\n".to_owned())]
        );

        run_sh(&finish_script("1-a.req", Finish::Rejected).unwrap());
        assert!(!outbox.join("1-a.req").exists());
        let done = std::fs::read_to_string(outbox.join("1-a.done")).unwrap();
        assert!(done.starts_with("source = '/x'") && done.contains("status = \"recusado\""));
        assert!(finish_script("../x.req", Finish::Sent).is_err());

        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn le_ssh_g() {
        let info = parse_ssh_g("user root\nhostname 10.0.0.1\nport 2222\n").unwrap();
        assert_eq!(info.user, "root");
        assert_eq!(info.port, 2222);
    }

    /// Roda os scripts gerados num `sh` de verdade (o do Git, no Windows) para pegar erros de sintaxe.
    #[test]
    fn scripts_tem_sintaxe_valida() {
        let Some(sh) = find_sh() else {
            eprintln!("sh não encontrado; teste pulado");
            return;
        };
        let opts = ClaudeOpts {
            permission: Some("plan".into()),
            instructions: Some("Isto é \"PRODUÇÃO\".\nNão reinicie nada, ok? $HOME `x`".into()),
            ..Default::default()
        };
        let claude = claude_command(&opts, "prod-1", Some("prod-1-123"), &["x".into()]);
        for script in [
            shell_script(Some("/srv/it's")),
            tmux_script("prod-1", Some("/"), Some(&claude)),
            claude.clone(),
            probe_script(),
            preview_script("~/it's a dir", true),
        ] {
            let out = Command::new(&sh)
                .args(["-n", "-c", &script])
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "sintaxe inválida: {}\n{script}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }

    /// O invólucro chega intacto a um programa MSYS (como o ssh do Git) e o `eval` roda o script.
    #[test]
    fn wrapper_roda_no_sh() {
        let Some(sh) = find_sh() else {
            eprintln!("sh não encontrado; teste pulado");
            return;
        };
        let script = format!(
            "{PRELUDE}x='a  b'; printf '%s|' \"$x\" {} *\n",
            quote("it's \"ok\"")
        );
        let out = Command::new(&sh)
            .args(["-c", &wrap(&script)])
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(text.starts_with("a  b|it's \"ok\"|"), "saída: {text:?}");
    }

    /// Caminho completo com `tmux` e `claude` falsos: confere que cada argumento chega
    /// intacto depois de passar pelo invólucro, pelo tmux e pelo shell de login.
    #[test]
    fn tmux_e_claude_recebem_os_argumentos_certos() {
        let Some(sh) = find_sh() else {
            eprintln!("sh não encontrado; teste pulado");
            return;
        };
        let dir = std::env::temp_dir().join(format!("battomic-desk-pipe-{}", std::process::id()));
        let bin = dir.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let fake = |name: &str| {
            std::fs::write(
                bin.join(name),
                format!("#!/bin/sh\nprintf '%s\\0' \"$@\" >> \"$HOME/{name}.args\"\nprintf '\\001' >> \"$HOME/{name}.args\"\n"),
            )
            .unwrap();
        };
        fake("tmux");
        fake("claude");

        let instructions = "Isto é \"PRODUÇÃO\".\nNada de `rm`, nem $HOME, nem 'aspas'.";
        let opts = ClaudeOpts {
            permission: Some("plan".into()),
            model: Some("opus".into()),
            instructions: Some(instructions.into()),
            ..Default::default()
        };
        let claude = claude_command(&opts, "prod-1", Some("prod-1-99"), &["x".into()]);
        let script = tmux_script("prod-1", Some("/srv/my app"), Some(&claude));

        let run = |command: &str| {
            let out = Command::new(&sh)
                .args(["-c", command])
                .env("HOME", &dir)
                .env("SHELL", "/usr/bin/sh")
                .env(
                    "PATH",
                    format!(
                        "{};{}",
                        bin.display(),
                        std::env::var("PATH").unwrap_or_default()
                    ),
                )
                .stdin(Stdio::null())
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "falhou: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        };
        let read_calls = |name: &str| -> Vec<Vec<String>> {
            std::fs::read_to_string(dir.join(format!("{name}.args")))
                .unwrap_or_default()
                .split('\u{1}')
                .filter(|l| !l.is_empty())
                .map(|l| {
                    l.trim_end_matches('\0')
                        .split('\0')
                        .map(str::to_owned)
                        .collect()
                })
                .collect()
        };

        run(&wrap(&script));
        let calls = read_calls("tmux");
        let last = calls.last().expect("tmux chamado");
        let conf = std::fs::read_to_string(dir.join(".config/battomic-desk/tmux.conf")).unwrap();
        assert!(conf.contains("set -g prefix None") && conf.contains("set -g status off"));
        assert!(
            !conf.contains("$t"),
            "variável não expandida na config: {conf}"
        );
        assert_eq!(&last[..2], ["-L", TMUX_SOCKET]);
        assert_eq!(
            &last[4..],
            [
                "new-session",
                "-A",
                "-s",
                "prod-1",
                "-c",
                "/srv/my app",
                claude.as_str()
            ]
        );

        // O tmux roda o comando com o shell padrão; ele chama o claude por um shell de login.
        run(&last[last.len() - 1]);
        let calls = read_calls("claude");
        let home = dir.display().to_string().replace('\\', "/");
        let args = calls.last().expect("claude chamado");
        assert_eq!(
            &args[..6],
            [
                "-n",
                "prod-1",
                "--permission-mode",
                "plan",
                "--model",
                "opus"
            ]
        );
        assert_eq!(&args[6..8], ["--append-system-prompt", instructions]);
        assert_eq!(args[8], "--plugin-dir");
        assert!(
            args[9].ends_with("/.cache/battomic-desk/plugins/prod-1-99"),
            "plugin-dir: {} (HOME {home})",
            args[9]
        );
        assert_eq!(&args[10..], ["--disallowedTools", "Skill(x)"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn find_sh() -> Option<PathBuf> {
        if cfg!(windows) {
            let p = PathBuf::from(r"C:\Program Files\Git\usr\bin\sh.exe");
            p.is_file().then_some(p)
        } else {
            Some(PathBuf::from("/bin/sh"))
        }
    }
}
