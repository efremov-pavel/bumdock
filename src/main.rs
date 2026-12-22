//! Док для Windows: панель с иконками, увеличение под курсором, перетаскивание
//! иконок, разделители, своя иконка, корзина, окно настроек.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod element_dialog;
mod i18n;
mod icon;
mod menu;
mod monitors;
mod render;
mod settings;
mod sysui;

use config::{config_path, Config, UiTheme, SEPARATOR, TRASH, TRASH_EMPTY, TRASH_FULL};
use i18n::t;
use render::{horizontal, icon_rects, metrics, render_frame};

use std::collections::HashMap;
use std::ffi::c_void;
use std::path::Path;

use windows::core::{w, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC,
    GetMonitorInfoW, MonitorFromWindow, ReleaseDC, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBRUSH, HGDIOBJ,
    MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::Shell::{
    SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW,
    DragAcceptFiles, DragFinish, DragQueryFileW, DragQueryPoint, HDROP, ShellExecuteW,
    SHEmptyRecycleBinW,
};
use windows::Win32::UI::WindowsAndMessaging::*;

const TIMER_BIN: usize = 2;
const TIMER_DROP: usize = 3;
const TIMER_RUN: usize = 5;
const TIMER_TRIM: usize = 6;
/// Повторная перекладка окна после смены дисплеев/выхода из сна.
const TIMER_RELAYOUT: usize = 7;
/// Событие оболочки пришло — просим пересканировать окна.
const WM_APP_RESYNC: u32 = 0x8000 + 10;

thread_local! {
    static DOCK_HWND: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
}
const TIMER_LAYER: usize = 4;

pub(crate) const WM_APP_SETTING: u32 = WM_APP + 100;
const CMD_SETTINGS: u32 = 1200;
const CMD_ADD_SEPARATOR: u32 = 1201;
const CMD_ADD_TRASH: u32 = 1202;
const CMD_REMOVE_LAST: u32 = 1300;
const CMD_QUIT: u32 = 1301;
const CMD_ITEM_OPEN: u32 = 1400;
const CMD_ITEM_ICON: u32 = 1401;
const CMD_ITEM_REMOVE: u32 = 1402;
const CMD_PIN_ITEM: u32 = 1409;
const CMD_TRASH_EMPTY: u32 = 1403;
const CMD_TRASH_ICON_EMPTY: u32 = 1404;
const CMD_TRASH_ICON_FULL: u32 = 1405;
const CMD_TOGGLE_LOCK: u32 = 1406;
const CMD_ADD_APP: u32 = 1407;
const CMD_EDIT_ELEMENT: u32 = 1408;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    App,
    Separator,
    Trash,
}

pub struct Slot {
    pub id: String,
    pub kind: Kind,
    pub pix: Option<tiny_skia::Pixmap>,
    /// Для корзины — иконка непустого состояния.
    pub pix_full: Option<tiny_skia::Pixmap>,
}

#[derive(Clone, Copy)]
pub struct Drag {
    pub from: usize,
    pub start_x: f32,
    pub start_y: f32,
    pub cur_x: f32,
    pub cur_y: f32,
    pub moved: bool,
    /// Иконку вытащили за пределы панели — при отпускании удалим.
    pub removing: bool,
}

pub struct App {
    pub config: Config,
    pub slots: Vec<Slot>,
    pub scales: Vec<f32>,
    /// Скорости масштаба для пружины (пружина с состоянием скорости).
    pub vel: Vec<f32>,
    pub pointer: Option<f32>,
    pub hwnd: HWND,
    pub frame_w: i32,
    pub frame_h: i32,
    pub dirty: bool,
    pub config_dirty: bool,
    /// Когда последний раз писали config.json (страховка от несохранённых правок).
    pub saved_at: Option<std::time::Instant>,
    pub dragging: Option<Drag>,
    pub bin_full: bool,
    /// Пути запущенных приложений (нижний регистр) — точки под иконками.
    pub running: std::collections::HashSet<String>,
    /// Открытые приложения, добавленные справа автоматически (пути exe).
    pub extras: Vec<String>,
    /// Последний активированный элемент — для переключения «активировать/свернуть».
    pub last_focus: Option<(usize, std::time::Instant)>,
    /// Кэш «pid → путь exe», чтобы не открывать процессы на каждом скане.
    pub pid_paths: HashMap<u32, String>,
    /// Заголовки видимых окон (нижний регистр): для UWP-приложений и папок.
    pub window_titles: Vec<String>,
    /// Имена процессов (exe, нижний регистр) — для UWP-приложений вроде Калькулятора.
    pub process_names: std::collections::HashSet<String>,
    /// Кэш «элемент → отображаемое имя» из оболочки.
    pub display_names: HashMap<String, String>,
    /// Кэш «ярлык → цель» для .lnk (для сопоставления с запущенными).
    pub link_targets: HashMap<String, String>,
    /// Когда последний раз сканировали окна.
    pub scanned_at: Option<std::time::Instant>,
    /// Когда док последний раз простаивал (для EmptyWorkingSet).
    pub idle_since: Option<std::time::Instant>,
    /// Смещения иконок при перестановке (анимация 140 мс, как в эталонном доке).
    pub reorder: Vec<f32>,
    pub reorder_at: Option<std::time::Instant>,
    /// Длительность анимации перестановки, мс.
    pub reorder_ms: u64,
    /// Сдвиг содержимого вдоль дока (иконка под курсором держится на месте).
    pub shift: f32,
    /// Куда встанет файл при перетаскивании из проводника.
    pub drop_at: Option<usize>,
    /// Предпросмотр вставки перетаскиваемого файла: (индекс, сколько вставлено).
    pub drop_preview: Option<(usize, usize)>,
    pub drop_paths: Vec<String>,
    /// Отложенная вставка: (индекс, пути).
    pub pending_drop: Option<(usize, Vec<String>)>,
    /// Панель временно поднята над окнами (слой «ниже всех»).
    pub revealed: bool,
    /// Сколько тиков курсор держится у кромки — для задержки появления.
    /// Момент, с которого курсор держится у кромки (мс).
    pub reveal_since: Option<u64>,
    /// Момент, когда курсор ушёл из области панели (мс).
    pub hide_since: Option<u64>,
    /// Счётчик для опроса кромки из быстрого таймера.
    pub poll_div: u32,
    /// Для контекстного меню иконки: на какой элемент кликнули.
    pub menu_item: usize,
    /// Индекс редактируемого элемента (если открыта форма редактирования).
    pub edit_index: Option<usize>,
    /// Клиентские координаты, где открыли контекстное меню.
    pub menu_at: (f32, f32),
    /// Момент прошлого тика анимации (для dt).
    pub last_tick: Option<std::time::Instant>,
}

impl App {
    fn new(config: Config) -> Self {
        let slots = build_slots(&config);
        let scales = vec![1.0; slots.len()];
        let scales_len = slots.len();
        Self {
            config,
            slots,
            scales,
            vel: vec![0.0; scales_len],
            pointer: None,
            hwnd: HWND::default(),
            frame_w: 0,
            frame_h: 0,
            dirty: true,
            config_dirty: false,
            saved_at: None,
            dragging: None,
            bin_full: false,
            running: std::collections::HashSet::new(),
            extras: Vec::new(),
            last_focus: None,
            pid_paths: HashMap::new(),
            window_titles: Vec::new(),
            process_names: std::collections::HashSet::new(),
            display_names: HashMap::new(),
            link_targets: HashMap::new(),
            scanned_at: None,
            idle_since: None,
            reorder: Vec::new(),
            reorder_at: None,
            reorder_ms: 250,
            shift: 0.0,
            drop_at: None,
            drop_preview: None,
            drop_paths: Vec::new(),
            pending_drop: None,
            revealed: false,
            reveal_since: None,
            hide_since: None,
            poll_div: 0,
            menu_item: 0,
            edit_index: None,
            menu_at: (0.0, 0.0),
            last_tick: None,
        }
    }


    fn metrics(&self) -> render::Metrics {
        metrics(&self.config, &self.slots, &self.scales)
    }

    fn rects(&self) -> Vec<render::Rect> {
        icon_rects(&self.config, &self.slots, &self.scales, self.shift)
    }

    /// Масштаб иконки зависит от расстояния курсора до её центра вдоль дока.
    fn target_scales(&self) -> Vec<f32> {
        let n = self.slots.len();
        let mut out = vec![1.0f32; n];
        let Some(p) = self.pointer else { return out };

        let base = self.config.icon_size as f32;
        let reach = (base * self.config.spread).max(1.0);
        let rest = icon_rects(&self.config, &self.slots, &vec![1.0; n], 0.0);
        for (i, slot) in self.slots.iter().enumerate() {
            if slot.kind == Kind::Separator {
                continue;
            }
            let center = if horizontal(self.config.edge) {
                rest[i].x + rest[i].w / 2.0
            } else {
                rest[i].y + rest[i].h / 2.0
            };
            let d = (p - center).abs();
            if d >= reach {
                continue;
            }
            let t = 1.0 - d / reach;
            let bump = (t * std::f32::consts::FRAC_PI_2).sin().powi(2);
            out[i] = 1.0 + (self.config.magnify - 1.0) * bump;
        }
        out
    }

    fn animate(&mut self) -> bool {
        if let Some(started) = self.reorder_at {
            if started.elapsed().as_secs_f32() >= self.reorder_ms as f32 / 1000.0 {
                self.reorder_at = None;
                self.reorder.clear();
            }
        }
        let targets = self.target_scales();
        // критически задемпфированная пружина с состоянием скорости (Spring в эталоне)
        let omega = 14.0 + (self.config.react.min(100) as f32 / 100.0) * 46.0;
        let dt = match self.last_tick {
            Some(prev) => prev.elapsed().as_secs_f32().clamp(0.0001, 0.05),
            None => 0.016,
        };
        self.last_tick = Some(std::time::Instant::now());
        let decay = (-omega * dt).exp();
        let mut changed = false;
        for (i, tgt) in targets.iter().enumerate() {
            let cur = match self.scales.get_mut(i) {
                Some(v) => v,
                None => continue,
            };
            let distance = *cur - *tgt;
            let velocity = self.vel.get(i).copied().unwrap_or(0.0);
            if distance.abs() < 0.001 && velocity.abs() < 0.01 {
                if (*cur - *tgt).abs() > f32::EPSILON {
                    *cur = *tgt;
                    changed = true;
                }
                if let Some(v) = self.vel.get_mut(i) {
                    *v = 0.0;
                }
                continue;
            }
            // точное решение: c = v + ω·d; следующий шаг через exp(−ω·dt)
            let c = velocity + omega * distance;
            let next = (distance + c * dt) * decay;
            if let Some(v) = self.vel.get_mut(i) {
                *v = (c - omega * (distance + c * dt)) * decay;
            }
            *cur = *tgt + next;
            changed = true;
        }

        // Содержимое сдвигаем внутри окна, чтобы иконка под курсором оставалась
        // на месте. Окно при этом не двигается — панель не дрожит.
        let n = self.slots.len();
        let target_shift = match self.pointer {
            Some(p) if n > 0 => {
                let rects = icon_rects(&self.config, &self.slots, &self.scales, 0.0);
                let horiz = horizontal(self.config.edge);
                let hovered = rects
                    .iter()
                    .position(|r| p >= if horiz { r.x } else { r.y } && p <= if horiz { r.right() } else { r.bottom() })
                    .or_else(|| {
                        rects.iter().enumerate().min_by(|(_, a), (_, b)| {
                            let ca = if horiz { a.x + a.w / 2.0 } else { a.y + a.h / 2.0 };
                            let cb = if horiz { b.x + b.w / 2.0 } else { b.y + b.h / 2.0 };
                            (ca - p).abs().partial_cmp(&(cb - p).abs()).unwrap_or(std::cmp::Ordering::Equal)
                        }).map(|(i, _)| i)
                    });
                match hovered {
                    Some(i) => {
                        let c = if horiz {
                            rects[i].x + rects[i].w / 2.0
                        } else {
                            rects[i].y + rects[i].h / 2.0
                        };
                        let total: f32 = rects
                            .iter()
                            .map(|r| if horiz { r.w } else { r.h } + self.metrics().spacing)
                            .sum::<f32>()
                            - self.metrics().spacing;
                        let along = self.metrics().win_w.max(1) as f32;
                        let pad = self.metrics().pad;
                        let max_shift = (along - pad * 2.0 - total).max(0.0);
                        let wanted = (p - c).clamp(-max_shift - pad, max_shift + pad);
                        wanted
                    }
                    None => self.shift * 0.9,
                }
            }
            _ => 0.0,
        };
        let d = target_shift - self.shift;
        if d.abs() > 0.05 {
            self.shift += d * 0.3;
            changed = true;
        } else if d != 0.0 {
            self.shift = target_shift;
            changed = true;
        }

        changed
    }

