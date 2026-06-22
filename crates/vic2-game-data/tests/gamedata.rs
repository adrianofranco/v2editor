//! Testes do oráculo contra os dados reais importados em `assets/gamedata`.
//! Se a pasta não existe (CI sem instalação do jogo), os testes se auto-pulam —
//! os dados são proprietários e não versionados (ADR 0003).

use std::path::PathBuf;

use vic2_game_data::GameData;

fn gamedata_dir() -> Option<PathBuf> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/gamedata");
    dir.join("common/governments.txt").exists().then_some(dir)
}

macro_rules! data_or_skip {
    () => {
        match gamedata_dir() {
            Some(d) => GameData::load(d),
            None => {
                eprintln!("assets/gamedata ausente — teste pulado");
                return;
            }
        }
    };
}

#[test]
fn governments_em_ordem_com_flagtype() {
    let data = data_or_skip!();
    // Ordem confirmada lendo o arquivo: hms_government é o 7º (índice 6).
    assert_eq!(data.governments[6].key, "hms_government");
    let hms = data.government_by_key("hms_government").unwrap();
    assert_eq!(hms.flag_type.as_deref(), Some("monarchy"));
    // proletarian_dictatorship é o 1º e usa eleição? (não): só checa que existe.
    assert_eq!(data.governments[0].key, "proletarian_dictatorship");
}

#[test]
fn ideologias_1_based() {
    let data = data_or_skip!();
    // Ordem achatada: fascist=1, reactionary=2, conservative=3, …
    assert_eq!(data.ideology_by_id(1).unwrap().key, "fascist");
    assert_eq!(data.ideology_by_id(3).unwrap().key, "conservative");
    assert!(data.ideology_by_id(0).is_none());
}

#[test]
fn goods_achatados_em_ordem() {
    let data = data_or_skip!();
    assert_eq!(data.good_by_index(0).unwrap().key, "ammunition");
    // military_goods tem 6 bens (índices 0–5); cotton abre raw_materials no índice 6.
    assert_eq!(data.good_by_index(6).unwrap().key, "cotton");
    assert!(data.goods.len() >= 40);
}

#[test]
fn issues_opcoes_e_categorias() {
    let data = data_or_skip!();
    // Primeira opção da primeira categoria (trade_policy): protectionism.
    assert_eq!(data.issue_option_by_id(1), Some("protectionism"));
    let trade = data
        .issues
        .categories
        .iter()
        .find(|c| c.key == "trade_policy")
        .unwrap();
    assert_eq!(trade.group, "party_issues");
    assert_eq!(trade.options, vec!["protectionism", "free_trade"]);
}

#[test]
fn nome_de_pais_e_provincia() {
    let data = data_or_skip!();
    assert_eq!(data.country_name("ENG", None), Some("The United Kingdom"));
    // Variante por governo existe na localização.
    assert_eq!(
        data.country_name("ENG", Some("absolute_monarchy")),
        Some("The British Empire")
    );
    assert_eq!(data.province_name(1), Some("Sitka"));
}
