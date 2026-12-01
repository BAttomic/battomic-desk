# B_Attomic Desk: detalhes técnicos

O lado de dentro do app: atalhos, como ele funciona por baixo, requisitos e instalação. A apresentação está no [README](../README.md).

## Como funciona por baixo

- **Terminais de servidor** rodam num tmux invisível (`tmux -L battomic-desk`, sem barra e sem atalhos), então sobrevivem a quedas e ao fechar o app.
- **Terminal local** é um PowerShell. Ao fechar o app, o texto dele é salvo e volta marcado como "sessão anterior".
- **Skills por sessão** vão num plugin temporário (`claude --plugin-dir`), apagado quando a sessão termina.
- **Transferências** usam o `scp` do OpenSSH do Windows (modo SFTP); entre dois servidores, os dados passam pelo PC (`scp -3`).
- **Pedidos** (do `bdesk` e dos Claudes) são arquivos `*.req` em `~/.cache/battomic-desk/outbox` no servidor, ou em `%APPDATA%\battomic-desk\outbox` neste PC. O app lê, mostra e só envia quando você confirma; o pedido vira `*.done` com o resultado.
- **Dados** ficam em `%APPDATA%\battomic-desk\`: `profiles.toml` (perfis), `transfers.toml` (transferências salvas), `settings.toml` (atalhos) e `state.toml` (abas). Nada disso entra no repositório.

## Atalhos

Os atalhos do app podem ser trocados em Ajuda > Atalhos do teclado (ficam no `settings.toml`). Os padrões seguem o Windows Terminal e usam Ctrl+Shift, porque Ctrl+T, Ctrl+W e Ctrl+F sozinhos já têm uso no Claude Code e no shell.

| Atalho | Ação |
|---|---|
| Ctrl+Shift+T | Nova aba do perfil selecionado |
| Ctrl+Shift+W | Fechar o terminal em foco (ou a aba) |
| Ctrl+Shift+D / Ctrl+Shift+H | Dividir na vertical (lado a lado) / na horizontal (empilhado) |
| Ctrl+Shift+Q | Dividir em 4 |
| Ctrl+Shift+setas | Foco no terminal vizinho |
| Ctrl+Shift+K | Reconectar a aba |
| Ctrl+Tab / Ctrl+Shift+Tab | Próxima / anterior |
| Ctrl+Shift+F | Buscar no terminal (inclui o histórico) |
| Ctrl+Shift+U | Mostrar ou esconder as transferências |
| Ctrl+Shift+B | Mostrar ou esconder o painel lateral |
| F11 | Tela cheia |
| Ctrl+= / Ctrl+- / Ctrl+0 | Tamanho da fonte |
| F1 | Atalhos do teclado |

Fixos no terminal: Ctrl+C copia se houver seleção (sem seleção, interrompe); Ctrl+V e o botão direito colam; Shift + arrastar seleciona mesmo dentro do tmux ou do vim.

## Stack

| Parte | Escolha |
|---|---|
| Interface | [egui / eframe](https://github.com/emilk/egui), com as fontes Inter e Geist Mono embutidas |
| Terminal | [alacritty_terminal](https://crates.io/crates/alacritty_terminal) (ConPTY no Windows) |
| Conexão | OpenSSH do sistema (`ssh.exe` e `scp.exe`): reaproveita `~/.ssh/config`, chaves e `known_hosts` |
| Persistência | tmux no servidor, num socket próprio (`tmux -L battomic-desk`) e sem atalhos |

Não usa HTML, navegador nem servidor: é um único `.exe` local.

## Requisitos

- Windows 10/11
- [Rust](https://rustup.rs) com toolchain MSVC e Visual Studio Build Tools (carga de trabalho C++)
- Cliente OpenSSH (o do Windows ou o do Git)
- Nas VPS: `tmux`, e o Claude Code para os perfis que abrem o Claude
- Para listar sessões, enviar skills e transferir arquivos, o app usa `ssh` sem pedir senha (`BatchMode`). Se a sua chave tem senha, carregue-a no `ssh-agent`.

## Instalar

```powershell
powershell -ExecutionPolicy Bypass -File scripts\instalar.ps1
```

O script compila a versão de release e copia o executável para `%LOCALAPPDATA%\Programs\B_Attomic Desk`. Também cria atalhos na Área de Trabalho e no Menu Iniciar, com o ícone do átomo. Rode de novo para atualizar (com o app fechado). Para só testar: `cargo run --release`.

## Privacidade

Seus perfis, hosts e IPs ficam em `%APPDATA%\battomic-desk\` e nunca entram no repositório. Há um exemplo com dados fictícios em [`examples/profiles.example.toml`](../examples/profiles.example.toml).

## Licenças das fontes

Inter e Geist Mono são distribuídas sob a SIL Open Font License 1.1 (veja `assets/fonts/`).
