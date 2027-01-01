use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

use eframe::egui::{
    self, Align, Align2, Button, Color32, CornerRadius, CursorIcon, FontId, Frame, Label, Layout,
    Margin, Pos2, ProgressBar, Rect, RichText, ScrollArea, Sense, Stroke, TextEdit, Theme, Ui, Vec2,
};

use crate::export::{self, ExportEntry};
use crate::fileinfo;
use crate::hash::Algorithm;
use crate::i18n::{Key, Lang, t};
use crate::util;
use crate::worker::{Event, Job, Pool};

const COL_PENDING: Color32 = Color32::from_rgb(110, 116, 129);
const COL_BLUE: Color32 = Color32::from_rgb(47, 128, 237);
const COL_GREEN: Color32 = Color32::from_rgb(35, 151, 90);
const COL_RED: Color32 = Color32::from_rgb(220, 68, 68);
const COL_AMBER: Color32 = Color32::from_rgb(202, 138, 4);
const COL_WHITE: Color32 = Color32::from_rgb(255, 255, 255);
const COL_META: Color32 = Color32::from_rgb(100, 116, 139);
const CARD_GAP: f32 = 8.0;

fn alg_color(alg: Algorithm) -> Color32 {
    match alg {
        Algorithm::Md5 => Color32::from_rgb(59, 130, 246),
        Algorithm::Sha1 => Color32::from_rgb(139, 92, 246),
        Algorithm::Sha256 => Color32::from_rgb(16, 185, 129),
        Algorithm::Sha512 => Color32::from_rgb(217, 119, 6),
        Algorithm::Crc32 => Color32::from_rgb(219, 39, 119),
    }
}

enum Status {
    Pending,
    Computing,
    Done,
    Failed(String),
    Cancelled,
}

struct Entry {
    id: u64,
    path: PathBuf,
    name: String,
    size: Option<u64>,
    modified: Option<SystemTime>,
    version: Option<String>,
    status: Status,
    bytes_done: u64,
    elapsed: Option<Duration>,
    hashes: BTreeMap<Algorithm, String>,
    computing: Vec<Algorithm>,
    cancel: Arc<AtomicBool>,
    generation: u64,
}

struct Settings {
    show_size: bool,
    show_version: bool,
    show_modified: bool,
    show_elapsed: bool,
    uppercase: bool,
    algs: [bool; 5],
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            show_size: true,
            show_version: true,
            show_modified: true,
            show_elapsed: true,
            uppercase: true,
            // MD5, SHA1, SHA256, CRC32 on; SHA512 off
            algs: [true, true, true, false, true],
        }
    }
}

enum Action {
    Copy { text: String, toast: String },
    Cancel(u64),
    Remove(u64),
}

struct Toast {
    text: String,
    at: Instant,
}

pub struct JHashApp {
    entries: Vec<Entry>,
    next_id: u64,
    pool: Pool,
    settings: Settings,
    lang: Lang,
    cjk_available: bool,
    font_probe_done: bool,
    dark: bool,
    compare_open: bool,
    compare_input: String,
    toast: Option<Toast>,
    card_rects: Vec<(usize, Rect)>,
    drop_area: Rect,
    last_dir: Option<PathBuf>,
}

impl JHashApp {
    pub fn new(cc: &eframe::CreationContext<'_>, initial_paths: Vec<PathBuf>) -> Self {
        let ctx = &cc.egui_ctx;
        ctx.set_theme(Theme::Dark);
        ctx.all_styles_mut(|style| {
            style.spacing.item_spacing = Vec2::new(8.0, 6.0);
            style.spacing.button_padding = Vec2::new(10.0, 4.0);
        });
        let mut app = Self {
            entries: Vec::new(),
            next_id: 1,
            pool: Pool::new(ctx.clone()),
            settings: Settings::default(),
            lang: Lang::detect(),
            cjk_available: true,
            font_probe_done: false,
            dark: true,
            compare_open: false,
            compare_input: String::new(),
            toast: None,
            card_rects: Vec::new(),
            drop_area: Rect::NOTHING,
            last_dir: None,
        };
        if !initial_paths.is_empty() {
            app.add_paths(initial_paths, None);
        }
        app
    }

    fn checked_algs(&self) -> Vec<Algorithm> {
        Algorithm::ALL
            .iter()
            .enumerate()
            .filter(|(i, _)| self.settings.algs[*i])
            .map(|(_, alg)| *alg)
            .collect()
    }

    fn toast(&mut self, text: impl Into<String>) {
        self.toast = Some(Toast {
            text: text.into(),
            at: Instant::now(),
        });
    }

