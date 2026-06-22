# CLAUDE.md — Editor de Save do Victoria 2

> Contexto de projeto para o Claude Code. Leia este arquivo inteiro antes de
> escrever qualquer linha. As seções **Formato do Save** e **Fidelidade de
> Round-Trip** contêm regras que, se ignoradas, corrompem saves de usuários.

---

## 1. O que estamos construindo

Um editor para arquivos de save do **Victoria 2** (Paradox Interactive), formato
texto da engine Clausewitz, extensão `.v2`. O objetivo é abrir um save, navegar/
editar valores com segurança, e gravar de volta um arquivo que o jogo carregue
**sem erro e sem comportamento estranho**.

Arquivo de referência: `The_United_Kingdom1836_01_01.v2` (~17,6 MB, ~1,37M
linhas, ~3.255 províncias, 221 países). Tratamos esse arquivo como o *golden
fixture* dos testes.

**Linguagem: Rust.** Justificativa em `docs/decisions/0001-rust.md`. Resumo: o
gargalo não é a velocidade de parsing (qualquer linguagem parseia 17 MB em <1s),
e sim (a) fidelidade de round-trip e (b) memória de uma árvore de 1,37M de nós.
Rust dá controle fino dos dois, e o *core* compila para **WASM**, mantendo a opção
web aberta sem reescrita.

> Se o projeto migrar para Go, os contratos das seções 4–6 continuam valendo;
> só muda a implementação. Não troque a linguagem sem atualizar este arquivo.

---

## 2. Princípio número um: NÃO CORROMPER O SAVE

Toda decisão de design se subordina a isto. O editor deve fazer **edição
cirúrgica de diff mínimo**: localizar o nó, trocar o texto bruto daquele valor, e
deixar todo o resto do arquivo **byte-idêntico**. Não reformatamos o arquivo
inteiro. Não "embelezamos". Não normalizamos números que não foram tocados.

O teste que prova isso (seção 7) é: parse → serialize sem editar → saída
byte-idêntica à entrada. Se esse teste falha, nada mais importa.

---

## 3. Formato do Save (Clausewitz texto) — engenharia do formato

Gramática informal:

```
file    := node*
node    := key '=' value
key     := identifier | integer | quoted_string      // PODE repetir
value   := scalar | block
scalar  := integer | float | quoted_string | bareword | date
block   := '{' ( node | scalar )* '}'                // mapa, lista, ou misto
```

Tipos de scalar observados no fixture:

| Tipo          | Exemplo                       |
| ------------- | ----------------------------- |
| inteiro       | `government=7`                |
| float         | `garrison=100.000`            |
| string        | `player="ENG"`                |
| bareword      | `automate_trade=no`           |
| data          | `start_date="1836.1.1"`       |
| bloco inline  | `flintlock_rifles={1 0.000}`  |
| bloco vazio   | `front={}`                    |

### 3.1 Armadilhas REAIS (todas confirmadas no fixture)

Estas são as coisas que derrubam um parser ingênuo. Cada uma tem teste dedicado.

1. **Chaves duplicadas são semânticas, não erro.** `active_party=1`,
   `active_party=2`, `active_party=5` aparecem em sequência. `vassal=` e
   `alliance=` se repetem dezenas de vezes em `diplomacy`. → O modelo de dados é
   uma **lista ordenada de pares (key, value)** (multimapa ordenado), **NUNCA** um
   `HashMap`. Colapsar duplicatas destrói o save.

2. **Ordem importa.** Para round-trip e possivelmente para semântica do jogo.
   Preserve a ordem de inserção sempre.

3. **Indentação é cosmética e inconsistente.** As chaves numéricas dentro de
   `ideology={}` e `issues={}` são escritas na **coluna 0**, sem tabs, parecendo
   chaves de topo. Faça parsing por chaves `{` `}`, **jamais por indentação**.

4. **Blocos de conteúdo misto.** Um bloco pode conter: pares nomeados, OU uma
   lista de scalars posicionais (ex.: `{1 0.000}`), OU os dois, OU nada (`{}`).
   `setgameplayoptions={ 2 }` tem um scalar solto `2`. O parser de bloco precisa
   aceitar `node | scalar` em qualquer ordem.

