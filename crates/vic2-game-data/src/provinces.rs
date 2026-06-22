//! `map/definition.csv` → ID de província → nome (e cor RGB do mapa).
//! Formato: `province;red;green;blue;name;x` (cabeçalho na 1ª linha; linhas-cauda
//! sem ID numérico — mares/inválidas — são ignoradas).

use std::collections::HashMap;

use crate::csv::rows;

#[derive(Debug, Clone)]
pub struct Province {
    pub name: String,
    pub rgb: [u8; 3],
}

/// Lê o mapa `id → província`. Pula a linha de cabeçalho e linhas sem ID válido.
pub fn parse(bytes: &[u8]) -> HashMap<u32, Province> {
    let mut out = HashMap::new();
    for row in rows(bytes) {
        if row.len() < 5 {
            continue;
        }
        let Ok(id) = row[0].trim().parse::<u32>() else {
            continue; // cabeçalho ("province") ou linha-cauda sem ID
        };
        let parse_u8 = |s: &str| s.trim().parse::<u8>().unwrap_or(0);
        out.insert(
            id,
            Province {
                name: row[4].trim().to_string(),
                rgb: [parse_u8(&row[1]), parse_u8(&row[2]), parse_u8(&row[3])],
            },
        );
    }
    out
}