    fn process_events(&mut self) {
        while let Ok(event) = self.pool.events.try_recv() {
            match event {
                Event::Progress {
                    id,
                    generation,
                    bytes,
                } => {
                    if let Some(e) = self.entry_for_event(id, generation) {
                        e.bytes_done = bytes;
                    }
                }
                Event::Done {
                    id,
                    generation,
                    hashes,
                    elapsed,
                } => {
                    if let Some(e) = self.entry_for_event(id, generation) {
                        for (alg, hash) in hashes {
                            e.hashes.insert(alg, hash);
                        }
                        e.status = Status::Done;
                        e.elapsed = Some(elapsed);
                        e.computing.clear();
                        e.bytes_done = e.size.unwrap_or(0);
                    }
                }
                Event::Failed {
                    id,
                    generation,
                    message,
                } => {
                    if let Some(e) = self.entry_for_event(id, generation) {
                        e.status = Status::Failed(message);
                        e.computing.clear();
                        e.bytes_done = 0;
                    }
                }
                Event::Cancelled { id, generation } => {
                    if let Some(e) = self.entry_for_event(id, generation) {
                        e.status = Status::Cancelled;
                        e.computing.clear();
                        e.bytes_done = 0;
                    }
                }
            }
        }
    }

    fn entry_for_event(&mut self, id: u64, generation: u64) -> Option<&mut Entry> {
        self.entries
            .iter_mut()
            .find(|e| e.id == id && e.generation == generation)
    }

    fn entry_index(&self, id: u64) -> Option<usize> {
        self.entries.iter().position(|e| e.id == id)
    }

    fn entry_needs_work(&self, idx: usize, checked: &[Algorithm]) -> bool {
        if checked.is_empty() {
            return false;
        }
        let e = &self.entries[idx];
        match e.status {
            Status::Pending | Status::Cancelled | Status::Failed(_) => true,
            Status::Computing => false,
            Status::Done => checked.iter().any(|a| !e.hashes.contains_key(a)),
        }
    }

    fn needs_work_count(&self) -> usize {
        let checked = self.checked_algs();
        (0..self.entries.len())
            .filter(|&i| self.entry_needs_work(i, &checked))
            .count()
    }