5. **Formatação numérica deve ser preservada.** `garrison=100.000` não pode
   virar `100`. `0.000` não pode virar `0`. **Não parseie para `f64` e
   reformate.** Guarde o texto bruto do scalar; só converta para número
   sob demanda (lazy). Round-trip = reemitir o token bruto.

6. **CRLF.** O arquivo usa `\r\n`. Leia preservando e grave `\r\n` de volta.

7. **Datas como chave.** Em blocos `history`, datas tipo `1835.10.2=` são chaves
   de sub-blocos de evento. A mesma data pode repetir (vários eventos no dia) —
   ver regra 1.

8. **Encoding é Windows-1252 (Latin-1), NÃO UTF-8.** Nomes de província/cultura
   podem ter caracteres acentuados em CP1252. Ler como UTF-8 quebra o parsing e a
   gravação. Use a crate `encoding_rs` (WINDOWS_1252) na borda de I/O; internamente
   trabalhe com bytes ou com strings já decodificadas, e reencode CP1252 ao gravar.

9. **Tags de país** são 3 letras maiúsculas. Aparecem como string (`owner="RUS"`)
   e como chave bareword de bloco (`RUS=`). `REB` = rebeldes, `---` = sem dono.

10. **Sem checksum / sem header binário.** Este `.v2` é texto puro desde a linha 1
    (`date=...`), não comprimido (não é ironman/binário). Não há linha de
    `checksum` para recalcular. Confirme `file` = ASCII/text antes de assumir.

### 3.2 Mapa das seções de topo (na ordem do arquivo)

1. **Cabeçalho/estado global:** `date`, `player`, `government`, `rebel`, `unit`,
   `state`, `flags`, `gameplaysettings`, `start_date`, `start_pop_index`.
2. **`worldmarket`:** `worldmarket_pool`, `price_pool` (todos os bens de comércio).
3. **Mecânicas globais:** `overseas_penalty`, `unit_cost`, `budget_balance`,
   pools ideológicos (`fascist`/`socialist`/`communist`/`anarcho_liberal`),
   `canals`, `id` (contador), `fired_events`.
4. **Províncias:** ~3.255 blocos numerados (`1=`, `2=`, …). Cada um:
   `name`, `owner`, `controller`, `garrison`, `colonial`, + grupos de POP.
5. **Grupos de POP** (dentro da província): `aristocrats`, `artisans`,
   `bureaucrats`, `capitalists`, `clergymen`, `clerks`, `craftsmen`, `farmers`,
   `labourers`, `officers`, `slaves`, `soldiers`. Cada POP: `id`, `size`,
   `cultura=religião`, `money`, `ideology={}`, `issues={}`, `con`, `literacy`,
   `bank`, `everyday_needs`, `luxury_needs`, `random`.
6. **Países:** 221 blocos de TAG (`ENG=`, `RUS=`…). Cada um: `human`, `tax_base`,
   `capital`, `research_points`, `technology={}`, reformas sociais/políticas,
   `upper_house`, `ruling_party`, `active_party` (múltiplos).
7. **Cauda:** `rebel_faction`, `diplomacy` (`vassal`/`alliance` com
   `first`/`second`/`start_date`/`end_date`), `combat`, `active_war`/`previous_war`
   (`history` por data, `attacker`/`defender`, `war_goal`, `casus_belli`),
   `great_nations`, `outliner`, `news_collector`, `crisis_manager`, `region`.

### 3.3 Observações dos arquivos de dados do jogo (mesma engine, outra formatação)

Os arquivos em `common/`, `history/`, `technologies/`, `inventions/` e `poptypes/`
usam **a mesma gramática Clausewitz** do save, porém escritos com estilo diferente.
Isso é evidência adicional da robustez exigida do lexer (confirmado lendo o
diretório de instalação):

- **Espaço ao redor de `=` é cosmético.** Dados do jogo usam `cost = 17.50`; o save
  usa `government=7`. O lexer **não** pode assumir `key=value` colado: aceite zero
  ou mais espaços/tabs antes e depois do `=`, e preserve-os no round-trip.
