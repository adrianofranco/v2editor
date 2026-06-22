//! Estado e UI do editor. A árvore é "virtualizada": a cada mudança de
//! expansão/seleção, achatamos os nós visíveis em `Vec<Row>` e renderizamos só as
//! linhas visíveis com `ScrollArea::show_rows` — assim um save de 1,37M de nós não
//! trava (CLAUDE.md §8). Nós são localizados por um caminho de índices
//! (`Vec<usize>`) para edição sem prender empréstimos da AST.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::time::Instant;

use eframe::egui::{self, Color32, TextureHandle};
use encoding_rs::WINDOWS_1252;
use vic2_game_data::GameData;
use vic2_save_core::{Block, Item, Save, Scalar, Value};

use crate::country::{self, CountryRef};
use crate::theme;

const SEARCH_CAP: usize = 1000;

/// Modo de visualização principal.
#[derive(PartialEq, Eq, Clone, Copy)]
enum View {
    /// Painel de nação, amigável (Fase 2).
    Dashboard,
    /// Árvore crua da AST (modo avançado).
    Tree,
}

// ---------------------------------------------------------------------------
// Assets (carregados em runtime; ausência é tolerada)
// ---------------------------------------------------------------------------

/// Procura um asset relativo a `assets/` em alguns locais plausíveis.
pub fn find_asset(rel: &str) -> Option<PathBuf> {
    let mut cands: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            cands.push(dir.join("assets").join(rel));
        }
    }
    cands.push(PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets")).join(rel));
    cands.push(PathBuf::from("assets").join(rel));
    cands.into_iter().find(|p| p.exists())
}

/// Ícone da janela (lido do `.ico` do jogo, se presente).
pub fn load_icon() -> Option<egui::IconData> {
    let path = find_asset("icon/Victoria2.ico")?;
    let bytes = std::fs::read(path).ok()?;
    let img = image::load_from_memory(&bytes).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    Some(egui::IconData {
        rgba: img.into_raw(),
        width: w,
        height: h,
    })
}

fn load_texture(ctx: &egui::Context, name: &str, bytes: &[u8]) -> Option<TextureHandle> {
    // TGA não tem magic bytes confiáveis, então a auto-detecção falha nas
    // bandeiras; caímos para o decoder TGA explícito.
    let img = image::load_from_memory(bytes)
        .or_else(|_| image::load_from_memory_with_format(bytes, image::ImageFormat::Tga))
        .ok()?
        .to_rgba8();
    let (w, h) = img.dimensions();
    let color = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], img.as_raw());
    Some(ctx.load_texture(name, color, egui::TextureOptions::LINEAR))
}

// ---------------------------------------------------------------------------
// Modelo de UI
// ---------------------------------------------------------------------------

/// Uma linha visível da árvore achatada.
struct Row {
    path: Vec<usize>,
    depth: usize,
    label: String,
    preview: String,
    is_block: bool,
    expanded: bool,
}

struct SearchHit {
    path: Vec<usize>,
    label: String,
    preview: String,
}

struct Meta {
    len: usize,
    parse_ms: u128,
    node_count: usize,
    roundtrip_ok: bool,
}

/// Resultado do carregamento assíncrono.
struct Loaded {
    path: PathBuf,
    len: usize,
    save: Save,
    node_count: usize,
    roundtrip_ok: bool,
    parse_ms: u128,
}

pub struct EditorApp {
    path: Option<PathBuf>,
    save: Option<Save>,
    meta: Option<Meta>,
    dirty: bool,

    expanded: HashSet<Vec<usize>>,
    rows: Vec<Row>,
    rows_dirty: bool,
    selected: Option<Vec<usize>>,

    edit_buf: String,
    edit_path: Option<Vec<usize>>,

    search: String,
    search_results: Vec<SearchHit>,
    search_active: bool,

    loading: Option<Receiver<Result<Loaded, String>>>,
    toast: Option<(String, Color32)>,

    bg: Option<TextureHandle>,
    flag_cache: HashMap<String, Option<TextureHandle>>,

    // Domínio / UX (Fases 1–2).
    game_data: GameData,
    view: View,
    countries: Vec<CountryRef>,
    /// Índice em `countries` do país aberto no dashboard.
    selected_country: Option<usize>,
}

