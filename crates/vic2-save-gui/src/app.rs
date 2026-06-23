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
use crate::province::{self, ProvinceRef};
use crate::theme;

const SEARCH_CAP: usize = 1000;

/// Modo de visualização principal.
#[derive(PartialEq, Eq, Clone, Copy)]
enum View {
    /// Painel de nação, amigável (Fase 2).
    Dashboard,
    /// Províncias e POPs (Fase 3).
    Provinces,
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

/// Uma edição reversível: troca do `raw` do escalar em `path`. Como nossos
/// editores nunca inserem/removem itens (só substituem escalares), o `path`
/// permanece válido para desfazer/refazer.
struct EditOp {
    path: Vec<usize>,
    old: Box<[u8]>,
    new: Box<[u8]>,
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

    // Domínio / UX (Fases 1–3).
    game_data: GameData,
    view: View,
    countries: Vec<CountryRef>,
    /// Índice em `countries` do país aberto no dashboard.
    selected_country: Option<usize>,
    /// Dashboard em modo edição (formulários) vs. visualização (cartões).
    dash_edit: bool,
    provinces: Vec<ProvinceRef>,
    province_filter: String,
    /// Índice em `provinces` da província aberta.
    selected_province: Option<usize>,
    /// `item_index` (dentro do bloco da província) do POP selecionado.
    selected_pop: Option<usize>,

