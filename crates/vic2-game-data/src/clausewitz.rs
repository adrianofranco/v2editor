//! Helpers de navegação sobre a AST do `vic2-save-core`, usados para ler os
//! arquivos de definição do jogo (que são Clausewitz puro — CLAUDE.md §3.3).
//!
//! Tudo aqui é tolerante: nada de `panic`/`unwrap` (CLAUDE.md §6, ADR 0003).

use vic2_save_core::{Block, Item, Scalar, Value};

/// Decodifica bytes CP1252 (Windows-1252) para `String`. A decodificação de
/// encoding vive **neste** crate; o core segue agnóstico (ADR 0003).
pub fn decode(bytes: &[u8]) -> String {
    encoding_rs::WINDOWS_1252.decode(bytes).0.into_owned()
}

/// Itera os pares nomeados de um bloco, **em ordem**: `(chave_decodificada, valor)`.
/// Ignora escalares posicionais soltos e blocos sem chave.
pub fn pairs(block: &Block) -> impl Iterator<Item = (String, &Value)> {
    block.items.iter().filter_map(|item| match item {
        Item::Pair { key, value, .. } => Some((decode(key.unquoted_bytes()), value)),
        _ => None,
    })
}

/// Bloco interno de um valor, se for bloco.
pub fn as_block(value: &Value) -> Option<&Block> {
    match value {
        Value::Block(b) => Some(b),
        Value::Scalar(_) => None,
    }
}

/// Valor escalar como `String` decodificada (sem aspas).
pub fn as_str(value: &Value) -> Option<String> {
    match value {
        Value::Scalar(s) => Some(decode(s.unquoted_bytes())),
        Value::Block(_) => None,
    }
}

/// Primeiro valor cujo par tem a chave dada (chaves podem repetir; pegamos o 1º).
pub fn find<'a>(block: &'a Block, key: &str) -> Option<&'a Value> {
    pairs(block).find(|(k, _)| k == key).map(|(_, v)| v)
}

/// Lê uma chave booleana estilo Clausewitz (`yes`/`no`); ausente => `default`.
pub fn get_bool(block: &Block, key: &str, default: bool) -> bool {
    match find(block, key).and_then(as_str).as_deref() {
        Some("yes") => true,
        Some("no") => false,
        _ => default,
    }
}

/// Lê uma chave inteira.
pub fn get_i64(block: &Block, key: &str) -> Option<i64> {
    match find(block, key)? {
        Value::Scalar(s) => s.as_i64(),
        Value::Block(_) => None,
    }
}

/// Lê uma chave float.
pub fn get_f64(block: &Block, key: &str) -> Option<f64> {
    match find(block, key)? {
        Value::Scalar(s) => s.as_f64(),
        Value::Block(_) => None,
    }
}

/// Escalares posicionais de um bloco-lista (ex.: `color = { 208 202 127 }`).
pub fn positional(block: &Block) -> impl Iterator<Item = &Scalar> {
    block.items.iter().filter_map(|item| match item {
        Item::Scalar { scalar, .. } => Some(scalar),
        _ => None,
    })
}

/// Lê uma cor RGB de um bloco `{ r g b }` (valores 0–255).
pub fn rgb(block: &Block) -> Option<[u8; 3]> {
    let mut it = positional(block).filter_map(|s| s.as_f64());
    let r = it.next()?;
    let g = it.next()?;
    let b = it.next()?;
    Some([r as u8, g as u8, b as u8])
}
