# Plano do B_Attomic Desk

> O projeto se chamava vps-deck até a Fase 6.

App desktop nativo em Rust: uma janela com **painel lateral** (perfis, sessões, skills) e **terminais em abas** para acessar VPS por SSH. Opcionalmente abre o Claude Code em sessões que sobrevivem a quedas de conexão.

## Decisões

| Tema | Decisão |
|---|---|
| Interface | Rust puro: egui/eframe. Sem HTML/JS, sem navegador. |
| Terminal | `alacritty_terminal` (emulação + ConPTY) desenhado dentro do egui |
| SSH | `ssh.exe` do sistema dentro de um PTY. Reaproveita `~/.ssh/config`, chaves, agente e `known_hosts`. |
| Layout | Painel lateral + abas |
| Perfis | Editáveis pela tela **e** pelo arquivo `%APPDATA%\battomic-desk\profiles.toml` (sincronizados) |
| Tipos de terminal (v1) | SSH só shell; SSH + Claude em sessão persistente |
| Persistência | tmux "invisível" no servidor |
| Sessões | Várias sessões nomeadas por VPS, listadas no painel para reconectar |
| Skills | Locais (`~/.claude/skills`) enviadas por sessão + as que já existem no servidor (com opção de bloquear) |
| Claude por perfil | Modo de permissão, modelo, esforço, instruções extras |
| Atalhos | Padrão Windows Terminal, tratados pelo app. Abas com Ctrl+Shift+T/W e busca com Ctrl+Shift+F, porque Ctrl+T é do Claude Code, Ctrl+W apaga palavra e Ctrl+F anda o cursor no shell. |
| Repositório | Público. Perfis, hosts e IPs nunca entram nele. |

## Fases

### Fase 0: preparação ✅
- Toolchain: rustup (stable MSVC) + Visual Studio Build Tools (C++)
- Projeto Cargo, README, plano, exemplo de perfis, repositório público

### Fase 1: um terminal funcionando 🧪 implementada, aguardando teste com o `claude`
- Janela eframe com um widget de terminal (`alacritty_terminal` + ConPTY) rodando `ssh <host>`
- Cores (256 e truecolor), cursor, redimensionamento, rolagem, seleção com mouse
- Ctrl+C copia se houver seleção; sem seleção, envia `^C`. Ctrl+V cola (com aviso em colagem de várias linhas).
- **Critério de saída:** a interface do `claude` aparece correta dentro do terminal (cores, Unicode, redesenho, entrada de texto).
- **Maior risco técnico do projeto:** se falhar aqui, reavaliamos antes de seguir.

### Fase 2: perfis e painel 🧪 implementada
- Leitura dos hosts do `~/.ssh/config` (resolução via `ssh -G <host>`); na primeira execução vira um perfil de shell por host
- Modelo de perfil (serde + toml); o app confere o arquivo a cada segundo, então editar à mão atualiza a tela. Erro no arquivo aparece no painel e os perfis anteriores continuam valendo.
- Salvar pela tela altera só os valores (via `toml_edit`): comentários e ordem das chaves ficam.
- Skills locais e hosts do `~/.ssh/config` são relidos a cada 5 s.
- Tela de criar/editar perfil
- Painel lateral, abas, cor por perfil, confirmação para perfis marcados (`confirm = true`) e para usuário root

### Fase 3: sessões persistentes 🧪 implementada
- tmux em socket próprio (`tmux -L battomic-desk`), para não interferir em outro tmux do usuário
- Config do app enviada ao servidor: `status off`, `prefix None`, `mouse on`, `set-clipboard on` (cópia via OSC 52)
- Abrir/reconectar: `tmux -L battomic-desk -f <conf> new-session -A -s <nome>`
- Painel lista sessões ativas (`tmux -L battomic-desk ls`) para reconectar
- Ao iniciar, reabre as abas da última execução; cada uma conecta quando é aberta (pedindo confirmação, se for o caso)
- Se a conexão cair (o `ssh` sai com 255) numa sessão que já estava de pé, o app reconecta sozinho: 2, 5, 10, 20 e depois a cada 30 s
- Os scripts remotos viajam em base64 num único argumento, para não depender das regras de aspas do Windows, do `ssh.exe` do Git (MSYS) e do shell remoto. Um teste com `tmux` e `claude` falsos confere que cada argumento chega intacto.