    fn computing_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|e| matches!(e.status, Status::Computing))
            .count()
    }

    // ---------- adding files ----------

    fn pick_files(&mut self) {
        let mut dlg = rfd::FileDialog::new();
        if let Some(dir) = &self.last_dir {
            dlg = dlg.set_directory(dir);
        }
        if let Some(paths) = dlg.pick_files() {
            if let Some(first) = paths.first() {
                self.last_dir = first.parent().map(|p| p.to_path_buf());
            }
            self.add_paths(paths, None);
        }
    }

    fn pick_folder(&mut self) {
        let mut dlg = rfd::FileDialog::new();
        if let Some(dir) = &self.last_dir {
            dlg = dlg.set_directory(dir);
        }
        if let Some(dir) = dlg.pick_folder() {
            self.last_dir = Some(dir.clone());
            self.add_paths(vec![dir], None);
        }
    }

    fn add_paths(&mut self, paths: Vec<PathBuf>, insert_at: Option<usize>) {
        let files = expand_paths(paths);
        if files.is_empty() {
            return;
        }
        let mut seen: HashSet<PathBuf> = self.entries.iter().map(|e| e.path.clone()).collect();
        let mut duplicates = 0usize;
        let mut pos = insert_at.unwrap_or(self.entries.len()).min(self.entries.len());
        let mut launch_now: Vec<usize> = Vec::new();
        for path in files {
            if !seen.insert(path.clone()) {
                duplicates += 1;
                continue;
            }
            let id = self.next_id;
            self.next_id += 1;
            let name = path
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.to_string_lossy().into_owned());
            let entry = match fileinfo::read_meta(&path) {
                Ok(meta) => Entry {
                    id,
                    path,
                    name,
                    size: Some(meta.size),
                    modified: meta.modified,
                    version: meta.version,
                    status: Status::Pending,
                    bytes_done: 0,
                    elapsed: None,
                    hashes: BTreeMap::new(),
                    computing: Vec::new(),
                    cancel: Arc::new(AtomicBool::new(false)),
                    generation: 0,
                },
                Err(message) => Entry {
                    id,
                    path,
                    name,
                    size: None,
                    modified: None,
                    version: None,
                    status: Status::Failed(message),
                    bytes_done: 0,
                    elapsed: None,
                    hashes: BTreeMap::new(),
                    computing: Vec::new(),
                    cancel: Arc::new(AtomicBool::new(false)),
                    generation: 0,
                },
            };
            let pending = matches!(entry.status, Status::Pending);
            self.entries.insert(pos, entry);
            if pending {
                launch_now.push(pos);
            }
            pos += 1;
        }
        if duplicates > 0 {
            let text = t(self.lang, Key::ToastDuplicates).replace("{n}", &duplicates.to_string());
            self.toast(text);
        }
        if !launch_now.is_empty() {
            if self.checked_algs().is_empty() {
                self.toast(t(self.lang, Key::NoAlgs));
            } else {
                self.launch(launch_now);
            }
        }
    }

    // ---------- computing ----------

    fn launch(&mut self, indices: Vec<usize>) {
        let checked = self.checked_algs();
        if checked.is_empty() {
            return;
        }
        for idx in indices {
            if matches!(self.entries[idx].status, Status::Failed(_)) {
                match fileinfo::read_meta(&self.entries[idx].path) {
                    Ok(meta) => {
                        let e = &mut self.entries[idx];
                        e.size = Some(meta.size);
                        e.modified = meta.modified;
                        e.version = meta.version;
                    }
                    Err(message) => {
                        self.entries[idx].status = Status::Failed(message);
                        continue;
                    }
                }
            }
            let e = &mut self.entries[idx];
            if matches!(e.status, Status::Computing) {
                continue;
            }
            let algs: Vec<Algorithm> = if matches!(e.status, Status::Done) {
                checked
                    .iter()
                    .copied()
                    .filter(|a| !e.hashes.contains_key(a))
                    .collect()
            } else {
                checked.clone()
            };
            if algs.is_empty() {
                continue;
            }
            e.generation += 1;
            e.cancel = Arc::new(AtomicBool::new(false));
            e.status = Status::Computing;
            e.computing = algs.clone();
            e.bytes_done = 0;
            e.elapsed = None;
            let job = Job {
                id: e.id,
                generation: e.generation,
                path: e.path.clone(),
                algs,
                cancel: e.cancel.clone(),
            };
            self.pool.submit(job);
        }
    }

    fn start_pending(&mut self) {
        let checked = self.checked_algs();
        if checked.is_empty() {
            self.toast(t(self.lang, Key::NoAlgs));
            return;
        }
        let indices: Vec<usize> = (0..self.entries.len())
            .filter(|&i| self.entry_needs_work(i, &checked))
            .collect();
        self.launch(indices);
    }

    fn cancel_entry(&mut self, idx: usize) {
        let e = &mut self.entries[idx];
        if matches!(e.status, Status::Computing) {
            e.cancel.store(true, Ordering::Relaxed);
            e.status = Status::Cancelled;
            e.computing.clear();
            e.bytes_done = 0;
            e.elapsed = None;
        }
    }

    fn cancel_all(&mut self) {
        for i in 0..self.entries.len() {
            self.cancel_entry(i);
        }
    }

    fn remove_entry(&mut self, idx: usize) {
        let e = &mut self.entries[idx];
        if matches!(e.status, Status::Computing) {
            e.cancel.store(true, Ordering::Relaxed);
            e.generation += 1;
        }
        self.entries.remove(idx);
    }

    fn clear_all(&mut self) {
        for e in &mut self.entries {
            if matches!(e.status, Status::Computing) {
                e.cancel.store(true, Ordering::Relaxed);
                e.generation += 1;
            }
        }
        self.entries.clear();
    }

    // ---------- export ----------

    fn export_entry<'a>(&self, e: &'a Entry) -> ExportEntry<'a> {
        let lang = self.lang;
        let _ = lang;
        let status = match &e.status {
            Status::Pending => "pending",
            Status::Computing => "computing",
            Status::Done => "done",
            Status::Failed(_) => "failed",
            Status::Cancelled => "cancelled",
        };
        let error = match &e.status {
            Status::Failed(message) => Some(message.as_str()),
            _ => None,
        };
        let hashes = self
            .checked_algs()
            .iter()
            .filter_map(|alg| {
                e.hashes.get(alg).map(|h| {
                    let value = if self.settings.uppercase {
                        h.to_ascii_uppercase()
                    } else {
                        h.clone()
                    };
                    (alg.label(), value)
                })
            })
            .collect();
        ExportEntry {
            name: &e.name,
            path: e.path.to_string_lossy().into_owned(),
            status,
            error,
            size: e.size,
            version: e.version.as_deref(),
            modified: e.modified.map(util::fmt_time),
            elapsed_ms: e
                .elapsed
                .map(|d| d.as_millis().min(u64::MAX as u128) as u64),
            hashes,
        }
    }

    fn build_export_entries(&self) -> Vec<ExportEntry<'_>> {
        self.entries.iter().map(|e| self.export_entry(e)).collect()
    }

    fn copy_all(&mut self, ctx: &egui::Context) {
        let entries = self.build_export_entries();
        if !entries.iter().any(|e| !e.hashes.is_empty()) {
            self.toast(t(self.lang, Key::ToastNothing));
            return;
        }
        let text = export::make_txt(&entries, self.lang);
        ctx.copy_text(text);
        self.toast(t(self.lang, Key::ToastCopiedAll));
    }

    fn export_report(&mut self) {
        let lang = self.lang;
        if self.entries.is_empty() {
            self.toast(t(lang, Key::ToastNothing));
            return;
        }
        let default_name = format!("hash-report-{}.txt", util::now_stamp());
        let Some(mut path) = rfd::FileDialog::new()
            .add_filter(t(lang, Key::FilterTxt), &["txt"])
            .add_filter(t(lang, Key::FilterJson), &["json"])
            .set_file_name(&default_name)
            .save_file()
        else {
            return;
        };
        let is_json = path
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.eq_ignore_ascii_case("json"))
            .unwrap_or(false);
        if path.extension().is_none() {
            path.set_extension("txt");
        }
        let entries = self.build_export_entries();
        let content = if is_json {
            export::make_json(&entries)
        } else {
            export::make_txt(&entries, lang)
        };
        match std::fs::write(&path, content) {
            Ok(()) => {
                let text = t(lang, Key::ToastExported)
                    .replace("{path}", &path.to_string_lossy());
                self.toast(text);
            }
            Err(e) => {
                let text = t(lang, Key::ToastExportFailed).replace("{msg}", &e.to_string());
                self.toast(text);
            }
        }
    }

    // ---------- compare ----------

    fn compare_targets(&self) -> Vec<String> {
        self.compare_input
            .split(|c: char| c.is_whitespace() || c == ',' || c == ';')
            .map(|s| s.trim().trim_matches('"').to_ascii_lowercase())
            .filter(|s| s.len() >= 8 && s.chars().all(|c| c.is_ascii_hexdigit()))
            .collect()
    }

    fn entry_matches(e: &Entry, checked: &[Algorithm], targets: &[String]) -> bool {
        checked.iter().any(|alg| {
            e.hashes
                .get(alg)
                .is_some_and(|h| targets.contains(&h.to_ascii_lowercase()))
        })
    }

    // ---------- panels ----------

    fn top_bar(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let lang = self.lang;
        egui::Panel::top("toolbar").show(ui, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui.button(t(lang, Key::AddFiles)).clicked() {
                    self.pick_files();
                }
                if ui.button(t(lang, Key::AddFolder)).clicked() {
                    self.pick_folder();
                }
                if ui.button(t(lang, Key::Clear)).clicked() {
                    self.clear_all();
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let theme_label = if self.dark {
                        t(lang, Key::LightTheme)
                    } else {
                        t(lang, Key::DarkTheme)
                    };
                    if ui.button(theme_label).clicked() {
                        self.dark = !self.dark;
                        ctx.set_theme(if self.dark { Theme::Dark } else { Theme::Light });
                    }
                    if self.cjk_available && ui.button(t(lang, Key::LangSwitch)).clicked() {
                        self.lang = match self.lang {
                            Lang::Zh => Lang::En,
                            Lang::En => Lang::Zh,
                        };
                    }
                });
            });
            ui.add_space(4.0);
        });
    }

    fn bottom_bar(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let lang = self.lang;
        egui::Panel::bottom("bottom").show(ui, |ui| {
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut self.settings.show_size, t(lang, Key::SettingSize));
                ui.checkbox(&mut self.settings.show_version, t(lang, Key::SettingVersion));
                ui.checkbox(&mut self.settings.show_modified, t(lang, Key::SettingModified));
                ui.checkbox(&mut self.settings.show_elapsed, t(lang, Key::SettingElapsed));
                ui.checkbox(&mut self.settings.uppercase, t(lang, Key::SettingUppercase));
            });
            ui.add_space(2.0);
            ui.horizontal_wrapped(|ui| {
                for (i, alg) in Algorithm::ALL.iter().enumerate() {
                    ui.checkbox(&mut self.settings.algs[i], alg.label());
                }
            });
            ui.add_space(4.0);
            ui.separator();
            ui.add_space(2.0);
            let checked = self.checked_algs();
            let needs_work = self.needs_work_count();
            let computing = self.computing_count();
            ui.horizontal(|ui| {
                let start = ui.add_enabled(
                    !checked.is_empty() && needs_work > 0,
                    Button::new(t(lang, Key::StartCompute)),
                );
                if start.clicked() {
                    self.start_pending();
                }
                if computing > 0 && ui.button(t(lang, Key::CancelAll)).clicked() {
                    self.cancel_all();
                }
                if ui.button(t(lang, Key::CopyAll)).clicked() {
                    self.copy_all(ctx);
                }
                if ui.button(t(lang, Key::ExportReport)).clicked() {
                    self.export_report();
                }
                if ui.button(t(lang, Key::Clear)).clicked() {
                    self.clear_all();
                }
                if ui.button(t(lang, Key::Compare)).clicked() {
                    self.compare_open = !self.compare_open;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if checked.is_empty() {
                        ui.add(Label::new(
                            RichText::new(t(lang, Key::NoAlgs))
                                .color(COL_AMBER)
                                .size(12.0),
                        ));
                    } else if computing > 0 {
                        let text = t(lang, Key::ComputingHint)
                            .replace("{n}", &computing.to_string());
                        ui.add(Label::new(
                            RichText::new(text).color(COL_BLUE).size(12.0),
                        ));
                    } else if needs_work > 0 {
                        let text = t(lang, Key::PendingHint)
                            .replace("{n}", &needs_work.to_string());
                        ui.add(Label::new(RichText::new(text).weak().size(12.0)));
                    } else if !self.entries.is_empty() {
                        ui.add(Label::new(
                            RichText::new(t(lang, Key::AllDoneHint))
                                .color(COL_GREEN)
                                .size(12.0),
                        ));
                    }
                });
            });
            ui.add_space(6.0);
        });
    }

    fn compare_panel(&mut self, ui: &mut Ui) {
        if !self.compare_open {
            return;
        }
        let lang = self.lang;
        egui::Panel::bottom("compare").show(ui, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.add(Label::new(
                    RichText::new(t(lang, Key::CompareTitle))
                        .strong()
                        .size(14.0),
                ));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button(t(lang, Key::Close)).clicked() {
                        self.compare_open = false;
                    }
                    if ui.button(t(lang, Key::ClearInput)).clicked() {
                        self.compare_input.clear();
                    }
                });
            });
            ui.add_space(4.0);
            ui.add(
                TextEdit::multiline(&mut self.compare_input)
                    .hint_text(t(lang, Key::CompareHint))
                    .desired_rows(3)
                    .desired_width(f32::INFINITY)
                    .code_editor(),
            );
            ui.add_space(4.0);
            let targets = self.compare_targets();
            if targets.is_empty() {
                ui.add(Label::new(
                    RichText::new(t(lang, Key::CompareNoTargets))
                        .weak()
                        .size(12.0),
                ));
            } else {
                let checked = self.checked_algs();
                let mut matched = 0usize;
                let mut unmatched = 0usize;
                for e in &self.entries {
                    if !checked.iter().any(|a| e.hashes.contains_key(a)) {
                        continue;
                    }
                    if Self::entry_matches(e, &checked, &targets) {
                        matched += 1;
                    } else {
                        unmatched += 1;
                    }
                }
                let text = t(lang, Key::CompareSummary)
                    .replace("{m}", &matched.to_string())
                    .replace("{u}", &unmatched.to_string());
                ui.add(Label::new(RichText::new(text).size(12.5)));
            }
            ui.add_space(6.0);
        });
    }

    fn central(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        hover_count: usize,
        pointer_pos: Option<Pos2>,
    ) {
        let lang = self.lang;
        egui::CentralPanel::default().show(ui, |ui| {
            self.card_rects.clear();
            let checked = self.checked_algs();
            let targets = self.compare_targets();
            let entries_len = self.entries.len();
            let mut actions: Vec<Action> = Vec::new();
            ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    self.drop_area = ui.clip_rect();
                    if entries_len == 0 {
                        ui.add_space((ui.available_height() * 0.27).max(40.0));
                        ui.vertical_centered(|ui| {
                            ui.add(Label::new(
                                RichText::new(t(lang, Key::EmptyHint)).size(15.0).weak(),
                            ));
                            ui.add_space(8.0);
                            ui.add(Label::new(
                                RichText::new(t(lang, Key::EmptyHintSub))
                                    .size(12.5)
                                    .weak(),
                            ));
                        });
                    } else {
                        for idx in 0..entries_len {
                            let rect = self.card(ui, idx, &checked, &targets, &mut actions);
                            self.card_rects.push((idx, rect));
                            ui.add_space(CARD_GAP);
                        }
                    }
                    if hover_count > 0 {
                        let clip = ui.clip_rect();
                        let content = ui.max_rect();
                        let pointer = pointer_pos.unwrap_or(clip.center());
                        let insert = if clip.contains(pointer) {
                            insertion_index(&self.card_rects, entries_len, pointer)
                        } else {
                            entries_len
                        };
                        let painter = ui.painter();
                        painter.rect_filled(
                            clip,
                            CornerRadius::ZERO,
                            Color32::from_rgba_unmultiplied(0, 0, 0, 110),
                        );
                        if entries_len > 0 {
                            let y = drop_indicator_y(&self.card_rects, entries_len, insert, &content);
                            let line = Rect::from_min_max(
                                Pos2::new(content.left() + 6.0, y - 1.5),
                                Pos2::new(content.right() - 6.0, y + 1.5),
                            );
                            painter.rect_filled(line, CornerRadius::same(1), COL_BLUE);
                        }
                        let text = t(lang, Key::DropHint)
                            .replace("{n}", &hover_count.to_string());
                        painter.text(
                            clip.center(),
                            Align2::CENTER_CENTER,
                            text,
                            FontId::proportional(16.0),
                            COL_WHITE,
                        );
                    }
                });
            self.apply_actions(ctx, actions);
        });
    }

    fn apply_actions(&mut self, ctx: &egui::Context, actions: Vec<Action>) {
        for action in actions {
            match action {
                Action::Copy { text, toast } => {
                    ctx.copy_text(text);
                    self.toast(toast);
                }
                Action::Cancel(id) => {
                    if let Some(i) = self.entry_index(id) {
                        self.cancel_entry(i);
                    }
                }
                Action::Remove(id) => {
                    if let Some(i) = self.entry_index(id) {
                        self.remove_entry(i);
                    }
                }
            }
        }
    }

    fn show_toast(&mut self, ctx: &egui::Context) {
        let Some(toast) = self.toast.as_ref() else {
            return;
        };
        let lifetime = Duration::from_millis(1800);
        let age = toast.at.elapsed();
        if age >= lifetime {
            self.toast = None;
            return;
        }
        egui::Area::new(egui::Id::unique("lhash_toast"))
            .order(egui::Order::Foreground)
            .anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, -16.0))
            .interactable(false)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(24, 26, 31, 235))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::symmetric(14, 8))
                    .show(ui, |ui| {
                        ui.add(Label::new(
                            RichText::new(&toast.text).color(COL_WHITE).size(13.0),
                        ));
                    });
            });
        ctx.request_repaint_after(lifetime - age);
    }

    fn card(
        &self,
        ui: &mut Ui,
        idx: usize,
        checked: &[Algorithm],
        targets: &[String],
        actions: &mut Vec<Action>,
    ) -> Rect {
        let e = &self.entries[idx];
        let lang = self.lang;
        let dark = ui.visuals().dark_mode;
        let error = matches!(e.status, Status::Failed(_));
        let has_any_hash = checked.iter().any(|a| e.hashes.contains_key(a));
        let match_state = if targets.is_empty() || !has_any_hash {
            None
        } else {
            Some(Self::entry_matches(e, checked, targets))
        };

        let fill = if dark {
            Color32::from_rgb(38, 41, 48)
        } else {
            Color32::from_rgb(255, 255, 255)
        };
        let default_stroke = if dark {
            Color32::from_rgba_unmultiplied(255, 255, 255, 22)
        } else {
            Color32::from_rgba_unmultiplied(0, 0, 0, 28)
        };
        let stroke_color = if error {
            COL_RED
        } else if match_state == Some(true) {
            COL_GREEN
        } else {
            default_stroke
        };

        let frame = Frame::new()
            .fill(fill)
            .stroke(Stroke::new(1.0, stroke_color))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::same(12));

        let resp = frame.show(ui, |ui| {
            ui.set_width(ui.available_width());

            // Title row: name + badges on the left, actions on the right.
            ui.horizontal(|ui| {
                let name_w = (ui.available_width() - 270.0).max(60.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(name_w, 22.0),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.add(Label::new(RichText::new(&e.name).strong()).truncate())
                    },
                )
                .inner
                .on_hover_text(e.path.to_string_lossy().to_string());
                let (status_text, status_color) = match &e.status {
                    Status::Pending => (t(lang, Key::StatusPending), COL_PENDING),
                    Status::Computing => (t(lang, Key::StatusComputing), COL_BLUE),
                    Status::Done => (t(lang, Key::StatusDone), COL_GREEN),
                    Status::Failed(_) => (t(lang, Key::StatusFailed), COL_RED),
                    Status::Cancelled => (t(lang, Key::StatusCancelled), COL_AMBER),
                };
                badge(ui, status_text, status_color);
                match match_state {
                    Some(true) => badge(ui, t(lang, Key::Match), COL_GREEN),
                    Some(false) => badge(ui, t(lang, Key::Mismatch), COL_RED),
                    None => {}
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button(t(lang, Key::Delete)).clicked() {
                        actions.push(Action::Remove(e.id));
                    }
                    if ui.button(t(lang, Key::CopyResult)).clicked() {
                        let one = self.export_entry(e);
                        let text = export::make_txt(std::slice::from_ref(&one), lang);
                        actions.push(Action::Copy {
                            text,
                            toast: format!("{} · {}", t(lang, Key::ToastCopied), e.name),
                        });
                    }
                });
            });

            // Meta rows: pill label + clickable value, same style as hash rows.
            let mut meta: Vec<(&'static str, Option<String>)> = Vec::new();
            if self.settings.show_size {
                meta.push((t(lang, Key::LabelSize), e.size.map(util::fmt_size)));
            }
            if self.settings.show_version {
                if let Some(version) = e.version.as_deref() {
                    meta.push((t(lang, Key::LabelVersion), Some(version.to_owned())));
                }
            }
            if self.settings.show_modified {
                meta.push((t(lang, Key::LabelModified), e.modified.map(util::fmt_time)));
            }
            if self.settings.show_elapsed {
                meta.push((t(lang, Key::LabelElapsed), e.elapsed.map(util::fmt_elapsed)));
            }
            if let Status::Failed(message) = &e.status {
                ui.add(Label::new(
                    RichText::new(message).color(COL_RED).size(12.0),
                ));
            }
            if !meta.is_empty() {
                ui.add_space(4.0);
                for (label, value) in meta {
                    ui.horizontal(|ui| {
                        pill(ui, label, COL_META);
                        if let Some(value) = value {
                            let resp = ui
                                .add(
                                    Label::new(
                                        RichText::new(value.clone()).monospace().size(13.0),
                                    )
                                    .sense(Sense::click())
                                    .wrap(),
                                )
                                .on_hover_text(t(lang, Key::CopyTooltip))
                                .on_hover_cursor(CursorIcon::Copy);
                            if resp.clicked() {
                                actions.push(Action::Copy {
                                    text: value,
                                    toast: format!(
                                        "{} · {}",
                                        t(lang, Key::ToastCopied),
                                        label
                                    ),
                                });
                            }
                        } else {
                            ui.add(Label::new(RichText::new("—").weak().size(12.5)));
                        }
                    });
                }
            }

            // Hash rows
            ui.add_space(4.0);
            for &alg in checked {
                ui.horizontal(|ui| {
                    pill(ui, alg.label(), alg_color(alg));
                    if let Some(hash) = e.hashes.get(&alg) {
                        let shown = if self.settings.uppercase {
                            hash.to_ascii_uppercase()
                        } else {
                            hash.clone()
                        };
                        let resp = ui
                            .add(
                                Label::new(RichText::new(shown.clone()).monospace().size(13.0))
                                    .sense(Sense::click())
                                    .wrap(),
                            )
                            .on_hover_text(t(lang, Key::CopyTooltip))
                            .on_hover_cursor(CursorIcon::Copy);
                        if resp.clicked() {
                            actions.push(Action::Copy {
                                text: shown,
                                toast: format!("{} · {}", t(lang, Key::ToastCopied), alg.label()),
                            });
                        }
                    } else if e.computing.contains(&alg) {
                        ui.add(Label::new(
                            RichText::new(format!("{}...", t(lang, Key::StatusComputing)))
                                .weak()
                                .size(12.5),
                        ));
                    } else {
                        ui.add(Label::new(
                            RichText::new(t(lang, Key::NotComputed))
                                .weak()
                                .size(12.5),
                        ));
                    }
                });
            }

            // Progress row
            if matches!(e.status, Status::Computing) {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let avail = ui.available_width();
                    let frac = match e.size {
                        Some(size) if size > 0 => {
                            (e.bytes_done as f32 / size as f32).clamp(0.0, 1.0)
                        }
                        _ => 0.0,
                    };
                    let bar_w = (avail - 200.0).max(100.0);
                    ui.add(
                        ProgressBar::new(frac)
                            .desired_width(bar_w)
                            .animate(true)
                            .show_percentage(),
                    );
                    if let Some(size) = e.size {
                        ui.add(Label::new(
                            RichText::new(format!(
                                "{} / {}",
                                util::fmt_size(e.bytes_done.min(size)),
                                util::fmt_size(size)
                            ))
                            .weak()
                            .size(11.5),
                        ));
                    }
                    if ui.button(t(lang, Key::Cancel)).clicked() {
                        actions.push(Action::Cancel(e.id));
                    }
                });
            }
        });
        resp.response.rect
    }

    fn drag_pointer_pos(&self, ctx: &egui::Context) -> Option<Pos2> {
        if let (Some((x, y)), Some(inner)) = (
            fileinfo::cursor_pos_screen(),
            ctx.input(|i| i.viewport().inner_rect),
        ) {
            let ppp = ctx.pixels_per_point();
            return Some(Pos2::new(x / ppp - inner.min.x, y / ppp - inner.min.y));
        }
        None
    }
}