    fn ensure_icons(&mut self) {
        // отображаемые имена нужны для сопоставления UWP-окон с элементом
        for slot in &self.slots {
            if slot.kind != Kind::App {
                continue;
            }
            let key = slot.id.to_lowercase();
            if !self.display_names.contains_key(&key) {
                let name = unsafe { shell_display_name(&slot.id) };
                self.display_names.insert(key.clone(), name);
            }
            if key.ends_with(".lnk") && !self.link_targets.contains_key(&key) {
                if let Some(target) = unsafe { resolve_shortcut(&slot.id) } {
                    self.link_targets.insert(key, target.to_lowercase());
                }
            }
        }
        for slot in &mut self.slots {
            if slot.pix.is_none() && slot.kind != Kind::Separator {
                slot.pix = load_slot_icon(&self.config, slot);
            }
            if slot.kind == Kind::Trash && slot.pix_full.is_none() {
                slot.pix_full = load_icon_variant(&self.config, slot, TRASH_FULL);
            }
        }
    }

    /// Перезагружает иконки после смены своей иконки.
    fn reload_icons(&mut self) {
        for slot in &mut self.slots {
            slot.pix = None;
            slot.pix_full = None;
        }
        self.ensure_icons();
        self.dirty = true;
    }


    /// Смещения соседей при перестановке: ease-out за 140 мс.
    fn reorder_eased(&self) -> Vec<f32> {
        let Some(started) = self.reorder_at else {
            return vec![0.0; self.slots.len()];
        };
        let elapsed = started.elapsed().as_secs_f32();
        let duration = self.reorder_ms as f32 / 1000.0;
        if elapsed >= duration || self.reorder.len() != self.slots.len() {
            return vec![0.0; self.slots.len()];
        }
        let remaining = 1.0 - elapsed / duration;
        let ease = remaining * remaining;
        self.reorder.iter().map(|o| o * ease).collect()
    }

    /// Флаги «приложение открыто» для каждого слота (для точек).
    fn running_flags(&self) -> Vec<bool> {
        self.slots
            .iter()
            .map(|s| {
                if s.kind != Kind::App {
                    return false;
                }
                let id = s.id.to_lowercase();
                if self.running.contains(&id) {
                    return true;
                }
                // ярлык .lnk: сверяем цель, а не сам файл ярлыка
                let mut target = id.as_str();
                if let Some(t) = self.link_targets.get(&id) {
                    if self.running.contains(t) {
                        return true;
                    }
                    target = t.as_str();
                }
                // UWP и папки: своего процесса в списке нет — сверяем заголовки окон
                let path = std::path::Path::new(target);
                if path.is_dir() {
                    if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                        let name = name.to_lowercase();
                        return self.window_titles.iter().any(|t| t.contains(&name));
                    }
                    return false;
                }
                // системные приложения: calc.exe запускается как win32calc.exe и т.п.
                if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                    let stem = stem.to_lowercase();
                    // explorer.exe — это оболочка Windows, она запущена всегда;
                    // индикатор должен появляться только при наличии окна проводника
                    if stem == "explorer" {
                        return self.running.contains(&stem_running_path(&id));
                    }
                    if system_app_running(&stem, &self.process_names) {
                        return true;
                    }
                    // launcher-пары: soffice.exe запускает soffice.bin и т.п.
                    // сравниваем имена без расширения
                    if self.running.iter().any(|r| {
                        std::path::Path::new(r)
                            .file_stem()
                            .and_then(|s| s.to_str())
                            .map(|s| s.eq_ignore_ascii_case(&stem))
                            .unwrap_or(false)
                    }) {
                        return true;
                    }
                    if self.process_names.iter().any(|p| {
                        let p = p.trim_end_matches(".exe");
                        p == stem || p.starts_with(&format!("{stem}."))
                    }) {
                        return true;
                    }
                }
                if let Some(name) = self.display_names.get(&id) {
                    if !name.is_empty() {
                        return self.window_titles.iter().any(|t| t.contains(name));
                    }
                }
                false
            })
            .collect()
    }

    fn paint(&mut self) {
        let drag = self
            .dragging
            .filter(|d| d.moved && !self.config.locked)
            .map(|d| (d.from, d.cur_x, d.cur_y));
        let Some((bgra, w, h)) = render_frame(
            &self.config,
            &self.slots,
            &self.scales,
            self.shift,
            drag,
            self.drop_at,
            self.bin_full,
            &self.running_flags(),
            &self.reorder_eased(),
        ) else {
            return;
        };
        // панель растёт от центра: центр «спокойной» раскладки остаётся на месте
        let calm = vec![1.0f32; self.slots.len()];
        let cm = metrics(&self.config, &self.slots, &calm);
        let wa = monitors::work_of(self.config.monitor);
        let (cx, cy) = unsafe { position_for(self, &wa, cm.win_w, cm.win_h) };
        let w_i = w as i32;
        let h_i = h as i32;
        let dst = match self.config.edge {
            config::Edge::Bottom => POINT {
                x: cx + cm.win_w / 2 - w_i / 2,
                y: cy + cm.win_h - h_i,
            },
            config::Edge::Top => POINT {
                x: cx + cm.win_w / 2 - w_i / 2,
                y: cy,
            },
            config::Edge::Left => POINT {
                x: cx,
                y: cy + cm.win_h / 2 - h_i / 2,
            },
            config::Edge::Right => POINT {
                x: cx + cm.win_w - w_i,
                y: cy + cm.win_h / 2 - h_i / 2,
            },
        };
        unsafe { blit(self.hwnd, &bgra, w, h, dst) };
        self.frame_w = w as i32;
        self.frame_h = h as i32;
        self.dirty = false;
    }
}

fn slots_signature(config: &Config) -> Vec<(String, Kind)> {
    config
        .items
        .iter()
        .map(|id| {
            let kind = if id == SEPARATOR {
                Kind::Separator
            } else if id == TRASH {
                Kind::Trash
            } else {
                Kind::App
            };
            (id.clone(), kind)
        })
        .collect()
}

fn custom_icon(config: &Config, id: &str) -> Option<String> {
    let raw = config.custom_icons.get(id).cloned().filter(|s| !s.is_empty())?;
    // относительный путь считается от папки данных дока
    let p = std::path::Path::new(&raw);
    if p.is_absolute() {
        Some(raw)
    } else {
        Some(config::data_dir().join(p).to_string_lossy().into_owned())
    }
}

/// Копирует выбранную картинку в папку дока и возвращает относительный путь.
fn stash_icon(path: &str) -> String {
    let src = std::path::Path::new(path);
    if !src.is_file() {
        return path.to_string();
    }
    let dir = config::data_dir().join("icons");
    if std::fs::create_dir_all(&dir).is_err() {
        return path.to_string();
    }
    let name = src.file_name().and_then(|n| n.to_str()).unwrap_or("icon.png");
    let dest = dir.join(name);
    if dest != src {
        let _ = std::fs::copy(src, &dest);
    }
    format!("icons/{name}")
}

/// Размер, в котором реально рисуются иконки: базовый размер × увеличение.
fn icon_px(config: &Config) -> u32 {
    let need = (config.icon_size as f32 * config.magnify.max(1.0)).ceil() as u32;
    ((need.clamp(48, 256) + 7) / 8 * 8).min(256)
}

fn load_icon_variant(config: &Config, slot: &Slot, key: &str) -> Option<tiny_skia::Pixmap> {
    if let Some(path) = custom_icon(config, key) {
        if let Some(p) = icon::load_file(&path, icon_px(config)) {
            return Some(p);
        }
    }
    if slot.kind == Kind::Trash {
        // своя иконка не задана — берём встроенную, а не системную
        return icon::load_builtin_trash(key == TRASH_FULL, icon_px(config));
    }
    // exe/dll/ico — иконка прямо из ресурсов (без shell/COM)
    let lower = slot.id.to_lowercase();
    if lower.ends_with(".exe") || lower.ends_with(".dll") || lower.ends_with(".ico") {
        if let Some(p) = icon::load_extracted(&slot.id, icon_px(config)) {
            return Some(p);
        }
    }
    icon::load(&slot.id, icon_px(config))
}

fn load_slot_icon(config: &Config, slot: &Slot) -> Option<tiny_skia::Pixmap> {
    if slot.kind == Kind::Separator {
        return None;
    }
    let key = if slot.kind == Kind::Trash {
        TRASH_EMPTY
    } else {
        slot.id.as_str()
    };
    load_icon_variant(config, slot, key)
}

/// Открытые приложения, которых нет среди настроенных элементов дока.
fn stem_running_path(id: &str) -> String {
    id.to_string()
}

fn extra_open_apps(app: &App, running: &std::collections::HashSet<String>) -> Vec<String> {
    let mut known: Vec<String> = Vec::new();
    for item in &app.config.items {
        if item == SEPARATOR || item == TRASH {
            continue;
        }
        let id = item.to_lowercase();
        if let Some(target) = app.link_targets.get(&id) {
            known.push(target.clone());
        }
        known.push(id);
    }
    let mut extras: Vec<String> = Vec::new();
    for path in running {
        let path_l = path.to_lowercase();
        let stem = Path::new(&path_l)
            .file_stem()
            .map(|s| s.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let mut shown = false;
        for k in &known {
            let kstem = Path::new(k)
                .file_stem()
                .map(|s| s.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            if *k == path_l || kstem == stem {
                shown = true;
                break;
            }
            let tokens = app_tokens(&kstem);
            if tokens.iter().any(|t| !stem.is_empty() && stem.contains(t)) {
                shown = true;
                break;
            }
        }
        if !shown {
            extras.push(path_l);
        }
    }
    extras.sort();
    extras.dedup();
    extras.truncate(24);
    extras
}

/// Пересобирает «хвост» панели: разделитель + иконки открытых приложений.
unsafe fn rebuild_open_apps(app: &mut App) {
    let n = app.config.items.len().min(app.slots.len());
    app.slots.truncate(n);
    app.scales.truncate(n);
    app.vel.truncate(n);
    // если иконка настроенного элемента не загрузилась — пробуем ещё раз
    for i in 0..n {
        if app.slots[i].kind != Kind::Separator && app.slots[i].pix.is_none() {
            app.slots[i].pix = load_slot_icon(&app.config, &app.slots[i]);
        }
    }
    if app.config.show_open_apps && !app.extras.is_empty() {
        app.slots.push(Slot {
            id: SEPARATOR.to_string(),
            kind: Kind::Separator,
            pix: None,
            pix_full: None,
        });
        app.scales.push(1.0);
        app.vel.push(0.0);
        for path in app.extras.clone() {
            let mut slot = Slot {
                id: path,
                kind: Kind::App,
                pix: None,
                pix_full: None,
            };
            slot.pix = load_slot_icon(&app.config, &slot);
            app.slots.push(slot);
            app.scales.push(1.0);
            app.vel.push(0.0);
        }
    }
    layout_window(app);
    app.dirty = true;
}
fn build_slots(config: &Config) -> Vec<Slot> {
    config
        .items
        .iter()
        .map(|id| {
            let kind = if id == SEPARATOR {
                Kind::Separator
            } else if id == TRASH {
                Kind::Trash
            } else {
                Kind::App
            };
            let mut slot = Slot {
                id: id.clone(),
                kind,
                pix: None,
                pix_full: None,
            };
            slot.pix = load_slot_icon(config, &slot);
            if kind == Kind::Trash {
                slot.pix_full = load_icon_variant(config, &slot, TRASH_FULL);
            }
            slot
        })
        .collect()

}

fn dir_has_files(dir: &std::path::Path, depth: u32) -> bool {
    if depth > 5 {
        return false;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return false;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if dir_has_files(&path, depth + 1) {
                return true;
            }
        } else {
            let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
            // реальное содержимое корзины — файлы $R*; $I* — только метаданные
            if name.len() >= 2 && name[0..2].eq_ignore_ascii_case("$R") {
                return true;
            }
        }
    }
    false
}

/// Есть ли файлы в корзине любого диска.
fn bin_has_items() -> bool {
    for d in b'A'..=b'Z' {
        let root = format!("{}:\\$Recycle.Bin", d as char);
        let path = std::path::PathBuf::from(root);
        if path.exists() && dir_has_files(&path, 0) {
            return true;
        }
    }
    false
}

fn empty_bin() {
    const SHERB_NOCONFIRMATION: u32 = 0x0000_0001;
    const SHERB_NOPROGRESSUI: u32 = 0x0000_0002;
    const SHERB_NOSOUND: u32 = 0x0000_0004;
    unsafe {
        let _ = SHEmptyRecycleBinW(None, PCWSTR::null(), SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND);
    }
}

/// Иконка под точкой в координатах клиента. У разделителя зона клика — вся
/// высота (ширина) панели, иначе по тонкой линии невозможно попасть.
fn icon_at(app: &App, x: f32, y: f32) -> Option<usize> {
    let rects = app.rects();
    let m = app.metrics();
    let bg = render::bg_rect(&app.config, &m);
    let horiz = horizontal(app.config.edge);
    for (i, (slot, r)) in app.slots.iter().zip(rects.iter()).enumerate() {
        if slot.kind == Kind::Separator {
            let inside = if horiz {
                x >= r.x - 4.0 && x <= r.right() + 4.0 && y >= bg.y && y <= bg.bottom()
            } else {
                y >= r.y - 4.0 && y <= r.bottom() + 4.0 && x >= bg.x && x <= bg.right()
            };
            if inside {
                return Some(i);
            }
        } else if x >= r.x && x <= r.right() && y >= r.y && y <= r.bottom() {
            return Some(i);
        }
    }
    None
}

/// Индекс, перед которым окажется новый элемент при броске в точку `pointer`.
fn insert_index(app: &App, pointer: f32) -> usize {
    let n = app.slots.len();
    if n == 0 {
        return 0;
    }
    let rest = icon_rects(&app.config, &app.slots, &vec![1.0; n], 0.0);
    let horiz = horizontal(app.config.edge);
    for (i, r) in rest.iter().enumerate() {
        let center = if horiz { r.x + r.w / 2.0 } else { r.y + r.h / 2.0 };
        if pointer < center {
            return i;
        }
    }
    n
}

fn target_under(app: &App, pointer: f32) -> Option<usize> {
    let n = app.slots.len();
    if n == 0 {
        return None;
    }
    let rest = icon_rects(&app.config, &app.slots, &vec![1.0; n], 0.0);
    let horiz = horizontal(app.config.edge);
    rest.iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| {
            let ca = if horiz { a.x + a.w / 2.0 } else { a.y + a.h / 2.0 };
            let cb = if horiz { b.x + b.w / 2.0 } else { b.y + b.h / 2.0 };
            (ca - pointer)
                .abs()
                .partial_cmp(&(cb - pointer).abs())
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|(i, _)| i)
}

fn move_item(app: &mut App, from: usize, to: usize) {
    let n = app.slots.len();
    if from == to || from >= n || to >= n {
        return;
    }
    let slot = app.slots.remove(from);
    app.slots.insert(to, slot);
    if from < app.config.items.len() && to <= app.config.items.len() {
        let item = app.config.items.remove(from);
        app.config.items.insert(to, item);
    }
    let scale = app.scales.remove(from);
    app.scales.insert(to, scale);
    app.config_dirty = true;
    app.dirty = true;
}

unsafe fn blit(hwnd: HWND, bgra: &[u8], w: u32, h: u32, dst: POINT) {
    let screen = GetDC(None);
    let mem = CreateCompatibleDC(Some(screen));

    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            biHeight: -(h as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };

    let mut bits: *mut c_void = std::ptr::null_mut();
    let Ok(dib) = CreateDIBSection(Some(screen), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        return;
    };

    if !bits.is_null() {
        std::ptr::copy_nonoverlapping(bgra.as_ptr(), bits as *mut u8, bgra.len());
    }
    let old = SelectObject(mem, HGDIOBJ(dib.0));

    let size = SIZE { cx: w as i32, cy: h as i32 };
    let src = POINT { x: 0, y: 0 };
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };

    if let Err(e) = UpdateLayeredWindow(
        hwnd,
        Some(screen),
        Some(&dst),
        Some(&size),
        Some(mem),
        Some(&src),
        COLORREF(0),
        Some(&blend),
        ULW_ALPHA,
    ) {
        eprintln!("bumdock: UpdateLayeredWindow: {e}");
    }

    SelectObject(mem, old);
    let _ = DeleteObject(HGDIOBJ(dib.0));
    let _ = DeleteDC(mem);
    ReleaseDC(None, screen);
}

