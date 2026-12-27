<p align="center">
  <img src="assets/logo.svg" alt="Autoflix" width="96" />
</p>

# Autoflix

Uma locadora particular para o seu servidor Jellyfin: aplicativo de desktop nativo, em Rust, feito para
ser usado do sofá com um teclado sem fio.

![Início do Autoflix](docs/screenshots/inicio.png)

## O que ele faz

**Assistir**
- Início com o que você estava vendo, o que acabou de chegar e uma fileira por gênero.
- Filtros por gênero, não assistidos e favoritos, e busca também pelo título original.
- Player próprio (libmpv): troca de qualidade sem perder o ponto, pular abertura, próximo episódio,
  picture-in-picture e legendas ajustáveis. Também abre em MPV, VLC, Celluloid e outros.
- Vários servidores juntos em uma biblioteca só, música, TV ao vivo e pessoas do elenco.
- Tudo pelo teclado ([atalhos](docs/teclado.md)), em português, inglês ou francês.

**Colocar na biblioteca** (precisa do [autoflix-server](https://github.com/murandido/autoflix-server))
- Buscar opções de download do título, ou colar um link magnet, e escolher o que importar (se o
  servidor tiver isso ligado).
- Importar por link HTTP, ou arrastar do computador um vídeo ou a pasta de uma temporada. O envio
  continua de onde parou se a rede cair.
- Achar o título no TMDB, com capa, ano e o que ainda falta de cada série.
- Animes: entende a numeração corrida e as temporadas como foram lançadas, e mostra onde cada arquivo
  vai entrar. Especiais e OVAs são escolhidos pelo nome.
- Guardar também uma cópia em 720p ou 1080p leve, convertida no servidor ou na placa NVIDIA deste PC (Linux).
- Legendas `.srt`, `.ass`, `.ssa` e `.vtt`, junto com o vídeo ou depois.
- Separar dublado, legendado e dual áudio como versões do mesmo título.

| Filmes | Ficha |
| :---: | :---: |
| ![Filmes](docs/screenshots/filmes.png) | ![Ficha](docs/screenshots/ficha.png) |

## Compilar

É preciso ter o [Rust](https://rustup.rs/) estável e, para reproduzir vídeo, o `mpv` com a `libmpv`.

No Fedora: `sudo dnf install mpv mpv-libs`. No Debian ou Ubuntu: `sudo apt install mpv libmpv2`.
As bibliotecas de desenvolvimento necessárias no Linux estão em
[`.github/workflows/testes.yml`](.github/workflows/testes.yml).

```bash
cargo test
cargo build --release   # target/release/autoflix
```

O dia a dia é no Linux. Windows e macOS vêm do projeto de origem e não foram testados com esta identidade.

## Dados

Contas e preferências ficam em `~/.local/share/Autoflix` no Linux, `%LOCALAPPDATA%\Autoflix` no Windows e
`~/Library/Application Support/Autoflix` no macOS.

## Organização

| Pasta | O que tem |
| :--- | :--- |
| `src/backend` | Jellyfin, importação, player, banco local |
| `src/ui` | Telas, componentes e tema |
| `src/i18n` | Traduções |
| `assets` | Ícones e fontes |
| `packaging` | Instalação no Linux e no macOS |
| `docs` | [Atalhos](docs/teclado.md), [identidade visual](docs/identidade.md) e imagens |

O que mudou em cada versão está no [CHANGELOG](CHANGELOG.md).

## Origem e licença

O Autoflix é baseado no [CrustyFin](https://github.com/denindavis01/CrustyFin), de denindavis01, sob a
[licença MIT](LICENSE), que também vale aqui. É um cliente para servidores Jellyfin, sem ligação com o
projeto Jellyfin.

Os títulos e as capas da busca vêm do TMDB. Este produto usa a API do TMDB, mas não é endossado nem
certificado pelo TMDB. Os animes usam também o AniList e a lista
[Fribb/anime-lists](https://github.com/Fribb/anime-lists).