- **Indentação por TAB** nos dados vs coluna 0 no save — reforça a regra 3.1#3
  (nunca parsear por indentação).
- **Comentários `#` até fim de linha** existem no formato e aparecem em todo `.txt`
  de dados. Provavelmente **não** ocorrem em `.v2`, mas o lexer deve reconhecê-los
  como trivia (preservar no round-trip) para também aceitar arquivos de `history/`.
- **`common/defines.lua` é Lua, não Clausewitz** (aspas simples, `--` comentário,
  vírgulas finais). **Nunca** alimente o parser de save com ele. É só referência de
  constantes do jogo (`BADBOY_LIMIT=25`, `GREAT_NATIONS_COUNT=8`, `start_date=...`).
- **CRLF + Windows-1252** confirmados em todos os arquivos (inclusive `.csv`),
  reforçando 3.1#6 e 3.1#8.

Consequência: arquivos de `history/countries/*.txt` (ASCII, CRLF) são **fixtures
de parsing reais e pequenos** que compartilham o vocabulário dos blocos de país/
província do save. Servem para testar variação de formatação — **não** para o
golden round-trip byte-idêntico do `.v2` (formatação diferente).

---

## 4. Arquitetura

Workspace Cargo, core isolado e WASM-friendly (sem dependências de I/O/SO no core).

```
vic2-editor/
├── Cargo.toml                 # workspace
├── CLAUDE.md
├── crates/
│   ├── vic2-save-core/        # biblioteca pura: lexer, parser, AST, serializer
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── lexer.rs       # tokenizer sobre &[u8], ciente de CP1252
│   │       ├── parser.rs      # descida recursiva → AST
│   │       ├── ast.rs         # árvore ordenada; scalars preservam texto bruto
│   │       ├── serialize.rs   # writer de round-trip (CRLF, formatação preservada)
│   │       ├── query.rs       # navegação/edição por path
│   │       └── domain/        # views tipadas (lazy): province, country, pop, war
│   ├── vic2-save-cli/         # CLI (primeiro entregável)
│   ├── vic2-save-gui/         # egui (depois)
│   └── vic2-save-wasm/        # wasm-bindgen wrapper (opcional)
├── tests/
│   └── fixtures/              # save real (ou recorte) p/ golden test
└── docs/decisions/           # ADRs
```

### 4.1 Modelo de AST (esboço)

```rust
/// Documento = lista ordenada de entradas de topo.
pub struct Save { pub root: Block }

pub struct Block {
    /// Ordenado. Aceita nomeados E scalars posicionais. NÃO usar HashMap.
    pub items: Vec<Item>,
}

pub enum Item {
    /// key = value
    Pair { key: Key, value: Value },
    /// scalar solto dentro de bloco-lista (ex.: `{1 0.000}` ou `{ 2 }`)
    Scalar(Scalar),
}

pub enum Value { Scalar(Scalar), Block(Block) }

pub struct Scalar {
    /// Texto BRUTO exatamente como no arquivo (sem aspas removidas? ver nota).
    /// Preservar isto é o que garante round-trip de números/formatação.
    pub raw: Box<str>,
    pub kind: ScalarKind, // Int | Float | Str | Bareword | Date (classificação lazy)
}

pub enum Key { Ident(Box<str>), Int(i64), Str(Box<str>) }
```

Notas:
- `raw` guarda o token como apareceu. Conversões numéricas/booleanas são feitas
  por métodos (`as_f64()`, `as_bool()`) e **nunca** persistidas de volta a menos
  que o usuário edite explicitamente aquele valor.
- Para arquivos enormes, prefira *slices* (`&[u8]` / `Cow<str>`) durante o parse
  e só materialize `Box<str>` no AST. Considere arena/índices se o profiling
  apontar custo de ponteiros.