/// Не даёт запустить второй док: два экземпляра перезаписывают config.json
/// и «сбрасывают» настройки друг друга.
unsafe fn already_running() -> bool {
    // второй экземпляр не нужен: два дока перезаписывают config.json
    matches!(
        FindWindowW(w!("BumDock"), PCWSTR::null()),
        Ok(h) if !h.is_invalid()
    )
}

unsafe fn position_for(app: &App, wa: &windows::Win32::Foundation::RECT, w: i32, h: i32) -> (i32, i32) {
    use config::{Align, Edge};
    let avail_w = wa.right - wa.left;
    let avail_h = wa.bottom - wa.top;
    let align = |avail: i32, win: i32| -> i32 {
        let base = match app.config.align {
            Align::Start => 0,
            Align::Center => (avail - win) / 2,
            Align::End => avail - win,
        };
        // смещение вдоль края: ±100 % раскидывают док от края до края
        let free = (avail - win).max(0) as f32;
        let shift = (app.config.align_shift as f32 / 100.0) * free / 2.0;
        (base + shift.round() as i32).clamp(0, free as i32)
    };
    let offset = app.config.offset;
    match app.config.edge {
        Edge::Bottom => (wa.left + align(avail_w, w), wa.bottom - h - offset),
        Edge::Top => (wa.left + align(avail_w, w), wa.top + offset),
        Edge::Left => (wa.left + offset, wa.top + align(avail_h, h)),
        Edge::Right => (wa.right - w - offset, wa.top + align(avail_h, h)),
    }
}

unsafe fn layout_window(app: &mut App) {
    // Окно двигается только при смене размера и выравнивания. Во время наведения
    // содержимое сдвигается внутри окна (app.shift), поэтому панель не дрожит.
    let m = app.metrics();
    let wa = monitors::work_of(app.config.monitor);
    let (x, y) = position_for(app, &wa, m.win_w, m.win_h);
    let _ = SetWindowPos(app.hwnd, None, x, y, m.win_w, m.win_h, SWP_NOZORDER | SWP_NOACTIVATE);
}


