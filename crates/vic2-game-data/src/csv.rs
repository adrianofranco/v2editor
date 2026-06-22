//! Leitor de CSV `;`-delimitado do Victoria 2 (`localisation/*.csv`,
//! `map/definition.csv`). Formato CP1252, terminadores CRLF, sem aspas reais —
//! os campos são texto bruto entre `;`. Tolerante: nunca falha, só ignora o que
//! não entende.

use crate::clausewitz::decode;

/// Itera as linhas de um CSV `;`-delimitado já decodificado de CP1252.
/// Cada item é o vetor de campos da linha. Pula linhas vazias.
pub fn rows(bytes: &[u8]) -> impl Iterator<Item = Vec<String>> + '_ {
    let text = decode(bytes);
    text.lines()
        .map(|l| l.trim_end_matches('\r'))
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.split(';').map(|f| f.to_string()).collect::<Vec<_>>())
        // `collect` para desacoplar o lifetime do `text` local.
        .collect::<Vec<_>>()
        .into_iter()
}