    // Histórico de edições (Fase 4).
    undo_stack: Vec<EditOp>,
    redo_stack: Vec<EditOp>,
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
            dash_edit: false,
            provinces: Vec::new(),
            province_filter: String::new(),
            selected_province: None,
            selected_pop: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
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
                self.provinces = province::scan(&l.save.root);
                self.province_filter.clear();
                self.selected_province = None;
                self.selected_pop = None;
                self.view = View::Dashboard;
                self.undo_stack.clear();
                self.redo_stack.clear();
                // Validação informativa: IDs de província devem ser únicos.
                let dups = province::duplicate_ids(&self.provinces);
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
                self.toast = if dups.is_empty() {
                    Some(("save carregado".into(), Color32::LIGHT_GREEN))
                } else {
                    Some((
                        format!(
                            "save carregado · ⚠ {} id(s) de província repetidos",
                            dups.len()
                        ),
                        Color32::from_rgb(240, 200, 80),
                    ))
                };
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
        // Backup: se já existe um arquivo no destino, preserva a versão anterior
        // em `<nome>.bak` antes de sobrescrever (rede de segurança da Fase 4).
        let mut backed_up = false;
        if path.exists() {
            let bak = backup_path(&path);
            match std::fs::copy(&path, &bak) {
                Ok(_) => backed_up = true,
                Err(e) => {
                    self.toast = Some((
                        format!("ABORTADO: falha ao criar backup .bak: {e}"),
                        Color32::LIGHT_RED,
                    ));
                    return;
                }
            }
        }
        match std::fs::write(&path, &out) {
            Ok(()) => {
                let msg = if backed_up {
                    format!("salvo (backup .bak criado): {}", path.display())
                } else {
                    format!("salvo: {}", path.display())
                };
                self.toast = Some((msg, Color32::LIGHT_GREEN));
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
        if self.record_set(path.to_vec(), bytes) {
            self.toast = Some(("valor aplicado (diff mínimo)".into(), Color32::LIGHT_GREEN));
        } else {
            self.toast = Some(("o alvo não é um escalar".into(), Color32::LIGHT_RED));
        }
    }

    /// Ponto único de mutação da AST: troca o `raw` do escalar em `path` por
    /// `new`, empurra a operação para a pilha de undo (coalescendo edições
    /// consecutivas ao mesmo caminho, p/ ex. arrastar um `DragValue` = 1 undo) e
    /// limpa o redo. Retorna `false` se o alvo não é um escalar ou nada mudou.
    fn record_set(&mut self, path: Vec<usize>, new: Vec<u8>) -> bool {
        let Some(save) = self.save.as_mut() else {
            return false;
        };
        let Some(old) = set_scalar_at(save, &path, &new) else {
            return false;
        };
        if *old == *new.as_slice() {
            return false; // no-op: não polui o histórico
        }
        match self.undo_stack.last_mut() {
            Some(top) if top.path == path => top.new = new.into_boxed_slice(),
            _ => self.undo_stack.push(EditOp {
                path,
                old,
                new: new.into_boxed_slice(),
            }),
        }
        self.redo_stack.clear();
        self.dirty = true;
        self.rows_dirty = true;
        true
    }

    fn undo(&mut self) {
        let Some(op) = self.undo_stack.pop() else {
            return;
        };
        if let Some(save) = self.save.as_mut() {
            set_scalar_at(save, &op.path, &op.old);
        }
        self.redo_stack.push(op);
        self.dirty = true;
        self.rows_dirty = true;
        self.toast = Some(("desfeito".into(), Color32::LIGHT_BLUE));
    }

    fn redo(&mut self) {
        let Some(op) = self.redo_stack.pop() else {
            return;
        };
        if let Some(save) = self.save.as_mut() {
            set_scalar_at(save, &op.path, &op.new);
        }
        self.undo_stack.push(op);
        self.dirty = true;
        self.rows_dirty = true;
        self.toast = Some(("refeito".into(), Color32::LIGHT_BLUE));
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
            let mut do_undo = false;
            let mut do_redo = false;
            ui.add_enabled_ui(!self.undo_stack.is_empty(), |ui| {
                if ui.button("↶ Desfazer").on_hover_text("Ctrl+Z").clicked() {
                    do_undo = true;
                }
            });
            ui.add_enabled_ui(!self.redo_stack.is_empty(), |ui| {
                if ui
                    .button("↷ Refazer")
                    .on_hover_text("Ctrl+Shift+Z")
                    .clicked()
                {
                    do_redo = true;
                }
            });
            if do_undo {
                self.undo();
            }
            if do_redo {
                self.redo();
            }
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
                    ui.selectable_value(&mut self.view, View::Provinces, "🗺 Províncias");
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

        // Linha de info read-only (capital/cultura ainda não editáveis aqui).
        let capital_txt = capital_name.unwrap_or_else(|| {
            summary
                .capital
                .map(|c| c.to_string())
                .unwrap_or_else(|| "—".into())
        });
        let culture_txt = culture_name.unwrap_or_else(|| "—".into());
        ui.label(
            egui::RichText::new(format!(
                "🏛 Capital: {capital_txt}    🌍 Cultura: {culture_txt}"
            ))
            .color(theme::FAINT),
        );
        ui.add_space(8.0);

        // Alternância visualizar (cartões bonitos) ↔ editar (formulários).
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.dash_edit, false, "👁  Visualizar");
            ui.selectable_value(&mut self.dash_edit, true, "✏  Editar");
        });
        ui.separator();

