# vic2-editor

Editor de saves do **Victoria 2** (formato Clausewitz texto, `.v2`). O princípio
número um é **não corromper o save**: parse → serialize é **byte-idêntico** e a
edição é cirúrgica (diff mínimo). Contexto completo em [`CLAUDE.md`](CLAUDE.md).

## Estado

- **M1 ✅** `vic2-save-core` — lexer + parser + AST lossless + serializer.
  Round-trip byte-idêntico (golden test sobre fixture real do jogo + sintético
  cobrindo as armadilhas da §3.1) + property test (`parse ∘ serialize = id`).
- **M2 (parcial) ✅** `vic2-save-cli` (binário `vic2`) — `validate`, `fmt --check`,
  `get`, `set` por path com diff mínimo.
- **M4 ✅** `vic2-save-gui` (binário **`vic2-editor`**) — GUI egui: abre o `.v2`,
  árvore virtualizada (suporta os ~1,37M de nós), busca, edição de valor com diff
  mínimo, salvar/salvar-como (revalida antes de gravar). Usa o background e as
  bandeiras do jogo (`assets/`).

Próximos: M3 (views de domínio com o oráculo de vocabulário do §12) e M5 (WASM).

## Editor gráfico (`vic2-editor`)

```bash
cargo build --release -p vic2-save-gui      # gera target/release/vic2-editor
./target/release/vic2-editor                # abre vazio (use 📂 Abrir)
./target/release/vic2-editor caminho/do/save.v2   # abre direto
```

O background e as bandeiras são carregados de `assets/` em runtime (opcionais; sem
eles a UI funciona igual). Para popular `assets/` a partir da sua instalação do
jogo: `scripts/import-assets.sh`. **Segurança:** salvar revalida (reparse) antes de
gravar e nunca reformata o que você não editou (diff mínimo).

## Uso

```bash
cargo build --workspace
cargo test  --workspace                 # golden + armadilhas + proptest
cargo clippy --all-targets -- -D warnings

# CLI (binário `vic2`)
cargo run -p vic2-save-cli -- validate <save.v2>
cargo run -p vic2-save-cli -- get <save.v2> "ENG.capital"
cargo run -p vic2-save-cli -- get <save.v2> "ENG.active_party[1]"   # chave duplicada
cargo run -p vic2-save-cli -- set <save.v2> "ENG.capital" 9999 -o out.v2
```

`set` grava sempre em `-o <output>` (nunca sobrescreve a entrada) e revalida o
resultado antes de gravar. `<value>` são os bytes do token; inclua aspas para
strings: `... set in.v2 player '"FRA"' -o out.v2`.

## Estrutura

```
crates/vic2-save-core/   # biblioteca pura, sem I/O, WASM-friendly
crates/vic2-save-cli/    # CLI; faz I/O e encoding CP1252
tests/fixtures/          # fixtures (o .v2 grande não é versionado — ver .gitignore)
assets/                  # arte do jogo p/ a GUI (não versionada — import-assets.sh)
docs/decisions/          # ADRs
```

## Dados do jogo como referência

Os arquivos da instalação (`common/`, `map/`, `localisation/`…) decodificam os
valores "mágicos" do save (ideologias, issues, bens, tags, províncias). Ver
`CLAUDE.md` §12. São referência read-only, fora do core.

## Licença

Código sob MIT OR Apache-2.0. **Assets e fixtures derivados do jogo são arte
proprietária da Paradox** — uso pessoal, não redistribuir (ver `assets/README.md`).
