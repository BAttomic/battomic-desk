# B_Attomic Desk

**Todas as suas VPS, os seus Claudes e os seus arquivos numa janela só.**

Um app para Windows feito para quem passa o dia em servidores: abre o terminal certo no servidor certo com um clique, mantém o Claude Code trabalhando mesmo quando a internet cai, e move arquivos entre o seu PC e as VPS sem você decorar um comando sequer.

> Em desenvolvimento ativo. Feito primeiro para o meu próprio dia a dia.

---

## As dores que ele resolve

### "Qual era o IP mesmo? E o usuário? E a pasta?"
Cada servidor vira um **perfil** com nome, cor e a pasta onde você sempre trabalha. Dois cliques e você está lá dentro. Os servidores de um mesmo cliente ficam juntos num **grupo**, e os que você quase não usa podem ficar **ocultos**, sem sumir.

### "A conexão caiu e eu perdi tudo o que estava rodando"
Os terminais dos servidores continuam vivos no servidor. Caiu a internet, fechou o app, reiniciou o PC: quando você volta, está tudo exatamente onde parou, inclusive o Claude no meio de uma tarefa. O app reconecta sozinho.

### "Dez janelas de terminal e eu não acho nenhuma"
Abas como no navegador, que você arrasta para pôr na ordem que quiser. Cada aba pode ser **dividida**: lado a lado, empilhada (ótima em monitor vertical) ou em 4, com um servidor diferente em cada parte.

### "Rodei o comando em produção achando que era o de teste"
Produção fica em vermelho e pede confirmação antes de abrir. Entrar como root também pede. A cor do servidor aparece na aba, para você saber onde está antes de digitar.

### "Configurar o Claude de cada servidor é sempre a mesma coisa"
Cada perfil já abre o Claude Code do jeito certo: o modelo, o nível de permissão, as instruções ("isto é produção, não reinicie nada") e as **skills** que aquela sessão precisa. Skills sensíveis, como auditoria de segurança, vão só quando você marcar.

### "Pegar um arquivo do servidor é uma novela"
A aba **Transferências** guarda as suas transferências com nome, como "Backup dos logs" ou "Deploy do site". Cada uma tem os arquivos, um ou mais destinos e o **histórico** de cada envio, e você manda de novo com um clique sempre que precisar.

Para montar uma, há um navegador de pastas no estilo WinSCP: dois painéis, cada um no seu PC ou numa VPS, e você escolhe os arquivos de um lado e a pasta de destino do outro. Também dá para arrastar direto do Explorer, ou digitar no terminal do servidor:

```sh
bdesk --para "Backup dos logs" erro.log acesso.log
```

Antes de enviar, você vê uma **prévia** (texto, imagem ou o conteúdo da pasta) e a lista exata do que vai para onde, e confirma.

### "E se o Claude mandar um arquivo para onde não devia?"
Ele não manda. O Claude pode **propor** uma transferência (ele entrega um relatório, você decide), mas o envio é sempre seu, depois da prévia. Pedidos estranhos, como um arquivo do seu PC, algo com cara de senha ou um servidor que não é seu, ganham um aviso e pedem uma confirmação a mais.

### "Fechei sem querer e perdi o que estava na tela"
Fechar o app não perde nada: as abas, as divisões, a ordem e o conteúdo voltam. Até o terminal do próprio PC reaparece com o texto da sessão anterior.

---

## Do jeito que eu gosto de trabalhar

- **Teclado primeiro:** tudo tem atalho, e você troca qualquer um em Ajuda > Atalhos.
- **Sem surpresa:** nada vai para lugar nenhum sem você ver antes.
- **Tudo local:** um único programa no seu PC. Nada de servidor, conta ou nuvem no meio. Seus servidores, senhas e arquivos não passam por mim.
- **Com a minha cara:** o visual segue a identidade do [meu site](https://www.battomic.com).

## Instalar

No Windows 10/11, com o [Rust](https://rustup.rs) instalado, na pasta do projeto:

```powershell
powershell -ExecutionPolicy Bypass -File scripts\instalar.ps1
```

O atalho **B_Attomic Desk** aparece na Área de Trabalho e no Menu Iniciar. Nas VPS, basta ter `tmux` (e o Claude Code, se for usar).

## Para quem quer os detalhes

Atalhos, como funciona por baixo, requisitos e privacidade estão em [docs/TECNICO.md](docs/TECNICO.md). O histórico das decisões está em [docs/PLANO.md](docs/PLANO.md).

Fontes Inter e Geist Mono sob a SIL Open Font License 1.1 (veja `assets/fonts/`).
