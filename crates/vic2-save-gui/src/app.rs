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
use vic2_save_core::{Block, Item, Save, Scalar, Value};

const SEARCH_CAP: usize = 1000;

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
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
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
}

impl EditorApp {
    pub fn new(cc: &eframe::CreationContext<'_>, initial: Option<PathBuf>) -> Self {
        let bg = find_asset("backgrounds/load_bg.jpg")
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|b| load_texture(&cc.egui_ctx, "bg", &b));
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
        egui::SidePanel::right("inspector")
            .resizable(true)
            .default_width(320.0)
            .show(ctx, |ui| self.ui_inspector(ui, ctx));
        egui::CentralPanel::default().show(ctx, |ui| {
            self.paint_background(ui);
            if self.loading.is_some() {
                ui.centered_and_justified(|ui| {
                    ui.add(egui::Spinner::new().size(48.0));
                });
                return;
            }
            self.ui_tree(ui);
        });
    }
}

// ---------------------------------------------------------------------------
// Funções livres sobre a AST (sem prender empréstimos de `self`)
// ---------------------------------------------------------------------------

fn decode(bytes: &[u8]) -> String {
    WINDOWS_1252.decode(bytes).0.into_owned()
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