/// В слое «ниже всех окон» панель поднимается, когда курсор уходит к кромке
/// экрана под ней (иначе до неё не добраться — её закрывают окна).
/// Слой «на рабочем столе»: панель поднимается, когда курсор касается кромки
/// монитора, и держится, пока курсор в области панели (включая полосу до края
/// экрана). Появление — с задержкой, чтобы не срабатывало случайно.
/// Слой «на рабочем столе»: панель поднимается, когда курсор задерживается у
/// кромки монитора, и держится, пока курсор в области панели (включая полосу
/// до края экрана).
unsafe fn poll_layer(app: &mut App) {
    use config::{Edge, Layer};
    if app.config.layer != Layer::Bottom {
        if app.revealed {
            app.revealed = false;
            app.reveal_since = None;
            apply_layer(app);
        }
        return;
    }

    let m = app.metrics();
    let (x, y) = {
        let wa = monitors::work_of(app.config.monitor);
        position_for(app, &wa, m.win_w, m.win_h)
    };

    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let monitor = MonitorFromWindow(app.hwnd, MONITOR_DEFAULTTONEAREST);
    if !GetMonitorInfoW(monitor, &mut info).as_bool() {
        return;
    }
    let screen = info.rcMonitor;

    let mut pt = POINT::default();
    if GetCursorPos(&mut pt).is_err() {
        return;
    }
    let (cx, cy) = (pt.x as f32, pt.y as f32);

    let left = x as f32;
    let top = y as f32;
    let right = left + m.win_w as f32;
    let bottom = top + m.win_h as f32;
    let pad_along = 24.0;

    // тонкая полоса у самой кромки экрана — «позвать» панель
    let edge = 3.0;
    let trigger = match app.config.edge {
        Edge::Bottom => {
            cx >= left - pad_along && cx <= right + pad_along && cy >= screen.bottom as f32 - edge
        }
        Edge::Top => {
            cx >= left - pad_along && cx <= right + pad_along && cy <= screen.top as f32 + edge
        }
        Edge::Left => {
            cy >= top - pad_along && cy <= bottom + pad_along && cx <= screen.left as f32 + edge
        }
        Edge::Right => {
            cy >= top - pad_along && cy <= bottom + pad_along && cx >= screen.right as f32 - edge
        }
    };

    // всё пространство панели и полоса от неё до края экрана — «удерживают»
    let hold = match app.config.edge {
        Edge::Bottom => {
            cx >= left - pad_along
                && cx <= right + pad_along
                && cy >= top
                && cy <= screen.bottom as f32
        }
        Edge::Top => {
            cx >= left - pad_along
                && cx <= right + pad_along
                && cy <= bottom
                && cy >= screen.top as f32
        }
        Edge::Left => {
            cy >= top - pad_along
                && cy <= bottom + pad_along
                && cx <= right
                && cx >= screen.left as f32
        }
        Edge::Right => {
            cy >= top - pad_along
                && cy <= bottom + pad_along
                && cx >= left
                && cx <= screen.right as f32
        }
    };

    if !app.revealed {
        if trigger {
            let now = GetTickCount64();
            let since = *app.reveal_since.get_or_insert(now);
            // показ дока поверх окон: короткая задержка, чтобы не срабатывало
            // от случайного движения у кромки
            if now.saturating_sub(since) >= 100 {
                app.revealed = true;
                app.reveal_since = None;
                app.hide_since = None;
                let _ = SetWindowPos(
                    app.hwnd,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
                app.dirty = true;
            }
        } else {
            app.reveal_since = None;
        }
    } else if hold {
        app.hide_since = None;
    } else {
        // скрываем с задержкой ~200 мс, чтобы не мигало на границе
        let now = GetTickCount64();
        let since = *app.hide_since.get_or_insert(now);
        if now.saturating_sub(since) >= 200 {
            app.revealed = false;
            app.hide_since = None;
            app.reveal_since = None;
            apply_layer(app);
        }
    }
}

unsafe fn apply_layer(app: &App) {
    use config::Layer;
    let after = match app.config.layer {
        Layer::Top => HWND_TOPMOST,
        Layer::Normal => HWND_NOTOPMOST,
        Layer::Bottom => HWND_BOTTOM,
    };
    let _ = SetWindowPos(app.hwnd, Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
}

unsafe fn apply_setting(app: &mut App, kind: u32, value: i32) {
    use config::{Align, Edge, Layer, Theme};
    match kind {
        1 => match value {
            0 => app.config.edge = Edge::Bottom,
            1 => app.config.edge = Edge::Top,
            2 => app.config.edge = Edge::Left,
            _ => app.config.edge = Edge::Right,
        },
        2 => match value {
            0 => app.config.align = Align::Start,
            1 => app.config.align = Align::Center,
            _ => app.config.align = Align::End,
        },
        3 => app.config.offset = value.clamp(0, 200),
        23 => {
            app.config.align = Align::Center;
            app.config.align_shift = value.clamp(-100, 100);
        }
        26 => {
            app.config.show_open_apps = value == 1;
            if value == 1 {
                let running = app.running.clone();
                app.extras = extra_open_apps(app, &running);
            } else {
                app.extras.clear();
            }
            rebuild_open_apps(app);
        }
        24 => {
            app.config.indicator = match value {
                0 => config::Indicator::None,
                1 => config::Indicator::White,
                _ => config::Indicator::Black,
            }
        }
        25 => {
            app.config.launch = if value == 1 {
                config::LaunchMode::Multi
            } else {
                config::LaunchMode::Single
            }
        }
        4 => match value {
            0 => app.config.layer = Layer::Top,
            1 => app.config.layer = Layer::Normal,
            _ => app.config.layer = Layer::Bottom,
        },
        5 => match value {
            0 => app.config.theme = Theme::Dark,
            1 => app.config.theme = Theme::Light,
            _ => app.config.theme = Theme::Slate,
        },
        6 => {
            // слайдер присылает «прозрачность» в процентах: 0 — плотный, 100 — прозрачный
            let transparency = value.clamp(0, 100) as f32 / 100.0;
            app.config.opacity = ((1.0 - transparency) * 255.0).round() as u8;
        }
        7 => app.config.radius = value.clamp(0, 50) as u8,
        8 => {
            app.config.icon_size = value.clamp(24, 128) as u32;
            app.scales = vec![1.0; app.slots.len()];
    app.vel = vec![0.0; app.slots.len()];
            app.reload_icons();
        }
        9 => {
            app.config.magnify = (value as f32 / 100.0).clamp(1.0, 2.5);
            app.scales = vec![1.0; app.slots.len()];
    app.vel = vec![0.0; app.slots.len()];
            app.reload_icons();
        }
        10 => {
            app.config.spacing = (value as f32 / 100.0).clamp(0.0, 0.8);
            app.scales = vec![1.0; app.slots.len()];
    app.vel = vec![0.0; app.slots.len()];
        }
        11 => app.config.pad_x = value.clamp(0, 80) as u32,
        12 => app.config.pad_y = value.clamp(0, 40) as u32,
        13 => app.config.monitor = value.max(0) as u32,
        14 => app.config.react = value.clamp(0, 100) as u32,
        15 => app.config.sep_thick = value.clamp(1, 12) as u32,
        16 => app.config.sep_alpha = value.clamp(0, 100) as u8,
        17 => {
            let index = value.clamp(0, config::SEP_COLORS.len() as i32 - 1) as usize;
            app.config.sep_color = config::SEP_COLORS[index].0;
        }
        18 => app.config.sep_pad = value.clamp(-30, 30),
        20 => {
            app.config.ui_theme = match value {
                0 => UiTheme::Dark,
                1 => UiTheme::Light,
                _ => UiTheme::System,
            }
        }
        21 => {
            if let Some((_, lang)) = crate::i18n::languages().get(value.max(0) as usize) {
                app.config.lang = lang.clone();
            }
        }
        22 => {
            let _ = sysui::set_autostart(value == 0);
        }
        _ => return,
    }
    app.config_dirty = true;
    layout_window(app);
    apply_layer(app);
    app.dirty = true;
}

unsafe fn open_bin(app: &App) {
    let _ = app;
    let target = HSTRING::from("shell:RecycleBinFolder");
    ShellExecuteW(None, w!("open"), &target, PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
}

/// Открывает файл, папку, ярлык или URL так же, как проводник.
/// Вызов уходит в отдельный поток с COM STA (как в эталонном доке): иначе
/// ShellExecute для части ярлыков молча ничего не делает.
unsafe fn launch(path: &str) {
    let target = path.to_string();
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let file = HSTRING::from(target.as_str());
        // программа должна стартовать в своей папке, а не в папке дока
        let directory = std::path::Path::new(&target)
            .parent()
            .filter(|p| p.is_absolute() && p.is_dir())
            .map(|p| HSTRING::from(p.as_os_str()));
        // ярлыки отдаём проводнику — ровно как двойной клик: часть
        // приложений (VS Code) не стартует при прямом ShellExecute по .lnk
        let is_lnk = target.to_lowercase().ends_with(".lnk");
        let params = is_lnk.then(|| HSTRING::from(format!("\"{target}\"")));
        let program = if is_lnk {
            HSTRING::from("explorer.exe")
        } else {
            file.clone()
        };
        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOASYNC,
            lpFile: PCWSTR(program.as_ptr()),
            lpParameters: params
                .as_ref()
                .map_or(PCWSTR::null(), |p| PCWSTR(p.as_ptr())),
            lpDirectory: if is_lnk {
                PCWSTR::null()
            } else {
                directory
                    .as_ref()
                    .map_or(PCWSTR::null(), |d| PCWSTR(d.as_ptr()))
            },
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        let _ = ShellExecuteExW(&mut info);
    });
}

unsafe fn activate_item(app: &mut App, index: usize) {
    if let Some(slot) = app.slots.get(index) {
        match slot.kind {
            Kind::App => {
                // «одна сессия»: если приложение уже запущено, второй экземпляр не открываем
                if app.config.launch == config::LaunchMode::Single
                    && app
                        .running_flags()
                        .get(index)
                        .copied()
                        .unwrap_or(false)
                {
                    // приложение уже открыто — активируем его окно;
                    // если окна нет (фоновый процесс, другой рабочий стол) — запускаем
                    if !focus_item(app, index) {
                        if let Some(slot) = app.slots.get(index) {
                            launch(&slot.id);
                        }
                    }
                    return;
                }
                launch(&slot.id)
            }
            Kind::Trash => open_bin(app),
            Kind::Separator => {}
        }
    }
}

unsafe fn refresh_slots(app: &mut App) {
    let wanted = slots_signature(&app.config);
    let same = wanted.len() == app.slots.len()
        && wanted
            .iter()
            .zip(&app.slots)
            .all(|((id, kind), slot)| *id == slot.id && *kind == slot.kind);
    if same {
        return;
    }
    app.slots = build_slots(&app.config);
    app.scales = vec![1.0; app.slots.len()];
    app.vel = vec![0.0; app.slots.len()];
    // новые элементы: подтягиваем иконки, цели ярлыков и отображаемые имена,
    // иначе для добавленных на ходу ярлыков не будет индикатора запуска
    app.ensure_icons();
    rebuild_open_apps(app);
}

/// Перетащенный ярлык копируем в своё хранилище: проводник при перетаскивании
/// внутри диска перемещает файл, и ссылка на рабочий стол перестала бы работать.
fn stash_dropped(path: &str) -> String {
    let lower = path.to_lowercase();
    if lower.ends_with(".lnk") {
        // из ярлыка берём путь к самой программе: своих ярлыков док не хранит
        if let Some(target) = unsafe { resolve_shortcut(path) } {
            if std::path::Path::new(&target).exists() {
                return target;
            }
        }
        return path.to_string();
    }
    if !lower.ends_with(".url") {
        return path.to_string();
    }
    let src = std::path::Path::new(path);
    let Some(name) = src.file_name().and_then(|n| n.to_str()) else {
        return path.to_string();
    };
    let Some(dir) = config_path().parent().map(|p| p.join("items")) else {
        return path.to_string();
    };
    if std::fs::create_dir_all(&dir).is_err() {
        return path.to_string();
    }
    let mut dest = dir.join(name);
    let mut n = 2;
    while dest.exists() {
        // тот же самый ярлык уже лежит — используем его
        if std::fs::read(&dest).ok() == std::fs::read(src).ok() {
            return dest.to_string_lossy().into_owned();
        }
        let stem = src.file_stem().and_then(|s| s.to_str()).unwrap_or("item");
        let ext = src.extension().and_then(|s| s.to_str()).unwrap_or("lnk");
        dest = dir.join(format!("{stem} ({n}).{ext}"));
        n += 1;
    }
    match std::fs::copy(src, &dest) {
        Ok(_) => dest.to_string_lossy().into_owned(),
        Err(_) => path.to_string(),
    }
}

unsafe fn remove_item(app: &mut App, index: usize) {
    if index >= app.slots.len() {
        return;
    }
    let removed = app.config.items.get(index).cloned().unwrap_or_default();
    app.slots.remove(index);
    if index < app.config.items.len() {
        app.config.items.remove(index);
    }
    if index < app.scales.len() {
        app.scales.remove(index);
    if index < app.vel.len() {
        app.vel.remove(index);
    }
    }
    // своя иконка удалённого элемента больше не нужна
    if removed == TRASH {
        app.config.custom_icons.remove(TRASH_EMPTY);
        app.config.custom_icons.remove(TRASH_FULL);
    } else if !removed.is_empty() {
        app.config.custom_icons.remove(&removed);
    }
    app.config.save();
    app.config_dirty = true;
    layout_window(app);
    app.dirty = true;
}

/// Добавляет элемент в конец (корзина — только одна).
/// Светлая ли тема интерфейса (с учётом «как в системе»).
pub fn ui_light(cfg: &Config) -> bool {
    match cfg.ui_theme {
        UiTheme::Dark => false,
        UiTheme::Light => true,
        UiTheme::System => sysui::system_light(),
    }
}

unsafe fn add_item(app: &mut App, id: &str) {
    if id != SEPARATOR && app.config.items.iter().any(|i| i == id) {
        return;
    }
    app.config.items.push(id.to_string());
    app.config_dirty = true;
    refresh_slots(app);
}

/// Вставляет элемент в указанную позицию (разделителей может быть несколько).
unsafe fn add_item_at(app: &mut App, id: &str, index: usize) {
    if id != SEPARATOR && app.config.items.iter().any(|i| i == id) {
        return;
    }
    let at = index.min(app.config.items.len());
    app.config.items.insert(at, id.to_string());
    app.config_dirty = true;
    refresh_slots(app);
}

unsafe fn pick_icon(app: &mut App, index: usize, trash_state: Option<bool>) {
    let Some(slot) = app.slots.get(index) else { return };
    let key = match (slot.kind, trash_state) {
        (Kind::Trash, Some(true)) => TRASH_FULL.to_string(),
        (Kind::Trash, _) => TRASH_EMPTY.to_string(),
        _ => slot.id.clone(),
    };

    let filter: Vec<u16> = "Иконки\0*.png;*.ico;*.bmp;*.jpg\0Программы\0*.exe;*.dll\0Все файлы\0*.*\0\0"
        .encode_utf16()
        .collect();
    // всегда открываем папку иконок дока
    let icons_dir = config::data_dir().join("icons");
    let _ = std::fs::create_dir_all(&icons_dir);
    let start_dir: Vec<u16> = icons_dir
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut buffer = [0u16; 1024];
    let prefill = app.config.custom_icons.get(&key).cloned().unwrap_or_else(|| slot.id.clone());
    {
        let full = if std::path::Path::new(&prefill).is_absolute() { prefill.clone() } else { config::data_dir().join(&prefill).to_string_lossy().into_owned() };
        if std::path::Path::new(&full).is_file() {
            let wide: Vec<u16> = full.encode_utf16().collect();
            let n = wide.len().min(buffer.len() - 1);
            buffer[..n].copy_from_slice(&wide[..n]);
        }
    }
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: app.hwnd,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrInitialDir: if start_dir.is_empty() { PCWSTR::null() } else { PCWSTR(start_dir.as_ptr()) },
        lpstrFile: PWSTR(buffer.as_mut_ptr()),
        nMaxFile: buffer.len() as u32,
        lpstrTitle: w!("Choose an icon"),
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST,
        ..Default::default()
    };
    if GetOpenFileNameW(&mut ofn).as_bool() {
        let len = buffer.iter().position(|c| *c == 0).unwrap_or(0);
        let path = String::from_utf16_lossy(&buffer[..len]);
        if !path.is_empty() {
            app.config.custom_icons.insert(key, stash_icon(&path));
            app.config_dirty = true;
            app.reload_icons();
        }
    }
}

/// Выбор новой программы и добавление её в док.
unsafe fn apply_edit(app: &mut App, index: usize, el: element_dialog::Element) {
    if index >= app.config.items.len() {
        return;
    }
    let old = app.config.items[index].clone();
    if old == TRASH {
        if !el.icon.trim().is_empty() {
            app.config
                .custom_icons
                .insert(TRASH_EMPTY.to_string(), el.icon.trim().to_string());
        }
        if !el.icon_full.trim().is_empty() {
            app.config
                .custom_icons
                .insert(TRASH_FULL.to_string(), el.icon_full.trim().to_string());
        }
        app.config_dirty = true;
        refresh_slots(app);
        app.reload_icons();
        app.dirty = true;
        return;
    }
    let new_id = el.address.trim().to_string();
    let special = old == TRASH || old == SEPARATOR;
    if !special && !new_id.is_empty() && new_id != old {
        app.config.items[index] = new_id.clone();
        if let Some(path) = app.config.custom_icons.remove(&old) {
            app.config.custom_icons.insert(new_id, path);
        }
    }
    let id = app.config.items[index].clone();
    if !el.icon.trim().is_empty() {
        app.config.custom_icons.insert(id, stash_icon(el.icon.trim()));
    }
    app.config_dirty = true;
    refresh_slots(app);
    app.reload_icons();
    app.dirty = true;
}

unsafe fn apply_element(app: &mut App, el: element_dialog::Element) {
    use element_dialog::EKind;
    let id = match el.kind {
        EKind::Trash => {
            if !el.icon.trim().is_empty() {
                app.config
                    .custom_icons
                    .insert(TRASH_EMPTY.to_string(), el.icon.trim().to_string());
            }
            if !el.icon_full.trim().is_empty() {
                app.config
                    .custom_icons
                    .insert(TRASH_FULL.to_string(), el.icon_full.trim().to_string());
            }
            add_item(app, TRASH);
            app.config_dirty = true;
            app.reload_icons();
            app.dirty = true;
            return;
        }
        _ => {
            if el.address.trim().is_empty() {
                return;
            }
            let path = el.address.trim().to_string();
            add_item(app, &path);
            path
        }
    };
    if !el.icon.trim().is_empty() {
        app.config.custom_icons.insert(id, stash_icon(el.icon.trim()));
        app.config_dirty = true;
        app.reload_icons();
    }
    app.dirty = true;
}

/// Закрепляет временную иконку открытого приложения на панели.
unsafe fn pin_extra(app: &mut App, index: usize) {
    let Some(slot) = app.slots.get(index) else { return };
    let path = slot.id.clone();
    if path.is_empty() || path == SEPARATOR || path == TRASH {
        return;
    }
    // вставляем перед завершающими разделителем и корзиной, если они есть
    let mut at = app.config.items.len();
    if app.config.items.last().map(|s| s.as_str()) == Some(TRASH) {
        at -= 1;
        if app.config.items.len() >= 2 && app.config.items[at - 1] == SEPARATOR {
            at -= 1;
        }
    }
    app.config.items.insert(at, path.clone());
    app.extras.retain(|p| !p.eq_ignore_ascii_case(&path));
    app.config_dirty = true;
    refresh_slots(app);
    rebuild_open_apps(app);
    app.dirty = true;
}


