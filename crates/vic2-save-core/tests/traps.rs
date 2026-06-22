//! Um teste por armadilha da CLAUDE.md §3.1. Cada um prova round-trip
//! byte-idêntico de um trecho que derruba parsers ingênuos.

use vic2_save_core::{parse, serialize, Item, ScalarKind, Value};

fn roundtrip(input: &[u8]) {
    let save = parse(input).expect("parse falhou");
    let out = serialize(&save);
    assert_eq!(out, input, "round-trip NÃO byte-idêntico");
}

#[test]
fn dup_keys() {
    // §3.1#1 — chaves duplicadas são semânticas: nunca colapsar.
    let input = b"active_party=1\r\nactive_party=2\r\nactive_party=5\r\n";
    roundtrip(input);
    let save = parse(input).unwrap();
    assert_eq!(
        save.root.items.len(),
        3,
        "as 3 ocorrências devem ser preservadas"
    );
}

#[test]
fn unindented_numeric_keys() {
    // §3.1#3 — chaves numéricas na coluna 0 dentro de um bloco.
    roundtrip(b"ideology=\r\n{\r\n1=0.500\r\n2=0.500\r\n}\r\n");
}

#[test]
fn mixed_block() {
    // §3.1#4 — escalar solto e bloco-lista posicional.
    roundtrip(b"setgameplayoptions={ 2 }\r\nflintlock_rifles={1 0.000}\r\n");
}

#[test]
fn empty_block() {
    roundtrip(b"front={}\r\n");
}

#[test]
fn float_formatting_preserved() {
    // §3.1#5 — 100.000 não pode virar 100; 0.000 não pode virar 0.
    let input = b"garrison=100.000\r\nzero=0.000\r\n";
    roundtrip(input);
    let save = parse(input).unwrap();
    match &save.root.items[0] {
        Item::Pair {
            value: Value::Scalar(s),
            ..
        } => {
            assert_eq!(&*s.raw, b"100.000");
            assert_eq!(s.kind, ScalarKind::Float);
        }
        _ => panic!("esperava par escalar"),
    }
}

#[test]
fn crlf_preserved() {
    // §3.1#6
    roundtrip(b"a=1\r\nb=2\r\n");
}

#[test]
fn mixed_line_endings() {
    // CRLF e LF misturados (visto em arquivos reais) — preservar exatamente.
    roundtrip(b"a=1\nb=2\r\nc=3\n");
}

#[test]
fn date_key_and_value() {
    // §3.1#7 — datas como chave (history) e como valor entre aspas.
    let input = b"start_date=\"1836.1.1\"\r\n1835.10.2=\r\n{\r\n\tevent=1\r\n}\r\n";
    roundtrip(input);
    let save = parse(input).unwrap();
    match &save.root.items[0] {
        Item::Pair {
            value: Value::Scalar(s),
            ..
        } => assert_eq!(s.kind, ScalarKind::Date),
        _ => panic!("esperava par escalar"),
    }
}

#[test]
fn cp1252_roundtrip() {
    // §3.1#8 — 0xE9 = 'é' em CP1252; o core trata como byte opaco.
    roundtrip(b"name=\"Z\xe9rich\"\r\n");
}

#[test]
fn country_tags_and_no_owner() {
    // §3.1#9 — tag como string e como chave bareword; "---" sem dono.
    roundtrip(b"owner=\"RUS\"\r\nRUS=\r\n{\r\nhuman=yes\r\n}\r\ncontroller=\"---\"\r\n");
}

#[test]
fn comment_preserved() {
    // §3.3 — comentários `#` existem no formato; preservados como trivia.
    roundtrip(b"# cabecalho\r\na=1 # inline\r\n");
}

#[test]
fn spaced_equals() {
    // §3.3 — formatação dos arquivos de dados do jogo (espaço ao redor de `=`).
    roundtrip(b"cost = 17.50\r\n");
}

#[test]
fn nested_blocks() {
    roundtrip(
        b"ENG=\r\n{\r\n\ttechnology=\r\n\t{\r\n\t\tflintlock_rifles={1 0.000}\r\n\t}\r\n}\r\n",
    );
}

#[test]
fn no_trailing_newline() {
    roundtrip(b"a=1");
}

#[test]
fn leading_and_trailing_whitespace() {
    roundtrip(b"\r\n\r\n  a=1\r\n\r\n");
}

#[test]
fn empty_input() {
    roundtrip(b"");
    roundtrip(b"\r\n  \r\n");
}

#[test]
fn trailing_extra_brace() {
    // Saves reais do Vic2 terminam com um `}` a mais (sem `{`) que o jogo tolera;
    // capturamos como trailer e reemitimos — round-trip preservado.
    let input = b"date=\"1836.1.1\"\r\nregion=\r\n{\r\n\tindex=1\r\n}\r\n}\r\n";
    roundtrip(input);
    let save = parse(input).unwrap();
    assert_eq!(&*save.trailer, b"}\r\n", "o '}}' extra vai pro trailer");
    assert_eq!(save.root.items.len(), 2, "date e region no topo");
}

#[test]
fn loose_blocks() {
    // §3.1#4 — arrays de blocos SEM chave, ex.: `employees={ {…} {…} }` (save real).
    let input = b"employees=\r\n{\r\n\r\n\t{\r\n\t\tprovince_pop_id=\r\n\t\t{\r\n\t\t\tprovince_id=1\r\n\t\t}\r\n\t}\r\n\t{\r\n\t\tid=2\r\n\t}\r\n}\r\n";
    roundtrip(input);
    let save = parse(input).unwrap();
    // `employees` é um par cujo valor-bloco contém dois itens, ambos blocos soltos.
    match &save.root.items[0] {
        Item::Pair {
            value: Value::Block(b),
            ..
        } => {
            assert_eq!(b.items.len(), 2);
            assert!(matches!(b.items[0], Item::Block { .. }));
            assert!(matches!(b.items[1], Item::Block { .. }));
        }
        _ => panic!("esperava employees= bloco"),
    }
}
