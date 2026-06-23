//! Extração e edição de domínio de **províncias e POPs** (Fase 3). Navega a AST
//! por índices (província no topo → POP dentro da província → campo dentro do
//! POP) e edita por diff mínimo (CLAUDE.md §2, §5).

use encoding_rs::WINDOWS_1252;
use vic2_save_core::{Block, Item, Scalar, ScalarKind, Value};

/// Os 12 tipos de POP (CLAUDE.md §5).
pub const POP_TYPES: [&str; 12] = [
    "aristocrats",
    "artisans",
    "bureaucrats",
    "capitalists",
    "clergymen",
    "clerks",
    "craftsmen",
    "farmers",
    "labourers",
    "officers",
    "slaves",
    "soldiers",
];

fn decode(bytes: &[u8]) -> String {
    WINDOWS_1252.decode(bytes).0.into_owned()
}

/// Ponteiro para uma província (bloco de chave inteira no topo do save).
pub struct ProvinceRef {
    pub id: u32,
    pub root_index: usize,
    pub name: String,
}

/// Ponteiro para um grupo de POP dentro de uma província.
pub struct PopRef {
    pub kind: String,
    /// Índice do item dentro do bloco da província.
    pub item_index: usize,
}

/// Resumo de um POP para o painel.
#[derive(Default, Clone)]
pub struct PopSummary {
    pub kind: String,
    pub culture: Option<String>,
    pub religion: Option<String>,
    pub size: Option<i64>,
    pub money: Option<f64>,
    /// `(id_ideologia, pct)` — IDs 1-based de `ideologies.txt`.
    pub ideology: Vec<(u32, f64)>,
    /// `(id_opcao_issue, pct)` — IDs 1-based de `issues.txt`.
    pub issues: Vec<(u32, f64)>,
}

/// Lista as províncias (pares de chave inteira no topo), em ordem do arquivo.
pub fn scan(root: &Block) -> Vec<ProvinceRef> {
    root.items
        .iter()
        .enumerate()
        .filter_map(|(i, item)| {
            let Item::Pair {
                key,
                value: Value::Block(b),
                ..
            } = item
            else {
                return None;
            };
            let id = std::str::from_utf8(key.unquoted_bytes())
                .ok()?
                .parse::<u32>()
                .ok()?;
            let name = b
                .items
                .iter()
                .find_map(|it| match it {
                    Item::Pair {
                        key,
                        value: Value::Scalar(s),
                        ..
                    } if key.unquoted_bytes() == b"name" => Some(decode(s.unquoted_bytes())),
                    _ => None,
                })
                .unwrap_or_default();
            Some(ProvinceRef {
                id,
                root_index: i,
                name,
            })
        })
        .collect()
}

fn province_block(root: &Block, root_index: usize) -> Option<&Block> {
    match root.items.get(root_index) {
        Some(Item::Pair {
            value: Value::Block(b),
            ..
        }) => Some(b),
        _ => None,
    }
}

/// Lista os grupos de POP de uma província (pares cujo nome é um tipo de POP).
pub fn pops(root: &Block, prov_root_index: usize) -> Vec<PopRef> {
    let Some(pb) = province_block(root, prov_root_index) else {
        return Vec::new();
    };
    pb.items
        .iter()
        .enumerate()
        .filter_map(|(i, item)| {
            let Item::Pair {
                key,
                value: Value::Block(_),
                ..
            } = item
            else {
                return None;
            };
            let kind = decode(key.unquoted_bytes());
            POP_TYPES.contains(&kind.as_str()).then_some(PopRef {
                kind,
                item_index: i,
            })
        })
        .collect()
}

/// Bloco de um POP (`prov.items[pop_item_index]`).
fn pop_block(root: &Block, prov_root_index: usize, pop_item_index: usize) -> Option<&Block> {
    let pb = province_block(root, prov_root_index)?;
    match pb.items.get(pop_item_index) {
        Some(Item::Pair {
            value: Value::Block(b),
            ..
        }) => Some(b),
        _ => None,
    }
}