/// Разбирает CF_HDROP из IDataObject в список путей.
unsafe fn hdrop_paths(data: &windows::Win32::System::Com::IDataObject) -> Vec<String> {
    use windows::Win32::System::Com::{FORMATETC, DVASPECT_CONTENT, TYMED_HGLOBAL};
    use windows::Win32::System::Ole::ReleaseStgMedium;
    use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
    let fmt = FORMATETC {
        cfFormat: 15, // CF_HDROP
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    };
    let mut stg = match data.GetData(&fmt) {
        Ok(s) => s,
        Err(_) => return Vec::new(),
    };
    let mut out = Vec::new();
    let ptr = GlobalLock(stg.u.hGlobal);
    if !ptr.is_null() {
        let bytes = ptr as *const u8;
        let pfiles = *(bytes as *const u32) as usize;
        let fwide = *(bytes.add(16) as *const u32) != 0;
        if fwide {
            let mut p = bytes.add(pfiles) as *const u16;
            loop {
                let mut s = String::new();
                while *p != 0 {
                    s.push(char::from_u32(*p as u32).unwrap_or('\u{FFFD}'));
                    p = p.add(1);
                }
                if s.is_empty() {
                    break;
                }
                out.push(s);
                p = p.add(1);
            }
        } else {
            let mut p = bytes.add(pfiles);
            loop {
                let mut s = Vec::new();
                while *p != 0 {
                    s.push(*p);
                    p = p.add(1);
                }
                if s.is_empty() {
                    break;
                }
                out.push(String::from_utf8_lossy(&s).into_owned());
                p = p.add(1);
            }
        }
        let _ = GlobalUnlock(stg.u.hGlobal);
    }
    ReleaseStgMedium(&mut stg);
    out
}

unsafe fn app_from_hwnd(hwnd: HWND) -> Option<&'static mut App> {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut App;
    if ptr.is_null() { None } else { Some(&mut *ptr) }
}

fn gap_width(rects: &[render::Rect], start: usize, count: usize, horiz: bool) -> f32 {
    let n = rects.len();
    let pos = |r: &render::Rect| if horiz { r.x } else { r.y };
    let size = |r: &render::Rect| if horiz { r.w } else { r.h };
    if start + count < n {
        pos(&rects[start + count]) - pos(&rects[start])
    } else if start > 0 && start < n {
        pos(&rects[start]) - (pos(&rects[start - 1]) + size(&rects[start - 1]))
    } else {
        0.0
    }
}

unsafe fn preview_rebuild(app: &mut App) {
    app.slots = build_slots(&app.config);
    // если число слотов не изменилось — сохраняем текущие масштабы (увеличение не «прыгает»)
    if app.scales.len() != app.slots.len() {
        app.scales = vec![1.0; app.slots.len()];
        app.vel = vec![0.0; app.slots.len()];
    }
    app.ensure_icons();
    layout_window(app);
    app.dirty = true;
}

unsafe fn preview_remove(app: &mut App) {
    if let Some((start, count)) = app.drop_preview.take() {
        let horiz = horizontal(app.config.edge);
        let old_rects = icon_rects(&app.config, &app.slots, &app.scales, 0.0);
        let gap = gap_width(&old_rects, start, count, horiz);
        for _ in 0..count {
            if start < app.config.items.len() {
                let removed = app.config.items.remove(start);
                app.config.custom_icons.remove(&removed);
            }
        }
        preview_rebuild(app);
        // закрытие зазора: иконки справа плавно съезжают влево
        if gap > 0.0 && start < app.slots.len() {
            let mut offs = vec![0.0f32; app.slots.len()];
            for i in start..offs.len() {
                offs[i] = gap;
            }
            app.reorder = offs;
            app.reorder_at = Some(std::time::Instant::now());
            app.reorder_ms = 500;
        }
    }
}

/// Показывает зазор: вставляет пути в config.items (без сохранения) на место index.
unsafe fn preview_show(app: &mut App, index: usize) {
    preview_remove(app);
    let paths: Vec<String> = app.drop_paths.clone();
    if paths.is_empty() {
        return;
    }
    let mut at = index.min(app.config.items.len());
    let start = at;
    let mut count = 0usize;
    for path in paths {
        if app.config.items.iter().any(|p| p.eq_ignore_ascii_case(&path)) {
            continue;
        }
        app.config.items.insert(at, path);
        at += 1;
        count += 1;
    }
    if count == 0 {
        return;
    }
    app.drop_preview = Some((start, count));
    preview_rebuild(app);
    // раскрытие зазора: иконки правее стартуют на старых местах и отъезжают
    let horiz = horizontal(app.config.edge);
    let rects = icon_rects(&app.config, &app.slots, &app.scales, 0.0);
    let gap = gap_width(&rects, start, count, horiz);
    if gap > 0.0 {
        let mut offs = vec![0.0f32; app.slots.len()];
        for i in (start + count)..offs.len() {
            offs[i] = -gap;
        }
        app.reorder = offs;
        app.reorder_at = Some(std::time::Instant::now());
        app.reorder_ms = 500;
    }
}

/// Перемещает зазор предпросмотра на новый индекс без лишней пересборки.
unsafe fn preview_move(app: &mut App, index: usize) {
    let old_pos = app.drop_preview;
    if let Some((start, count)) = app.drop_preview.take() {
        for _ in 0..count {
            if start < app.config.items.len() {
                let removed = app.config.items.remove(start);
                app.config.custom_icons.remove(&removed);
            }
        }
    }
    let paths: Vec<String> = app.drop_paths.clone();
    if paths.is_empty() {
        return;
    }
    let mut at = index.min(app.config.items.len());
    let start = at;
    let mut count = 0usize;
    for path in paths {
        if app.config.items.iter().any(|p| p.eq_ignore_ascii_case(&path)) {
            continue;
        }
        app.config.items.insert(at, path);
        at += 1;
        count += 1;
    }
    if count > 0 {
        app.drop_preview = Some((start, count));
        preview_rebuild(app);
        // плавно передвигаем иконки из старого положения зазора в новое
        if let Some((a, _)) = old_pos {
            if a != start {
                let horiz = horizontal(app.config.edge);
                let rects = icon_rects(&app.config, &app.slots, &app.scales, 0.0);
                let gap = gap_width(&rects, start, count, horiz);
                if gap > 0.0 {
                    let mut offs = vec![0.0f32; app.slots.len()];
                    if start > a {
                        for i in a..start.min(offs.len()) {
                            offs[i] = gap;
                        }
                    } else {
                        for i in (start + count)..(a + count).min(offs.len()) {
                            offs[i] = -gap;
                        }
                    }
                    app.reorder = offs;
                    app.reorder_at = Some(std::time::Instant::now());
                    app.reorder_ms = 150;
                }
            }
        }
    }
}

/// Индекс вставки без учёта уже открытого зазора предпросмотра.
fn preview_index(app: &App, along: f32) -> usize {
    let Some((start, count)) = app.drop_preview else {
        return insert_index(app, along);
    };
    let n = app.slots.len();
    if n == 0 {
        return 0;
    }
    let rects = icon_rects(&app.config, &app.slots, &vec![1.0; n], 0.0);
    let horiz = horizontal(app.config.edge);

    let center = |r: &render::Rect| if horiz { r.x + r.w / 2.0 } else { r.y + r.h / 2.0 };
    let end = (start + count).min(n);
    if start >= n {
        return insert_index(app, along);
    }
    // сравниваем с центрами как они нарисованы (с учётом открытого зазора):
    // курсор внутри зазора остаётся перед иконками, которые правее него
    let mut base = 0usize;
    for i in 0..n {
        if i >= start && i < end {
            continue;
        }
        if along < center(&rects[i]) {
            return base;
        }
        base += 1;
    }
    base
}

fn drop_along(app: &App, hwnd: HWND, pt: &windows::Win32::Foundation::POINTL) -> f32 {
    let mut p = POINT { x: pt.x, y: pt.y };
    unsafe { let _ = windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut p); }
    if horizontal(app.config.edge) { p.x as f32 } else { p.y as f32 }
}

#[windows::core::implement(windows::Win32::System::Ole::IDropTarget)]
struct FileDropTarget {
    hwnd: isize,
}


impl windows::Win32::System::Ole::IDropTarget_Impl for FileDropTarget_Impl {
    fn DragEnter(
        &self,
        pdataobj: windows::core::Ref<'_, windows::Win32::System::Com::IDataObject>,
        _grfkeystate: windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS,
        pt: &windows::Win32::Foundation::POINTL,
        pdweffect: *mut windows::Win32::System::Ole::DROPEFFECT,
    ) -> windows::core::Result<()> {
        unsafe {
            let hwnd = HWND(self.hwnd as *mut _);
            if let Some(app) = app_from_hwnd(hwnd) {
                let mut paths = Vec::new();
                if let Some(data) = pdataobj.as_ref() {
                    paths = hdrop_paths(data);
                }
                // ярлыки-ссылки превращаем в пути к программам
                paths = paths.into_iter().map(|p| stash_dropped(&p)).collect();
                app.drop_paths = paths;
                app.drop_preview = None;
                if !app.drop_paths.is_empty() {
                    let along = drop_along(app, hwnd, pt);
                    app.pointer = Some(along);
                    let index = insert_index(app, along);
                    preview_show(app, index);
                }
            }
            if !pdweffect.is_null() {
                *pdweffect = windows::Win32::System::Ole::DROPEFFECT(1); // COPY
            }
        }
        Ok(())
    }

    fn DragOver(
        &self,
        _grfkeystate: windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS,
        pt: &windows::Win32::Foundation::POINTL,
        pdweffect: *mut windows::Win32::System::Ole::DROPEFFECT,
    ) -> windows::core::Result<()> {
        unsafe {
            let hwnd = HWND(self.hwnd as *mut _);
            if let Some(app) = app_from_hwnd(hwnd) {
                if !app.drop_paths.is_empty() {
                    let along = drop_along(app, hwnd, pt);
                    app.pointer = Some(along);
                    let desired = preview_index(app, along);
                    let current = app.drop_preview.map(|(start, _)| start);
                    if current != Some(desired) {
                        preview_move(app, desired);
                    }
                }
            }
            if !pdweffect.is_null() {
                *pdweffect = windows::Win32::System::Ole::DROPEFFECT(1);
            }
        }
        Ok(())
    }

    fn DragLeave(&self) -> windows::core::Result<()> {
        unsafe {
            let hwnd = HWND(self.hwnd as *mut _);
            if let Some(app) = app_from_hwnd(hwnd) {
                preview_remove(app);
                app.drop_paths.clear();
                app.pointer = None;
                app.dirty = true;
            }
        }
        Ok(())
    }

    fn Drop(
        &self,
        _pdataobj: windows::core::Ref<'_, windows::Win32::System::Com::IDataObject>,
        _grfkeystate: windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS,
        pt: &windows::Win32::Foundation::POINTL,
        pdweffect: *mut windows::Win32::System::Ole::DROPEFFECT,
    ) -> windows::core::Result<()> {
        unsafe {
            let hwnd = HWND(self.hwnd as *mut _);
            if let Some(app) = app_from_hwnd(hwnd) {
                if app.drop_paths.is_empty() {
                    if !pdweffect.is_null() {
                        *pdweffect = windows::Win32::System::Ole::DROPEFFECT(1);
                    }
                    return Ok(());
                }
                // зазор ставим точно по точке отпускания (например, курсор успел сдвинуться)
                let along = drop_along(app, hwnd, pt);
                if app.drop_preview.is_none() {
                    let index = insert_index(app, along);
                    preview_show(app, index);
                } else {
                    let desired = preview_index(app, along);
                    if app.drop_preview.map(|(start, _)| start) != Some(desired) {
                        preview_move(app, desired);
                    }
                }
                let inserted = app.drop_preview;
                app.config_dirty = true;
                app.drop_preview = None;
                app.drop_paths.clear();
                app.ensure_icons();
                layout_window(app);
                // иконка «входит» в панель: маленькая -> обычная (пружина)
                if let Some((start, count)) = inserted {
                    for i in start..(start + count).min(app.scales.len()) {
                        app.scales[i] = 0.2;
                        if let Some(v) = app.vel.get_mut(i) {
                            *v = 0.0;
                        }
                    }
                }
                app.dirty = true;
            }
            if !pdweffect.is_null() {
                *pdweffect = windows::Win32::System::Ole::DROPEFFECT(1);
            }
        }
        Ok(())
    }
}

unsafe fn icon_menu(hwnd: HWND, app: &mut App, x: i32, y: i32) {
    let index = app.menu_item;
    if index >= app.slots.len() {
        return;
    }
    let kind = app.slots[index].kind;
    let is_extra = index >= app.config.items.len();
    let locked = app.config.locked;
    let lang = app.config.lang.clone();

    let mut entries: Vec<menu::Entry> = Vec::new();
    if is_extra && kind == Kind::App {
        entries.push(menu::Entry::Item {
            id: CMD_PIN_ITEM as usize,
            label: t(&lang, "Pin"),
        });
    }
    // временная иконка: только «Закрепить», без редактирования и удаления
    if is_extra {
        let mut pt = POINT { x, y };
        let _ = ClientToScreen(hwnd, &mut pt);
        let _ = menu::show(hwnd, entries, pt.x, pt.y, ui_light(&app.config));
        app.dirty = true;
        return;
    }
    if locked {
        // при блокировке у корзины остаётся только «Очистить корзину»
        if kind == Kind::Trash {
            entries.push(menu::Entry::Item {
                id: CMD_TRASH_EMPTY as usize,
                label: t(&lang, "Empty trash"),
            });
        } else {
            return;
        }
    } else {
        if kind != Kind::Separator {
            entries.push(menu::Entry::Item {
                id: CMD_EDIT_ELEMENT as usize,
                label: t(&lang, "Edit"),
            });
            entries.push(menu::Entry::Separator);
        }
        if kind == Kind::Trash {
            entries.push(menu::Entry::Item {
                id: CMD_TRASH_EMPTY as usize,
                label: t(&lang, "Empty trash"),
            });
        } else {
            entries.push(menu::Entry::Item {
                id: CMD_ITEM_REMOVE as usize,
                label: t(&lang, "Remove"),
            });
        }
    }


    let mut pt = POINT { x, y };
    let _ = ClientToScreen(hwnd, &mut pt);
    let _ = menu::show(hwnd, entries, pt.x, pt.y, ui_light(&app.config));
    app.dirty = true;
}

