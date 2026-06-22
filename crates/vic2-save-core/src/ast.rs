//! AST *lossless* do save Clausewitz (texto).
//!
//! Decisão de arquitetura (ver `docs/decisions/0002-lossless-trivia-cst.md` e
//! CLAUDE.md §4.1): para garantir round-trip **byte-idêntico** mesmo com a
//! indentação inconsistente do save (CLAUDE.md §3.1#3), cada nó guarda, além do
//! texto bruto (`raw`) de cada token, a **trivia** (espaços/tabs/CRLF/comentários
//! `#`) que o antecede. `raw` e trivia são `Box<[u8]>` — o core é
//! **encoding-agnóstico**: bytes altos de CP1252 são opacos e só são decodificados
//! na camada de domínio.

/// Classificação léxica de um token escalar.
///
/// É *best-effort* e **não** afeta o round-trip: a serialização sempre reemite o
/// `raw` original. Serve apenas para conversões sob demanda (`as_i64`, etc.) e
/// para as views de domínio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScalarKind {
    /// Inteiro, ex.: `government=7`.
    Int,
    /// Float, ex.: `garrison=100.000`.
    Float,
    /// String entre aspas, ex.: `player="ENG"`.
    Str,
    /// Identificador/booleano/tag sem aspas, ex.: `automate_trade=no`, `owner=RUS`.
    Bareword,
    /// Data `a.b.c` (com ou sem aspas), ex.: `start_date="1836.1.1"`, `1835.10.2=`.
    Date,
}

/// Token escalar: `raw` são os bytes exatamente como apareceram no arquivo
/// (inclui as aspas, se for string). Reemitir `raw` é o que garante o round-trip
/// de números e formatação (CLAUDE.md §3.1#5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scalar {
    pub raw: Box<[u8]>,
    pub kind: ScalarKind,
}

/// Chave de um par. Lexicamente idêntica a um escalar (identificador, inteiro,
/// data ou string entre aspas) e **pode repetir** (CLAUDE.md §3.1#1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Key {
    pub raw: Box<[u8]>,
    pub kind: ScalarKind,
}

/// Valor de um par: escalar ou bloco.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Scalar(Scalar),
    Block(Block),
}

/// Item de um bloco: par nomeado **ou** escalar posicional solto
/// (CLAUDE.md §3.1#4). Cada variante carrega a trivia que a antecede para
/// reconstrução byte-exata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    /// `key = value`.
    Pair {
        /// Trivia antes da chave (inclui a indentação).
        ws_before_key: Box<[u8]>,
        key: Key,
        /// Trivia entre a chave e o `=` (geralmente vazia no save).
        ws_before_eq: Box<[u8]>,
        /// Trivia entre o `=` e o valor (geralmente vazia no save).
        ws_before_value: Box<[u8]>,
        value: Value,
    },
    /// Escalar solto dentro de bloco-lista, ex.: `{1 0.000}` ou `{ 2 }`.
    Scalar {
        /// Trivia antes do escalar (separa do anterior).
        ws_before: Box<[u8]>,
        scalar: Scalar,
    },
    /// Bloco posicional solto (sem chave) — elemento de um array de blocos, ex.:
    /// cada item de `employees={ {...} {...} }` no save real (CLAUDE.md §3.1#4).
    Block {
        /// Trivia antes do `{`.
        ws_before: Box<[u8]>,
        block: Block,
    },
}

/// Bloco `{ ... }` — ou o documento inteiro (sem chaves). Ordenado; aceita pares
/// e escalares posicionais. **Nunca** é um mapa: chaves duplicadas são
/// preservadas (CLAUDE.md §3.1#1).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Block {
    pub items: Vec<Item>,
    /// Trivia imediatamente antes do `}` de fechamento (ou trivia final do
    /// arquivo, no bloco de topo).
    pub ws_before_close: Box<[u8]>,
}

/// Documento inteiro = bloco de topo, sem chaves envolventes.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Save {
    pub root: Block,
    /// Bytes brutos após o fim do conteúdo de topo. Saves reais do Victoria 2
    /// terminam com um `}` extra (sem `{` correspondente) que o jogo tolera; em
    /// vez de falhar, capturamos esse resto e o reemitimos para manter o
    /// round-trip byte-idêntico. Vazio em arquivos balanceados.
    pub trailer: Box<[u8]>,
}

#[inline]
fn boxed(s: &[u8]) -> Box<[u8]> {
    s.to_vec().into_boxed_slice()
}

/// Remove as aspas externas, se houver, devolvendo o conteúdo interno.
fn unquote(raw: &[u8]) -> &[u8] {
    if raw.len() >= 2 && raw[0] == b'"' && raw[raw.len() - 1] == b'"' {
        &raw[1..raw.len() - 1]
    } else {
        raw
    }
}

impl Scalar {
    /// Cria um escalar a partir de bytes brutos, classificando-o.
    pub fn new(raw: &[u8]) -> Self {
        Self {
            raw: boxed(raw),
            kind: crate::lexer::classify(raw),
        }
    }

    /// Bytes brutos exatos (com aspas, se string).
    pub fn as_bytes(&self) -> &[u8] {
        &self.raw
    }

    /// Bytes sem as aspas externas (se houver).
    pub fn unquoted_bytes(&self) -> &[u8] {
        unquote(&self.raw)
    }

    /// Conversão lazy para `i64` (None se não for um inteiro válido).
    pub fn as_i64(&self) -> Option<i64> {
        std::str::from_utf8(self.unquoted_bytes())
            .ok()?
            .parse()
            .ok()
    }

    /// Conversão lazy para `f64` (None se não for numérico).
    pub fn as_f64(&self) -> Option<f64> {
        std::str::from_utf8(self.unquoted_bytes())
            .ok()?
            .parse()
            .ok()
    }

    /// Booleano no estilo Clausewitz (`yes`/`no`).
    pub fn as_bool(&self) -> Option<bool> {
        match self.unquoted_bytes() {
            b"yes" => Some(true),
            b"no" => Some(false),
            _ => None,
        }
    }
}

impl Key {
    /// Cria uma chave a partir de bytes brutos, classificando-a.
    pub fn new(raw: &[u8]) -> Self {
        Self {
            raw: boxed(raw),
            kind: crate::lexer::classify(raw),
        }
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.raw
    }

    pub fn unquoted_bytes(&self) -> &[u8] {
        unquote(&self.raw)
    }
}
