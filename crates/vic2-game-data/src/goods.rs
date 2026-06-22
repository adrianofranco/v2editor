//! `common/goods.txt` → bens de comércio, **achatados na ordem de arquivo**.
//!
//! A ordem define os índices de `worldmarket_pool`/`price_pool` no save
//! (CLAUDE.md §12.1). O arquivo é categorizado (`military_goods = { ammunition =
//! {...} ... }`); achatamos ignorando os blocos de categoria.

use crate::clausewitz::{as_block, find, get_f64, pairs, rgb};
use vic2_save_core::Block;

#[derive(Debug, Clone)]
pub struct Good {
    pub key: String,
    pub cost: Option<f64>,
    pub color: Option<[u8; 3]>,
}

/// Lê os bens achatados, na ordem de carga (= ordem dos índices no save).
pub fn parse(root: &Block) -> Vec<Good> {
    let mut out = Vec::new();
    for (_category, cat_value) in pairs(root) {
        let Some(cat_block) = as_block(cat_value) else {
            continue;
        };
        for (key, good_value) in pairs(cat_block) {
            let Some(gb) = as_block(good_value) else {
                continue;
            };
            out.push(Good {
                key,
                cost: get_f64(gb, "cost"),
                color: find(gb, "color").and_then(as_block).and_then(rgb),
            });
        }
    }
    out
}