unsafe fn dock_menu(hwnd: HWND, app: &mut App, x: i32, y: i32) {
    let lang = app.config.lang.clone();
    let locked = app.config.locked;
    let add_items: Vec<menu::Entry> = vec![
        menu::Entry::Item {
            id: CMD_ADD_APP as usize,
            label: t(&lang, "New item…"),
        },
        menu::Entry::Item {
            id: CMD_ADD_SEPARATOR as usize,
            label: t(&lang, "Separator"),
        },
    ];

    let entries = vec![
        menu::Entry::Item {
            id: CMD_SETTINGS as usize,
            label: t(&lang, "Settings"),
        },
        menu::Entry::Separator,
        menu::Entry::Submenu {
            label: t(&lang, "Add"),
            items: add_items,
        },
        menu::Entry::Separator,
        menu::Entry::Item {
            id: CMD_TOGGLE_LOCK as usize,
            label: if locked {
                t(&lang, "Unlock")
            } else {
                t(&lang, "Lock")
            },
        },
        menu::Entry::Separator,
        menu::Entry::Item {
            id: CMD_QUIT as usize,
            label: t(&lang, "Quit"),
        },
    ];

    let mut pt = POINT { x, y };
    let _ = ClientToScreen(hwnd, &mut pt);
    let _ = menu::show(hwnd, entries, pt.x, pt.y, ui_light(&app.config));
    app.dirty = true;
}

unsafe fn handle_command(app: &mut App, id: u32) {
    match id {
        CMD_SETTINGS => {
            let instance: HINSTANCE = GetModuleHandleW(None).map(Into::into).unwrap_or_default();
            let _ = settings::open(app.hwnd, instance);
        }
        CMD_ADD_SEPARATOR => {
            // вставляем туда, где была правая кнопка
            let along = if horizontal(app.config.edge) {
                app.menu_at.0
            } else {
                app.menu_at.1
            };
            let index = insert_index(app, along);
            add_item_at(app, SEPARATOR, index);
        }
        CMD_ADD_TRASH => add_item(app, TRASH),
        CMD_REMOVE_LAST => {
            if !app.slots.is_empty() {
                remove_item(app, app.slots.len() - 1);
            }
        }
        CMD_QUIT => {
            let _ = PostQuitMessage(0);
        }
        CMD_ITEM_OPEN => activate_item(app, app.menu_item),
        CMD_ITEM_ICON => pick_icon(app, app.menu_item, None),
        CMD_TRASH_ICON_EMPTY => pick_icon(app, app.menu_item, Some(false)),
        CMD_TRASH_ICON_FULL => pick_icon(app, app.menu_item, Some(true)),
        CMD_ITEM_REMOVE => remove_item(app, app.menu_item),
        CMD_PIN_ITEM => pin_extra(app, app.menu_item),
        CMD_TOGGLE_LOCK => {
            app.config.locked = !app.config.locked;
            app.config_dirty = true;
        }
        CMD_ADD_APP => {
            app.edit_index = None;
            let _ = element_dialog::show_create(app.hwnd, ui_light(&app.config), app.config.lang.clone());
        }
        CMD_EDIT_ELEMENT => {
            app.edit_index = Some(app.menu_item);
            let id = app.config.items.get(app.menu_item).cloned().unwrap_or_default();
            let kind = match app.slots.get(app.menu_item).map(|s| s.kind) {
                Some(Kind::Trash) => element_dialog::EKind::Trash,
                Some(Kind::Separator) => element_dialog::EKind::File,
                _ => {
                    let lower = id.to_lowercase();
                    if lower.starts_with("http") || lower.starts_with("file:") {
                        element_dialog::EKind::Link
                    } else if std::path::Path::new(&id).is_dir() {
                        element_dialog::EKind::Folder
                    } else {
                        element_dialog::EKind::App
                    }
                }
            };
            let is_trash = kind == element_dialog::EKind::Trash;
            let icon = if is_trash {
                app.config.custom_icons.get(TRASH_EMPTY).cloned().unwrap_or_default()
            } else {
                app.config.custom_icons.get(&id).cloned().unwrap_or_default()
            };
            let icon_full = if is_trash {
                app.config.custom_icons.get(TRASH_FULL).cloned().unwrap_or_default()
            } else {
                String::new()
            };
            let address = if is_trash { String::new() } else { id };
            let _ = element_dialog::show_edit(app.hwnd, ui_light(&app.config), app.config.lang.clone(), kind, &address, &icon, &icon_full, true);
        }
        CMD_TRASH_EMPTY => {
            empty_bin();
            app.bin_full = false; // сразу показываем пустую, опрос уточнит
            app.dirty = true;
        }
        id if id == element_dialog::CMD_ELEMENT_DELETE => {
            remove_item(app, app.menu_item);
        }
        id if id == element_dialog::CMD_ELEMENT_DONE => {
            if let Some(el) = element_dialog::take() {
                match app.edit_index.take() {
                    Some(index) => apply_edit(app, index, el),
                    None => apply_element(app, el),
                }
            } else {
                app.edit_index = None;
            }

        }
        _ => {}
    }
}