/// Lê `(id, pct)` de um sub-bloco `ideology={}`/`issues={}` (chaves inteiras).
fn id_pct(pop: &Block, name: &[u8]) -> Vec<(u32, f64)> {
    let block = pop.items.iter().find_map(|it| match it {
        Item::Pair {
            key,
            value: Value::Block(b),
            ..
        } if key.unquoted_bytes() == name => Some(b),
        _ => None,
    });
    let Some(block) = block else {
        return Vec::new();
    };
    block
        .items
        .iter()
        .filter_map(|it| match it {
            Item::Pair {
                key,
                value: Value::Scalar(s),
                ..
            } => {
                let id = std::str::from_utf8(key.unquoted_bytes())
                    .ok()?
                    .parse()
                    .ok()?;
                Some((id, s.as_f64()?))
            }
            _ => None,
        })
        .collect()
}

fn scalar_field<'a>(pop: &'a Block, key: &str) -> Option<&'a Scalar> {
    pop.items.iter().find_map(|it| match it {
        Item::Pair {
            key: k,
            value: Value::Scalar(s),
            ..
        } if k.unquoted_bytes() == key.as_bytes() => Some(s),
        _ => None,
    })
}

/// Resume um POP. A cultura/religião é o único par `bareword=bareword` do POP
/// (todos os outros campos são numéricos ou blocos), então é detectada por isso.
pub fn summarize_pop(root: &Block, prov_root_index: usize, pop_item_index: usize) -> PopSummary {
    let Some(pop) = pop_block(root, prov_root_index, pop_item_index) else {
        return PopSummary::default();
    };
    let mut summary = PopSummary {
        size: scalar_field(pop, "size").and_then(Scalar::as_i64),
        money: scalar_field(pop, "money").and_then(Scalar::as_f64),
        ideology: id_pct(pop, b"ideology"),
        issues: id_pct(pop, b"issues"),
        ..Default::default()
    };
    for item in &pop.items {
        if let Item::Pair {
            key,
            value: Value::Scalar(s),
            ..
        } = item
        {
            let k = key.unquoted_bytes();
            if s.kind == ScalarKind::Bareword
                && s.unquoted_bytes() != b"yes"
                && s.unquoted_bytes() != b"no"
                && k != b"type"
            {
                summary.culture = Some(decode(k));
                summary.religion = Some(decode(s.unquoted_bytes()));
                break;
            }
        }
    }
    summary
}

/// Caminho até o escalar de um campo do POP (ex.: `size`, `money`). A mutação é
/// feita por `crate::app::set_scalar_at` (que registra undo).
pub fn pop_scalar_path(
    root: &Block,
    prov_root_index: usize,
    pop_item_index: usize,
    key: &str,
) -> Option<Vec<usize>> {
    let pop = pop_block(root, prov_root_index, pop_item_index)?;
    let fi = pop.items.iter().position(|it| {
        matches!(it,
            Item::Pair { key: k, value: Value::Scalar(_), .. }
            if k.unquoted_bytes() == key.as_bytes())
    })?;
    Some(vec![prov_root_index, pop_item_index, fi])
}

/// Caminho até a entrada de chave inteira `id` no sub-bloco `ideology`/`issues`
/// (`dist`) de um POP. A edição (via `crate::app::set_scalar_at`) é local: NÃO
/// renormaliza a soma para 100 — isso é oferecido como ação explícita na UI.
pub fn pop_dist_path(
    root: &Block,
    prov_root_index: usize,
    pop_item_index: usize,
    dist: &str,
    id: u32,
) -> Option<Vec<usize>> {
    let pop = pop_block(root, prov_root_index, pop_item_index)?;
    let di = pop.items.iter().position(|it| {
        matches!(it,
            Item::Pair { key, value: Value::Block(_), .. }
            if key.unquoted_bytes() == dist.as_bytes())
    })?;
    let Item::Pair {
        value: Value::Block(b),
        ..
    } = &pop.items[di]
    else {
        return None;
    };
    let id_s = id.to_string();
    let ei = b.items.iter().position(|it| {
        matches!(it,
            Item::Pair { key: k, value: Value::Scalar(_), .. }
            if k.unquoted_bytes() == id_s.as_bytes())
    })?;
    Some(vec![prov_root_index, pop_item_index, di, ei])
}