impl EditorApp {
    pub fn new(cc: &eframe::CreationContext<'_>, initial: Option<PathBuf>) -> Self {
        theme::apply(&cc.egui_ctx);
        let bg = find_asset("backgrounds/load_bg.jpg")
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|b| load_texture(&cc.egui_ctx, "bg", &b));
        // Oráculo de vocabulário (opcional): sem ele, a UI degrada p/ índices crus.
        let game_data = match find_asset("gamedata") {
            Some(dir) => GameData::load(dir),
            None => GameData::default(),
        };
        let mut app = Self {
            path: None,
            save: None,
            meta: None,
            dirty: false,
            expanded: HashSet::new(),
            rows: Vec::new(),
            rows_dirty: false,
            selected: None,
            edit_buf: String::new(),
            edit_path: None,
            search: String::new(),
            search_results: Vec::new(),
            search_active: false,
            loading: None,
            toast: None,
            bg,
            flag_cache: HashMap::new(),
            game_data,
            view: View::Dashboard,
            countries: Vec::new(),
            selected_country: None,
        };
        if let Some(p) = initial {
            app.start_load(&cc.egui_ctx, p);
        }
        app
    }

    // -- carregamento ------------------------------------------------------

    fn start_load(&mut self, ctx: &egui::Context, path: PathBuf) {
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let res = (|| -> Result<Loaded, String> {
                let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
                let t = Instant::now();
                let save = vic2_save_core::parse(&bytes).map_err(|e| e.to_string())?;
                let parse_ms = t.elapsed().as_millis();
                let out = vic2_save_core::serialize(&save);
                let roundtrip_ok = out == bytes;
                let node_count = count_nodes(&save.root);
                Ok(Loaded {
                    path,
                    len: bytes.len(),
                    save,
                    node_count,
                    roundtrip_ok,
                    parse_ms,
                })
            })();
            let _ = tx.send(res);
            ctx.request_repaint();
        });
        self.loading = Some(rx);
        self.toast = Some(("carregando…".into(), Color32::LIGHT_BLUE));
    }

    fn poll_loading(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.loading else { return };
        match rx.try_recv() {
            Ok(Ok(l)) => {
                self.path = Some(l.path);
                // Varre países e seleciona o jogador para abrir no dashboard.
                self.countries = country::scan(&l.save.root);
                let player = country::player_tag(&l.save.root);
                self.selected_country = player
                    .and_then(|tag| self.countries.iter().position(|c| c.tag == tag))
                    .or(if self.countries.is_empty() {
                        None
                    } else {
                        Some(0)
                    });
                self.view = View::Dashboard;
                self.save = Some(l.save);
                self.meta = Some(Meta {
                    len: l.len,
                    parse_ms: l.parse_ms,
                    node_count: l.node_count,
                    roundtrip_ok: l.roundtrip_ok,
                });
                self.dirty = false;
                self.selected = None;
                self.edit_path = None;
                self.expanded.clear();
                self.rows_dirty = true;
                self.search_results.clear();
                self.search_active = false;
                self.toast = Some(("save carregado".into(), Color32::LIGHT_GREEN));
                self.loading = None;
            }
            Ok(Err(e)) => {
                self.toast = Some((format!("erro ao abrir: {e}"), Color32::LIGHT_RED));
                self.loading = None;
            }
            Err(mpsc::TryRecvError::Empty) => ctx.request_repaint(),
            Err(mpsc::TryRecvError::Disconnected) => self.loading = None,
        }
    }

    fn pick_and_open(&mut self, ctx: &egui::Context) {
        if self.loading.is_some() {
            return;
        }
        if let Some(p) = rfd::FileDialog::new()
            .add_filter("Save Victoria 2", &["v2"])
            .add_filter("Todos", &["*"])
            .pick_file()
        {
            self.start_load(ctx, p);
        }
    }

    // -- salvar ------------------------------------------------------------

    fn save_to(&mut self, path: PathBuf) {
        let Some(save) = &self.save else { return };
        let out = vic2_save_core::serialize(save);
        // Segurança: o editado deve reparsear antes de gravar (não corromper).
        if vic2_save_core::parse(&out).is_err() {
            self.toast = Some((
                "ABORTADO: o save editado não reparseia".into(),
                Color32::LIGHT_RED,
            ));
            return;
        }
        match std::fs::write(&path, &out) {
            Ok(()) => {
                self.toast = Some((format!("salvo: {}", path.display()), Color32::LIGHT_GREEN));
                self.path = Some(path);
                self.dirty = false;
            }
            Err(e) => self.toast = Some((format!("erro ao salvar: {e}"), Color32::LIGHT_RED)),
        }
    }

    fn save_current(&mut self) {
        if let Some(p) = self.path.clone() {
            self.save_to(p);
        }
    }

    fn save_as(&mut self) {
        if self.save.is_none() {
            return;
        }
        let mut dlg = rfd::FileDialog::new().add_filter("Save Victoria 2", &["v2"]);
        if let Some(p) = &self.path {
            if let Some(dir) = p.parent() {
                dlg = dlg.set_directory(dir);
            }
            if let Some(name) = p.file_name() {
                dlg = dlg.set_file_name(name.to_string_lossy());
            }
        }
        if let Some(p) = dlg.save_file() {
            self.save_to(p);
        }
    }

    // -- árvore ------------------------------------------------------------

    fn rebuild_rows(&mut self) {
        let mut rows = Vec::new();
        if let Some(save) = &self.save {
            flatten(&save.root, &self.expanded, &mut Vec::new(), 0, &mut rows);
        }
        self.rows = rows;
        self.rows_dirty = false;
    }

    fn toggle_expand(&mut self, path: Vec<usize>) {
        if self.expanded.contains(&path) {
            self.expanded.remove(&path);
        } else {
            self.expanded.insert(path);
        }
        self.rows_dirty = true;
    }

    fn select(&mut self, path: Vec<usize>) {
        self.selected = Some(path);
    }

    fn run_search(&mut self) {
        self.search_results.clear();
        let q = self.search.trim().to_lowercase();
        if q.is_empty() {
            self.search_active = false;
            return;
        }
        if let Some(save) = &self.save {
            search(
                &save.root,
                &q,
                &mut Vec::new(),
                &mut self.search_results,
                SEARCH_CAP,
            );
        }
        self.search_active = true;
    }

    fn open_search_hit(&mut self, path: Vec<usize>) {
        for k in 1..path.len() {
            self.expanded.insert(path[..k].to_vec());
        }
        self.selected = Some(path);
        self.rows_dirty = true;
        self.search_active = false;
    }

    fn apply_edit(&mut self, path: &[usize]) {
        let (encoded, _, unmappable) = WINDOWS_1252.encode(&self.edit_buf);
        if unmappable {
            self.toast = Some((
                "valor contém caracteres fora de Windows-1252".into(),
                Color32::LIGHT_RED,
            ));
            return;
        }
        let bytes = encoded.into_owned();
        let Some(save) = &mut self.save else { return };
        match item_at_mut(&mut save.root, path) {
            Some(Item::Pair {
                value: Value::Scalar(s),
                ..
            }) => *s = Scalar::new(&bytes),
            Some(Item::Scalar { scalar, .. }) => *scalar = Scalar::new(&bytes),
            _ => {
                self.toast = Some(("o alvo não é um escalar".into(), Color32::LIGHT_RED));
                return;
            }
        }
        self.dirty = true;
        self.rows_dirty = true;
        self.toast = Some(("valor aplicado (diff mínimo)".into(), Color32::LIGHT_GREEN));
    }

    fn path_label(&self, path: &[usize]) -> String {
        let Some(save) = &self.save else {
            return String::new();
        };
        let mut parts = Vec::new();
        let mut block = &save.root;
        for (k, &idx) in path.iter().enumerate() {
            let Some(item) = block.items.get(idx) else {
                break;
            };
            let (label, ..) = item_strings(item);
            parts.push(label);
            if k + 1 < path.len() {
                match item {
                    Item::Pair {
                        value: Value::Block(b),
                        ..
                    } => block = b,
                    _ => break,
                }
            }
        }
        parts.join(" › ")
    }

    fn tag_for(&self, path: &[usize]) -> Option<String> {
        let item = item_at(&self.save.as_ref()?.root, path)?;
        let is_tag = |b: &[u8]| b.len() == 3 && b.iter().all(u8::is_ascii_uppercase);
        match item {
            Item::Pair { key, value, .. } => {
                if let Value::Scalar(s) = value {
                    let u = s.unquoted_bytes();
                    if is_tag(u) {
                        return Some(String::from_utf8_lossy(u).into_owned());
                    }
                }
                let k = key.unquoted_bytes();
                is_tag(k).then(|| String::from_utf8_lossy(k).into_owned())
            }
            Item::Scalar { scalar, .. } => {
                let u = scalar.unquoted_bytes();
                is_tag(u).then(|| String::from_utf8_lossy(u).into_owned())
            }
            Item::Block { .. } => None,
        }
    }

    fn flag_texture(&mut self, ctx: &egui::Context, tag: &str) -> Option<TextureHandle> {
        if let Some(cached) = self.flag_cache.get(tag) {
            return cached.clone();
        }
        let tex = find_asset(&format!("flags/{tag}.tga"))
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|b| load_texture(ctx, &format!("flag_{tag}"), &b));
        self.flag_cache.insert(tag.to_string(), tex.clone());
        tex
    }

    /// Bandeira escolhendo a variante de governo (`TAG_<flag_type>.tga`), com
    /// fallback para a bandeira base. `flag_type` vem de `governments.txt`.
    fn flag_variant(
        &mut self,
        ctx: &egui::Context,
        tag: &str,
        flag_type: Option<&str>,
    ) -> Option<TextureHandle> {
        if let Some(ft) = flag_type {
            let key = format!("{tag}_{ft}");
            if let Some(cached) = self.flag_cache.get(&key) {
                if cached.is_some() {
                    return cached.clone();
                }
            } else {
                let tex = find_asset(&format!("flags/{key}.tga"))
                    .and_then(|p| std::fs::read(p).ok())
                    .and_then(|b| load_texture(ctx, &format!("flag_{key}"), &b));
                self.flag_cache.insert(key, tex.clone());
                if tex.is_some() {
                    return tex;
                }
            }
        }
        self.flag_texture(ctx, tag)
    }

    // -- painéis -----------------------------------------------------------

    fn ui_menu(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.horizontal(|ui| {
            if ui.button("📂 Abrir…").clicked() {
                self.pick_and_open(ctx);
            }
            ui.add_enabled_ui(
                self.save.is_some() && self.dirty && self.path.is_some(),
                |ui| {
                    if ui.button("💾 Salvar").clicked() {
                        self.save_current();
                    }
                },
            );
            ui.add_enabled_ui(self.save.is_some(), |ui| {
                if ui.button("Salvar como…").clicked() {
                    self.save_as();
                }
            });
            ui.separator();
            match &self.path {
                Some(p) => {
                    let name = p.file_name().map(|n| n.to_string_lossy().into_owned());
                    ui.monospace(name.unwrap_or_else(|| p.display().to_string()));
                }
                None => {
                    ui.weak("nenhum arquivo aberto");
                }
            }
            if self.dirty {
                ui.colored_label(Color32::from_rgb(240, 200, 80), "● editado");
            }

            if self.save.is_some() {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.selectable_value(&mut self.view, View::Tree, "🌳 Árvore");
                    ui.selectable_value(&mut self.view, View::Dashboard, "🏛 Painel");
                });
            }
        });
    }

    fn ui_status(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            if let Some(m) = &self.meta {
                ui.label(format!(
                    "{} bytes · {} nós · parse {} ms",
                    m.len, m.node_count, m.parse_ms
                ));
                ui.separator();
                if m.roundtrip_ok {
                    ui.colored_label(Color32::LIGHT_GREEN, "round-trip byte-idêntico ✓");
                } else {
                    ui.colored_label(Color32::LIGHT_RED, "round-trip ✗ (não editar!)");
                }
            }
            if let Some((msg, col)) = &self.toast {
                ui.separator();
                ui.colored_label(*col, msg);
            }
        });
    }

    fn ui_tree(&mut self, ui: &mut egui::Ui) {
        // Barra de busca.
        let mut do_search = false;
        let mut do_clear = false;
        ui.horizontal(|ui| {
            ui.label("🔎");
            let resp = ui.add(
                egui::TextEdit::singleline(&mut self.search)
                    .hint_text("buscar chave ou valor…")
                    .desired_width(220.0),
            );
            if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                do_search = true;
            }
            if ui.button("Buscar").clicked() {
                do_search = true;
            }
            if self.search_active && ui.button("✕").clicked() {
                do_clear = true;
            }
        });
        if do_search {
            self.run_search();
        }
        if do_clear {
            self.search.clear();
            self.search_results.clear();
            self.search_active = false;
        }
        ui.separator();

        if self.save.is_none() {
            ui.vertical_centered(|ui| {
                ui.add_space(40.0);
                ui.heading("Editor de Save — Victoria 2");
                ui.label("Abra um arquivo .v2 para começar.");
            });
            return;
        }

        if self.search_active {
            self.ui_search_results(ui);
        } else {
            self.ui_tree_rows(ui);
        }
    }

    fn ui_tree_rows(&mut self, ui: &mut egui::Ui) {
        if self.rows_dirty {
            self.rebuild_rows();
        }
        let row_h = ui.text_style_height(&egui::TextStyle::Body) + 6.0;
        let selected = self.selected.clone();
        let rows = &self.rows;
        let mut toggle: Option<Vec<usize>> = None;
        let mut select: Option<Vec<usize>> = None;

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show_rows(ui, row_h, rows.len(), |ui, range| {
                for i in range {
                    let row = &rows[i];
                    ui.horizontal(|ui| {
                        ui.add_space(row.depth as f32 * 14.0);
                        if row.is_block {
                            let tri = if row.expanded { "▾" } else { "▸" };
                            if ui.add(egui::Button::new(tri).frame(false)).clicked() {
                                toggle = Some(row.path.clone());
                            }
                        } else {
                            ui.add_space(16.0);
                        }
                        let is_sel = selected.as_deref() == Some(row.path.as_slice());
                        let text = if row.is_block {
                            format!("{}  {}", row.label, row.preview)
                        } else {
                            format!("{} = {}", row.label, row.preview)
                        };
                        if ui.selectable_label(is_sel, text).clicked() {
                            select = Some(row.path.clone());
                        }
                    });
                }
            });

        if let Some(p) = toggle {
            self.toggle_expand(p);
        }
        if let Some(p) = select {
            self.select(p);
        }
    }

    fn ui_search_results(&mut self, ui: &mut egui::Ui) {
        ui.label(format!(
            "{} resultado(s){}",
            self.search_results.len(),
            if self.search_results.len() >= SEARCH_CAP {
                " (limite atingido)"
            } else {
                ""
            }
        ));
        let row_h = ui.text_style_height(&egui::TextStyle::Body) + 6.0;
        let results = &self.search_results;
        let mut open: Option<Vec<usize>> = None;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show_rows(ui, row_h, results.len(), |ui, range| {
                for i in range {
                    let hit = &results[i];
                    let text = format!("{} = {}", hit.label, hit.preview);
                    if ui.selectable_label(false, text).clicked() {
                        open = Some(hit.path.clone());
                    }
                }
            });
        if let Some(p) = open {
            self.open_search_hit(p);
        }
    }

    fn ui_inspector(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.heading("Inspetor");
        let Some(path) = self.selected.clone() else {
            ui.weak("Selecione um nó na árvore.");
            return;
        };

        ui.monospace(self.path_label(&path));
        ui.separator();

        let info = self
            .save
            .as_ref()
            .and_then(|s| item_at(&s.root, &path))
            .map(item_strings);
        let Some((label, preview, is_block, editable)) = info else {
            ui.colored_label(Color32::LIGHT_RED, "nó não encontrado");
            return;
        };

        ui.label(format!("Chave: {label}"));

        if is_block {
            ui.label(format!("Bloco com {preview}"));
            let expanded = self.expanded.contains(&path);
            if ui
                .button(if expanded { "Recolher" } else { "Expandir" })
                .clicked()
            {
                self.toggle_expand(path.clone());
            }
        } else if editable {
            // (Re)carrega o buffer ao trocar de seleção.
            if self.edit_path.as_deref() != Some(path.as_slice()) {
                self.edit_buf = preview.clone();
                self.edit_path = Some(path.clone());
            }
            ui.label("Valor (token bruto — inclua aspas p/ string):");
            ui.add(egui::TextEdit::singleline(&mut self.edit_buf).desired_width(f32::INFINITY));
            ui.horizontal(|ui| {
                if ui.button("✔ Aplicar").clicked() {
                    self.apply_edit(&path);
                }
                if ui.button("Reverter").clicked() {
                    self.edit_buf = preview.clone();
                }
            });
        }

        // Bandeira do país, se o nó referenciar uma TAG.
        if let Some(tag) = self.tag_for(&path) {
            if let Some(tex) = self.flag_texture(ctx, &tag) {
                ui.separator();
                ui.label(format!("Bandeira: {tag}"));
                ui.add(
                    egui::Image::new(egui::load::SizedTexture::from_handle(&tex)).max_height(56.0),
                );
            }
        }
    }

    // -- tela inicial ------------------------------------------------------

    fn ui_landing(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.vertical_centered(|ui| {
            ui.add_space(110.0);
            ui.label(
                egui::RichText::new("Editor de Save")
                    .size(40.0)
                    .color(theme::GOLD)
                    .strong(),
            );
            ui.label(
                egui::RichText::new("VICTORIA 2")
                    .size(20.0)
                    .color(theme::FAINT)
                    .strong(),
            );
            ui.add_space(28.0);
            if ui
                .add(
                    egui::Button::new(egui::RichText::new("📂   Abrir Save…").size(18.0))
                        .min_size(egui::vec2(240.0, 48.0)),
                )
                .clicked()
            {
                self.pick_and_open(ctx);
            }
            ui.add_space(10.0);
            ui.label(egui::RichText::new("ou arraste um arquivo .v2").color(theme::FAINT));
        });
    }

    // -- dashboard de país -------------------------------------------------

    fn ui_dashboard(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let Some(sel) = self.selected_country else {
            ui.add_space(40.0);
            ui.vertical_centered(|ui| ui.label("Nenhum país encontrado no save."));
            return;
        };

        // Seletor de país (rótulo = TAG — nome base, busca por nome embutida).
        let entries: Vec<(usize, String)> = self
            .countries
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let name = self.game_data.loc(&c.tag).unwrap_or("");
                let label = if name.is_empty() {
                    c.tag.clone()
                } else {
                    format!("{} — {name}", c.tag)
                };
                (i, label)
            })
            .collect();
        let current_label = entries
            .iter()
            .find(|(i, _)| *i == sel)
            .map(|(_, l)| l.clone())
            .unwrap_or_default();

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("País:").color(theme::FAINT));
            egui::ComboBox::from_id_salt("country_picker")
                .selected_text(current_label)
                .width(280.0)
                .show_ui(ui, |ui| {
                    for (i, label) in &entries {
                        ui.selectable_value(&mut self.selected_country, Some(*i), label);
                    }
                });
        });
        ui.separator();

        // Resumo + traduções (borrow curto da AST e do oráculo).
        let Some(country) = self.countries.get(sel) else {
            return;
        };
        let root_index = country.root_index;
        let summary = match &self.save {
            Some(save) => country::summarize(&save.root, country),
            None => return,
        };
        let gov = summary
            .government_key
            .as_deref()
            .and_then(|k| self.game_data.government_by_key(k));
        let flag_type = gov.and_then(|g| g.flag_type.clone());
        let gov_name = summary
            .government_key
            .as_deref()
            .map(|k| self.game_data.loc(k).unwrap_or(k).to_string());
        let country_name = self
            .game_data
            .country_name(&summary.tag, summary.government_key.as_deref())
            .unwrap_or(&summary.tag)
            .to_string();
        let culture_name = summary.primary_culture.as_deref().map(|c| {
            // Cultura também tem chave de localização (ex.: "british").
            self.game_data.loc(c).unwrap_or(c).to_string()
        });
        let capital_name = summary
            .capital
            .and_then(|id| u32::try_from(id).ok())
            .and_then(|id| self.game_data.province_name(id).map(str::to_string));
        let tag = summary.tag.clone();

        // Cabeçalho: bandeira + nome + governo.
        let flag = self.flag_variant(ctx, &tag, flag_type.as_deref());
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if let Some(tex) = &flag {
                ui.add(
                    egui::Image::new(egui::load::SizedTexture::from_handle(tex))
                        .fit_to_exact_size(egui::vec2(96.0, 64.0)),
                );
            }
            ui.vertical(|ui| {
                ui.label(
                    egui::RichText::new(&country_name)
                        .size(28.0)
                        .color(theme::GOLD)
                        .strong(),
                );
                let mut sub = tag.clone();
                if let Some(g) = &gov_name {
                    sub = format!("{tag}  ·  {g}");
                }
                if summary.human {
                    sub.push_str("  ·  👤 jogador");
                }
                ui.label(egui::RichText::new(sub).color(theme::FAINT));
            });
        });
        ui.add_space(14.0);

        // Cartões de métricas.
        let civ = if summary.civilized {
            "civilizado".to_string()
        } else {
            "não civilizado".to_string()
        };
        let cards: Vec<(&str, String)> = vec![
            ("💰 Tesouro", fmt_money(summary.money)),
            ("⭐ Prestígio", fmt_num(summary.prestige, 0)),
            ("☠ Infâmia", fmt_num(summary.badboy, 1)),
            ("🔬 Pesquisa", fmt_num(summary.research_points, 1)),
            ("🏦 Base tributária", fmt_num(summary.tax_base, 0)),
            ("🗳 Pluralidade", fmt_pct(summary.plurality)),
            (
                "🏛 Capital",
                capital_name.unwrap_or_else(|| {
                    summary
                        .capital
                        .map(|c| c.to_string())
                        .unwrap_or_else(|| "—".into())
                }),
            ),
            (
                "🌍 Cultura principal",
                culture_name.unwrap_or_else(|| "—".into()),
            ),
            ("📜 Status", civ),
        ];
        cards_grid(ui, &cards);

        ui.add_space(16.0);
        if ui.button("🌳 Inspecionar na árvore (avançado)").clicked() {
            self.selected = Some(vec![root_index]);
            self.expanded.insert(vec![root_index]);
            self.rows_dirty = true;
            self.view = View::Tree;
        }
        if self.game_data.governments.is_empty() {
            ui.add_space(8.0);
            ui.label(
                egui::RichText::new(
                    "ⓘ dados do jogo não carregados — rode scripts/import-assets.sh \
                     para nomes e bandeiras por governo.",
                )
                .color(theme::FAINT)
                .size(12.0),
            );
        }
    }

    fn paint_background(&self, ui: &egui::Ui) {
        if let Some(tex) = &self.bg {
            let rect = ui.max_rect();
            let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            ui.painter()
                .image(tex.id(), rect, uv, Color32::from_white_alpha(22));
        }
    }
}

