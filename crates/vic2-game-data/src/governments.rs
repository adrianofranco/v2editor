//! `common/governments.txt` → tipos de governo, em ordem de carga.
//!
//! No save, o bloco de país usa o **nome** (`government=hms_government`), já
//! legível; o campo numérico `government=N` do cabeçalho (jogador) é um índice
//! nesta ordem. A `flag_type` escolhe a variante de bandeira (`TAG_<flag_type>.tga`).

use crate::clausewitz::{as_block, as_str, find, get_bool, get_i64, pairs};
use vic2_save_core::Block;

#[derive(Debug, Clone)]
pub struct Government {
    /// Chave/nome do governo (ex.: `hms_government`).
    pub key: String,
    /// Variante de bandeira (`monarchy`, `republic`, `communist`, `fascist`).
    pub flag_type: Option<String>,
    pub election: bool,
    pub appoint_ruling_party: bool,
    pub duration: Option<i64>,
}

/// Lê os governos na ordem em que aparecem no arquivo.
pub fn parse(root: &Block) -> Vec<Government> {
    pairs(root)
        .filter_map(|(key, value)| {
            let b = as_block(value)?;
            Some(Government {
                key,
                flag_type: find(b, "flagType").and_then(as_str),
                election: get_bool(b, "election", false),
                appoint_ruling_party: get_bool(b, "appoint_ruling_party", false),
                duration: get_i64(b, "duration"),
            })
        })
        .collect()
}
