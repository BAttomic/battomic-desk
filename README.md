# B_Attomic Desk

App desktop nativo, escrito em Rust, para abrir terminais SSH pré-configurados nas suas VPS. Ele também abre sessões do Claude Code que continuam vivas no servidor, com skills ligadas por sessão, e tem uma área de transferência de arquivos em que nada é enviado sem a sua confirmação.

> 🧪 Todas as fases do [plano](docs/PLANO.md) estão implementadas e aguardam o primeiro teste em servidores de verdade.

## O que ele faz

- **Painel lateral + abas.** Os perfis ficam à esquerda e os terminais em abas à direita, com a barra de menus no topo (Arquivo, Abas, Exibir, Ajuda).
- **Perfis.**
  - Cada perfil abre um terminal num servidor (um alias do seu `~/.ssh/config`) ou neste computador (o perfil Local, sempre no topo).
  - Cada um define a pasta inicial, a cor e se pede confirmação antes de abrir.
  - Dá para editar pela tela ou direto no arquivo: um reflete o outro, e salvar pela tela mantém os seus comentários no arquivo.
- **Grupos e perfis ocultos.**
  - Junte os perfis de um cliente (por exemplo, as VPS de uma empresa) num grupo, que recolhe com um clique.
  - Arquivo > Importar hosts do ssh cria vários perfis de uma vez, já no grupo.
  - Perfis ocultos saem da lista, mas continuam no arquivo.
- **Sessões persistentes.**
  - Se a conexão cair, o Claude continua rodando no servidor e o app reconecta sozinho.
  - Por baixo usa tmux de forma invisível (sem barra, sem prefixo), então você não precisa decorar nenhum atalho dele.
  - Fechar a aba não encerra a sessão: ela aparece no painel para você voltar.
- **Várias sessões por servidor**, com nome automático (`prod-claude-1`, `-2`...) ou escolhido por você.
- **Skills por sessão.**
  - Marque as skills locais (`~/.claude/skills`) que vão para aquela sessão. Elas são enviadas como um plugin temporário (`claude --plugin-dir`) e apagadas quando a sessão termina.
  - As skills que já estão no servidor também aparecem, e dá para desligar cada uma.
- **Claude por perfil:** modo de permissão, modelo, esforço e instruções extras.
- **Transferências.**
  - Uma gaveta embaixo da janela (Ctrl+Shift+U) junta o que vai ser enviado entre este PC e as VPS, ou entre duas VPS (os dados passam pelo PC).
  - Para começar, arraste arquivos do Explorer para a janela ou clique em Nova.
  - Cada item mostra origem, destino e uma prévia (texto, imagem ou o conteúdo da pasta). O envio só libera depois da prévia, e alguns casos pedem uma segunda confirmação:
    - substituir um arquivo que já existe;
    - caminho com cara de segredo;
    - servidor que não é dos seus perfis;
    - o Claude pedindo um arquivo do seu PC.
- **Os Claudes só propõem.** Toda sessão do Claude aberta pelo app recebe a skill `propor-transferencia`. Com ela, o Claude deixa um pedido numa pasta de fila no servidor (`~/.cache/battomic-desk/outbox`), e o pedido aparece na gaveta. Quem envia ou recusa é você, e o Claude fica sabendo do resultado.
- **Proteção de produção:** perfis marcados e entradas como root pedem confirmação.
- **Status dos servidores:** um indicador mostra se a porta SSH de cada VPS responde.
- **Reabre as abas** da última execução.
- **Aviso ao colar várias linhas** num programa em que cada linha viraria um comando. No Claude Code e no bash atual a colagem já é segura e o aviso não aparece.
- **Aba pede atenção.** Quando o programa toca o sinal do terminal, a aba fica destacada e a barra de tarefas pisca. Para o Claude avisar assim ao terminar, escolha o sinal do terminal nas notificações do `/config` dele.

## Atalhos

Os atalhos do app podem ser trocados em Ajuda > Atalhos do teclado (ficam no `settings.toml`). Os padrões seguem o Windows Terminal e usam Ctrl+Shift, porque Ctrl+T, Ctrl+W e Ctrl+F sozinhos já têm uso no Claude Code e no shell.

| Atalho | Ação |
|---|---|
| Ctrl+Shift+T | Nova aba do perfil selecionado |
| Ctrl+Shift+W | Fechar a aba |
| Ctrl+Shift+R | Reconectar a aba |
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

Seus perfis, hosts e IPs ficam em `%APPDATA%\battomic-desk\` e nunca entram no repositório. Quem usava o nome antigo (`%APPDATA%\vps-deck`) tem a pasta migrada na primeira execução. Há um exemplo com dados fictícios em [`examples/profiles.example.toml`](examples/profiles.example.toml).

## Licenças das fontes

Inter e Geist Mono são distribuídas sob a SIL Open Font License 1.1 (veja `assets/fonts/`).