impl eframe::App for EditorApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_loading(ctx);

        egui::TopBottomPanel::top("menu").show(ctx, |ui| self.ui_menu(ui, ctx));
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| self.ui_status(ui));

        // Inspetor só faz sentido no modo árvore (avançado).
        if self.save.is_some() && self.view == View::Tree {
            egui::SidePanel::right("inspector")
                .resizable(true)
                .default_width(320.0)
                .show(ctx, |ui| self.ui_inspector(ui, ctx));
        }

        egui::CentralPanel::default().show(ctx, |ui| {
            self.paint_background(ui);
            if self.loading.is_some() {
                ui.centered_and_justified(|ui| {
                    ui.add(egui::Spinner::new().size(48.0));
                });
                return;
            }
            if self.save.is_none() {
                self.ui_landing(ui, ctx);
                return;
            }
            match self.view {
                View::Dashboard => self.ui_dashboard(ui, ctx),
                View::Tree => self.ui_tree(ui),
            }
        });
    }
}

// ---------------------------------------------------------------------------
// Funções livres sobre a AST (sem prender empréstimos de `self`)
// ---------------------------------------------------------------------------

fn decode(bytes: &[u8]) -> String {
    WINDOWS_1252.decode(bytes).0.into_owned()
}

/// Agrupa milhares com `.` (estilo PT-BR): `38985` → `38.985`.
fn group_thousands(n: i64) -> String {
    let digits = n.unsigned_abs().to_string();
    let len = digits.len();
    let mut out = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (len - i) % 3 == 0 {
            out.push('.');
        }
        out.push(ch);
    }
    if n < 0 {
        format!("-{out}")
    } else {
        out
    }
}