impl eframe::App for JHashApp {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if !self.font_probe_done {
            self.font_probe_done = true;
            let font_id = FontId::proportional(14.0);
            let ok = ctx.fonts_mut(|fonts| fonts.has_glyphs(&font_id, "哈希"));
            self.cjk_available = ok;
            if !ok && self.lang == Lang::Zh {
                self.lang = Lang::En;
            }
            ctx.request_repaint();
        }
        self.process_events();

        let (hover_count, dropped, egui_pointer) = ctx.input(|i| {
            let dropped: Vec<PathBuf> = i
                .raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect();
            (
                i.raw.hovered_files.len(),
                dropped,
                i.pointer.hover_pos(),
            )
        });
        let pointer_pos = if hover_count > 0 || !dropped.is_empty() {
            self.drag_pointer_pos(&ctx).or(egui_pointer)
        } else {
            None
        };

        self.top_bar(ui, &ctx);
        self.bottom_bar(ui, &ctx);
        self.compare_panel(ui);
        self.central(ui, &ctx, hover_count, pointer_pos);

        if !dropped.is_empty() {
            let area = self.drop_area;
            let insert = match pointer_pos {
                Some(pos) if area.is_positive() && area.contains(pos) => {
                    insertion_index(&self.card_rects, self.entries.len(), pos)
                }
                _ => self.entries.len(),
            };
            self.add_paths(dropped, Some(insert));
        }

