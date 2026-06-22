//! Writer de round-trip: percorre a AST e reemite cada token e cada byte de
//! trivia na ordem original. Se nada foi editado, a saída é **byte-idêntica** à
//! entrada (CLAUDE.md §2, §7).

use crate::ast::{Block, Item, Save, Value};

pub(crate) fn serialize(save: &Save) -> Vec<u8> {
    // Pré-aloca uma estimativa grosseira para reduzir realocações.
    let mut out = Vec::with_capacity(estimate(&save.root) + save.trailer.len());
    write_items(&save.root, &mut out);
    out.extend_from_slice(&save.root.ws_before_close);
    out.extend_from_slice(&save.trailer);
    out
}

pub(crate) fn serialize_value(value: &Value) -> Vec<u8> {
    let mut out = Vec::new();
    write_value(value, &mut out);
    out
}

fn write_items(block: &Block, out: &mut Vec<u8>) {
    for item in &block.items {
        write_item(item, out);
    }
}

fn write_item(item: &Item, out: &mut Vec<u8>) {
    match item {
        Item::Pair {
            ws_before_key,
            key,
            ws_before_eq,
            ws_before_value,
            value,
        } => {
            out.extend_from_slice(ws_before_key);
            out.extend_from_slice(&key.raw);
            out.extend_from_slice(ws_before_eq);
            out.push(b'=');
            out.extend_from_slice(ws_before_value);
            write_value(value, out);
        }
        Item::Scalar { ws_before, scalar } => {
            out.extend_from_slice(ws_before);
            out.extend_from_slice(&scalar.raw);
        }
        Item::Block { ws_before, block } => {
            out.extend_from_slice(ws_before);
            out.push(b'{');
            write_items(block, out);
            out.extend_from_slice(&block.ws_before_close);
            out.push(b'}');
        }
    }
}

fn write_value(value: &Value, out: &mut Vec<u8>) {
    match value {
        Value::Scalar(s) => out.extend_from_slice(&s.raw),
        Value::Block(b) => {
            out.push(b'{');
            write_items(b, out);
            out.extend_from_slice(&b.ws_before_close);
            out.push(b'}');
        }
    }
}

/// Estimativa de tamanho do bloco de topo (apenas para `with_capacity`).
fn estimate(block: &Block) -> usize {
    // Soma rasa dos tokens/trivia do primeiro nível; suficiente como hint.
    let mut n = block.ws_before_close.len();
    for item in &block.items {
        n += match item {
            Item::Pair {
                ws_before_key,
                key,
                ws_before_eq,
                ws_before_value,
                ..
            } => {
                ws_before_key.len() + key.raw.len() + ws_before_eq.len() + ws_before_value.len() + 1
            }
            Item::Scalar { ws_before, scalar } => ws_before.len() + scalar.raw.len(),
            Item::Block { ws_before, block } => ws_before.len() + block.ws_before_close.len() + 2,
        };
    }
    n
}