        // --- Modo visualização: cartões read-only (Fase 2, restaurado) ---
        if !self.dash_edit {
            let mut cards: Vec<(String, String)> = Vec::new();
            if let Some(v) = summary.money {
                cards.push(("💰 Tesouro".into(), fmt_money(v)));
            }
            if let Some(v) = summary.prestige {
                cards.push(("⭐ Prestígio".into(), fmt_num(v)));
            }
            if let Some(v) = summary.badboy {
                cards.push(("☠ Infâmia".into(), fmt_num(v)));
            }
            if let Some(v) = summary.research_points {
                cards.push(("🔬 Pesquisa".into(), fmt_num(v)));
            }
            if let Some(v) = summary.tax_base {
                cards.push(("🏦 Base tributária".into(), fmt_money(v)));
            }
            if let Some(v) = summary.plurality {
                cards.push(("🗳 Pluralidade".into(), fmt_pct(v)));
            }
            cards.push((
                "📜 Civilizado".into(),
                if summary.civilized { "sim" } else { "não" }.into(),
            ));
            cards.push(("🏛 Capital".into(), capital_txt.clone()));
            cards.push(("🌍 Cultura".into(), culture_txt.clone()));
            let techs = self
                .save
                .as_ref()
                .map(|s| country::technologies(&s.root, root_index))
                .unwrap_or_default();
            if !techs.is_empty() {
                let researched = techs.iter().filter(|(_, r)| *r).count();
                cards.push((
                    "🔬 Tecnologias".into(),
                    format!("{researched} / {}", techs.len()),
                ));
            }
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    cards_grid(ui, &cards);
                    if self.game_data.governments.is_empty() {
                        ui.add_space(12.0);
                        ui.label(
                            egui::RichText::new(
                                "ⓘ dados do jogo não carregados — rode \
                                 scripts/import-assets.sh para nomes, bandeiras e edição.",
                            )
                            .color(theme::FAINT)
                            .size(12.0),
                        );
                    }
                });
            return;
        }

        // Edições coletadas durante a UI e aplicadas ao final (evita conflito de
        // borrow com a AST). Cada uma é diff mínima via `country::set_field`.
        let mut edits: Vec<(String, String)> = Vec::new();
        let mut tech_edits: Vec<(String, bool)> = Vec::new();
        let mut goto_tree = false;
        // Estado atual das techs (lista pequena; computada uma vez por frame).
        let techs = self
            .save
            .as_ref()
            .map(|s| country::technologies(&s.root, root_index))
            .unwrap_or_default();

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                section_header(ui, "💰 Economia & Estado");
                egui::Grid::new("econ_grid")
                    .num_columns(2)
                    .spacing([16.0, 8.0])
                    .show(ui, |ui| {
                        const NN: std::ops::RangeInclusive<f64> = 0.0..=f64::MAX;
                        if let Some(v) = summary.money {
                            // Tesouro pode ficar negativo (dívida); só avisamos.
                            num_row(
                                ui,
                                "💰 Tesouro (£)",
                                v,
                                50.0,
                                "money",
                                f64::MIN..=f64::MAX,
                                &mut edits,
                            );
                            if v < 0.0 {
                                ui.label("⚠ negativo");
                                ui.end_row();
                            }
                        }
                        if let Some(v) = summary.prestige {
                            num_row(ui, "⭐ Prestígio", v, 0.5, "prestige", NN, &mut edits);
                        }
                        if let Some(v) = summary.badboy {
                            num_row(ui, "☠ Infâmia", v, 0.1, "badboy", NN, &mut edits);
                        }
                        if let Some(v) = summary.research_points {
                            num_row(ui, "🔬 Pesquisa", v, 0.5, "research_points", NN, &mut edits);
                        }
                        if let Some(v) = summary.tax_base {
                            num_row(ui, "🏦 Base tributária", v, 5.0, "tax_base", NN, &mut edits);
                        }
                        if let Some(v) = summary.plurality {
                            num_row(
                                ui,
                                "🗳 Pluralidade (%)",
                                v,
                                0.2,
                                "plurality",
                                0.0..=100.0,
                                &mut edits,
                            );
                        }
                        // Civilizado (yes/no).
                        ui.label("📜 Civilizado");
                        let mut civ = summary.civilized;
                        if ui.checkbox(&mut civ, "").changed() {
                            edits.push(("civilized".into(), if civ { "yes" } else { "no" }.into()));
                        }
                        ui.end_row();
                    });

                section_header(ui, "🏛 Governo & Política");
                let loc = |s: &str| self.game_data.loc(s).unwrap_or(s).to_string();
                egui::Grid::new("politics_grid")
                    .num_columns(2)
                    .spacing([16.0, 8.0])
                    .show(ui, |ui| {
                        // Governo: dropdown das chaves de governments.txt.
                        if let Some(current) = &summary.government_key {
                            ui.label("Governo");
                            egui::ComboBox::from_id_salt("gov_pick")
                                .selected_text(loc(current))
                                .width(240.0)
                                .show_ui(ui, |ui| {
                                    for g in &self.game_data.governments {
                                        if ui
                                            .selectable_label(&g.key == current, loc(&g.key))
                                            .clicked()
                                        {
                                            edits.push(("government".into(), g.key.clone()));
                                        }
                                    }
                                });
                            ui.end_row();
                        }
                        // Reformas: cada categoria de issues.txt presente no país.
                        if let Some(save) = &self.save {
                            for cat in &self.game_data.issues.categories {
                                let Some(current) =
                                    country::field_str(&save.root, root_index, &cat.key)
                                else {
                                    continue;
                                };
                                ui.label(loc(&cat.key));
                                egui::ComboBox::from_id_salt(&cat.key)
                                    .selected_text(loc(&current))
                                    .width(240.0)
                                    .show_ui(ui, |ui| {
                                        for opt in &cat.options {
                                            if ui
                                                .selectable_label(opt == &current, loc(opt))
                                                .clicked()
                                            {
                                                edits.push((cat.key.clone(), opt.clone()));
                                            }
                                        }
                                    });
                                ui.end_row();
                            }
                        }
                    });

                // --- Tecnologia: checkbox "pesquisada" por tech ---
                if !techs.is_empty() {
                    let researched = techs.iter().filter(|(_, r)| *r).count();
                    section_header(
                        ui,
                        &format!("🔬 Tecnologia  ({researched}/{} pesquisadas)", techs.len()),
                    );
                    egui::Grid::new("tech_grid")
                        .num_columns(2)
                        .spacing([24.0, 4.0])
                        .show(ui, |ui| {
                            for (i, (name, done)) in techs.iter().enumerate() {
                                let mut checked = *done;
                                if ui.checkbox(&mut checked, loc(name)).changed() {
                                    tech_edits.push((name.clone(), checked));
                                }
                                // Duas techs por linha.
                                if i % 2 == 1 {
                                    ui.end_row();
                                }
                            }
                        });
                }

                ui.add_space(16.0);
                if ui.button("🌳 Inspecionar na árvore (avançado)").clicked() {
                    goto_tree = true;
                }
                if self.game_data.governments.is_empty() {
                    ui.add_space(8.0);
                    ui.label(
                        egui::RichText::new(
                            "ⓘ dados do jogo não carregados — rode scripts/import-assets.sh \
                             para nomes, bandeiras e edição por dropdown.",
                        )
                        .color(theme::FAINT)
                        .size(12.0),
                    );
                }
            });

        // Localiza os caminhos (borrow imutável) e aplica via `record_set`
        // (mutação + histórico de undo). Valores são ASCII → CP1252 trivial.
        if !edits.is_empty() || !tech_edits.is_empty() {
            let mut ops: Vec<(Vec<usize>, Vec<u8>)> = Vec::new();
            if let Some(save) = &self.save {
                for (key, val) in &edits {
                    let (enc, _, unmappable) = WINDOWS_1252.encode(val);
                    if unmappable {
                        continue;
                    }
                    if let Some(path) = country::field_path(&save.root, root_index, key) {
                        ops.push((path, enc.into_owned()));
                    }
                }
                for (name, researched) in &tech_edits {
                    if let Some(path) = country::tech_path(&save.root, root_index, name) {
                        let v = if *researched {
                            b"1".to_vec()
                        } else {
                            b"0".to_vec()
                        };
                        ops.push((path, v));
                    }
                }
            }
            for (path, bytes) in ops {
                self.record_set(path, bytes);
            }
        }

        if goto_tree {
            self.selected = Some(vec![root_index]);
            self.expanded.insert(vec![root_index]);
            self.rows_dirty = true;
            self.view = View::Tree;
        }
    }

    // -- províncias & POPs -------------------------------------------------

    fn ui_provinces(&mut self, ui: &mut egui::Ui) {
        // --- Pré-cálculo de tudo que depende de save/game_data (owned), para a
        // UI poder mutar seleção/filtro sem conflito de borrow com a AST. ---
        let filter = self.province_filter.trim().to_lowercase();
        let filtered: Vec<(usize, String)> = self
            .provinces
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                let name = if p.name.is_empty() {
                    self.game_data.province_name(p.id).unwrap_or("").to_string()
                } else {
                    p.name.clone()
                };
                let label = format!(
                    "{} — {}",
                    p.id,
                    if name.is_empty() { "(sem nome)" } else { &name }
                );
                (filter.is_empty() || label.to_lowercase().contains(&filter)).then_some((i, label))
            })
            .collect();

        let prov_root_index = self
            .selected_province
            .and_then(|i| self.provinces.get(i))
            .map(|p| p.root_index);
        let detail_pop = self.selected_pop;

        let pops: Vec<province::PopRef> = match (prov_root_index, &self.save) {
            (Some(idx), Some(save)) => province::pops(&save.root, idx),
            _ => Vec::new(),
        };

        // Resumo do POP em detalhe + barras nomeadas (owned).
        let summary = match (prov_root_index, detail_pop, &self.save) {
            (Some(pi), Some(popi), Some(save)) => {
                Some(province::summarize_pop(&save.root, pi, popi))
            }
            _ => None,
        };
        let loc_name = |key: &str| self.game_data.loc(key).unwrap_or(key).to_string();
        // Barras carregam o `id` para permitir edição diff-mínima por entrada.
        let ideology_bars: Vec<(u32, String, f64)> = summary
            .as_ref()
            .map(|s| {
                s.ideology
                    .iter()
                    .map(|(id, pct)| {
                        let key = self
                            .game_data
                            .ideology_by_id(*id)
                            .map(|i| i.key.clone())
                            .unwrap_or_else(|| format!("#{id}"));
                        (*id, loc_name(&key), *pct)
                    })
                    .collect()
            })
            .unwrap_or_default();
        let issue_bars: Vec<(u32, String, f64)> = summary
            .as_ref()
            .map(|s| {
                s.issues
                    .iter()
                    .map(|(id, pct)| {
                        let key = self
                            .game_data
                            .issue_option_by_id(*id)
                            .map(str::to_string)
                            .unwrap_or_else(|| format!("#{id}"));
                        (*id, loc_name(&key), *pct)
                    })
                    .collect()
            })
            .unwrap_or_default();

        let mut pop_edits: Vec<(&'static str, String)> = Vec::new();
        // Edições de distribuição: (`"ideology"|"issues"`, id, token).
        let mut dist_edits: Vec<(&'static str, u32, String)> = Vec::new();

        ui.add_space(6.0);
        ui.horizontal_top(|ui| {
            // ===== Coluna esquerda: províncias + POPs =====
            ui.vertical(|ui| {
                ui.set_width(300.0);
                ui.horizontal(|ui| {
                    ui.label("🔎");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.province_filter)
                            .hint_text("filtrar por id/nome…")
                            .desired_width(220.0),
                    );
                });
                ui.label(
                    egui::RichText::new(format!("{} província(s)", filtered.len()))
                        .color(theme::FAINT)
                        .size(12.0),
                );
                ui.separator();
                let row_h = ui.text_style_height(&egui::TextStyle::Body) + 6.0;
                egui::ScrollArea::vertical()
                    .id_salt("prov_list")
                    .auto_shrink([false, false])
                    .max_height(240.0)
                    .show_rows(ui, row_h, filtered.len(), |ui, range| {
                        for r in range {
                            let (real_idx, label) = &filtered[r];
                            let sel = self.selected_province == Some(*real_idx);
                            if ui.selectable_label(sel, label).clicked() {
                                self.selected_province = Some(*real_idx);
                                self.selected_pop = None;
                            }
                        }
                    });
                ui.separator();
                if !pops.is_empty() {
                    ui.label(egui::RichText::new("POPs").color(theme::GOLD).strong());
                    egui::ScrollArea::vertical()
                        .id_salt("pop_list")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for p in &pops {
                                let sel = self.selected_pop == Some(p.item_index);
                                if ui.selectable_label(sel, &p.kind).clicked() {
                                    self.selected_pop = Some(p.item_index);
                                }
                            }
                        });
                } else if self.selected_province.is_some() {
                    ui.label(egui::RichText::new("(sem POPs)").color(theme::FAINT));
                }
            });
            ui.separator();

            // ===== Coluna direita: detalhe do POP =====
            ui.vertical(|ui| {
                let Some(summary) = &summary else {
                    ui.add_space(20.0);
                    ui.label(
                        egui::RichText::new("Selecione uma província e um POP à esquerda.")
                            .color(theme::FAINT),
                    );
                    return;
                };
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(&summary.kind)
                        .size(24.0)
                        .color(theme::GOLD)
                        .strong(),
                );
                if let (Some(c), Some(r)) = (&summary.culture, &summary.religion) {
                    ui.label(
                        egui::RichText::new(format!("{} · {}", loc_name(c), loc_name(r)))
                            .color(theme::FAINT),
                    );
                }
                ui.add_space(8.0);

                egui::Grid::new("pop_grid")
                    .num_columns(2)
                    .spacing([16.0, 8.0])
                    .show(ui, |ui| {
                        if let Some(sz) = summary.size {
                            ui.label("👥 Tamanho");
                            let mut v = sz;
                            if ui
                                .add(egui::DragValue::new(&mut v).speed(10.0).range(0..=i64::MAX))
                                .changed()
                            {
                                pop_edits.push(("size", v.to_string()));
                            }
                            ui.end_row();
                        }
                        if let Some(m) = summary.money {
                            ui.label("💰 Dinheiro");
                            let mut v = m;
                            if ui
                                .add(
                                    egui::DragValue::new(&mut v)
                                        .speed(1.0)
                                        .range(0.0..=f64::MAX),
                                )
                                .changed()
                            {
                                pop_edits.push(("money", fmt_f64_token(v)));
                            }
                            ui.end_row();
                        }
                    });

                if !ideology_bars.is_empty() {
                    section_header(ui, "🎭 Ideologia");
                    dist_grid(
                        ui,
                        "ideology_grid",
                        "ideology",
                        &ideology_bars,
                        &mut dist_edits,
                    );
                }
                if !issue_bars.is_empty() {
                    section_header(ui, "🗳 Questões");
                    dist_grid(ui, "issues_grid", "issues", &issue_bars, &mut dist_edits);
                }
            });
        });

        // Localiza caminhos e aplica via `record_set` (mutação + undo).
        if !pop_edits.is_empty() || !dist_edits.is_empty() {
            let mut ops: Vec<(Vec<usize>, Vec<u8>)> = Vec::new();
            if let (Some(pi), Some(popi), Some(save)) = (prov_root_index, detail_pop, &self.save) {
                for (key, val) in &pop_edits {
                    let (enc, _, unmappable) = WINDOWS_1252.encode(val);
                    if unmappable {
                        continue;
                    }
                    if let Some(path) = province::pop_scalar_path(&save.root, pi, popi, key) {
                        ops.push((path, enc.into_owned()));
                    }
                }
                for (dist, id, val) in &dist_edits {
                    let (enc, _, unmappable) = WINDOWS_1252.encode(val);
                    if unmappable {
                        continue;
                    }
                    if let Some(path) = province::pop_dist_path(&save.root, pi, popi, dist, *id) {
                        ops.push((path, enc.into_owned()));
                    }
                }
            }
            for (path, bytes) in ops {
                self.record_set(path, bytes);
            }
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

        // Atalhos de teclado (Fase 4): undo/redo e salvar.
        if self.save.is_some() {
            let (undo, redo, save) = ctx.input_mut(|i| {
                let undo = i.consume_key(egui::Modifiers::COMMAND, egui::Key::Z);
                let redo = i.consume_key(
                    egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                    egui::Key::Z,
                ) || i.consume_key(egui::Modifiers::COMMAND, egui::Key::Y);
                let save = i.consume_key(egui::Modifiers::COMMAND, egui::Key::S);
                (undo, redo, save)
            });
            if undo {
                self.undo();
            }
            if redo {
                self.redo();
            }
            if save && self.dirty && self.path.is_some() {
                self.save_current();
            }
        }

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
                View::Provinces => self.ui_provinces(ui),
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

/// Título de seção do dashboard (dourado).
fn section_header(ui: &mut egui::Ui, text: &str) {
    ui.add_space(12.0);
    ui.label(
        egui::RichText::new(text)
            .size(17.0)
            .color(theme::GOLD)
            .strong(),
    );
    ui.add_space(2.0);
}

/// Linha de grade com rótulo + `DragValue`; registra a edição (chave→token) se
/// o valor mudou. O token preserva o estilo `.000` do jogo para inteiros.
/// `range` é a guarda de domínio (ex.: pluralidade 0–100; tributos ≥ 0).
fn num_row(
    ui: &mut egui::Ui,
    label: &str,
    value: f64,
    speed: f64,
    key: &str,
    range: std::ops::RangeInclusive<f64>,
    edits: &mut Vec<(String, String)>,
) {
    ui.label(label);
    let mut v = value;
    if ui
        .add(egui::DragValue::new(&mut v).speed(speed).range(range))
        .changed()
    {
        edits.push((key.to_string(), fmt_f64_token(v)));
    }
    ui.end_row();
}

/// Grade editável de uma distribuição de POP (ideologia/questões): por entrada,
/// nome + `DragValue` (0–100, uma casa) + barra de proporção. Edições viram
/// `(dist, id, token)` no `.000` do jogo, aplicadas por diff mínimo.
fn dist_grid(
    ui: &mut egui::Ui,
    grid_id: &str,
    dist: &'static str,
    bars: &[(u32, String, f64)],
    edits: &mut Vec<(&'static str, u32, String)>,
) {
    egui::Grid::new(grid_id)
        .num_columns(3)
        .spacing([10.0, 6.0])
        .show(ui, |ui| {
            for (id, name, pct) in bars {
                ui.label(name);
                let mut v = *pct;
                if ui
                    .add(
                        egui::DragValue::new(&mut v)
                            .speed(0.1)
                            .range(0.0..=100.0)
                            .suffix("%"),
                    )
                    .changed()
                {
                    edits.push((dist, *id, fmt_f64_token(v)));
                }
                ui.add(
                    egui::ProgressBar::new(*pct as f32 / 100.0)
                        .desired_width(120.0)
                        .desired_height(8.0),
                );
                ui.end_row();
            }
        });

    // Guarda de domínio: a distribuição deveria somar 100%. Mostra a soma e,
    // se destoar, oferece normalizar (escala proporcional) como ação explícita.
    let sum: f64 = bars.iter().map(|(_, _, p)| *p).sum();
    let ok = (sum - 100.0).abs() < 0.1;
    ui.horizontal(|ui| {
        let col = if ok {
            theme::FAINT
        } else {
            Color32::from_rgb(240, 200, 80)
        };
        ui.label(
            egui::RichText::new(format!("Σ {sum:.1}%"))
                .color(col)
                .size(12.0),
        );
        if !ok && sum > 0.0 && ui.small_button("⚖ Normalizar p/ 100%").clicked() {
            for (id, _, pct) in bars {
                edits.push((dist, *id, fmt_f64_token(pct / sum * 100.0)));
            }
        }
    });
}

/// Grade responsiva de cartões de métrica (modo visualização do dashboard). O
/// número de colunas é calculado pela largura disponível.
fn cards_grid(ui: &mut egui::Ui, cards: &[(String, String)]) {
    const CARD_W: f32 = 172.0;
    let cols = ((ui.available_width() / (CARD_W + 8.0)).floor() as usize).max(1);
    egui::Grid::new("dash_cards")
        .spacing([8.0, 8.0])
        .show(ui, |ui| {
            for (i, (label, value)) in cards.iter().enumerate() {
                metric_card(ui, label, value, CARD_W);
                if (i + 1) % cols == 0 {
                    ui.end_row();
                }
            }
        });
}

/// Um cartão de métrica: rótulo apagado em cima, valor dourado em destaque.
fn metric_card(ui: &mut egui::Ui, label: &str, value: &str, width: f32) {
    egui::Frame::new()
        .fill(theme::CARD)
        .corner_radius(egui::CornerRadius::same(6))
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(width);
            ui.vertical(|ui| {
                ui.label(egui::RichText::new(label).color(theme::FAINT).size(12.0));
                ui.label(
                    egui::RichText::new(value)
                        .color(theme::GOLD_BRIGHT)
                        .size(20.0)
                        .strong(),
                );
            });
        });
}

