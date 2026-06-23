//! Extração de domínio dos países do save, para o dashboard (Fases 2–3). Opera
//! sobre a AST do `vic2-save-core`; os números mágicos (governo, cultura) são
//! traduzidos via `vic2-game-data`. A edição é **diff mínima**: troca apenas o
//! `raw` do escalar alvo (CLAUDE.md §2, §5).

use encoding_rs::WINDOWS_1252;
use vic2_save_core::{Block, Item, Save, Scalar, Value};

/// Ponteiro para um bloco de país no topo do save.
pub struct CountryRef {
    pub tag: String,
    /// Índice em `save.root.items` (caminho de 1 nível p/ a árvore/edição).
    pub root_index: usize,
}

/// Resumo dos campos exibidos no painel de nação.
#[derive(Default, Clone)]
pub struct CountrySummary {
    pub tag: String,
    pub government_key: Option<String>,
    pub primary_culture: Option<String>,
    pub money: Option<f64>,
    pub prestige: Option<f64>,
    pub badboy: Option<f64>,
    pub research_points: Option<f64>,
    pub tax_base: Option<f64>,
    pub plurality: Option<f64>,
    pub capital: Option<i64>,
    pub civilized: bool,
    pub human: bool,
}

fn is_tag(b: &[u8]) -> bool {
    b.len() == 3 && b.iter().all(u8::is_ascii_uppercase)
}

fn decode(bytes: &[u8]) -> String {
    WINDOWS_1252.decode(bytes).0.into_owned()
}

/// Escalar de um campo nomeado direto do bloco (primeira ocorrência).
fn field<'a>(block: &'a Block, key: &str) -> Option<&'a Scalar> {
    block.items.iter().find_map(|item| match item {
        Item::Pair {
            key: k,
            value: Value::Scalar(s),
            ..
        } if k.unquoted_bytes() == key.as_bytes() => Some(s),
        _ => None,
    })
}

fn f64_of(block: &Block, key: &str) -> Option<f64> {
    field(block, key)?.as_f64()
}
fn str_of(block: &Block, key: &str) -> Option<String> {
    field(block, key).map(|s| decode(s.unquoted_bytes()))
}

/// Lista, em ordem do arquivo, os blocos de país (chaves TAG de 3 maiúsculas).
pub fn scan(root: &Block) -> Vec<CountryRef> {
    root.items
        .iter()
        .enumerate()
        .filter_map(|(i, item)| match item {
            Item::Pair {
                key,
                value: Value::Block(_),
                ..
            } if is_tag(key.unquoted_bytes()) => Some(CountryRef {
                tag: decode(key.unquoted_bytes()),
                root_index: i,
            }),
            _ => None,
        })
        .collect()
}

/// TAG do jogador, lida do cabeçalho `player="ENG"`.
pub fn player_tag(root: &Block) -> Option<String> {
    str_of(root, "player")
}

/// Resume os campos do bloco de um país (já localizado por índice).
pub fn summarize(root: &Block, country: &CountryRef) -> CountrySummary {
    let block = match root.items.get(country.root_index) {
        Some(Item::Pair {
            value: Value::Block(b),
            ..
        }) => b,
        _ => return CountrySummary::default(),
    };
    CountrySummary {
        tag: country.tag.clone(),
        government_key: str_of(block, "government"),
        primary_culture: str_of(block, "primary_culture"),
        money: f64_of(block, "money"),
        prestige: f64_of(block, "prestige"),
        badboy: f64_of(block, "badboy"),
        research_points: f64_of(block, "research_points"),
        tax_base: f64_of(block, "tax_base"),
        plurality: f64_of(block, "plurality"),
        capital: field(block, "capital").and_then(Scalar::as_i64),
        civilized: field(block, "civilized")
            .and_then(Scalar::as_bool)
            .unwrap_or(false),
        human: field(block, "human")
            .and_then(Scalar::as_bool)
            .unwrap_or(false),
    }
}

/// Bloco do país localizado por índice de topo.
fn country_block(root: &Block, root_index: usize) -> Option<&Block> {
    match root.items.get(root_index) {
        Some(Item::Pair {
            value: Value::Block(b),
            ..
        }) => Some(b),
        _ => None,
    }
}

/// Valor escalar (decodificado, sem aspas) de um campo do país. `None` se o
/// campo não existe ou é um bloco. Usado para ler reformas/governo na edição.
pub fn field_str(root: &Block, root_index: usize, key: &str) -> Option<String> {
    str_of(country_block(root, root_index)?, key)
}

/// **Edição diff mínima**: substitui o `raw` do escalar do campo `key` no bloco
/// do país por `raw`. Não cria campos novos (retorna `false` se ausente) e não
/// toca em nenhum outro byte. `raw` deve ser o token bruto já em CP1252 (sem
/// aspas para barewords/números).
pub fn set_field(save: &mut Save, root_index: usize, key: &str, raw: &[u8]) -> bool {
    let Some(Item::Pair {
        value: Value::Block(block),
        ..
    }) = save.root.items.get_mut(root_index)
    else {
        return false;
    };
    for item in &mut block.items {
        if let Item::Pair {
            key: k,
            value: Value::Scalar(s),
            ..
        } = item
        {
            if k.unquoted_bytes() == key.as_bytes() {
                *s = Scalar::new(raw);
                return true;
            }
        }
    }
    false
}