### Fase 4: Claude e skills 🧪 implementada
- **Skills locais:** as marcadas viram um plugin temporário
  ```
  <bundle>/.claude-plugin/plugin.json
  <bundle>/skills/<skill>/SKILL.md (+ arquivos da skill)
  ```
  enviado com `tar | ssh <host> "mkdir -p ~/.cache/battomic-desk/<sessão> && tar -x -C ..."`.
- **Skills do servidor:** listadas lendo `~/.claude/skills` remoto. Desmarcar = bloquear só naquela sessão com `--disallowedTools 'Skill(nome)'` (falta confirmar no servidor que o bloqueio pega).
- Comando final, por exemplo:
  ```
  claude -n "<sessão>" --plugin-dir ~/.cache/battomic-desk/<sessão> \
         --permission-mode plan --model opus --effort high \
         --append-system-prompt "<instruções do perfil>"
  ```
- O pacote enviado é apagado quando o `claude` termina, ao encerrar a sessão pelo painel, ou (se sobrar) na próxima listagem, quando tem mais de 10 minutos e a sessão dele não existe mais.
- O `claude` roda por um shell de login (`$SHELL -lic`), para o PATH incluir `~/.local/bin`.

### Fase 5: extras 🧪 implementada
- Status dos servidores: teste TCP na porta SSH resolvida por `ssh -G`, sem autenticar, a cada 30 s
- Busca no terminal (Ctrl+Shift+F), com destaque dos resultados e navegação pelo histórico
- Aba destacada (e barra de tarefas piscando) quando o programa toca o sinal do terminal
- Itálico com a Consolas Itálico (a Cascadia Mono do Windows não tem itálico)
- CI no GitHub Actions (Windows): formatação, clippy e testes
- Acabamento visual e ícone desenhado em código

### Fase 6: identidade, organização e transferências 🧪 implementada
- Novo nome: **B_Attomic Desk** (executável `battomic-desk.exe`, pasta `%APPDATA%\battomic-desk`, com migração da pasta antiga)
- Identidade visual do site: fundo `#181818`/`#1f1f1f`, destaque `#f7f4be`, Inter e Geist Mono embutidas, barrinha de destaque no item ativo, o átomo B_Attomic como ícone (rasterizado em código) e animado no Sobre e na tela vazia
- Barra de menus (Arquivo, Abas, Exibir, Ajuda) com atalhos à direita; Ajuda com atalhos, guia e Sobre
- Atalhos configuráveis (`settings.toml`), com captura de tecla e recusa de combinações que atrapalham o terminal (Ctrl+letra, Alt/AltGr, Ctrl+Shift+C/V)
- Perfil Local (PowerShell neste PC) sempre no topo; grupos recolhíveis; perfis ocultos; filtro de perfis; importar hosts do ssh em lote; duplicar perfil
- Transferências: gaveta embaixo com fila, origem/destino, prévia (texto, imagem, pasta) e confirmação; `scp` do OpenSSH do Windows (SFTP), `-3` entre servidores; arrastar arquivos do Explorer
- Os Claudes propõem transferências pela skill `propor-transferencia` (enviada em toda sessão): pedidos `*.req` em `~/.cache/battomic-desk/outbox`, lidos a cada 20 s com sessão aberta; o resultado volta como `*.done`
- `scripts/instalar.ps1`: release em `%LOCALAPPDATA%\Programs\B_Attomic Desk` com atalhos e ícone

## Riscos e pendências
- **Desenho do terminal no egui** (Fase 1): a interface do Claude Code é exigente.
- **Bloqueio de skill específica do servidor** (Fase 4): confirmar no servidor que `--disallowedTools 'Skill(nome)'` bloqueia.
- **Primeiro teste real:** SSH, tmux e `claude` só foram testados com programas falsos; falta rodar contra as VPS.
- ~~**tmux nas VPS**~~: confirmado, tmux 3.4 em todas as VPS atuais.
- **Transferências:** testar `scp` de verdade (PC↔VPS e VPS↔VPS com `-3`) e o ciclo do pedido do Claude (`.req` → gaveta → `.done`).
- **Renomear o repositório** no GitHub para `battomic-desk` (o endereço antigo redireciona).
- **Licença** do repositório: a definir.
