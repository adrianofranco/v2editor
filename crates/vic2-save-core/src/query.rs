//! Navegação e edição por *path* (CLAUDE.md §5).
//!
//! Sintaxe de path: segmentos separados por `.`; cada segmento é o nome de uma
//! chave, com índice opcional `[n]` (0-based) para escolher a n-ésima ocorrência
//! de uma chave duplicada (CLAUDE.md §3.1#1). Exemplos:
//!
//! ```text
//! ENG.capital
//! ENG.technology.flintlock_rifles
//! diplomacy.alliance[3].second
//! 300.name              # províncias são chaves numéricas
//! ```
//!
//! A comparação de chave é feita sobre a forma **sem aspas** do `raw`.

use crate::ast::{Block, Item, Key, Value};
use crate::error::{Error, Result};

/// Um segmento de path já analisado: nome da chave + índice da ocorrência.
struct Seg<'a> {
    name: &'a [u8],
    idx: usize,
}

fn parse_path(path: &str) -> Vec<Seg<'_>> {
    path.split('.')
        .map(|seg| {
            if let Some(open) = seg.find('[') {
                if seg.ends_with(']') {
                    let name = &seg[..open];
                    let idx = seg[open + 1..seg.len() - 1].parse().unwrap_or(0);
                    return Seg {
                        name: name.as_bytes(),
                        idx,
                    };
                }
            }
            Seg {
                name: seg.as_bytes(),
                idx: 0,
            }
        })
        .collect()
}

fn key_matches(key: &Key, name: &[u8]) -> bool {
    key.unquoted_bytes() == name
}

fn find<'a>(block: &'a Block, seg: &Seg) -> Option<&'a Value> {
    let mut count = 0usize;
    for item in &block.items {
        if let Item::Pair { key, value, .. } = item {
            if key_matches(key, seg.name) {
                if count == seg.idx {
                    return Some(value);
                }
                count += 1;
            }
        }
    }
    None
}

fn find_mut<'a>(block: &'a mut Block, seg: &Seg) -> Option<&'a mut Value> {
    let mut count = 0usize;
    for item in &mut block.items {
        if let Item::Pair { key, value, .. } = item {
            if key_matches(key, seg.name) {
                if count == seg.idx {
                    return Some(value);
                }
                count += 1;
            }
        }
    }
    None
}

/// Resolve um path read-only, devolvendo o `Value` alvo.
pub fn get<'a>(root: &'a Block, path: &str) -> Result<&'a Value> {
    let segs = parse_path(path);
    let mut block = root;
    let mut current: Option<&Value> = None;
    for (i, seg) in segs.iter().enumerate() {
        let v = find(block, seg).ok_or_else(|| Error::PathNotFound {
            path: path.to_string(),
        })?;
        current = Some(v);
        if i + 1 < segs.len() {
            match v {
                Value::Block(b) => block = b,
                Value::Scalar(_) => {
                    return Err(Error::CannotDescend {
                        path: path.to_string(),
                    })
                }
            }
        }
    }
    current.ok_or_else(|| Error::PathNotFound {
        path: path.to_string(),
    })
}

/// Resolve um path mutável (recursivo para satisfazer o borrow checker).
fn resolve_mut<'a>(block: &'a mut Block, segs: &[Seg], full: &str) -> Result<&'a mut Value> {
    let (head, tail) = segs.split_first().ok_or_else(|| Error::PathNotFound {
        path: full.to_string(),
    })?;
    let v = find_mut(block, head).ok_or_else(|| Error::PathNotFound {
        path: full.to_string(),
    })?;
    if tail.is_empty() {
        Ok(v)
    } else {
        match v {
            Value::Block(b) => resolve_mut(b, tail, full),
            Value::Scalar(_) => Err(Error::CannotDescend {
                path: full.to_string(),
            }),
        }
    }
}

/// Edição cirúrgica: substitui o `raw` do escalar no path por `new_raw`,
/// preservando todo o resto (CLAUDE.md §2, §5). `new_raw` são os bytes exatos do
/// novo token (o chamador é responsável por incluir aspas se for string).
pub fn set_scalar(root: &mut Block, path: &str, new_raw: &[u8]) -> Result<()> {
    let segs = parse_path(path);
    let v = resolve_mut(root, &segs, path)?;
    match v {
        Value::Scalar(s) => {
            *s = crate::ast::Scalar::new(new_raw);
            Ok(())
        }
        Value::Block(_) => Err(Error::NotAScalar {
            path: path.to_string(),
        }),
    }
}
