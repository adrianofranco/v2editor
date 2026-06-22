//! Extração de domínio (read-only) dos países do save, para o dashboard
//! (Fase 2). Opera sobre a AST do `vic2-save-core`; os números mágicos
//! (governo, cultura) são traduzidos depois via `vic2-game-data`.

use encoding_rs::WINDOWS_1252;
use vic2_save_core::{Block, Item, Scalar, Value};

/// Ponteiro para um bloco de país no topo do save.
pub struct CountryRef {
    pub tag: String,
    /// Índice em `save.root.items` (caminho de 1 nível p/ a árvore/edição).
    pub root_index: usize,
}

/// Resumo dos campos exibidos no painel de nação.
#[derive(Default, Clone)]
pub struct CountrySummary {
    pub tag: String,
    pub government_key: Option<String>,
    pub primary_culture: Option<String>,
    pub money: Option<f64>,
    pub prestige: Option<f64>,
    pub badboy: Option<f64>,
    pub research_points: Option<f64>,
    pub tax_base: Option<f64>,
    pub plurality: Option<f64>,
    pub capital: Option<i64>,
    pub civilized: bool,
    pub human: bool,
}

fn is_tag(b: &[u8]) -> bool {
    b.len() == 3 && b.iter().all(u8::is_ascii_uppercase)
}

fn decode(bytes: &[u8]) -> String {
    WINDOWS_1252.decode(bytes).0.into_owned()
}

/// Escalar de um campo nomeado direto do bloco (primeira ocorrência).
fn field<'a>(block: &'a Block, key: &str) -> Option<&'a Scalar> {
    block.items.iter().find_map(|item| match item {
        Item::Pair {
            key: k,
            value: Value::Scalar(s),
            ..
        } if k.unquoted_bytes() == key.as_bytes() => Some(s),
        _ => None,
    })
}

fn f64_of(block: &Block, key: &str) -> Option<f64> {
    field(block, key)?.as_f64()
}
fn str_of(block: &Block, key: &str) -> Option<String> {
    field(block, key).map(|s| decode(s.unquoted_bytes()))
}

/// Lista, em ordem do arquivo, os blocos de país (chaves TAG de 3 maiúsculas).
pub fn scan(root: &Block) -> Vec<CountryRef> {
    root.items
        .iter()
        .enumerate()
        .filter_map(|(i, item)| match item {
            Item::Pair {
                key,
                value: Value::Block(_),
                ..
            } if is_tag(key.unquoted_bytes()) => Some(CountryRef {
                tag: decode(key.unquoted_bytes()),
                root_index: i,
            }),
            _ => None,
        })
        .collect()
}

/// TAG do jogador, lida do cabeçalho `player="ENG"`.
pub fn player_tag(root: &Block) -> Option<String> {
    str_of(root, "player")
}

/// Resume os campos do bloco de um país (já localizado por índice).
pub fn summarize(root: &Block, country: &CountryRef) -> CountrySummary {
    let block = match root.items.get(country.root_index) {
        Some(Item::Pair {
            value: Value::Block(b),
            ..
        }) => b,
        _ => return CountrySummary::default(),
    };
    CountrySummary {
        tag: country.tag.clone(),
        government_key: str_of(block, "government"),
        primary_culture: str_of(block, "primary_culture"),
        money: f64_of(block, "money"),
        prestige: f64_of(block, "prestige"),
        badboy: f64_of(block, "badboy"),
        research_points: f64_of(block, "research_points"),
        tax_base: f64_of(block, "tax_base"),
        plurality: f64_of(block, "plurality"),
        capital: field(block, "capital").and_then(Scalar::as_i64),
        civilized: field(block, "civilized")
            .and_then(Scalar::as_bool)
            .unwrap_or(false),
        human: field(block, "human")
            .and_then(Scalar::as_bool)
            .unwrap_or(false),
    }
}
