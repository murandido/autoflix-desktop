<p align="center">
  <img src="assets/logo.svg" alt="Autoflix" width="96" />
</p>

# Autoflix

Uma locadora particular para o seu servidor Jellyfin: aplicativo de desktop nativo, em Rust, feito para
ser usado do sofá com um teclado sem fio.

![Início do Autoflix](docs/screenshots/inicio.png)

## O que ele faz

- **Início** com o que você estava assistindo, o que acabou de chegar e uma fileira por gênero.
- **Filmes e Séries** com filtro por gênero, por não assistidos e por favoritos.
- **Ficha** com sinopse, direção, versões, faixas de áudio e legendas, temporadas e episódios.
- **Importar**: cola-se um link HTTP e o servidor baixa o filme ou episódio direto para a biblioteca
  (precisa da `autoflix-api`, no repositório do servidor). Dá para guardar também uma cópia em 720p
  ou 1080p leve, com a estimativa de espaço antes de importar.
- **Enviar do computador**: arrasta-se um vídeo, ou a pasta de uma temporada, para a tela Importar. O
  envio retoma do mesmo ponto se a rede cair ou o app fechar.
- **Legendas**: vão junto com o vídeo na importação ou entram depois, pelo menu do título, em um filme,
  um episódio ou uma série inteira. Aceita `.srt`, `.ass`, `.ssa` e `.vtt`.
- **Dublado, legendado ou dual áudio**: a etiqueta é sugerida pelo arquivo ao importar, e arquivos separados
  viram versões do mesmo título. A legenda liga sozinha só quando o áudio está em outro idioma.
  Pelo menu do título dá para adicionar outra versão ou trocar a etiqueta depois.
- **Player próprio** (libmpv), com troca de qualidade sem perder o ponto, pular abertura, próximo episódio, picture-in-picture, legendas
  ajustáveis e retomada de onde parou. Também abre em players externos: MPV, VLC, Celluloid e outros.
- **Vários servidores** juntos em uma biblioteca só, música, TV ao vivo e pessoas do elenco.
- Interface em português, inglês e francês.

| Filmes | Ficha |
| :---: | :---: |
| ![Filmes](docs/screenshots/filmes.png) | ![Ficha](docs/screenshots/ficha.png) |

## Teclado

As setas andam pela tela, `Enter` abre, `Menu` mostra as opções do item e `Esc` ou `Backspace` volta.

| Tecla | No aplicativo |
| :--- | :--- |
| `Ctrl+K` | Buscar |
| `Ctrl+,` | Configurações |
| `F5` ou `Ctrl+R` | Atualizar a página |
| `Alt+←` / `Alt+→` | Voltar / avançar |
| `F11` | Tela cheia |

| Tecla | No player |
| :--- | :--- |
| `Espaço` ou `K` | Pausar e continuar |
| `←` / `→` ou `J` / `L` | 10 s para trás / para a frente (30 s com `Shift`) |
| `↑` / `↓` | Volume |
| `M` / `V` | Silenciar / ligar e desligar legendas |
| `C` / `A` / `E` / `Q` | Menu de legendas / de áudio e velocidade / de episódios / de qualidade |
| `S` / `N` | Pular abertura ou créditos / próximo episódio |
| `0` a `9` | Ir para 0% a 90% do vídeo |
| `,` / `.` | Um quadro para trás / para a frente |
| `<` / `>` | Mais devagar / mais rápido |
| `I` / `P` / `F` | Informações técnicas / picture-in-picture / tela cheia |
| `Esc` | Fechar o menu ou o player |

Com um menu do player aberto, as setas e o `Enter` valem para ele.

## Compilar

É preciso ter o [Rust](https://rustup.rs/) estável e, para reproduzir vídeo, o `mpv` com a `libmpv`.

No Fedora: `sudo dnf install mpv mpv-libs`. No Debian ou Ubuntu: `sudo apt install mpv libmpv2`.
As bibliotecas de desenvolvimento necessárias no Linux estão em
[`.github/workflows/release.yml`](.github/workflows/release.yml).

```bash
cargo test
cargo build --release   # target/release/autoflix
```

O dia a dia é no Linux. Windows e macOS vêm do projeto de origem e não foram testados com esta identidade.

## Dados

Contas e preferências ficam em `~/.local/share/Autoflix` no Linux, `%LOCALAPPDATA%\Autoflix` no Windows e
`~/Library/Application Support/Autoflix` no macOS.

As regras visuais estão em [`DESIGN.md`](DESIGN.md).

## Origem e licença

O Autoflix é baseado no [CrustyFin](https://github.com/denindavis01/CrustyFin), de denindavis01, sob a
[licença MIT](LICENSE), que também vale aqui. É um cliente para servidores Jellyfin, sem ligação com o
projeto Jellyfin.
