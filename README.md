<p align="center">
  <img src="docs/img/logo.png" width="112" alt="Logo do B_Attomic Desk: o átomo com um B no núcleo">
</p>

<h1 align="center">B_Attomic Desk</h1>

<p align="center">
  <b>Suas VPS, seus Claudes e seus arquivos numa janela só.</b><br>
  Terminais SSH com um clique, sessões que não caem e transferências que você confere antes de enviar.
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011-1f1f1f?style=flat-square&logo=windows&logoColor=f7f4be" alt="Windows 10 e 11">
  <img src="https://img.shields.io/badge/feito%20em-Rust-1f1f1f?style=flat-square&logo=rust&logoColor=f7f4be" alt="Feito em Rust">
  <img src="https://img.shields.io/badge/app-nativo%2C%20sem%20navegador-1f1f1f?style=flat-square&labelColor=1f1f1f&color=f7f4be" alt="App nativo, sem navegador">
</p>

<p align="center">
  <img src="docs/img/principal.png" alt="A janela principal: perfis agrupados à esquerda e uma aba dividida em três terminais" width="920">
</p>

---

## Por que ele existe

Quem cuida de vários servidores conhece a rotina: dez janelas de terminal, um arquivo de anotações com IPs, a sessão que caiu no meio do deploy, o comando que você quase rodou em produção achando que era o teste, e aquele `scp` que você sempre esquece a ordem dos argumentos.

O B_Attomic Desk junta tudo isso num lugar só, do jeito que eu queria trabalhar.

## O que ele resolve

<table>
  <tr>
    <td width="50%" valign="top">
      <h3>🔌 Um clique e você está no servidor</h3>
      Cada servidor vira um perfil com nome, cor e a pasta onde você trabalha. Os de um mesmo cliente ficam num grupo; os que você quase não usa podem ficar ocultos, sem sumir.
    </td>
    <td width="50%" valign="top">
      <h3>🛟 A conexão caiu? Nada se perdeu</h3>
      Os terminais continuam vivos no servidor. Caiu a internet, fechou o app, reiniciou o PC: quando você volta, está tudo onde parou, inclusive o Claude no meio de uma tarefa.
    </td>
  </tr>
  <tr>
    <td valign="top">
      <h3>🪟 Várias telas, uma janela</h3>
      Abas que você arrasta e renomeia ("Loja Online", "Clínica"), cada uma dividida do jeito que quiser: lado a lado, empilhado no monitor vertical ou em 4.
    </td>
    <td valign="top">
      <h3>🚨 Produção não é teste</h3>
      Produção aparece em vermelho e pede confirmação antes de abrir; entrar como root também. A cor do servidor acompanha a aba, para você saber onde está antes de digitar.
    </td>
  </tr>
</table>

## Claude Code pronto em cada servidor

<p align="center">
  <img src="docs/img/editor.png" alt="O editor de perfil, com as opções do Claude Code" width="720">
</p>

Cada perfil já abre o Claude do jeito certo para aquele servidor: modelo, nível de permissão, instruções fixas ("isto é produção, não reinicie nada") e as skills que a sessão precisa. Skills sensíveis, como uma auditoria de segurança, só vão quando você marca.

## Transferências que você confere antes

<p align="center">
  <img src="docs/img/transferencias.png" alt="A aba de transferências: lista salva à esquerda, arquivos, destinos e histórico à direita" width="920">
</p>

Monte uma transferência uma vez ("Logs da loja", "Backup do banco") e mande de novo sempre que precisar, para um ou vários destinos ao mesmo tempo. Você escolhe os arquivos num navegador de dois painéis, arrasta do Explorer ou digita no terminal do servidor:

```sh
bdesk --para "Logs da loja" erro.log acesso.log
```

Antes de qualquer envio, aparece a **prévia** do arquivo e a lista exata do que vai para onde. Cada transferência guarda o **histórico**: quando foi, o que deu certo, quanto tempo levou.

> **O Claude propõe, você decide.** Os Claudes podem sugerir uma transferência, como entregar um relatório no seu PC, mas nunca enviam sozinhos. Pedidos estranhos (um arquivo do seu PC, algo com cara de senha, um servidor que não é seu) ganham um aviso e uma confirmação a mais.

## Do seu jeito

<p align="center">
  <img src="docs/img/ajuda.png" alt="A tela de atalhos, onde cada atalho pode ser trocado" width="720">
</p>

- **Teclado primeiro:** tudo tem atalho, e você troca qualquer um com um clique.
- **Sem surpresa:** nada vai para lugar nenhum sem você ver antes.
- **Tudo local:** um único programa no seu PC. Sem conta, sem nuvem, sem servidor no meio. Seus servidores, chaves e arquivos não passam por ninguém.
- **Com identidade:** o visual segue a do [battomic.com](https://www.battomic.com).

## Começar

No Windows 10 ou 11, com o [Rust](https://rustup.rs) instalado:

```powershell
git clone https://github.com/BAttomic/battomic-desk
cd battomic-desk
powershell -ExecutionPolicy Bypass -File scripts\instalar.ps1
```

O atalho **B_Attomic Desk** aparece na Área de Trabalho e no Menu Iniciar. Ele já lê os servidores do seu `~/.ssh/config`. Nas VPS, basta ter o `tmux` (e o Claude Code, se for usar).

---

<p align="center">
  Detalhes técnicos, atalhos e requisitos em <a href="docs/TECNICO.md">docs/TECNICO.md</a> · Histórico das decisões em <a href="docs/PLANO.md">docs/PLANO.md</a><br>
  <sub>Fontes Inter e Geist Mono sob a SIL Open Font License 1.1.</sub>
</p>
