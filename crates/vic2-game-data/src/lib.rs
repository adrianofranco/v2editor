//! `vic2-game-data` — oráculo de vocabulário do Victoria 2.
//!
//! Decodifica os números mágicos do save (índices de governo/bem, IDs de
//! ideologia/issue, IDs de província, TAGs) lendo os arquivos de definição da
//! instalação do jogo. **Opcional e tolerante**: arquivo ausente vira dado
//! faltante; a GUI degrada para mostrar o índice cru (ADR 0003, CLAUDE.md §12).
//!
//! Este crate faz I/O e resolve CP1252 — por isso fica **fora** do
//! `vic2-save-core` (que segue puro/WASM). Reusa `vic2-save-core::parse` para os
//! arquivos `.txt` (Clausewitz) e tem um leitor CSV próprio para `.csv`.
//!
//! ```no_run
//! let data = vic2_game_data::GameData::load("assets/gamedata");
//! assert_eq!(data.country_name("ENG", None).as_deref(), Some("The United Kingdom"));
//! ```

mod clausewitz;
mod csv;
pub mod goods;
pub mod governments;
pub mod ideologies;
pub mod issues;
pub mod localisation;
pub mod provinces;

use std::collections::HashMap;
use std::path::Path;

pub use goods::Good;
pub use governments::Government;
pub use ideologies::Ideology;
pub use issues::{Category, Issues};
pub use provinces::Province;

/// Vocabulário do jogo carregado de uma instalação (ou de `assets/gamedata`).
#[derive(Debug, Clone, Default)]
pub struct GameData {
    /// Governos na ordem de carga (índice = `government=N` do cabeçalho).
    pub governments: Vec<Government>,
    /// Bens achatados na ordem (= índices de `worldmarket_pool`).
    pub goods: Vec<Good>,
    /// Ideologias achatadas; ID do save = índice + 1.
    pub ideologies: Vec<Ideology>,
    /// Questões/reformas (categorias + opções achatadas).
    pub issues: Issues,
    /// `id de província → nome/cor` (de `map/definition.csv`).
    pub provinces: HashMap<u32, Province>,
    /// `chave → nome humano` (de `localisation/*.csv`).
    pub localisation: HashMap<String, String>,
}

impl GameData {
    /// Carrega tudo de um diretório no layout do jogo (`common/`, `map/`,
    /// `localisation/`). Cada peça é best-effort: o que faltar fica vazio.
    pub fn load(dir: impl AsRef<Path>) -> Self {
        let dir = dir.as_ref();
        let mut data = GameData::default();

        if let Some(root) = parse_clausewitz(&dir.join("common/governments.txt")) {
            data.governments = governments::parse(&root);
        }
        if let Some(root) = parse_clausewitz(&dir.join("common/goods.txt")) {
            data.goods = goods::parse(&root);
        }
        if let Some(root) = parse_clausewitz(&dir.join("common/ideologies.txt")) {
            data.ideologies = ideologies::parse(&root);
        }
        if let Some(root) = parse_clausewitz(&dir.join("common/issues.txt")) {
            data.issues = issues::parse(&root);
        }
        if let Ok(bytes) = std::fs::read(dir.join("map/definition.csv")) {
            data.provinces = provinces::parse(&bytes);
        }
        data.load_localisation(&dir.join("localisation"));

        data
    }

    fn load_localisation(&mut self, dir: &Path) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        // Ordem estável para precedência reprodutível de chaves repetidas.
        let mut files: Vec<_> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("csv")))
            .collect();
        files.sort();
        for path in files {
            if let Ok(bytes) = std::fs::read(&path) {
                localisation::merge_into(&mut self.localisation, &bytes);
            }
        }
    }

    /// Nome humano de uma chave de localização (ex.: TAG, ou chave de UI).
    pub fn loc(&self, key: &str) -> Option<&str> {
        self.localisation.get(key).map(String::as_str)
    }

    /// Nome do país por TAG, preferindo a variante por governo quando informada
    /// (`ENG` + `hms_government` → tenta `ENG_hms_government`, senão `ENG`).
    pub fn country_name(&self, tag: &str, government_key: Option<&str>) -> Option<&str> {
        if let Some(gov) = government_key {
            if let Some(name) = self.loc(&format!("{tag}_{gov}")) {
                return Some(name);
            }
        }
        self.loc(tag)
    }

    /// Governo pela chave/nome (como aparece no bloco de país do save).
    pub fn government_by_key(&self, key: &str) -> Option<&Government> {
        self.governments.iter().find(|g| g.key == key)
    }

    /// Ideologia pelo ID do save (1-based).
    pub fn ideology_by_id(&self, id: u32) -> Option<&Ideology> {
        self.ideologies.get((id as usize).checked_sub(1)?)
    }

    /// Opção de issue pelo ID do save (1-based, sobre a lista achatada).
    pub fn issue_option_by_id(&self, id: u32) -> Option<&str> {
        self.issues
            .options
            .get((id as usize).checked_sub(1)?)
            .map(String::as_str)
    }

    /// Bem pelo índice de `worldmarket_pool` (0-based, ordem de carga).
    pub fn good_by_index(&self, index: usize) -> Option<&Good> {
        self.goods.get(index)
    }

    /// Nome da província pelo ID (`1=`, `2=`, …).
    pub fn province_name(&self, id: u32) -> Option<&str> {
        self.provinces.get(&id).map(|p| p.name.as_str())
    }
}

/// Lê e parseia um arquivo Clausewitz (`.txt`) reusando o core. `None` se o
/// arquivo não existe ou não parseia (tolerante — nunca `panic`).
fn parse_clausewitz(path: &Path) -> Option<vic2_save_core::Block> {
    let bytes = std::fs::read(path).ok()?;
    vic2_save_core::parse(&bytes).ok().map(|save| save.root)
}
