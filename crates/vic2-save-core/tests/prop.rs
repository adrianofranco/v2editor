//! Property test (CLAUDE.md §7#3): para qualquer AST gerada, `parse` é o
//! inverso à esquerda de `serialize` — `parse(serialize(ast)) == ast`.
//!
//! O gerador garante que toda fronteira entre tokens tenha um separador
//! não-vazio (caso contrário dois tokens se fundiriam), e nunca emite `#` na
//! trivia nem caracteres estruturais dentro de tokens.

use proptest::prelude::*;
use vic2_save_core::{parse, serialize, Block, Item, Key, Save, Scalar, Value};

/// Separador obrigatório (sempre não-vazio) antes de cada item.
fn sep() -> impl Strategy<Value = Vec<u8>> {
    prop_oneof![
        Just(b" ".to_vec()),
        Just(b"  ".to_vec()),
        Just(b"\t".to_vec()),
        Just(b"\r\n".to_vec()),
        Just(b"\n".to_vec()),
        Just(b" \t ".to_vec()),
    ]
}

/// Trivia opcional (pode ser vazia): em volta de `=` e antes de `}`.
fn opt_ws() -> impl Strategy<Value = Vec<u8>> {
    prop_oneof![
        Just(Vec::new()),
        Just(b" ".to_vec()),
        Just(b"\t".to_vec()),
        Just(b"\r\n".to_vec()),
    ]
}

/// Token sem whitespace/estrutural/`#`/aspas internas.
fn token() -> impl Strategy<Value = Vec<u8>> {
    prop_oneof![
        "[0-9]{1,5}".prop_map(String::into_bytes),
        "[a-z]{1,4}".prop_map(String::into_bytes),
        "[a-zA-Z0-9]{0,4}".prop_map(|s| {
            let mut v = vec![b'"'];
            v.extend_from_slice(s.as_bytes());
            v.push(b'"');
            v
        }),
    ]
}

fn scalar() -> impl Strategy<Value = Scalar> {
    token().prop_map(|t| Scalar::new(&t))
}

fn block_with<S>(value_strat: S) -> impl Strategy<Value = Block>
where
    S: Strategy<Value = Value> + 'static,
{
    let pair = (sep(), token(), opt_ws(), opt_ws(), value_strat).prop_map(|(wk, k, weq, wv, v)| {
        Item::Pair {
            ws_before_key: wk.into_boxed_slice(),
            key: Key::new(&k),
            ws_before_eq: weq.into_boxed_slice(),
            ws_before_value: wv.into_boxed_slice(),
            value: v,
        }
    });
    let loose = (sep(), scalar()).prop_map(|(w, s)| Item::Scalar {
        ws_before: w.into_boxed_slice(),
        scalar: s,
    });
    let item = prop_oneof![pair, loose];
    (prop::collection::vec(item, 0..4), opt_ws()).prop_map(|(items, w)| Block {
        items,
        ws_before_close: w.into_boxed_slice(),
    })
}

/// Valor aninhado até profundidade 2 (escalar | bloco-de-escalares).
fn nested_value() -> impl Strategy<Value = Value> {
    prop_oneof![
        scalar().prop_map(Value::Scalar),
        block_with(scalar().prop_map(Value::Scalar)).prop_map(Value::Block),
    ]
}

fn save_strat() -> impl Strategy<Value = Save> {
    block_with(nested_value()).prop_map(|root| Save {
        root,
        ..Default::default()
    })
}

proptest! {
    #[test]
    fn parse_is_left_inverse_of_serialize(save in save_strat()) {
        let bytes = serialize(&save);
        let parsed = parse(&bytes);
        prop_assert!(
            parsed.is_ok(),
            "parse falhou em {:?}",
            String::from_utf8_lossy(&bytes)
        );
        prop_assert_eq!(parsed.unwrap(), save);
    }
}
