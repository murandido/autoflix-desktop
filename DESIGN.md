# Autoflix: guia de identidade

Referência visual: `../identidade/maquete-5.html` (abrir no navegador; setas, Enter, Espaço, Esc).

## Ideia
Uma locadora dos anos 90, usada do sofá com teclado. O filme em foco manda no ambiente; a interface
é o que foi colado por cima dele: etiqueta âmbar impressa, fita crepe e marcador.

## Regras
- Todo elemento tem motivo. Sem brilho, vidro fosco, pílulas, gradiente decorativo ou rótulo em maiúsculas.
- Âmbar é a única cor da marca: etiqueta, item em foco, progresso. As cores de gênero só aparecem nas fitas.
- Foco nunca é contorno em volta de botão: o botão em foco fica preenchido, a fita desliza e cresce,
  a capa sobe de tamanho com borda âmbar e as outras escurecem. Em diálogos e nos menus do player, onde
  âmbar já marca a opção escolhida, o foco é uma borda branca.
- Tudo é alcançável por setas, Enter, Esc e Espaço.
- Texto com contraste de 4,5:1 ou mais; controles 3:1; alvo de 24 px ou mais.
- Um visual só, escuro. Sem temas nem modo claro.

## Cores
| Papel | Valor |
|---|---|
| Fundo | `#0F0F10` |
| Texto | `#F4F4F2` |
| Texto secundário | `#C2C2BF` |
| Âmbar | `#FFB000` |
| Tinta sobre âmbar | `#111111` |
| Animação, Comédia, Ficção | `#6FB1DC`, `#E79BBD`, `#74BF8E` |
| Fantasia, Terror, Ação | `#AE9BE0`, `#E2735F`, `#D9D6C8` |

## Letras
- **Archivo**: tudo. Larga (112%) e peso 800 nos títulos; peso 450 a 650 no resto.
- **Permanent Marker**: só o que alguém teria escrito à mão, ou seja, fitas de gênero e os valores da etiqueta.

## Formas
Cantos de 3 a 4 px. Fita crepe lisa, com as pontas rasgadas e leve inclinação, sempre igual para o mesmo gênero.

## Telas
- **Início**: etiqueta com o que está em andamento (cena à esquerda, âmbar à direita), depois as fileiras,
  com o nome à esquerda. Mudar a capa em foco em "Continuar assistindo" troca a etiqueta.
- **Filmes e Séries**: fitas de gênero à esquerda filtram a grade de quatro colunas.
- **Ficha**: verso da caixa, com capa grande, etiqueta com o título, sinopse e tabela de dados.
- **Importar**: formulário à esquerda, fila à direita; a etiqueta se enche de âmbar conforme baixa.
- **Player**: limpo tocando; ao pausar, a etiqueta é colada na tela com tempo restante e hora do fim.
- **Navegação**: barra lateral fina que abre com os nomes.

## Movimento
Foco responde em até 220 ms; troca de tela em 420 ms; ambiente em 900 ms. Ao abrir a ficha, a faixa do
título se desenrola e o resto entra em seguida. Quem pede menos movimento no sistema não vê animação.

## Vocabulário
"Acabaram de chegar", "Rebobinar" (recomeçar). O resto em português direto.

Baseado no CrustyFin (MIT).