        if hover_count > 0 {
            ctx.request_repaint();
        }
        self.show_toast(&ctx);
    }
}

fn badge(ui: &mut Ui, text: &str, bg: Color32) {
    Frame::new()
        .fill(bg)
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.add(Label::new(RichText::new(text).color(COL_WHITE).size(11.0)));
        });
}

fn pill(ui: &mut Ui, text: &str, bg: Color32) {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), FontId::monospace(11.0), COL_WHITE);
    let width = (galley.size().x + 14.0).max(58.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 18.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(4), bg);
    let pos = rect.center() - galley.size() / 2.0;
    ui.painter().galley(pos, galley, COL_WHITE);
}

fn expand_paths(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for path in paths {
        if path.is_dir() {
            let mut sub: Vec<PathBuf> = walkdir::WalkDir::new(&path)
                .follow_links(false)
                .into_iter()
                .filter_map(|e| e.ok())
                .filter(|e| e.file_type().is_file())
                .map(|e| e.into_path())
                .collect();
            sub.sort();
            files.extend(sub);
        } else {
            files.push(path);
        }
    }
    files
}

fn insertion_index(card_rects: &[(usize, Rect)], entries_len: usize, pointer: Pos2) -> usize {
    for (idx, rect) in card_rects {
        if pointer.y < rect.center().y {
            return *idx;
        }
    }
    entries_len
}

fn drop_indicator_y(
    card_rects: &[(usize, Rect)],
    entries_len: usize,
    insert: usize,
    content: &Rect,
) -> f32 {
    if let Some((_, rect)) = card_rects.iter().find(|(idx, _)| *idx == insert) {
        rect.top() - 5.0
    } else if let Some((_, rect)) = card_rects.iter().find(|(idx, _)| *idx + 1 == entries_len) {
        rect.bottom() + 4.0
    } else if let Some((_, rect)) = card_rects.last() {
        rect.bottom() + 4.0
    } else {
        content.top() + 8.0
    }
}