fn fmt_money(v: Option<f64>) -> String {
    match v {
        Some(v) => format!("£ {}", group_thousands(v.round() as i64)),
        None => "—".into(),
    }
}

fn fmt_num(v: Option<f64>, dec: usize) -> String {
    match v {
        Some(v) if dec == 0 => group_thousands(v.round() as i64),
        Some(v) => format!("{v:.dec$}"),
        None => "—".into(),
    }
}

fn fmt_pct(v: Option<f64>) -> String {
    match v {
        Some(v) => format!("{v:.1}%"),
        None => "—".into(),
    }
}

/// Renderiza os cartões de métrica em fileiras, com nº de colunas calculado da
/// largura disponível (quebra determinística — `horizontal_wrapped` não quebrava
/// com os frames de largura fixa).
fn cards_grid(ui: &mut egui::Ui, cards: &[(&str, String)]) {
    const CARD_W: f32 = 180.0;
    let step = CARD_W + 12.0 * 2.0 + ui.spacing().item_spacing.x; // largura + margem + gap
    let cols = ((ui.available_width() / step).floor() as usize).clamp(1, cards.len().max(1));
    for chunk in cards.chunks(cols) {
        ui.horizontal(|ui| {
            for (title, value) in chunk {
                metric_card(ui, title, value, CARD_W);
            }
        });
    }
}