/// Sub-bloco `technology` do país.
fn tech_block(block: &Block) -> Option<&Block> {
    block.items.iter().find_map(|it| match it {
        Item::Pair {
            key,
            value: Value::Block(b),
            ..
        } if key.unquoted_bytes() == b"technology" => Some(b),
        _ => None,
    })
}

/// Primeiro escalar posicional de um bloco-lista (ex.: o `1` em `{1 0.000}`).
fn first_positional(block: &Block) -> Option<&Scalar> {
    block.items.iter().find_map(|it| match it {
        Item::Scalar { scalar, .. } => Some(scalar),
        _ => None,
    })
}

/// Lista as tecnologias do país: `(nome, pesquisada)`. Cada tech é
/// `nome={pesquisada progresso}`; o 1º número (`1`/`0`) é "pesquisada".
pub fn technologies(root: &Block, root_index: usize) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    let Some(cblock) = country_block(root, root_index) else {
        return out;
    };
    let Some(tech) = tech_block(cblock) else {
        return out;
    };
    for item in &tech.items {
        if let Item::Pair {
            key,
            value: Value::Block(b),
            ..
        } = item
        {
            let researched = first_positional(b).is_some_and(|s| s.unquoted_bytes() == b"1");
            out.push((decode(key.unquoted_bytes()), researched));
        }
    }
    out
}

/// **Edição diff mínima** de uma tech: troca só o 1º escalar (`1`/`0`) do bloco
/// `nome={..}`, preservando o progresso. `false` se a tech não existe no país.
pub fn set_tech(save: &mut Save, root_index: usize, tech_name: &str, researched: bool) -> bool {
    let Some(Item::Pair {
        value: Value::Block(cblock),
        ..
    }) = save.root.items.get_mut(root_index)
    else {
        return false;
    };
    let Some(tech) = cblock.items.iter_mut().find_map(|it| match it {
        Item::Pair {
            key,
            value: Value::Block(b),
            ..
        } if key.unquoted_bytes() == b"technology" => Some(b),
        _ => None,
    }) else {
        return false;
    };
    for item in &mut tech.items {
        if let Item::Pair {
            key,
            value: Value::Block(b),
            ..
        } = item
        {
            if key.unquoted_bytes() == tech_name.as_bytes() {
                for inner in &mut b.items {
                    if let Item::Scalar { scalar, .. } = inner {
                        *scalar = Scalar::new(if researched { b"1" } else { b"0" });
                        return true;
                    }
                }
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_field_e_diff_minimo() {
        let input = b"ENG=\r\n{\r\n\tmoney=100.000\r\n\tprestige=5.000\r\n}\r\n";
        let mut save = vic2_save_core::parse(input).unwrap();
        assert!(set_field(&mut save, 0, "money", b"999"));
        // Só `money` mudou; `prestige` e toda a formatação intactos.
        assert_eq!(
            vic2_save_core::serialize(&save),
            b"ENG=\r\n{\r\n\tmoney=999\r\n\tprestige=5.000\r\n}\r\n"
        );
        // Campo inexistente é no-op (não cria nada).
        assert!(!set_field(&mut save, 0, "inexistente", b"1"));
    }

    #[test]
    fn set_tech_preserva_progresso_e_e_diff_minimo() {
        let input =
            b"ENG=\r\n{\r\n\ttechnology=\r\n\t{\r\n\t\tflintlock_rifles={0 0.500}\r\n\t}\r\n}\r\n";
        let mut save = vic2_save_core::parse(input).unwrap();
        assert_eq!(
            technologies(&save.root, 0),
            vec![("flintlock_rifles".to_string(), false)]
        );
        assert!(set_tech(&mut save, 0, "flintlock_rifles", true));
        // Só o `0`→`1` mudou; o progresso `0.500` ficou intacto.
        assert_eq!(
            vic2_save_core::serialize(&save),
            b"ENG=\r\n{\r\n\ttechnology=\r\n\t{\r\n\t\tflintlock_rifles={1 0.500}\r\n\t}\r\n}\r\n"
        );
    }

    /// Ponta a ponta no save real: scan → set_field → serialize muda só o token
    /// alvo; o resto do arquivo de 17 MB fica byte-idêntico. Auto-pula se ausente.
    #[test]
    fn edicao_no_save_real_e_diff_minima() {
        let p = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../The_United Kingdom1836_01_01.v2"
        );
        if !std::path::Path::new(p).exists() {
            eprintln!("fixture ausente — teste pulado");
            return;
        }
        let bytes = std::fs::read(p).unwrap();
        let mut save = vic2_save_core::parse(&bytes).unwrap();
        // Canário: round-trip sem editar é idêntico.
        assert_eq!(vic2_save_core::serialize(&save), bytes);

        let tag = player_tag(&save.root).unwrap();
        let idx = scan(&save.root)
            .into_iter()
            .find(|c| c.tag == tag)
            .unwrap()
            .root_index;
        assert!(set_field(&mut save, idx, "money", b"1.000"));

        let out = vic2_save_core::serialize(&save);
        assert_ne!(out, bytes);
        // Prefixo + sufixo comuns cobrem quase tudo: a mudança é um trecho ínfimo.
        let pre = bytes.iter().zip(&out).take_while(|(a, b)| a == b).count();
        let suf = bytes
            .iter()
            .rev()
            .zip(out.iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        let changed = bytes.len().saturating_sub(pre + suf);
        assert!(changed < 40, "mudança não foi mínima: {changed} bytes");
    }
}