/// Valor monetário com separador de milhar (`£ 1.234.567`).
fn fmt_money(v: f64) -> String {
    format!("£ {}", group_thousands(v.round() as i64))
}

/// Número com separador de milhar e até uma casa decimal quando relevante.
fn fmt_num(v: f64) -> String {
    if (v.round() - v).abs() < 0.05 {
        group_thousands(v.round() as i64)
    } else {
        format!("{v:.1}")
    }
}

/// Percentual com uma casa.
fn fmt_pct(v: f64) -> String {
    format!("{v:.1}%")
}

/// Agrupa milhares com `.` (estilo pt-BR), preservando sinal.
fn group_thousands(n: i64) -> String {
    let neg = n < 0;
    let digits = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push('.');
        }
        out.push(c);
    }
    if neg {
        format!("-{out}")
    } else {
        out
    }
}

/// Formata um `f64` como token Clausewitz: inteiros viram `n.000`; frações são
/// emitidas com até 5 casas, sem zeros à direita supérfluos.
fn fmt_f64_token(v: f64) -> String {
    if (v.round() - v).abs() < 1e-9 {
        format!("{v:.3}")
    } else {
        let s = format!("{v:.5}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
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

/// Mutação genérica por caminho: troca o `raw` do escalar em `path` e devolve o
/// `raw` anterior (para undo). `None` se o alvo não existe ou não é escalar.
/// Único lugar que escreve na AST — domínio (country/province) só localiza.
pub(crate) fn set_scalar_at(save: &mut Save, path: &[usize], raw: &[u8]) -> Option<Box<[u8]>> {
    match item_at_mut(&mut save.root, path)? {
        Item::Pair {
            value: Value::Scalar(s),
            ..
        } => {
            let old = s.raw.clone();
            *s = Scalar::new(raw);
            Some(old)
        }
        Item::Scalar { scalar, .. } => {
            let old = scalar.raw.clone();
            *scalar = Scalar::new(raw);
            Some(old)
        }
        _ => None,
    }
}

/// Caminho do backup `<arquivo>.bak` ao lado do save (ex.: `uk.v2` → `uk.v2.bak`).
fn backup_path(path: &std::path::Path) -> PathBuf {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    path.with_file_name(format!("{name}.bak"))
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

#[cfg(test)]
mod tests {
    use super::*;

    /// O alicerce do undo: aplicar uma edição e depois regravar o `raw` antigo
    /// devolvido por `set_scalar_at` reproduz o arquivo byte-idêntico.
    #[test]
    fn set_scalar_at_e_reversivel_byte_a_byte() {
        let input = b"ENG=\r\n{\r\n\tmoney=100.000\r\n\tplayer=\"ENG\"\r\n}\r\n";
        let mut save = vic2_save_core::parse(input).unwrap();
        let path = vec![0, 0]; // ENG → money
        let old = set_scalar_at(&mut save, &path, b"999").unwrap();
        assert_eq!(&*old, b"100.000");
        assert_ne!(vic2_save_core::serialize(&save), input);
        // "undo": regrava o raw antigo → idêntico ao original.
        set_scalar_at(&mut save, &path, &old).unwrap();
        assert_eq!(vic2_save_core::serialize(&save), input);
        // Caminho que aponta para um bloco (não-escalar) não é editável.
        assert!(set_scalar_at(&mut save, &[0], b"x").is_none());
    }

    #[test]
    fn backup_path_anexa_bak() {
        assert_eq!(
            backup_path(std::path::Path::new("/saves/uk.v2")),
            PathBuf::from("/saves/uk.v2.bak")
        );
    }
}