fn metric_card(ui: &mut egui::Ui, title: &str, value: &str, width: f32) {
    egui::Frame::new()
        .fill(theme::CARD)
        .corner_radius(egui::CornerRadius::same(5))
        .inner_margin(egui::Margin::same(12))
        .stroke(egui::Stroke::new(1.0, theme::GOLD.gamma_multiply(0.4)))
        .show(ui, |ui| {
            ui.set_width(width);
            ui.vertical(|ui| {
                ui.label(egui::RichText::new(title).color(theme::FAINT).size(13.0));
                ui.label(
                    egui::RichText::new(value)
                        .color(theme::PARCHMENT)
                        .size(22.0)
                        .strong(),
                );
            });
        });
}

/// (label, preview, is_block, editable)
fn item_strings(item: &Item) -> (String, String, bool, bool) {
    match item {
        Item::Pair { key, value, .. } => {
            let label = decode(&key.raw);
            match value {
                Value::Scalar(s) => (label, decode(&s.raw), false, true),
                Value::Block(b) => (label, format!("{{ {} itens }}", b.items.len()), true, false),
            }
        }
        Item::Scalar { scalar, .. } => ("·".into(), decode(&scalar.raw), false, true),
        Item::Block { block, .. } => (
            "{ }".into(),
            format!("{{ {} itens }}", block.items.len()),
            true,
            false,
        ),
    }
}