- **Implementação (M1): CST lossless em bytes.** Para garantir round-trip
  byte-idêntico mesmo com indentação inconsistente (3.1#3), o core opera sobre
  `&[u8]` e a árvore guarda, além do `raw` de cada token, a **trivia** (espaços/
  tabs/CRLF/comentários `#`) que antecede cada token. `raw` e trivia são
  `Box<[u8]>` (não `Box<str>`): o core fica **encoding-agnóstico** — bytes altos
  CP1252 são opacos e a decodificação acontece só no domínio. Editar um valor =
  trocar o `raw` do `Scalar`. A otimização de memória/diff por spans no buffer
  original fica para depois (§8). Ver `docs/decisions/0002-lossless-trivia-cst.md`.

---

## 5. Modelo de edição

- **Diff mínimo:** edição localiza o nó por `query::Path` e troca apenas o `raw`
  do `Scalar` alvo (ou insere/remove um `Item`), preservando bytes vizinhos.
- **Paths:** sintaxe tipo `ENG.technology.flintlock_rifles` e, para duplicatas,
  índice: `diplomacy.alliance[3].second`, `provinces[300].artisans[0].size`.
- **API de edição** retorna `Result`; nunca usa `unwrap`/`expect` na lib.
- Validações de domínio (ex.: `money >= 0`) ficam em `domain/`, opcionais e
  separadas do core sintático.

---

## 6. Convenções de código

- Erros: `thiserror` na lib (`vic2-save-core`), `anyhow` só no CLI/GUI.
- Proibido `unwrap`/`expect`/`panic!` em código de biblioteca (ok em testes).
- `cargo clippy --all-targets -- -D warnings` deve passar limpo.
- `cargo fmt` antes de commit.
- Sem `unsafe` salvo justificativa em comentário + benchmark que comprove ganho.
- I/O e encoding ficam **fora** do core (core recebe/devolve bytes ou `Save`).
  Isso mantém o core compilável para `wasm32-unknown-unknown`.
- Comentários e docstrings em PT-BR ok; identificadores em inglês.

---

## 7. Estratégia de testes (o coração do projeto)

1. **Golden round-trip (teste #1):** ler o fixture → serializar sem editar →
   assert byte-idêntico. Mantenha um recorte menor versionado no git e, se
   possível, o save completo via Git LFS ou um script de download.
   ```rust
   let bytes = std::fs::read("tests/fixtures/uk_1836.v2")?;
   let save = vic2_save_core::parse(&bytes)?;
   let out  = vic2_save_core::serialize(&save);
   assert_eq!(bytes, out); // byte-identical
   ```
2. **Edição → round-trip:** editar 1 valor; assert que **só** aquele intervalo de
   bytes mudou (diff mínimo).
3. **Property tests** (`proptest`): gerar ASTs válidos, serializar, reparsear,
   comparar — parse/serialize são inversos.
4. **Unit tests por armadilha da seção 3.1:** um teste nomeado por item
   (`dup_keys`, `unindented_numeric_keys`, `mixed_block`, `cp1252_roundtrip`,
   `float_formatting_preserved`, `crlf_preserved`, …).
5. **Checklist manual de jogo** (na milestone de edição): editar tesouro/pop/tech,
   abrir no Victoria 2, confirmar carga sem erro. Documentar em `docs/manual-qa.md`.

---

## 8. Performance — metas e técnicas

Alvos (no fixture de 17,6 MB, hardware desktop comum):
- Parse completo: **< 500 ms**.
- Serialize completo: **< 300 ms**.
- Memória residente do AST: idealmente **< 3×** o tamanho do arquivo.

Técnicas: tokenizar sobre `&[u8]` com `memchr`; evitar `String` por token (use
slices/`Cow`); decodificar CP1252 só onde necessário; medir antes de otimizar
(`cargo bench` com `criterion`). A UI (GUI/web) **deve** virtualizar a árvore —
nunca renderizar 1,37M de nós de uma vez.

---

## 9. Roadmap (milestones)

1. **M1 — Core round-trip:** lexer + parser + serialize. CLI `validate` e
   `fmt --check` (prova byte-idêntico). *Definition of done:* golden test passa.
2. **M2 — Query/edit por path:** CLI `get <path>` e `set <path> <valor>` com
   diff mínimo.
3. **M3 — Views de domínio (read-only):** `list provinces|countries|pops|wars`.
4. **M4 — GUI nativa (egui):** árvore virtualizada + painéis de domínio.
5. **M5 — WASM/web (opcional):** mesmo core via `wasm-bindgen`.
6. **M6 — Editores de conveniência:** tesouro, população, tecnologia, reformas,
   relações diplomáticas.

Trabalhe em ordem. Não comece M4 antes de M1 estar verde.

---

## 10. Comandos

```bash
# Build / lint / format
cargo build --workspace
cargo clippy --all-targets -- -D warnings
cargo fmt --all

# Testes
cargo test --workspace
cargo test -p vic2-save-core roundtrip   # só o golden + variações

# Rodar o CLI
cargo run -p vic2-save-cli -- validate tests/fixtures/uk_1836.v2
cargo run -p vic2-save-cli -- get  tests/fixtures/uk_1836.v2 "ENG.capital"
cargo run -p vic2-save-cli -- set  in.v2 "ENG.money" 999999 -o out.v2

# Bench (depois de M1)
cargo bench -p vic2-save-core

# WASM (M5)
wasm-pack build crates/vic2-save-wasm --target web
```

---

## 11. Lembretes finais para o agente

- Antes de mexer no parser/serializer, rode o golden round-trip e garanta que
  continua passando depois. É o canário.
- Nunca colapse chaves duplicadas. Nunca reformate números intocados. Nunca
  assuma UTF-8. Nunca parseie por indentação.
- Mudou uma decisão de arquitetura? Atualize este arquivo e abra um ADR em
  `docs/decisions/`.

---

## 12. Dados do jogo como referência (oráculo de vocabulário)

O diretório de instalação do Victoria 2 contém os arquivos que **definem o
significado dos valores "mágicos" do save**. Vários campos do save são índices
numéricos ou enums cujo nome só existe nesses arquivos. São **referência
read-only** para as camadas de domínio (M3), rótulos da GUI (M4) e validação/
editores (M6). **Não pertencem ao `vic2-save-core`** (que continua puro/WASM):
carregue-os num crate/módulo separado (sugestão: `vic2-game-data`), opcional.

### 12.1 Mapa arquivo → uso no save

| Arquivo do jogo                          | Decodifica no save                                                |
| ---------------------------------------- | ----------------------------------------------------------------- |
| `common/goods.txt`                       | ordem/nomes dos bens → índices de `worldmarket_pool`/`price_pool` |
| `common/ideologies.txt`                  | IDs de ideologia → chaves numéricas de `ideology={}` (POP)        |
| `common/issues.txt`                      | IDs de issue → chaves numéricas de `issues={}` (POP)              |
| `common/cultures.txt`, `religion.txt`    | nomes de cultura/religião dos POPs                                |
| `common/pop_types.txt` + `poptypes/`     | os 12 tipos de POP                                                |
| `technologies/*.txt`, `inventions/*.txt` | nomes em `technology={}`                                          |
| `common/cb_types.txt`                    | `casus_belli`/`war_goal` nas guerras                              |
| `common/governments.txt`, `rebel_types.txt`, `buildings.txt`, `nationalvalues.txt` | enums diversos          |
| `common/countries.txt`                   | TAG → arquivo/cor; lista canônica de tags (`REB` especial)        |
| `map/definition.csv`                     | ID de província → nome (e RGB) → decodifica os blocos `1=`,`2=`   |
| `localisation/*.csv`                     | TAG/chave → nome humano (`;`-delimitado, CP1252)                  |

### 12.2 Caveat de versão

O mapeamento ID→nome de **ideologia/issue depende da versão do jogo e de mods**
(ordem de carga). O save **não** carrega esse mapa. Para rotular POPs corretamente,
leia `ideologies.txt`/`issues.txt` da **mesma instalação** que gerou o save. Não
hardcode a ordem.

### 12.3 Assets gráficos

`load_bg.jpg` (700×400) serve de background; `gfx/flags/*.tga` (1367, RGBA) são as
bandeiras por TAG/governo para as views de domínio; `gfx/loadingscreens/*.dds` são
backgrounds adicionais (DXT3, precisam conversão p/ PNG antes de egui/web).
Estagiados em `assets/` — ver `assets/README.md`. É arte proprietária da Paradox:
uso pessoal, **não redistribuir** (manter fora de qualquer release público).
