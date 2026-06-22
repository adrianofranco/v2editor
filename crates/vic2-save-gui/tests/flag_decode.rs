//! Verifica se o crate `image` decodifica as bandeiras TGA-RLE do jogo.
//! Auto-pula se os assets não estão presentes.

#[test]
fn decodifica_bandeira_tga_rle() {
    let p = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../assets/flags/ENG_monarchy.tga"
    );
    if !std::path::Path::new(p).exists() {
        eprintln!("flag ausente — teste pulado");
        return;
    }
    let bytes = std::fs::read(p).expect("ler tga");
    // TGA não tem magic bytes: a auto-detecção falha; o formato precisa ser
    // explícito (espelha o fallback de `load_texture`).
    assert!(
        image::load_from_memory(&bytes).is_err(),
        "TGA passou a ter auto-detecção? revisar o fallback"
    );
    match image::load_from_memory_with_format(&bytes, image::ImageFormat::Tga) {
        Ok(img) => assert_eq!(img.to_rgba8().dimensions(), (93, 64)),
        Err(e) => panic!("image falhou ao decodificar TGA-RLE: {e}"),
    }
}