/// IDs de província repetidos no save (devem ser únicos). Vazio = ok. Usado como
/// aviso de validação ao carregar — não bloqueia nada.
pub fn duplicate_ids(provinces: &[ProvinceRef]) -> Vec<u32> {
    let mut seen = std::collections::HashSet::new();
    let mut dups = Vec::new();
    for p in provinces {
        if !seen.insert(p.id) && !dups.contains(&p.id) {
            dups.push(p.id);
        }
    }
    dups
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAVE: &[u8] = b"1=\r\n{\r\n\tname=\"Sitka\"\r\n\towner=\"RUS\"\r\n\tfarmers=\r\n\t{\r\n\t\tid=1\r\n\t\tsize=902\r\n\t\trussian=orthodox\r\n\t\tmoney=67.000\r\n\t\tideology=\r\n\t\t{\r\n2=10.000\r\n6=90.000\r\n\t\t}\r\n\t}\r\n}\r\n";

    #[test]
    fn scan_e_pops() {
        let save = vic2_save_core::parse(SAVE).unwrap();
        let provs = scan(&save.root);
        assert_eq!(provs.len(), 1);
        assert_eq!(provs[0].id, 1);
        assert_eq!(provs[0].name, "Sitka");
        let pops = pops(&save.root, provs[0].root_index);
        assert_eq!(pops.len(), 1);
        assert_eq!(pops[0].kind, "farmers");
    }

    #[test]
    fn resumo_do_pop() {
        let save = vic2_save_core::parse(SAVE).unwrap();
        let idx = pops(&save.root, 0)[0].item_index;
        let s = summarize_pop(&save.root, 0, idx);
        assert_eq!(s.size, Some(902));
        assert_eq!(s.culture.as_deref(), Some("russian"));
        assert_eq!(s.religion.as_deref(), Some("orthodox"));
        assert_eq!(s.ideology, vec![(2, 10.0), (6, 90.0)]);
    }

    #[test]
    fn edita_size_diff_minimo() {
        let mut save = vic2_save_core::parse(SAVE).unwrap();
        let idx = pops(&save.root, 0)[0].item_index;
        let path = pop_scalar_path(&save.root, 0, idx, "size").unwrap();
        crate::app::set_scalar_at(&mut save, &path, b"5000").unwrap();
        let out = vic2_save_core::serialize(&save);
        // round-trip muda só "902"→"5000".
        assert_eq!(out, SAVE.to_vec().replace_once(b"size=902", b"size=5000"));
    }

    #[test]
    fn detecta_ids_duplicados() {
        let two = b"1=\r\n{\r\n\tname=\"A\"\r\n}\r\n1=\r\n{\r\n\tname=\"B\"\r\n}\r\n2=\r\n{\r\n\tname=\"C\"\r\n}\r\n";
        let save = vic2_save_core::parse(two).unwrap();
        let provs = scan(&save.root);
        assert_eq!(provs.len(), 3);
        assert_eq!(duplicate_ids(&provs), vec![1]);
        // Sem duplicatas → vazio.
        let one = vic2_save_core::parse(SAVE).unwrap();
        assert!(duplicate_ids(&scan(&one.root)).is_empty());
    }

    #[test]
    fn edita_ideologia_diff_minimo() {
        let mut save = vic2_save_core::parse(SAVE).unwrap();
        let idx = pops(&save.root, 0)[0].item_index;
        // Troca a ideologia de id 6 de 90.000 → 50.000.
        let path = pop_dist_path(&save.root, 0, idx, "ideology", 6).unwrap();
        crate::app::set_scalar_at(&mut save, &path, b"50.000").unwrap();
        let out = vic2_save_core::serialize(&save);
        assert_eq!(out, SAVE.to_vec().replace_once(b"6=90.000", b"6=50.000"));
        // Id inexistente não tem caminho.
        assert!(pop_dist_path(&save.root, 0, idx, "ideology", 99).is_none());
    }

    // Helper de teste: substitui a primeira ocorrência de um padrão de bytes.
    trait ReplaceOnce {
        fn replace_once(self, from: &[u8], to: &[u8]) -> Vec<u8>;
    }
    impl ReplaceOnce for Vec<u8> {
        fn replace_once(self, from: &[u8], to: &[u8]) -> Vec<u8> {
            let pos = self.windows(from.len()).position(|w| w == from);
            match pos {
                Some(p) => {
                    let mut out = self[..p].to_vec();
                    out.extend_from_slice(to);
                    out.extend_from_slice(&self[p + from.len()..]);
                    out
                }
                None => self,
            }
        }
    }
}
