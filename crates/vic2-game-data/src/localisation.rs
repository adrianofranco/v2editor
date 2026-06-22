//! `localisation/*.csv` → `chave → nome humano` (inglês).
//!
//! Formato: `KEY;English;French;German;…` (`;`-delimitado, CP1252). Mescla todos
//! os CSVs num só mapa; arquivos lidos depois sobrescrevem (mods/expansões têm
//! precedência — CLAUDE.md §12.2). A coluna 1 (índice 0) é a chave; a coluna 2
//! (índice 1) é o texto em inglês.
//!
//! Chaves úteis: a própria TAG → nome do país (`ENG` → "The United Kingdom"),
//! e `TAG_<governo>` → nome por governo (`ENG_absolute_monarchy` → "The British
//! Empire").

use std::collections::HashMap;

use crate::csv::rows;

/// Acumula as entradas de um CSV no mapa (sobrescrevendo chaves repetidas).
pub fn merge_into(map: &mut HashMap<String, String>, bytes: &[u8]) {
    for row in rows(bytes) {
        if row.len() < 2 {
            continue;
        }
        let key = row[0].trim();
        let value = row[1].trim();
        if key.is_empty() || value.is_empty() {
            continue;
        }
        map.insert(key.to_string(), value.to_string());
    }
}
