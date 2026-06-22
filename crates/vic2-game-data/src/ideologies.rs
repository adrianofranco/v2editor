//! `common/ideologies.txt` → ideologias, **achatadas na ordem de arquivo**.
//!
//! O save usa IDs numéricos (`ideology={ 1=… 2=… }`) que são **1-based** nesta
//! ordem achatada (CLAUDE.md §5, §12.1). O arquivo agrupa as ideologias
//! (`fascist_group = { fascist = {...} }`); achatamos ignorando os grupos.

use crate::clausewitz::{as_block, find, pairs, rgb};
use vic2_save_core::Block;

#[derive(Debug, Clone)]
pub struct Ideology {
    pub key: String,
    pub color: Option<[u8; 3]>,
}

/// Lê as ideologias achatadas, na ordem de carga. O índice `i` (0-based) do
/// vetor corresponde ao ID `i + 1` usado no save.
pub fn parse(root: &Block) -> Vec<Ideology> {
    let mut out = Vec::new();
    for (_group, group_value) in pairs(root) {
        let Some(group_block) = as_block(group_value) else {
            continue;
        };
        for (key, ideo_value) in pairs(group_block) {
            let Some(ib) = as_block(ideo_value) else {
                continue;
            };
            out.push(Ideology {
                key,
                color: find(ib, "color").and_then(as_block).and_then(rgb),
            });
        }
    }
    out
}
