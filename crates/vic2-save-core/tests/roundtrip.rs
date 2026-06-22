//! Golden round-trip (CLAUDE.md §7, teste #1) + edição com diff mínimo (#2).
//!
//! O save real de 17,6 MB não está versionado; usamos (a) um arquivo real de
//! `history/countries` (mesma engine Clausewitz) e (b) um save sintético que
//! reúne as armadilhas da §3.1. Quando o `.v2` completo estiver disponível,
//! aponte um teste para `tests/fixtures/uk_1836.v2`.

use std::path::PathBuf;
use vic2_save_core::{parse, query, serialize, serialize_value};

/// Golden no save real de 17,6 MB (não versionado). Roda se o arquivo existir na
/// raiz do projeto ou em `$VIC2_GOLDEN`; caso contrário, é pulado (não falha).
#[test]
fn golden_roundtrip_real_full_save() {
    let path = std::env::var_os("VIC2_GOLDEN")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
                .join("The_United Kingdom1836_01_01.v2")
        });
    let Ok(bytes) = std::fs::read(&path) else {
        eprintln!("(pulado: save real não encontrado em {})", path.display());
        return;
    };
    let save = parse(&bytes).expect("parse do save real");
    assert_eq!(serialize(&save), bytes, "save real NÃO byte-idêntico");
}

/// Arquivo real do jogo (history/countries/ABU). ASCII + CRLF (com LF solto).
const ABU_HISTORY: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tests/fixtures/abu_history.txt"
));

#[test]
fn golden_roundtrip_real_history_file() {
    let save = parse(ABU_HISTORY).expect("parse do history real");
    let out = serialize(&save);
    assert_eq!(out, ABU_HISTORY, "history real NÃO byte-idêntico");
}

/// Save sintético: CRLF + CP1252 + dup keys + bloco misto + chaves numéricas não
/// indentadas + datas + tags.
const SYNTH: &[u8] = b"date=\"1836.1.1\"\r\nplayer=\"ENG\"\r\n\
1=\r\n{\r\nname=\"Z\xe9rich\"\r\nartisans=\r\n{\r\nsize=1000\r\n\
ideology=\r\n{\r\n1=0.500\r\n2=0.500\r\n}\r\n}\r\n}\r\n\
ENG=\r\n{\r\nactive_party=1\r\nactive_party=2\r\n\
technology={flintlock_rifles={1 0.000}}\r\n}\r\n\
setgameplayoptions={ 2 }\r\n";

#[test]
fn golden_roundtrip_synthetic() {
    let save = parse(SYNTH).expect("parse sintético");
    assert_eq!(serialize(&save), SYNTH, "sintético NÃO byte-idêntico");
}

#[test]
fn get_navigates_paths() {
    let save = parse(SYNTH).unwrap();

    let v = query::get(&save.root, "player").unwrap();
    assert_eq!(serialize_value(v), b"\"ENG\"");

    let v = query::get(&save.root, "1.artisans.size").unwrap();
    assert_eq!(serialize_value(v), b"1000");

    // chave duplicada por índice (§3.1#1)
    let v = query::get(&save.root, "ENG.active_party[1]").unwrap();
    assert_eq!(serialize_value(v), b"2");

    // caminho inexistente
    assert!(query::get(&save.root, "ENG.inexistente").is_err());
}

#[test]
fn set_is_minimal_diff() {
    // CLAUDE.md §7#2 — editar 1 valor muda SÓ aquele intervalo de bytes.
    let mut save = parse(SYNTH).unwrap();
    query::set_scalar(&mut save.root, "1.artisans.size", b"999999").unwrap();
    let out = serialize(&save);

    let original = String::from_utf8_lossy(SYNTH).into_owned();
    let edited = String::from_utf8_lossy(&out).into_owned();
    // O único delta possível é "size=1000" -> "size=999999".
    assert_eq!(original.replace("size=1000", "size=999999"), edited);
}

#[test]
fn set_rejects_block_target() {
    let mut save = parse(SYNTH).unwrap();
    assert!(query::set_scalar(&mut save.root, "ENG", b"x").is_err());
}
