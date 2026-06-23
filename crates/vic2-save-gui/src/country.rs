//! Extração de domínio dos países do save, para o dashboard (Fases 2–3). Opera
//! sobre a AST do `vic2-save-core`; os números mágicos (governo, cultura) são
//! traduzidos via `vic2-game-data`. A edição é **diff mínima**: troca apenas o
//! `raw` do escalar alvo (CLAUDE.md §2, §5).

use encoding_rs::WINDOWS_1252;
use vic2_save_core::{Block, Item, Scalar, Value};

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

/// Caminho (índices na AST) até o escalar do campo `key` no bloco do país, ou
/// `None` se ausente/não-escalar. A mutação em si é feita por
/// `crate::app::set_scalar_at`, que registra undo. Não cria campos novos.
pub fn field_path(root: &Block, root_index: usize, key: &str) -> Option<Vec<usize>> {
    let block = country_block(root, root_index)?;
    let item_index = block.items.iter().position(|item| {
        matches!(item,
            Item::Pair { key: k, value: Value::Scalar(_), .. }
            if k.unquoted_bytes() == key.as_bytes())
    })?;
    Some(vec![root_index, item_index])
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

/// Caminho até o 1º escalar posicional (`1`/`0` = "pesquisada") do bloco
/// `nome={..}` da tech. O token de progresso fica intacto na edição.
pub fn tech_path(root: &Block, root_index: usize, tech_name: &str) -> Option<Vec<usize>> {
    let cblock = country_block(root, root_index)?;
    let tech_idx = cblock.items.iter().position(|it| {
        matches!(it,
            Item::Pair { key, value: Value::Block(_), .. }
            if key.unquoted_bytes() == b"technology")
    })?;
    let Item::Pair {
        value: Value::Block(tech),
        ..
    } = &cblock.items[tech_idx]
    else {
        return None;
    };
    let entry_idx = tech.items.iter().position(|it| {
        matches!(it,
            Item::Pair { key, value: Value::Block(_), .. }
            if key.unquoted_bytes() == tech_name.as_bytes())
    })?;
    let Item::Pair {
        value: Value::Block(b),
        ..
    } = &tech.items[entry_idx]
    else {
        return None;
    };
    let scalar_idx = b
        .items
        .iter()
        .position(|it| matches!(it, Item::Scalar { .. }))?;
    Some(vec![root_index, tech_idx, entry_idx, scalar_idx])
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::app::set_scalar_at;

    #[test]
    fn set_field_e_diff_minimo() {
        let input = b"ENG=\r\n{\r\n\tmoney=100.000\r\n\tprestige=5.000\r\n}\r\n";
        let mut save = vic2_save_core::parse(input).unwrap();
        let path = field_path(&save.root, 0, "money").unwrap();
        let old = set_scalar_at(&mut save, &path, b"999").unwrap();
        assert_eq!(&*old, b"100.000");
        // Só `money` mudou; `prestige` e toda a formatação intactos.
        assert_eq!(
            vic2_save_core::serialize(&save),
            b"ENG=\r\n{\r\n\tmoney=999\r\n\tprestige=5.000\r\n}\r\n"
        );
        // Campo inexistente não tem caminho (não cria nada).
        assert!(field_path(&save.root, 0, "inexistente").is_none());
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
        let path = tech_path(&save.root, 0, "flintlock_rifles").unwrap();
        set_scalar_at(&mut save, &path, b"1").unwrap();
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
        let path = field_path(&save.root, idx, "money").unwrap();
        set_scalar_at(&mut save, &path, b"1.000").unwrap();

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
