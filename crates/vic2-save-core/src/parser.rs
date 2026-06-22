//! Parser de descida recursiva → AST lossless.
//!
//! Estratégia de trivia: cada `read_trivia()` que **não** for seguido por um item
//! é "devolvido" (rebobinando `pos`) para que pertença ao próximo item ou ao
//! fechamento do bloco. Isso preserva a posição exata de cada byte de whitespace.

use crate::ast::{Block, Item, Key, Save, Scalar, Value};
use crate::error::{Error, Result};
use crate::lexer::Lexer;

pub(crate) fn parse(input: &[u8]) -> Result<Save> {
    let mut lx = Lexer::new(input);
    let root = parse_block(&mut lx, true)?;
    // Resto após o conteúdo de topo (ex.: o `}` extra dos saves reais — ver
    // `Save::trailer`). Vazio em arquivos balanceados.
    let trailer = boxed(&input[lx.pos..]);
    Ok(Save { root, trailer })
}

#[inline]
fn boxed(s: &[u8]) -> Box<[u8]> {
    s.to_vec().into_boxed_slice()
}

/// Lê itens até `}` (quando `!top`) ou EOF (quando `top`). **Não** consome o `}`
/// final — quem o consome é [`parse_value`]. Preenche `ws_before_close`.
fn parse_block(lx: &mut Lexer, top: bool) -> Result<Block> {
    let mut items = Vec::new();
    loop {
        let ws = lx.read_trivia();
        match lx.peek() {
            None => {
                if top {
                    return Ok(Block {
                        items,
                        ws_before_close: boxed(ws),
                    });
                }
                return Err(Error::UnexpectedEof { pos: lx.pos });
            }
            Some(b'}') => {
                // Aninhado: `parse_braced` consome o `}`. No topo: `}` extra
                // (quirk dos saves reais) — paramos aqui e o resto vira trailer.
                // Em ambos os casos NÃO consumimos o `}`.
                return Ok(Block {
                    items,
                    ws_before_close: boxed(ws),
                });
            }
            Some(b'{') => {
                // Bloco posicional solto (array de blocos, ex.: `employees={ {…} }`).
                let block = parse_braced(lx)?;
                items.push(Item::Block {
                    ws_before: boxed(ws),
                    block,
                });
            }
            Some(_) => items.push(parse_item(lx, ws)?),
        }
    }
}

/// Consome `{ … }` assumindo o cursor sobre `{`; devolve o bloco interno e
/// consome o `}` final.
fn parse_braced(lx: &mut Lexer) -> Result<Block> {
    lx.pos += 1; // consome '{'
    let block = parse_block(lx, false)?;
    match lx.peek() {
        Some(b'}') => {
            lx.pos += 1; // consome '}'
            Ok(block)
        }
        _ => Err(Error::UnexpectedEof { pos: lx.pos }),
    }
}

/// `ws` é a trivia já lida que antecede este item.
fn parse_item<'a>(lx: &mut Lexer<'a>, ws: &'a [u8]) -> Result<Item> {
    let tok_pos = lx.pos;
    let tok = lx
        .read_token()
        .ok_or(Error::ExpectedToken { pos: tok_pos })?;
    if tok.is_empty() {
        return Err(Error::ExpectedToken { pos: tok_pos });
    }

    // Espia se vem um `=` (após eventual trivia). Se vier, é um par; senão é um
    // escalar solto e a trivia lida pertence ao próximo item (rebobina).
    let mark = lx.pos;
    let ws_after = lx.read_trivia();
    if lx.peek() == Some(b'=') {
        lx.pos += 1; // consome '='
        let ws_value = lx.read_trivia();
        let value = parse_value(lx)?;
        Ok(Item::Pair {
            ws_before_key: boxed(ws),
            key: Key::new(tok),
            ws_before_eq: boxed(ws_after),
            ws_before_value: boxed(ws_value),
            value,
        })
    } else {
        lx.pos = mark; // devolve a trivia
        Ok(Item::Scalar {
            ws_before: boxed(ws),
            scalar: Scalar::new(tok),
        })
    }
}

fn parse_value(lx: &mut Lexer) -> Result<Value> {
    match lx.peek() {
        Some(b'{') => Ok(Value::Block(parse_braced(lx)?)),
        Some(_) => {
            let pos = lx.pos;
            let tok = lx.read_token().ok_or(Error::ExpectedValue { pos })?;
            if tok.is_empty() {
                return Err(Error::ExpectedValue { pos });
            }
            Ok(Value::Scalar(Scalar::new(tok)))
        }
        None => Err(Error::UnexpectedEof { pos: lx.pos }),
    }
}