/// Колбэк WinEvent: события окон оболочки → просим синхронизацию.
unsafe extern "system" fn win_event_proc(
    _hook: windows::Win32::UI::Accessibility::HWINEVENTHOOK,
    _event: u32,
    _hwnd: HWND,
    id_object: i32,
    _id_child: i32,
    _thread: u32,
    _time: u32,
) {
    const OBJID_WINDOW: i32 = 0;
    if id_object != OBJID_WINDOW {
        return;
    }
    let dock = DOCK_HWND.with(|c| c.get());
    if dock != 0 {
        let _ = PostMessageW(
            Some(HWND(dock as *mut core::ffi::c_void)),
            WM_APP_RESYNC,
            WPARAM(0),
            LPARAM(0),
        );
    }
}
unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut App;
    let app = if ptr.is_null() { None } else { Some(&mut *ptr) };

    match msg {
        WM_CREATE => {
            DOCK_HWND.with(|c| c.set(hwnd.0 as isize));
            {
                use windows::Win32::UI::Accessibility::SetWinEventHook;
                use windows::Win32::UI::WindowsAndMessaging::{
                    EVENT_OBJECT_CREATE, EVENT_OBJECT_HIDE, EVENT_SYSTEM_FOREGROUND,
                    EVENT_SYSTEM_MINIMIZEEND, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
                };
                let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
                // создание/удаление/показ/скрытие окон
                let _ = SetWinEventHook(
                    EVENT_OBJECT_CREATE,
                    EVENT_OBJECT_HIDE,
                    None,
                    Some(win_event_proc),
                    0,
                    0,
                    flags,
                );
                // фокус и сворачивание окон
                let _ = SetWinEventHook(
                    EVENT_SYSTEM_FOREGROUND,
                    EVENT_SYSTEM_MINIMIZEEND,
                    None,
                    Some(win_event_proc),
                    0,
                    0,
                    flags,
                );
            }

    let _ = SetTimer(Some(hwnd), TIMER_BIN, 1000, None);
    let _ = SetTimer(Some(hwnd), TIMER_RUN, 40, None);
    let _ = SetTimer(Some(hwnd), TIMER_TRIM, 1000, None);
            let _ = SetTimer(Some(hwnd), TIMER_LAYER, 400, None);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_APP_RESYNC => {
            // события приходят пачками: один пересканируем через 40 мс
            let _ = SetTimer(Some(hwnd), TIMER_RUN, 40, None);
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_RELAYOUT {
                let _ = KillTimer(Some(hwnd), TIMER_RELAYOUT);
                if let Some(app) = app {
                    layout_window(app);
                    app.dirty = true;
                }
                return LRESULT(0);
            }
            if wparam.0 == TIMER_DROP {
                let _ = KillTimer(Some(hwnd), TIMER_DROP);
                if let Some(app) = app {
                    app.drop_at = None;
                    if let Some((index, paths)) = app.pending_drop.take() {
                        let old_rects = icon_rects(&app.config, &app.slots, &app.scales, 0.0);
                        let start_at = index.min(app.config.items.len());
                        let mut at = start_at;
                        for path in paths {
                            if app.config.items.iter().any(|p| p.eq_ignore_ascii_case(&path)) {
                                continue;
                            }
                            app.config.items.insert(at.min(app.config.items.len()), path);
                            at += 1;
                        }
                        app.config_dirty = true;
                        app.slots = build_slots(&app.config);
                        app.scales = vec![1.0; app.slots.len()];
                        app.vel = vec![0.0; app.slots.len()];
                        app.ensure_icons();
                        layout_window(app);
                        // раздвигаем иконки: вставленные и всё правее сначала стоят на старых местах
                        if at > start_at && at < app.slots.len() && start_at < old_rects.len() {
                            let new_rects = icon_rects(&app.config, &app.slots, &app.scales, 0.0);
                            if let (Some(o), Some(n)) = (old_rects.get(start_at), new_rects.get(at)) {
                                let horiz = horizontal(app.config.edge);
                                let shift = if horiz { n.x - o.x } else { n.y - o.y };
                                if shift > 0.0 {
                                    app.reorder = (0..app.slots.len())
                                        .map(|i| if i >= start_at { -shift } else { 0.0 })
                                        .collect();
                                    app.reorder_at = Some(std::time::Instant::now());
                                    app.reorder_ms = 500;
                                }
                            }
                        }
                    }
                    app.dirty = true;
                }
                return LRESULT(0);
            }
            if wparam.0 == TIMER_LAYER {
                if let Some(app) = app {
                    poll_layer(app);
                }
                return LRESULT(0);
            }
            if wparam.0 == TIMER_TRIM {
                if let Some(app) = app {
                    // после простоя отдаём страницы ОС
                    if !app.dirty && app.pointer.is_none() {
                        let now = std::time::Instant::now();
                        let since = *app.idle_since.get_or_insert(now);
                        if now.duration_since(since).as_secs() >= 3 {
                            unsafe {
                                let _ = windows::Win32::System::ProcessStatus::EmptyWorkingSet(
                                    windows::Win32::System::Threading::GetCurrentProcess(),
                                );
                            }
                            app.idle_since = Some(now);
                        }
                    } else {
                        app.idle_since = None;
                    }
                }
                return LRESULT(0);
            }
            if wparam.0 == TIMER_RUN {
                if let Some(app) = app {
                    let _ = KillTimer(Some(hwnd), TIMER_RUN);
                    // не чаще 5 раз в секунду: события приходят пачками
                    if let Some(last) = app.scanned_at {
                        if last.elapsed().as_millis() < 200 {
                            let _ = SetTimer(Some(hwnd), TIMER_RUN, 200, None);
                            return LRESULT(0);
                        }
                    }
                    app.scanned_at = Some(std::time::Instant::now());
                    let running = collect_running(&mut app.pid_paths);
                    let procs = collect_process_names();
                    let procs_changed = procs != app.process_names;
                    app.process_names = procs;
                    let titles = collect_window_titles();
                    let titles_changed = titles != app.window_titles;
                    app.window_titles = titles;
                    let running_changed = running != app.running;
                    // иконки открытых приложений справа от разделителя
                    let mut extras_changed = false;
                    if app.config.show_open_apps {
                        let extras = extra_open_apps(app, &running);
                        if extras != app.extras {
                            app.extras = extras;
                            extras_changed = true;
                        }
                    } else if !app.extras.is_empty() {
                        app.extras.clear();
                        extras_changed = true;
                    }
                    app.running = running;
                    if extras_changed {
                        rebuild_open_apps(app);
                    } else if titles_changed || running_changed || procs_changed {
                        app.dirty = true;
                        app.paint();
                    }
                }
                return LRESULT(0);
            }
            if wparam.0 == TIMER_BIN {
                if let Some(app) = app {
                    let full = bin_has_items();
                    if full != app.bin_full {
                        app.bin_full = full;
                        app.dirty = true;
                        app.paint();
                    }
                }
                return LRESULT(0);
            }
            if let Some(app) = app {
                app.poll_div = app.poll_div.wrapping_add(1);
                if app.poll_div % 8 == 0 {
                    poll_layer(app);
                }
                // иконка могла не загрузиться при старте (оболочка ещё не готова) —
                // раз в ~2 с пробуем добрать недостающие
                if app.poll_div % 120 == 0
                    && app
                        .slots
                        .iter()
                        .any(|s| s.kind != Kind::Separator && s.pix.is_none())
                {
                    app.ensure_icons();
                    app.dirty = true;
                }
                if app.animate() {
                    app.dirty = true;
                }
                let m = app.metrics();
                if m.win_w != app.frame_w || m.win_h != app.frame_h {
                    app.frame_w = m.win_w;
                    app.frame_h = m.win_h;
                    layout_window(app);
                    app.dirty = true;
                }
                if app.dirty {
                    app.paint();
                }
                // настройки пишем сразу и, на всякий случай, раз в ~2 с:
                // если флаг где-то не выставлен, изменения всё равно сохранятся
                if app.config_dirty {
                    app.config.save();
                    app.config_dirty = false;
                    app.saved_at = Some(std::time::Instant::now());
                } else if app
                    .saved_at
                    .map(|t| t.elapsed().as_secs() >= 2)
                    .unwrap_or(true)
                {
                    app.config.save();
                    app.saved_at = Some(std::time::Instant::now());
                }
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if let Some(app) = app {
                let x = (lparam.0 & 0xFFFF) as i16 as f32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
                let along = if horizontal(app.config.edge) { x } else { y };

                if let Some(drag) = app.dragging {
                    // иконку нельзя вынести за панель: курсор для увеличения и перестановки
                    // ограничиваем пределами панели
                    let m = app.metrics();
                    let pad = app.config.pad_x as f32;
                    let along = if horizontal(app.config.edge) {
                        along.clamp(pad, (m.win_w as f32 - pad).max(pad))
                    } else {
                        along.clamp(pad, (m.win_h as f32 - pad).max(pad))
                    };
                    // увеличение следует за курсором (как в Nexus: перемещаемая иконка самая большая)
                    app.pointer = Some(along);
                    let dist = (x - drag.start_x).abs() + (y - drag.start_y).abs();
                    // порог как в эталонном доке: системный размер рамки перетаскивания
                    let threshold = (GetSystemMetrics(SM_CXDRAG).max(1)) as f32;
                    // вынос за панель отключён
                    let removing = false;
                    if let Some(d) = &mut app.dragging {
                        d.cur_x = x;
                        d.cur_y = y;
                        // движение мыши фиксируем всегда: при блокировке иконка
                        // не переставляется и не запускается, но и не считается кликом
                        if !d.moved && dist > threshold {
                            d.moved = true;
                        }
                        d.removing = removing;
                    }
                    if !app.config.locked
                        && app.dragging.map(|d| d.moved && !d.removing).unwrap_or(false)
                    {
                        if let Some(target) = target_under(app, along) {
                            if target != drag.from {
                                let from = drag.from;
                                let old_rects = icon_rects(&app.config, &app.slots, &app.scales, 0.0);
                                let gap = old_rects
                                    .get(from)
                                    .map(|r| {
                                        let side = if horizontal(app.config.edge) { r.w } else { r.h };
                                        side + app.metrics().spacing
                                    })
                                    .unwrap_or(0.0);
                                move_item(app, from, target);
                                if let Some(d) = &mut app.dragging {
                                    d.from = target;
                                }
                                layout_window(app);
                                // плавный сдвиг соседей, как при добавлении файла
                                if gap > 0.0 && target != from {
                                    let mut offs = vec![0.0f32; app.slots.len()];
                                    if target > from {
                                        for i in from..target.min(offs.len()) {
                                            offs[i] = gap;
                                        }
                                    } else {
                                        for i in (target + 1)..(from + 1).min(offs.len()) {
                                            offs[i] = -gap;
                                        }
                                    }
                                    app.reorder = offs;
                                    app.reorder_at = Some(std::time::Instant::now());
                                    app.reorder_ms = 300;
                                }
                            }
                        }
                        app.dirty = true;
                    } else if app.dragging.map(|d| d.removing).unwrap_or(false) {
                        app.dirty = true;
                    }
                } else if app.pointer != Some(along) {
                    app.pointer = Some(along);
                    app.dirty = true;
                }

                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut tme);
            }
            LRESULT(0)
        }
        // WM_MOUSELEAVE = 0x02A3
        0x02A3 => {
            if let Some(app) = app {
                app.pointer = None;
                app.dirty = true;
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let x = (lparam.0 & 0xFFFF) as i16 as f32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            if let Some(app) = app {
                if let Some(i) = icon_at(app, x, y) {
                    app.dragging = Some(Drag {
                        from: i,
                        start_x: x,
                        start_y: y,
                        cur_x: x,
                        cur_y: y,
                        moved: false,
                        removing: false,
                    });
                    let _ = SetCapture(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if let Some(app) = app {
                let _ = ReleaseCapture();
                if let Some(drag) = app.dragging.take() {
                    if drag.moved {
                        if !app.config.locked {
                            // удаление перетаскиванием отключено: элемент остаётся на панели,
                            // убрать его можно только через контекстное меню («Удалить»)
                            app.config_dirty = true;
                            layout_window(app);
                        }
                    } else {
                        activate_item(app, drag.from);
                    }
                }
                app.pointer = None;
                app.dirty = true;
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            // (debug removed)
            let x = (lparam.0 & 0xFFFF) as i16 as f32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            if let Some(app) = app {
                match icon_at(app, x, y) {
                    Some(i) => {
                        app.menu_item = i;
                        icon_menu(hwnd, app, x as i32, y as i32);
                    }
                    None => {
                        app.menu_at = (x, y);
                        dock_menu(hwnd, app, x as i32, y as i32)
                    }
                }
            }
            LRESULT(0)
        }
        WM_APP_SETTING => {
            if let Some(app) = app {
                let kind = ((lparam.0 >> 16) & 0xFFFF) as u32;
                let value = ((lparam.0 & 0xFFFF) as u16 as i16) as i32;
                apply_setting(app, kind, value);
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            if let Some(app) = app {
                handle_command(app, (wparam.0 & 0xFFFF) as u32);
            }
            LRESULT(0)
        }
        WM_DROPFILES => {
            let hdrop = HDROP(wparam.0 as *mut c_void);
            let mut pt = POINT::default();
            let _ = DragQueryPoint(hdrop, &mut pt);

            let count = DragQueryFileW(hdrop, 0xFFFF_FFFF, None);
            let mut paths = Vec::new();
            for i in 0..count {
                let len = DragQueryFileW(hdrop, i, None);
                let mut buf = vec![0u16; len as usize + 1];
                DragQueryFileW(hdrop, i, Some(&mut buf));
                let path = String::from_utf16_lossy(&buf[..len as usize]);
                if !path.is_empty() {
                    // ярлык копируется к нам, поэтому его можно убрать с рабочего стола
                    paths.push(stash_dropped(&path));
                }
            }
            DragFinish(hdrop);

            if let Some(app) = app {
                if !paths.is_empty() {
                    let along = if horizontal(app.config.edge) {
                        pt.x as f32
                    } else {
                        pt.y as f32
                    };
                    let index = insert_index(app, along);
                    app.pending_drop = Some((index, paths));
                    app.drop_at = Some(index);
                    app.dirty = true;
                    let _ = SetTimer(Some(hwnd), TIMER_DROP, 220, None);
                }
            }
            LRESULT(0)
        }
        WM_NCHITTEST => LRESULT(HTCLIENT as isize),
        WM_DISPLAYCHANGE => {
            // Набор мониторов/основной мог поменяться (сон, выход из системы,
            // подключение монитора): окно должно вернуться на свой монитор.
            if let Some(app) = app {
                layout_window(app);
                app.dirty = true;
            }
            // Перечисление мониторов может ещё не устаканиться — повторим.
            let _ = SetTimer(Some(hwnd), TIMER_RELAYOUT, 300, None);
            LRESULT(0)
        }
        WM_POWERBROADCAST => {
            // Только выход из сна/гибернации: перекладка как при смене дисплеев.
            // Остальные события (в т.ч. запросы на сон) не трогаем и не блокируем.
            if matches!(
                wparam.0 as u32,
                PBT_APMRESUMESUSPEND | PBT_APMRESUMESTANDBY | PBT_APMRESUMEAUTOMATIC
            ) {
                if let Some(app) = app {
                    layout_window(app);
                    app.dirty = true;
                }
                let _ = SetTimer(Some(hwnd), TIMER_RELAYOUT, 300, None);
            }
            LRESULT(1)
        }
        WM_DESTROY => {
            let _ = PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn main() -> windows::core::Result<()> {
    unsafe {
        // единственный экземпляр: иначе два дока перезаписывают настройки
        if already_running() {
            return Ok(());
        }
        let _ = windows::Win32::System::Ole::OleInitialize(None);
        if let Err(e) = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) {
            eprintln!("bumdock: DPI awareness: {e}");
        }

        let config = Config::load();
        let mut app = Box::new(App::new(config));

        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let class_name = w!("BumDock");

        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance,
            // иконка приложения из ресурса exe (bumdock.rc)
            hIcon: LoadImageW(
                Some(instance),
                windows::core::PCWSTR(1 as *const u16),
                IMAGE_ICON,
                0,
                0,
                LR_DEFAULTSIZE | LR_DEFAULTCOLOR,
            )
            .map(|h| HICON(h.0))
            .unwrap_or_default(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hbrBackground: HBRUSH::default(),
            lpszMenuName: PCWSTR::null(),
            lpszClassName: class_name,
        };
        RegisterClassW(&wc);

        let m = app.metrics();
        let ex_style = WS_EX_LAYERED
            | WS_EX_TOOLWINDOW
            | WS_EX_NOACTIVATE
            | if let config::Layer::Top = app.config.layer {
                WS_EX_TOPMOST
            } else {
                WINDOW_EX_STYLE(0)
            };

        let hwnd = CreateWindowExW(
            ex_style,
            class_name,
            w!("Dock Proto"),
            WS_POPUP,
            0,
            0,
            m.win_w,
            m.win_h,
            None,
            None,
            Some(instance),
            Some(&mut *app as *mut App as *const c_void),
        )?;

        app.hwnd = hwnd;
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, &mut *app as *mut App as isize);

        DragAcceptFiles(hwnd, false);
        {
            let target: windows::Win32::System::Ole::IDropTarget =
                FileDropTarget { hwnd: hwnd.0 as isize }.into();
            if windows::Win32::System::Ole::RegisterDragDrop(hwnd, &target).is_err() {
                // если OLE-приём не зарегистрировался — старый приём WM_DROPFILES
                DragAcceptFiles(hwnd, true);
            }
        }
        app.ensure_icons();
        // сразу подтягиваем открытые приложения, если включено в настройках
        let running0 = collect_running(&mut app.pid_paths);
        app.running = running0.clone();
        if app.config.show_open_apps {
            app.extras = extra_open_apps(&app, &running0);
        }
        layout_window(&mut app);
        let m0 = app.metrics();
        app.frame_w = m0.win_w;
        app.frame_h = m0.win_h;
        apply_layer(&app);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        app.paint();


        // Кадры — в такт монитору, как в эталонном доке: пока идёт анимация,
        // крутим animate → paint → DwmFlush; в покое спим на GetMessage.
        let app_ptr = &mut *app as *mut App;
        let mut msg = MSG::default();
        loop {
            if !GetMessageW(&mut msg, None, 0, 0).as_bool() {
                break;
            }
            if msg.message == WM_QUIT {
                break;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
            loop {
                let app = &mut *app_ptr;
                // сохраняем настройки сразу после обработки сообщения:
                // раньше запись жила только в WM_TIMER и не срабатывала
                if app.config_dirty {
                    app.config.save();
                    app.config_dirty = false;
                    app.saved_at = Some(std::time::Instant::now());
                } else if app
                    .saved_at
                    .map(|t| t.elapsed().as_secs() >= 2)
                    .unwrap_or(true)
                {
                    app.config.save();
                    app.saved_at = Some(std::time::Instant::now());
                }
                let anim = app.animate();
                if anim || app.reorder_at.is_some() {
                    app.dirty = true;
                }
                if !app.dirty {
                    break;
                }
                app.paint();
                let _ = windows::Win32::Graphics::Dwm::DwmFlush();
                let mut m2 = MSG::default();
                if windows::Win32::UI::WindowsAndMessaging::PeekMessageW(
                    &mut m2,
                    None,
                    0,
                    0,
                    windows::Win32::UI::WindowsAndMessaging::PM_REMOVE,
                )
                .as_bool()
                {
                    if m2.message == WM_QUIT {
                        break;
                    }
                    let _ = TranslateMessage(&m2);
                    DispatchMessageW(&m2);
                }
            }
        }

        app.config.save();
        let _ = app;
        Ok(())
    }
}

/// Используется в `slots_signature`, чтобы не тянуть лишние типы наружу.
pub type SlotList = Vec<Slot>;
pub type IconMap = HashMap<String, tiny_skia::Pixmap>;
fn _unused(_: &Path) {}

/// Список запущенных приложений: нижний регистр полного пути exe.
unsafe fn collect_running(cache: &mut HashMap<u32, String>) -> std::collections::HashSet<String> {
    use windows::Win32::Foundation::{CloseHandle, HWND as W_HWND};
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, GetWindow, GetWindowLongPtrW, GetWindowTextLengthW, GetWindowThreadProcessId,
        IsWindowVisible, GWL_EXSTYLE, GW_OWNER, WS_EX_APPWINDOW, WS_EX_NOACTIVATE,
        WS_EX_TOOLWINDOW,
    };

    unsafe extern "system" fn enum_proc(hwnd: W_HWND, lparam: windows::Win32::Foundation::LPARAM) -> windows::core::BOOL {
        let state = &mut *(lparam.0 as *mut (std::collections::HashSet<String>, &mut HashMap<u32, String>));
        let set = &mut state.0;
        let cache = &mut state.1;
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 || pid == std::process::id() {
            return windows::core::BOOL(1);
        }
        if !IsWindowVisible(hwnd).as_bool() || GetWindowTextLengthW(hwnd) == 0 {
            return windows::core::BOOL(1);
        }
        // рабочий стол и панель задач — служебные окна проводника, а не открытое приложение
        let mut class_buf = [0u16; 64];
        let class_len = GetClassNameW(hwnd, &mut class_buf) as usize;
        let class_name = String::from_utf16_lossy(&class_buf[..class_len]);
        if matches!(class_name.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") {
            return windows::core::BOOL(1);
        }
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        if style & WS_EX_TOOLWINDOW.0 != 0 {
            return windows::core::BOOL(1);
        }
        let owned = matches!(GetWindow(hwnd, GW_OWNER), Ok(o) if !o.is_invalid());
        if (owned || style & WS_EX_NOACTIVATE.0 != 0) && style & WS_EX_APPWINDOW.0 == 0 {
            return windows::core::BOOL(1);
        }
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut u32 as *mut _,
            std::mem::size_of::<u32>() as u32,
        );
        if cloaked != 0 {
            return windows::core::BOOL(1);
        }
        if let Some(path) = cache.get(&pid).cloned() {
            set.insert(path);
            return windows::core::BOOL(1);
        }
        if let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            let mut buf = [0u16; 1024];
            let mut len = buf.len() as u32;
            if QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut len).is_ok() {
                let path = String::from_utf16_lossy(&buf[..len as usize]).to_lowercase();
                if !path.is_empty() {
                    set.insert(path);
                }
            }
            let _ = CloseHandle(handle);
        }
        windows::core::BOOL(1)
    }

    let set = std::collections::HashSet::new();
    let mut state = (set, cache);
    let _ = EnumWindows(Some(enum_proc), windows::Win32::Foundation::LPARAM(&mut state as *mut _ as isize));
    state.0
}

/// Заголовки видимых окон приложений (нижний регистр).
unsafe fn collect_window_titles() -> Vec<String> {
    use windows::Win32::Foundation::HWND as W_HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindow, GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW,
        GetWindowThreadProcessId, IsWindowVisible, GWL_EXSTYLE, GW_OWNER, WS_EX_APPWINDOW,
        WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    };

    unsafe extern "system" fn proc(hwnd: W_HWND, lparam: windows::Win32::Foundation::LPARAM) -> windows::core::BOOL {
        let titles = &mut *(lparam.0 as *mut Vec<String>);
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 || pid == std::process::id() || !IsWindowVisible(hwnd).as_bool() {
            return windows::core::BOOL(1);
        }
        if GetWindowTextLengthW(hwnd) == 0 {
            return windows::core::BOOL(1);
        }
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        if style & WS_EX_TOOLWINDOW.0 != 0 {
            return windows::core::BOOL(1);
        }
        let owned = matches!(GetWindow(hwnd, GW_OWNER), Ok(o) if !o.is_invalid());
        if (owned || style & WS_EX_NOACTIVATE.0 != 0) && style & WS_EX_APPWINDOW.0 == 0 {
            return windows::core::BOOL(1);
        }
        let mut buf = [0u16; 512];
        let len = GetWindowTextW(hwnd, &mut buf);
        if len > 0 {
            let title = String::from_utf16_lossy(&buf[..len as usize]).to_lowercase();
            if title.len() >= 2 {
                titles.push(title);
            }
        }
        windows::core::BOOL(1)
    }

    let mut titles: Vec<String> = Vec::new();
    let _ = EnumWindows(
        Some(proc),
        windows::Win32::Foundation::LPARAM(&mut titles as *mut _ as isize),
    );
    titles
}

/// Активирует окно уже запущенного приложения (режим «одна сессия»).
unsafe fn focus_item(app: &mut App, index: usize) -> bool {
    use windows::Win32::Foundation::{CloseHandle, HWND as W_HWND};
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindow, GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW,
        GetForegroundWindow, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
        PostMessageW, SetForegroundWindow, ShowWindow, SwitchToThisWindow, GWL_EXSTYLE, GW_OWNER,
        SC_MINIMIZE, SW_MINIMIZE, SW_RESTORE, WM_SYSCOMMAND, WS_EX_APPWINDOW, WS_EX_NOACTIVATE,
        WS_EX_TOOLWINDOW,
    };

    let Some(slot) = app.slots.get(index) else {
        return false;
    };
    let id = slot.id.to_lowercase();
    let target = app.link_targets.get(&id).cloned().unwrap_or_else(|| id.clone());
    let stem = Path::new(&target)
        .file_stem()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let display = app.display_names.get(&id).cloned().unwrap_or_default();

    struct Ctx<'a> {
        target: &'a str,
        stem: &'a str,
        display: &'a str,
        found: HWND,
    }

    unsafe extern "system" fn proc(
        hwnd: W_HWND,
        lparam: LPARAM,
    ) -> windows::core::BOOL {
        let ctx = &mut *(lparam.0 as *mut Ctx);
        if !ctx.found.is_invalid() {
            return windows::core::BOOL(0);
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 || pid == std::process::id() {
            return windows::core::BOOL(1);
        }
        if !IsWindowVisible(hwnd).as_bool() || GetWindowTextLengthW(hwnd) == 0 {
            return windows::core::BOOL(1);
        }
        // рабочий стол и панель задач — служебные окна проводника, а не открытое приложение
        let mut class_buf = [0u16; 64];
        let class_len = GetClassNameW(hwnd, &mut class_buf) as usize;
        let class_name = String::from_utf16_lossy(&class_buf[..class_len]);
        if matches!(class_name.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") {
            return windows::core::BOOL(1);
        }
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        if style & WS_EX_TOOLWINDOW.0 != 0 {
            return windows::core::BOOL(1);
        }
        let owned = matches!(GetWindow(hwnd, GW_OWNER), Ok(o) if !o.is_invalid());
        if (owned || style & WS_EX_NOACTIVATE.0 != 0) && style & WS_EX_APPWINDOW.0 == 0 {
            return windows::core::BOOL(1);
        }
        let mut path = String::new();
        if let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            let mut buf = [0u16; 1024];
            let mut len = buf.len() as u32;
            if QueryFullProcessImageNameW(
                handle,
                PROCESS_NAME_WIN32,
                windows::core::PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
            .is_ok()
            {
                path = String::from_utf16_lossy(&buf[..len as usize]).to_lowercase();
            }
            let _ = CloseHandle(handle);
        }
        let pstem = Path::new(&path)
            .file_stem()
            .map(|s| s.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let mut title_buf = [0u16; 512];
        let tlen = GetWindowTextW(hwnd, &mut title_buf);
        let title = String::from_utf16_lossy(&title_buf[..tlen as usize]).to_lowercase();
        let alias = app_tokens(ctx.stem)
            .iter()
            .any(|t| !pstem.is_empty() && pstem.contains(t));
        let by_path =
            !path.is_empty() && (path == ctx.target || pstem == ctx.stem || alias);
        let by_title = !ctx.display.is_empty() && title.contains(ctx.display);
        if by_path || by_title {
            ctx.found = hwnd;
            return windows::core::BOOL(0);
        }
        windows::core::BOOL(1)
    }

    let mut ctx = Ctx {
        target: &target,
        stem: &stem,
        display: &display,
        found: HWND::default(),
    };
    let _ = EnumWindows(Some(proc), LPARAM(&mut ctx as *mut _ as isize));
    if ctx.found.is_invalid() {
        return false;
    }
    // как в панели задач Windows: свёрнутое — развернуть, активное — свернуть,
    // перекрытое — поднять наверх
    // повторный клик по той же иконке (в пределах 4 с) сворачивает окно,
    // даже если GetForegroundWindow не считает его активным (диспетчер задач)
    let now = std::time::Instant::now();
    let recent = matches!(app.last_focus, Some((i, t)) if i == index && now.duration_since(t) < std::time::Duration::from_secs(4));
    if IsIconic(ctx.found).as_bool() {
        let _ = ShowWindow(ctx.found, SW_RESTORE);
        let _ = SetForegroundWindow(ctx.found);
        app.last_focus = Some((index, now));
    } else if GetForegroundWindow() == ctx.found || recent {
        let _ = ShowWindow(ctx.found, SW_MINIMIZE);
        if !IsIconic(ctx.found).as_bool() {
            // некоторые приложения (диспетчер задач) не слушают ShowWindow
            let _ = PostMessageW(
                Some(ctx.found),
                WM_SYSCOMMAND,
                WPARAM(SC_MINIMIZE as usize),
                LPARAM(0),
            );
        }
        app.last_focus = None;
    } else {
        let _ = ShowWindow(ctx.found, SW_RESTORE);
        let _ = SetForegroundWindow(ctx.found);
        // окна с повышенными правами (диспетчер задач) не слушают SetForegroundWindow —
        // выводим их вперёд принудительно
        if GetForegroundWindow() != ctx.found {
            SwitchToThisWindow(ctx.found, true);
        }
        app.last_focus = Some((index, now));
    }
    true
}

/// Отображаемое имя файла/папки (как в проводнике), для сопоставления с заголовками.
unsafe fn shell_display_name(path: &str) -> String {
    use windows::Win32::UI::Shell::{SHGetFileInfoW, SHFILEINFOW, SHGFI_DISPLAYNAME};
    let wide = windows::core::HSTRING::from(path);
    let mut info = SHFILEINFOW::default();
    let ok = SHGetFileInfoW(
        windows::core::PCWSTR(wide.as_ptr()),
        windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL,
        Some(&mut info),
        std::mem::size_of::<SHFILEINFOW>() as u32,
        SHGFI_DISPLAYNAME,
    );
    if ok == 0 {
        return String::new();
    }
    let len = info.szDisplayName.iter().position(|&c| c == 0).unwrap_or(0);
    String::from_utf16_lossy(&info.szDisplayName[..len]).to_lowercase()
}

/// Имена запущенных процессов (exe, нижний регистр).
unsafe fn collect_process_names() -> std::collections::HashSet<String> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    let mut set = std::collections::HashSet::new();
    let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
        return set;
    };
    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    if Process32FirstW(snap, &mut entry).is_ok() {
        loop {
            let len = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..len]).to_lowercase();
            if !name.is_empty() {
                set.insert(name);
            }
            if Process32NextW(snap, &mut entry).is_err() {
                break;
            }
        }
    }
    let _ = CloseHandle(snap);
    set
}

