//! `common/issues.txt` → questões políticas e reformas, em **3 níveis**:
//! `grupo { categoria { opção {...} } }`. Ex.: `political_reforms { slavery {
//! yes_slavery {...} no_slavery {...} } }`.
//!
//! Dois usos no save:
//! - **POPs** (`issues={ N=valor }`) referenciam a **opção** por ID numérico,
//!   1-based na ordem achatada de todas as opções (CLAUDE.md §5).
//! - **Reformas de país** usam o **nome** da opção diretamente, então as
//!   `categorias` viram dropdowns nomeados na Fase 3.

use crate::clausewitz::{as_block, pairs};
use vic2_save_core::Block;

/// Uma categoria de questão/reforma (ex.: `vote_franschise`) e suas opções.
#[derive(Debug, Clone)]
pub struct Category {
    pub key: String,
    /// Grupo de origem (`party_issues`, `political_reforms`, `social_reforms`).
    pub group: String,
    /// Opções na ordem do arquivo (ex.: `none_voting`, `landed_voting`, …).
    pub options: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Issues {
    /// Categorias estruturadas (para dropdowns de reforma).
    pub categories: Vec<Category>,
    /// Todas as opções achatadas, na ordem do arquivo. O índice `i` (0-based)
    /// corresponde ao ID `i + 1` em `issues={}` dos POPs.
    pub options: Vec<String>,
}

/// Lê a árvore de questões em 3 níveis.
pub fn parse(root: &Block) -> Issues {
    let mut issues = Issues::default();
    for (group, group_value) in pairs(root) {
        let Some(group_block) = as_block(group_value) else {
            continue;
        };
        for (cat_key, cat_value) in pairs(group_block) {
            let Some(cat_block) = as_block(cat_value) else {
                continue;
            };
            let options: Vec<String> = pairs(cat_block)
                .filter(|(_, v)| as_block(v).is_some())
                .map(|(k, _)| k)
                .collect();
            issues.options.extend(options.iter().cloned());
            issues.categories.push(Category {
                key: cat_key,
                group: group.clone(),
                options,
            });
        }
    }
    issues
}