/// Bloco-filho de um item (par com valor-bloco ou bloco solto), p/ descer na árvore.
fn child_block(item: &Item) -> Option<&Block> {
    match item {
        Item::Pair {
            value: Value::Block(b),
            ..
        } => Some(b),
        Item::Block { block, .. } => Some(block),
        _ => None,
    }
}

fn child_block_mut(item: &mut Item) -> Option<&mut Block> {
    match item {
        Item::Pair {
            value: Value::Block(b),
            ..
        } => Some(b),
        Item::Block { block, .. } => Some(block),
        _ => None,
    }
}

fn flatten(
    block: &Block,
    expanded: &HashSet<Vec<usize>>,
    path: &mut Vec<usize>,
    depth: usize,
    out: &mut Vec<Row>,
) {
    for (i, item) in block.items.iter().enumerate() {
        path.push(i);
        let (label, preview, is_block, _editable) = item_strings(item);
        let is_expanded = is_block && expanded.contains(path);
        out.push(Row {
            path: path.clone(),
            depth,
            label,
            preview,
            is_block,
            expanded: is_expanded,
        });
        if is_expanded {
            if let Some(b) = child_block(item) {
                flatten(b, expanded, path, depth + 1, out);
            }
        }
        path.pop();
    }
}

fn search(block: &Block, q: &str, path: &mut Vec<usize>, out: &mut Vec<SearchHit>, cap: usize) {
    for (i, item) in block.items.iter().enumerate() {
        if out.len() >= cap {
            return;
        }
        path.push(i);
        let (label, preview, ..) = item_strings(item);
        if label.to_lowercase().contains(q) || preview.to_lowercase().contains(q) {
            out.push(SearchHit {
                path: path.clone(),
                label,
                preview,
            });
        }
        if let Some(b) = child_block(item) {
            search(b, q, path, out, cap);
        }
        path.pop();
    }
}

fn item_at<'a>(block: &'a Block, path: &[usize]) -> Option<&'a Item> {
    let (idx, rest) = path.split_first()?;
    let item = block.items.get(*idx)?;
    if rest.is_empty() {
        return Some(item);
    }
    child_block(item).and_then(|b| item_at(b, rest))
}

fn item_at_mut<'a>(block: &'a mut Block, path: &[usize]) -> Option<&'a mut Item> {
    let (idx, rest) = path.split_first()?;
    let item = block.items.get_mut(*idx)?;
    if rest.is_empty() {
        return Some(item);
    }
    child_block_mut(item).and_then(|b| item_at_mut(b, rest))
}

fn count_nodes(block: &Block) -> usize {
    let mut n = 0;
    for item in &block.items {
        n += 1;
        if let Some(b) = child_block(item) {
            n += count_nodes(b);
        }
    }
    n
}