/// Системные приложения: calc.exe запускается как win32calc.exe или CalculatorApp.exe.
fn app_tokens(stem: &str) -> &'static [&'static str] {
    match stem {
        "calc" => &["calc"],
        "notepad" => &["notepad"],
        "mspaint" => &["paint"],
        "msedge" => &["msedge"],
        "control" => &["systemsettings", "control"],
        "taskmgr" => &["taskmgr"],
        _ => &[],
    }
}

/// Системные приложения сравниваем по набору токенов имени процесса.
fn system_app_running(stem: &str, procs: &std::collections::HashSet<String>) -> bool {
    app_tokens(stem)
        .iter()
        .any(|t| procs.iter().any(|p| p.contains(t)))
}

/// Путь, на который указывает ярлык .lnk (через IShellLink).
unsafe fn resolve_shortcut(path: &str) -> Option<String> {
    use windows::core::Interface;
    use windows::Win32::System::Com::{
        CoCreateInstance, CLSCTX_INPROC_SERVER, IPersistFile,
    };
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
    // IPersistFile берём у ТОГО ЖЕ объекта, иначе Load грузит пустой ярлык
    let file: IPersistFile = link.cast::<IPersistFile>().ok()?;
    let wide = windows::core::HSTRING::from(path);
    file.Load(windows::core::PCWSTR(wide.as_ptr()), windows::Win32::System::Com::STGM_READ)
        .ok()?;
    let mut buf = [0u16; 1024];
    link.GetPath(&mut buf, std::ptr::null_mut(), 0).ok()?;
    let len = buf.iter().position(|&c| c == 0).unwrap_or(0);
    if len == 0 {
        return None;
    }
    Some(String::from_utf16_lossy(&buf[..len]))
}
