//! Окно настроек дока: четыре вкладки, строки «подпись — контрол», списки в
//! стиле основного меню. Рисуется GDI, без заголовка.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;

use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWA_WINDOW_CORNER_PREFERENCE,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, ClientToScreen, CombineRgn, CreateBitmap, CreateCompatibleBitmap,
    CreateCompatibleDC, CreateFontW, CreatePen, CreateRectRgn, CreateRoundRectRgn,
    CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, Ellipse, EndPaint, FillRect, GetDIBits,
    GetStockObject, GetTextExtentPoint32W, InvalidateRect, SelectObject, SetBkMode,
    SetTextCharacterExtra, SetTextColor, SetWindowRgn, TextOutW, UpdateWindow, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET,
    DIB_RGB_COLORS, DRAW_TEXT_FORMAT, FF_DONTCARE, FW_NORMAL, FW_SEMIBOLD, HDC, HFONT, HGDIOBJ,
    NULL_BRUSH, OUT_DEFAULT_PRECIS, PAINTSTRUCT, PS_SOLID, RGN_AND, SRCCOPY, TRANSPARENT,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::config::{
    Align, Config, Edge, Indicator, Lang, LaunchMode, Layer, Theme, UiTheme, SEP_COLORS,
};
use crate::WM_APP_SETTING;

pub const TAB_POSITION: u32 = 1;
pub const TAB_PANEL: u32 = 2;
pub const TAB_ICONS: u32 = 3;
pub const TAB_GENERAL: u32 = 4;

const WIN_W: f32 = 600.0;
const HEADER_H: f32 = 58.0;
const ROW_H: f32 = 50.0;
const GROUP_H: f32 = 34.0;
const PAD: f32 = 24.0;
const LABEL_W: f32 = 196.0;
const TAB_W: f32 = 122.0;

// ---- тёмная палитра (значения по умолчанию)
const BG: u32 = 0x1E1E24;
const HEADER: u32 = 0x2C2C36;
const CARD: u32 = 0x2A2A33;
const CARD_HOVER: u32 = 0x34343F;
const TEXT: u32 = 0xECECF2;
const DIM: u32 = 0x9A9AA8;
const GROUP_TEXT: u32 = 0x8E8E9E;
const GROUP_LINE: u32 = 0x3C3C48;
const ACCENT: u32 = 0x059C93;
const TRACK: u32 = 0x3C3C48;
const TAB_BG: u32 = 0x262630;
const TAB_STROKE: u32 = 0x5A5A66;
const TAB_SEP: u32 = 0x4C4C58;

#[derive(Clone, Copy)]
struct Pal {
    header: u32,
    bg: u32,
    card: u32,
    card_hover: u32,
    text: u32,
    dim: u32,
    group_text: u32,
    group_line: u32,
    accent: u32,
    track: u32,
    tab_bg: u32,
    tab_stroke: u32,
    tab_sep: u32,
}

fn palette(light: bool) -> Pal {
    if light {
        Pal {
            header: 0xECECF1,
            bg: 0xF7F7FA,
            card: 0xFFFFFF,
            card_hover: 0xEFEFF4,
            text: 0x1B1B21,
            dim: 0x6A6A78,
            group_text: 0x84848F,
            group_line: 0xE2E2EA,
            accent: 0x059C93,
            track: 0xDCDCE4,
            tab_bg: 0xE9E9EF,
            tab_stroke: 0xB9B9C6,
            tab_sep: 0xCFCFD9,
        }
    } else {
        Pal {
            header: HEADER,
            bg: BG,
            card: CARD,
            card_hover: CARD_HOVER,
            text: TEXT,
            dim: DIM,
            group_text: GROUP_TEXT,
            group_line: GROUP_LINE,
            accent: ACCENT,
            track: TRACK,
            tab_bg: TAB_BG,
            tab_stroke: TAB_STROKE,
            tab_sep: TAB_SEP,
        }
    }
}

thread_local! {
    static LIGHT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn p() -> Pal {
    palette(LIGHT.with(|c| c.get()))
}

fn rgb(c: u32) -> COLORREF {
    COLORREF(((c & 0xFF) << 16) | (c & 0xFF00) | ((c >> 16) & 0xFF))
}

fn s(v: f32, k: f32) -> i32 {
    (v * k).round() as i32
}

// ---------------------------------------------------------------- данные

#[derive(Clone, Copy)]
struct Row {
    label: &'static str,
    kind: u32,
    slider: bool,
    header: bool,
}

fn item(label: &'static str, kind: u32, slider: bool) -> Row {
    Row { label, kind, slider, header: false }
}

fn group(label: &'static str) -> Row {
    Row { label, kind: 0, slider: false, header: true }
}

pub struct Settings {
    pub cfg: Config,
    pub tab: u32,
    pub dragging: Option<u32>,
    pub hwnd: HWND,
    pub dock: HWND,
    pub k: f32,
    /// Настройка, чей список сейчас открыт.
    pub drop_kind: u32,
    /// Перетаскивание окна: смещение курсора внутри окна.
    pub moving: Option<(i32, i32)>,
}

fn tab_rows(tab: u32) -> Vec<Row> {
    match tab {
        TAB_GENERAL => vec![
            item("Interface theme", 20, false),
            item("Language", 21, false),
            item("Autostart", 22, false),
        ],
        TAB_POSITION => vec![
            item("Monitor", 13, false),
            item("Position", 4, false),
            item("Position", 1, false),
            item("Alignment", 23, true),
            item("Edge offset", 3, true),
        ],
        TAB_PANEL => vec![
            item("Panel color", 5, false),
            item("Background opacity", 6, true),
            item("Corner radius", 7, true),
            item("Padding (width)", 11, true),
            item("Padding (height)", 12, true),
            item("Open apps", 26, false),
            item("Activity indicator", 24, false),
            item("App launch", 25, false),
        ],
        _ => vec![
            group("Icons"),
            item("Size", 8, true),
            item("Spacing", 10, true),
            group("Effect"),
            item("Magnification", 9, true),
            item("Reaction speed", 14, true),
            group("Separator"),
            item("Thickness", 15, true),
            item("Opacity", 16, true),
            item("Color", 17, false),
            item("Spacing", 18, true),
        ],
    }
}

fn window_width(k: f32) -> i32 {
    s(WIN_W, k)
}

fn rows_layout(tab: u32, k: f32) -> Vec<(i32, i32)> {
    let mut y = s(HEADER_H, k) + s(PAD, k);
    let mut out = Vec::new();
    for row in tab_rows(tab) {
        let h = if row.header { s(GROUP_H, k) } else { s(ROW_H, k) };
        out.push((y, h));
        y += h;
    }
    out
}

fn window_height(tab: u32, k: f32) -> i32 {
    match rows_layout(tab, k).last() {
        Some((y, h)) => y + h + s(PAD, k),
        None => s(HEADER_H, k) + s(PAD, k),
    }
}

fn control_rect(tab: u32, index: usize, k: f32) -> (i32, i32, i32, i32) {
    if tab_rows(tab).get(index).map(|r| r.header).unwrap_or(true) {
        return (0, 0, 0, 0);
    }
    let (y, _) = rows_layout(tab, k)[index];
    let x = s(PAD, k) + s(LABEL_W, k);
    (x, y + s(7.0, k), window_width(k) - x - s(PAD, k), s(32.0, k))
}

fn slider_rect(tab: u32, index: usize, k: f32) -> (i32, i32, i32, i32) {
    let (x, y, w, h) = control_rect(tab, index, k);
    (x, y + h / 2 - s(3.0, k), w - s(66.0, k), s(6.0, k))
}

fn tab_rects(k: f32) -> [(u32, i32); 4] {
    let w = s(TAB_W, k);
    // группа прижата к кнопке закрытия с тем же зазором, что и кнопка к краю
    let start = window_width(k) - s(30.0, k) - s(18.0, k) * 2 - w * 4;
    [
        (TAB_POSITION, start),
        (TAB_PANEL, start + w),
        (TAB_ICONS, start + w * 2),
        (TAB_GENERAL, start + w * 3),
    ]
}

fn close_rect(k: f32) -> (i32, i32, i32, i32) {
    let side = s(30.0, k);
    (window_width(k) - side - s(18.0, k), s(12.0, k), side, side)
}

fn tab_title(id: u32) -> &'static str {
    match id {
        TAB_POSITION => "Position",
        TAB_PANEL => "Panel",
        TAB_ICONS => "Icons",
        _ => "General",
    }
}

fn options(kind: u32) -> Vec<(String, i32)> {
    match kind {
        1 => vec![
            ("Bottom".into(), 0),
            ("Top".into(), 1),
            ("Left".into(), 2),
            ("Right".into(), 3),
        ],
        2 => vec![("Start".into(), 0), ("Center".into(), 1), ("End".into(), 2)],
        26 => vec![
            ("Hide".into(), 0),
            ("Show".into(), 1),
        ],
        24 => vec![
            ("Off".into(), 0),
            ("White".into(), 1),
            ("Black".into(), 2),
        ],
        25 => vec![
            ("Single session".into(), 0),
            ("Multiple sessions".into(), 1),
        ],
        4 => vec![
            ("On desktop".into(), 0),
            ("Always on top".into(), 1),
        ],
        5 => vec![
            ("Black".into(), 0),
            ("White".into(), 1),
            ("Graphite".into(), 2),
        ],
        13 => crate::monitors::labels()
            .into_iter()
            .enumerate()
            .map(|(i, label)| (label, i as i32))
            .collect(),
        17 => SEP_COLORS
            .iter()
            .enumerate()
            .map(|(i, (_, name))| ((*name).to_string(), i as i32))
            .collect(),
        20 => vec![
            ("Dark".into(), 0),
            ("Light".into(), 1),
            ("System".into(), 2),
        ],
        21 => crate::i18n::languages()
            .into_iter()
            .enumerate()
            .map(|(i, (label, _))| (label, i as i32))
            .collect(),
        22 => vec![("Yes".into(), 0), ("No".into(), 1)],
        _ => Vec::new(),
    }
}

fn current(kind: u32, cfg: &Config) -> i32 {
    match kind {
        1 => match cfg.edge {
            Edge::Bottom => 0,
            Edge::Top => 1,
            Edge::Left => 2,
            Edge::Right => 3,
        },
        2 => match cfg.align {
            Align::Start => 0,
            Align::Center => 1,
            Align::End => 2,
        },
        3 => cfg.offset,
        23 => cfg.align_shift,
        26 => cfg.show_open_apps as i32,
        24 => match cfg.indicator {
            Indicator::None => 0,
            Indicator::White => 1,
            Indicator::Black => 2,
        },
        25 => match cfg.launch {
            LaunchMode::Single => 0,
            LaunchMode::Multi => 1,
        },
        4 => match cfg.layer {
            Layer::Top => 1,
            _ => 0,
        },
        5 => match cfg.theme {
            Theme::Dark => 0,
            Theme::Light => 1,
            Theme::Slate => 2,
        },
        6 => ((255.0 - cfg.opacity as f32) / 255.0 * 100.0) as i32,
        7 => cfg.radius as i32,
        8 => cfg.icon_size as i32,
        9 => (cfg.magnify * 100.0).round() as i32,
        10 => (cfg.spacing * 100.0).round() as i32,
        11 => cfg.pad_x as i32,
        12 => cfg.pad_y as i32,
        13 => cfg.monitor as i32,
        14 => cfg.react as i32,
        15 => cfg.sep_thick as i32,
        16 => cfg.sep_alpha as i32,
        17 => SEP_COLORS
            .iter()
            .position(|(c, _)| *c == cfg.sep_color)
            .unwrap_or(1) as i32,
        18 => cfg.sep_pad as i32,
        20 => match cfg.ui_theme {
            UiTheme::Dark => 0,
            UiTheme::Light => 1,
            UiTheme::System => 2,
        },
        21 => crate::i18n::languages()
            .iter()
            .position(|(_, lang)| *lang == cfg.lang)
            .unwrap_or(0) as i32,
        22 => {
            if crate::sysui::autostart_enabled() {
                0
            } else {
                1
            }
        }
        _ => 0,
    }
}

fn range(kind: u32) -> (i32, i32) {
    match kind {
        3 => (0, 200),
        23 => (-100, 100),
        6 | 14 | 16 => (0, 100),
        7 => (0, 50),
        8 => (24, 128),
        9 => (100, 250),
        10 => (0, 80),
        11 => (0, 80),
        12 => (0, 40),
        15 => (1, 12),
        18 => (-30, 30),
        _ => (0, 100),
    }
}

fn value_text(kind: u32, v: i32) -> String {
    match kind {
        3 | 8 | 11 | 12 | 15 => format!("{v} px"),
        6 | 7 | 10 | 14 | 16 => format!("{v} %"),
        9 => format!("{:.1}×", v as f32 / 100.0),
        18 => {
            if v > 0 {
                format!("+{v} px")
            } else {
                format!("{v} px")
            }
        }
        23 => {
            if v > 0 {
                format!("+{v} %")
            } else {
                format!("{v} %")
            }
        }
        _ => format!("{v}"),
    }
}

fn localize_monitor(label: String, lang: &Lang, kind: u32) -> String {
    if kind != 13 || *lang == Lang::Ru {
        return label;
    }
    label
        .replace("Основной монитор", "Primary monitor")
        .replace("Монитор ", "Monitor ")
        .replace(" — основной", " — primary")
}

fn selected_label(kind: u32, cfg: &Config) -> String {
    let cur = current(kind, cfg);
    options(kind)
        .into_iter()
        .find(|(_, v)| *v == cur)
        .map(|(label, _)| localize_monitor(crate::i18n::t(&cfg.lang, &label), &cfg.lang, kind))
        .unwrap_or_else(|| value_text(kind, cur))
}

fn apply_value(state: &mut Settings, kind: u32, value: i32) {
    match kind {
        1 => {
            state.cfg.edge = match value {
                0 => Edge::Bottom,
                1 => Edge::Top,
                2 => Edge::Left,
                _ => Edge::Right,
            }
        }
        2 => {
            state.cfg.align = match value {
                0 => Align::Start,
                1 => Align::Center,
                _ => Align::End,
            }
        }
        3 => state.cfg.offset = value.clamp(0, 200),
        23 => {
            // ползунок центрирования: 0 — ровно по центру
            state.cfg.align = Align::Center;
            state.cfg.align_shift = value.clamp(-100, 100);
        }
        26 => {
            state.cfg.show_open_apps = value == 1;
        }
        24 => {
            state.cfg.indicator = match value {
                0 => Indicator::None,
                1 => Indicator::White,
                _ => Indicator::Black,
            }
        }
        25 => {
            state.cfg.launch = if value == 1 {
                LaunchMode::Multi
            } else {
                LaunchMode::Single
            }
        }
        4 => state.cfg.layer = if value == 1 { Layer::Top } else { Layer::Bottom },
        5 => {
            state.cfg.theme = match value {
                0 => Theme::Dark,
                1 => Theme::Light,
                _ => Theme::Slate,
            }
        }
        6 => {
            let transparency = value.clamp(0, 100) as f32 / 100.0;
            state.cfg.opacity = ((1.0 - transparency) * 255.0).round().clamp(0.0, 255.0) as u8;
        }
        7 => state.cfg.radius = value.clamp(0, 50) as u8,
        8 => state.cfg.icon_size = value.clamp(24, 128) as u32,
        9 => state.cfg.magnify = (value as f32 / 100.0).clamp(1.0, 2.5),
        10 => state.cfg.spacing = (value as f32 / 100.0).clamp(0.0, 0.8),
        11 => state.cfg.pad_x = value.clamp(0, 80) as u32,
        12 => state.cfg.pad_y = value.clamp(0, 40) as u32,
        13 => state.cfg.monitor = value.max(0) as u32,
        14 => state.cfg.react = value.clamp(0, 100) as u32,
        15 => state.cfg.sep_thick = value.clamp(1, 12) as u32,
        16 => state.cfg.sep_alpha = value.clamp(0, 100) as u8,
        17 => {
            let index = value.clamp(0, SEP_COLORS.len() as i32 - 1) as usize;
            state.cfg.sep_color = SEP_COLORS[index].0;
        }
        18 => state.cfg.sep_pad = value.clamp(-30, 30),
        20 => {
            state.cfg.ui_theme = match value {
                0 => UiTheme::Dark,
                1 => UiTheme::Light,
                _ => UiTheme::System,
            }
        }
        21 => {
            if let Some((_, lang)) = crate::i18n::languages().get(value.max(0) as usize) {
                state.cfg.lang = lang.clone();
            }
        }
        22 => {}
        _ => {}
    }

    let packed = ((kind as isize) << 16) | (value as isize & 0xFFFF);
    unsafe {
        let _ = PostMessageW(Some(state.dock), WM_APP_SETTING, WPARAM(0), LPARAM(packed));
    }
}

// ---------------------------------------------------------------- рисование

fn rc(x: i32, y: i32, w: i32, h: i32) -> RECT {
    RECT { left: x, top: y, right: x + w, bottom: y + h }
}

unsafe fn fill_round(hdc: HDC, x: i32, y: i32, w: i32, h: i32, r: i32, color: u32) {
    // сглаженные края: 4x4 подвыборки в DIB + AlphaBlend
    crate::menu::fill_round_rect(hdc, &RECT { left: x, top: y, right: x + w, bottom: y + h }, r, rgb(color).0);
}

unsafe fn rect_fill(hdc: HDC, x: i32, y: i32, w: i32, h: i32, color: u32) {
    fill_round(hdc, x, y, w, h, 0, color);
}

unsafe fn circle(hdc: HDC, cx: i32, cy: i32, r: i32, color: u32) {
    crate::menu::fill_circle(hdc, cx, cy, r, rgb(color).0);
}

/// Обводка круга в 1 px.
unsafe fn ring(hdc: HDC, cx: i32, cy: i32, r: i32, color: u32) {
    let pen = CreatePen(PS_SOLID, 1, rgb(color));
    let old_pen = SelectObject(hdc, HGDIOBJ(pen.0));
    let old_brush = SelectObject(hdc, GetStockObject(NULL_BRUSH));
    let _ = Ellipse(hdc, cx - r, cy - r, cx + r, cy + r);
    SelectObject(hdc, old_brush);
    SelectObject(hdc, old_pen);
    let _ = DeleteObject(HGDIOBJ(pen.0));
}

unsafe fn triangle(hdc: HDC, cx: i32, cy: i32, r: i32, color: u32) {
    // сглаженный треугольник (4x4 подвыборки, DIB + AlphaBlend)
    let pts = [
        (cx as f32 - r as f32, cy as f32 - r as f32 / 2.0),
        (cx as f32 + r as f32, cy as f32 - r as f32 / 2.0),
        (cx as f32, cy as f32 + r as f32),
    ];
    crate::menu::fill_polygon(hdc, &pts, rgb(color).0);
}

unsafe fn make_font(size: i32, bold: bool) -> HFONT {
    CreateFontW(
        -size,
        0,
        0,
        0,
        if bold { FW_SEMIBOLD.0 as i32 } else { FW_NORMAL.0 as i32 },
        0,
        0,
        0,
        DEFAULT_CHARSET,
        OUT_DEFAULT_PRECIS,
        CLIP_DEFAULT_PRECIS,
        CLEARTYPE_QUALITY,
        FF_DONTCARE.0 as u32,
        w!("Segoe UI"),
    )
}

thread_local! {
    static INK: RefCell<HashMap<(String, i32), (i32, i32)>> = RefCell::new(HashMap::new());
}

unsafe fn ink_metrics(hdc: HDC, font: HFONT, txt: &str, size: i32) -> (i32, i32) {
    if let Some(v) = INK.with(|c| c.borrow().get(&(txt.to_string(), size)).copied()) {
        return v;
    }
    let w = 600;
    let h = 120;
    let mem = CreateCompatibleDC(Some(hdc));
    let bmp = CreateBitmap(w, h, 1, 32, None);
    let old_bmp = SelectObject(mem, HGDIOBJ(bmp.0));
    let old_font = SelectObject(mem, HGDIOBJ(font.0));
    let black = CreateSolidBrush(rgb(0x000000));
    let rect = RECT { left: 0, top: 0, right: w, bottom: h };
    FillRect(mem, &rect, black);
    let _ = DeleteObject(HGDIOBJ(black.0));
    let _ = SetBkMode(mem, TRANSPARENT);
    let _ = SetTextColor(mem, rgb(0xFFFFFF));
    let buf: Vec<u16> = txt.encode_utf16().collect();
    let _ = TextOutW(mem, 0, 0, &buf);
    let mut bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut data = vec![0u8; (w * h * 4) as usize];
    let lines = GetDIBits(
        mem,
        bmp,
        0,
        h as u32,
        Some(data.as_mut_ptr() as *mut c_void),
        &mut bmi,
        DIB_RGB_COLORS,
    );
    let mut top = -1i32;
    let mut bottom = -1i32;
    if lines > 0 {
        for y in 0..h {
            let mut hit = false;
            for x in 0..w {
                let idx = ((y * w + x) * 4) as usize;
                if data[idx] > 24 || data[idx + 1] > 24 || data[idx + 2] > 24 {
                    hit = true;
                    break;
                }
            }
            if hit {
                if top < 0 {
                    top = y;
                }
                bottom = y;
            }
        }
    }
    if top < 0 {
        top = 0;
        bottom = size;
    }
    SelectObject(mem, old_font);
    SelectObject(mem, old_bmp);
    let _ = DeleteObject(HGDIOBJ(bmp.0));
    let _ = DeleteDC(mem);
    let result = (top, bottom - top + 1);
    INK.with(|c| c.borrow_mut().insert((txt.to_string(), size), result));
    result
}

/// Текст: 0 — по центру, 1 — слева, 2 — справа; по вертикали — по заглавным.
unsafe fn draw_text(
    hdc: HDC,
    rect: RECT,
    txt: &str,
    size: i32,
    color: u32,
    bold: bool,
    align: i32,
) {
    let font = make_font(size, bold);
    let old = SelectObject(hdc, HGDIOBJ(font.0));
    let _ = SetBkMode(hdc, TRANSPARENT);
    let _ = SetTextColor(hdc, rgb(color));
    let (cap_top, cap_h) = ink_metrics(hdc, font, "Н", size);
    let y = rect.top + ((rect.bottom - rect.top) - cap_h) / 2 - cap_top;
    let mut r = RECT { left: rect.left, top: y, right: rect.right, bottom: rect.bottom };
    let format: DRAW_TEXT_FORMAT = match align {
        1 => DRAW_TEXT_FORMAT(0x0000 | 0x0020),
        2 => DRAW_TEXT_FORMAT(0x0002 | 0x0020),
        _ => DRAW_TEXT_FORMAT(0x0001 | 0x0020),
    };
    let mut buf: Vec<u16> = txt.encode_utf16().collect();
    DrawTextW(hdc, &mut buf, &mut r, format);
    SelectObject(hdc, old);
    let _ = DeleteObject(HGDIOBJ(font.0));
}

/// Одиночный глиф (например, «×») центрируется по своим «чернилам».
unsafe fn draw_glyph(hdc: HDC, rect: RECT, txt: &str, size: i32, color: u32) {
    let font = make_font(size, false);
    let old = SelectObject(hdc, HGDIOBJ(font.0));
    let _ = SetBkMode(hdc, TRANSPARENT);
    let _ = SetTextColor(hdc, rgb(color));
    let (ink_top, ink_h) = ink_metrics(hdc, font, txt, size);
    let y = rect.top + ((rect.bottom - rect.top) - ink_h) / 2 - ink_top;
    let mut r = RECT { left: rect.left, top: y, right: rect.right, bottom: rect.bottom };
    let mut buf: Vec<u16> = txt.encode_utf16().collect();
    DrawTextW(hdc, &mut buf, &mut r, DRAW_TEXT_FORMAT(0x0001 | 0x0020));
    SelectObject(hdc, old);
    let _ = DeleteObject(HGDIOBJ(font.0));
}

unsafe fn paint_tabs(hdc: HDC, state: &Settings, k: f32, w: i32, h: i32) {
    rect_fill(hdc, 0, 0, w, h, p().bg);
    fill_round(hdc, 0, 0, w, s(HEADER_H, k), s(12.0, k), p().header);
    rect_fill(hdc, 0, s(HEADER_H, k) - s(12.0, k), w, s(12.0, k), p().header);

    let tab_size = s(16.0, k);
    let tab_w = s(TAB_W, k);
    let tab_h = s(34.0, k);
    let tab_y = s(12.0, k);
    let tabs = tab_rects(k);
    let radius = s(4.0, k);
    let group_x = tabs[0].1;
    let group_w = tab_w * 4;
    let line = 1;

    fill_round(hdc, group_x, tab_y, group_w, tab_h, radius, p().tab_stroke);
    fill_round(
        hdc,
        group_x + line,
        tab_y + line,
        group_w - line * 2,
        tab_h - line * 2,
        radius - line,
        p().tab_bg,
    );

    for (id, x) in tabs.iter() {
        let active = state.tab == *id;
        if active {
            let inner = CreateRoundRectRgn(
                group_x + line,
                tab_y + line,
                group_x + group_w - line + 1,
                tab_y + tab_h - line + 1,
                (radius - line) * 2,
                (radius - line) * 2,
            );
            let seg = CreateRectRgn(*x, tab_y + line, *x + tab_w, tab_y + tab_h - line);
            let clip = CreateRectRgn(0, 0, 0, 0);
            CombineRgn(Some(clip), Some(seg), Some(inner), RGN_AND);
            let brush = CreateSolidBrush(rgb(p().tab_stroke));
            let _ = windows::Win32::Graphics::Gdi::FillRgn(hdc, clip, brush);
            let _ = DeleteObject(HGDIOBJ(clip.0));
            let _ = DeleteObject(HGDIOBJ(seg.0));
            let _ = DeleteObject(HGDIOBJ(inner.0));
            let _ = DeleteObject(HGDIOBJ(brush.0));
        }
        draw_text(
            hdc,
            rc(*x, tab_y, tab_w, tab_h),
            &crate::i18n::t(&state.cfg.lang, tab_title(*id)),
            tab_size,
            if active { p().text } else { p().dim },
            false,
            0,
        );
    }

    for (index, (_, x)) in tabs.iter().enumerate() {
        if index > 0 {
            rect_fill(hdc, *x - line, tab_y + line + 1, line, tab_h - (line + 1) * 2, p().tab_sep);
        }
    }
}

unsafe fn paint_rows(hdc: HDC, state: &Settings, k: f32) {
    for (i, row) in tab_rows(state.tab).iter().enumerate() {
        let (rx, ry, rw, rh) = control_rect(state.tab, i, k);
        let size = s(16.0, k);

        if row.header {
            let (hy, hh) = rows_layout(state.tab, k)[i];
            let spaced = crate::i18n::t(&state.cfg.lang, row.label).to_uppercase();
            let size = s(12.0, k);
            let extra = s(0.7, k).max(1);
            let font = make_font(size, false);
            let old_font = SelectObject(hdc, HGDIOBJ(font.0));
            let wide: Vec<u16> = spaced.encode_utf16().collect();
            let mut extent = SIZE::default();
            let _ = GetTextExtentPoint32W(hdc, &wide, &mut extent);
            SelectObject(hdc, old_font);
            let _ = DeleteObject(HGDIOBJ(font.0));

            let text_w = extent.cx + extra * (wide.len() as i32 - 1).max(0);
            let center = s(WIN_W, k) / 2;
            let half = text_w / 2;
            let gap = s(12.0, k);
            let line_y = hy + (hh - s(6.0, k)) / 2;

            let left_end = center - half - gap;
            if left_end > s(PAD, k) {
                rect_fill(hdc, s(PAD, k), line_y, left_end - s(PAD, k), 1, p().group_line);
            }
            let right_start = center + half + gap;
            let right_end = s(WIN_W, k) - s(PAD, k);
            if right_end > right_start {
                rect_fill(hdc, right_start, line_y, right_end - right_start, 1, p().group_line);
            }

            let prev = SetTextCharacterExtra(hdc, extra);
            draw_text(
                hdc,
                rc(s(PAD, k), hy, s(WIN_W, k) - s(PAD, k) * 2, hh - s(6.0, k)),
                &spaced,
                size,
                p().group_text,
                false,
                0,
            );
            let _ = SetTextCharacterExtra(hdc, prev);
            continue;
        }

        draw_text(
            hdc,
            rc(s(PAD, k), ry, s(LABEL_W, k) - s(14.0, k), rh),
            &crate::i18n::t(&state.cfg.lang, row.label),
            size,
            p().text,
            false,
            2,
        );

        if row.slider {
            let (min, max) = range(row.kind);
            let val = current(row.kind, &state.cfg).clamp(min, max);
            let (sx, sy, sw, sh) = slider_rect(state.tab, i, k);
            let t = if max > min {
                (val - min) as f32 / (max - min) as f32
            } else {
                0.0
            };
            let knob = sx + (t * sw as f32) as i32;
            fill_round(hdc, sx, sy, sw, sh, sh / 2, p().track);
            fill_round(hdc, sx, sy, (knob - sx).max(2), sh, sh / 2, p().accent);
            circle(hdc, knob, sy + sh / 2, s(8.0, k), p().accent);
            draw_text(
                hdc,
                rc(rx, ry, rw - s(4.0, k), rh),
                &value_text(row.kind, val),
                size,
                p().dim,
                false,
                2,
            );
        } else {
            fill_round(hdc, rx, ry, rw, rh, s(8.0, k), p().card);
            draw_text(
                hdc,
                rc(rx + s(12.0, k), ry, rw - s(44.0, k), rh),
                &selected_label(row.kind, &state.cfg),
                size,
                p().text,
                false,
                1,
            );
            triangle(hdc, rx + rw - s(18.0, k), ry + rh / 2, s(6.0, k), p().dim);
        }
    }
}

unsafe fn paint(hwnd: HWND, state: &Settings) {
    let light_now = crate::ui_light(&state.cfg);
    LIGHT.with(|c| c.set(light_now));
    let dark_flag = if light_now { 0i32 } else { 1i32 };
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_USE_IMMERSIVE_DARK_MODE,
        &dark_flag as *const i32 as *const _,
        std::mem::size_of::<i32>() as u32,
    );
    let frame = COLORREF(0xFFFFFFFE);
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_BORDER_COLOR,
        &frame as *const COLORREF as *const _,
        std::mem::size_of::<COLORREF>() as u32,
    );

    let k = state.k;
    let mut ps = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut ps);
    if hdc.is_invalid() {
        return;
    }
    let mut client = RECT::default();
    let _ = GetClientRect(hwnd, &mut client);
    let w = client.right;
    let h = client.bottom;

    let mem = CreateCompatibleDC(Some(hdc));
    let canvas = CreateCompatibleBitmap(hdc, w, h);
    let old_bmp = SelectObject(mem, HGDIOBJ(canvas.0));

    paint_tabs(mem, state, k, w, h);
    paint_rows(mem, state, k);

    let (cx, cy, cw, ch) = close_rect(k);
    circle(mem, cx + cw / 2, cy + ch / 2, cw / 2, p().card_hover);
    ring(mem, cx + cw / 2, cy + ch / 2, cw / 2 - 1, p().tab_stroke);
    draw_glyph(mem, rc(cx, cy, cw, ch), "×", s(20.0, k), p().text);

    let _ = BitBlt(hdc, 0, 0, w, h, Some(mem), 0, 0, SRCCOPY);
    SelectObject(mem, old_bmp);
    let _ = DeleteObject(HGDIOBJ(canvas.0));
    let _ = DeleteDC(mem);
    let _ = EndPaint(hwnd, &ps);
}

/// Список значений — тем же меню, что и у дока.
unsafe fn show_dropdown(parent: HWND, tab: u32, kind: u32, index: usize, k: f32, lang: Lang, light: bool) {
    let opts = options(kind);
    if opts.is_empty() {
        return;
    }
    let entries: Vec<crate::menu::Entry> = opts
        .iter()
        .enumerate()
        .map(|(i, (label, _))| crate::menu::Entry::Item {
            id: i,
            label: localize_monitor(crate::i18n::t(&lang, &label), &lang, kind),
        })
        .collect();
    let (cx, cy, cw, ch) = control_rect(tab, index, k);
    let mut pt = POINT { x: cx, y: cy + ch + s(4.0, k) };
    let _ = ClientToScreen(parent, &mut pt);
    let _ = crate::menu::show_below_sized(parent, entries, pt.x, pt.y, cw, light);
}

// ---------------------------------------------------------------- окно

unsafe fn switch_tab(hwnd: HWND, state: &mut Settings, tab: u32) {
    state.tab = tab;
    let mut r = RECT::default();
    let _ = GetWindowRect(hwnd, &mut r);
    let w = window_width(state.k);
    let h = window_height(tab, state.k);
    let _ = SetWindowPos(hwnd, None, r.left, r.top, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
    let region = CreateRoundRectRgn(0, 0, w + 1, h + 1, s(12.0, state.k), s(12.0, state.k));
    let _ = SetWindowRgn(hwnd, Some(region), true);
    let _ = InvalidateRect(Some(hwnd), None, false);
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Settings;
    let state = if ptr.is_null() { None } else { Some(&mut *ptr) };

    match msg {
        WM_PAINT => {
            if let Some(state) = state {
                paint(hwnd, state);
            }
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_COMMAND => {
            // выбор из списка: меню присылает индекс пункта
            if let Some(state) = state {
                let kind = state.drop_kind;
                if kind != 0 {
                    let index = wparam.0;
                    let opts = options(kind);
                    if let Some((_, value)) = opts.get(index) {
                        let value = *value;
                        apply_value(state, kind, value);
                    }
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            if let Some(state) = state {
                let k = state.k;
                let (cx, cy, cw, ch) = close_rect(k);
                if x >= cx && x <= cx + cw && y >= cy && y <= cy + ch {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                    return LRESULT(0);
                }
                for (id, tx) in tab_rects(k) {
                    if x >= tx
                        && x <= tx + s(TAB_W, k)
                        && y >= s(12.0, k)
                        && y <= s(12.0, k) + s(34.0, k)
                    {
                        switch_tab(hwnd, state, id);
                        return LRESULT(0);
                    }
                }
                // пустое место в шапке — тащим окно
                if y < s(HEADER_H, k) {
                    let mut pt = POINT::default();
                    if GetCursorPos(&mut pt).is_ok() {
                        let mut wr = RECT::default();
                        let _ = GetWindowRect(hwnd, &mut wr);
                        state.moving = Some((pt.x - wr.left, pt.y - wr.top));
                        let _ = SetCapture(hwnd);
                    }
                    return LRESULT(0);
                }
                for (i, row) in tab_rows(state.tab).iter().enumerate() {
                    if row.header {
                        continue;
                    }
                    let (rx, ry, rw, rh) = control_rect(state.tab, i, k);
                    if x < rx || x > rx + rw || y < ry || y > ry + rh {
                        continue;
                    }
                    if row.slider {
                        state.dragging = Some(row.kind);
                        let (sx, _, sw, _) = slider_rect(state.tab, i, k);
                        let (min, max) = range(row.kind);
                        let t = ((x - sx) as f32 / sw as f32).clamp(0.0, 1.0);
                        let v = min + ((max - min) as f32 * t).round() as i32;
                        if v != current(row.kind, &state.cfg) {
                            apply_value(state, row.kind, v);
                            let _ = InvalidateRect(Some(hwnd), None, false);
                        }
                    } else {
                        state.drop_kind = row.kind;
                        show_dropdown(hwnd, state.tab, row.kind, i, k, state.cfg.lang.clone(), crate::ui_light(&state.cfg));
                    }
                    return LRESULT(0);
                }
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if let Some(state) = state {
                if let Some((ox, oy)) = state.moving {
                    let mut pt = POINT::default();
                    if GetCursorPos(&mut pt).is_ok() {
                        let _ = SetWindowPos(
                            hwnd,
                            None,
                            pt.x - ox,
                            pt.y - oy,
                            0,
                            0,
                            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                        );
                    }
                    return LRESULT(0);
                }
                if let Some(kind) = state.dragging {
                    let k = state.k;
                    let x = (lparam.0 & 0xFFFF) as i16 as i32;
                    if let Some(i) = tab_rows(state.tab).iter().position(|r| r.kind == kind) {
                        let (sx, _, sw, _) = slider_rect(state.tab, i, k);
                        let (min, max) = range(kind);
                        let t = ((x - sx) as f32 / sw as f32).clamp(0.0, 1.0);
                        let v = min + ((max - min) as f32 * t).round() as i32;
                        if v != current(kind, &state.cfg) {
                            apply_value(state, kind, v);
                            let _ = InvalidateRect(Some(hwnd), None, false);
                        }
                    }
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if let Some(state) = state {
                state.dragging = None;
                state.moving = None;
                let _ = ReleaseCapture();
            }
            LRESULT(0)
        }
        WM_DPICHANGED => {
            if let Some(state) = state {
                let dpi = (wparam.0 & 0xFFFF) as u32;
                state.k = if dpi > 0 { dpi as f32 / 96.0 } else { 1.0 };
                let suggested = lparam.0 as *const RECT;
                if !suggested.is_null() {
                    let r = *suggested;
                    let w = window_width(state.k);
                    let h = window_height(state.tab, state.k);
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        r.left,
                        r.top,
                        w,
                        h,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                    let region =
                        CreateRoundRectRgn(0, 0, w + 1, h + 1, s(12.0, state.k), s(12.0, state.k));
                    let _ = SetWindowRgn(hwnd, Some(region), true);
                }
                let _ = InvalidateRect(Some(hwnd), None, true);
            }
            LRESULT(0)
        }
        WM_NCHITTEST => LRESULT(HTCLIENT as isize),
        WM_CLOSE => {
            let _ = ShowWindow(hwnd, SW_HIDE);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

pub unsafe fn open(dock: HWND, owner: HINSTANCE) -> HWND {
    if let Some(hwnd) = existing() {
        let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
        let _ = SetForegroundWindow(hwnd);
        return hwnd;
    }

    let class = w!("BumDockSettings");
    let wc = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(wndproc),
        hInstance: owner,
        hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
        lpszClassName: class,
        ..Default::default()
    };
    RegisterClassW(&wc);

    let cfg = Config::load();
    let tab = TAB_POSITION;
    // DPI берём у целевого монитора до создания окна: окно, созданное на
    // основном, при переносе получает WM_DPICHANGED, а старые w/h ниже
    // обрезали его регионом до размеров под DPI основного.
    let wa = crate::monitors::work_of(cfg.monitor);
    let k = crate::monitors::dpi_of(cfg.monitor) as f32 / 96.0;
    let w = window_width(k);
    let h = window_height(tab, k);
    let x = wa.left + (wa.right - wa.left - w) / 2;
    let y = wa.top + (wa.bottom - wa.top - h) / 2;
    let mut state = Box::new(Settings {
        cfg,
        tab,
        dragging: None,
        hwnd: HWND::default(),
        dock,
        k,
        drop_kind: 0,
        moving: None,
    });

    let hwnd = CreateWindowExW(
        WS_EX_TOOLWINDOW,
        class,
        w!("Настройки дока"),
        WS_POPUP | WS_CLIPCHILDREN,
        x,
        y,
        w,
        h,
        None,
        None,
        Some(owner),
        Some(&mut *state as *mut Settings as *const c_void),
    )
    .unwrap_or_default();
    if hwnd.is_invalid() {
        return HWND::default();
    }

    let dpi = GetDpiForWindow(hwnd);
    let k = if dpi > 0 { dpi as f32 / 96.0 } else { 1.0 };
    state.k = k;
    SetWindowLongPtrW(hwnd, GWLP_USERDATA, &mut *state as *mut Settings as isize);
    state.hwnd = hwnd;
    let light_now = crate::ui_light(&Config::load());
    std::mem::forget(state);

    let w = window_width(k);
    let h = window_height(tab, k);
    let wa = crate::monitors::work_of(Config::load().monitor);
    let x = wa.left + (wa.right - wa.left - w) / 2;
    let y = wa.top + (wa.bottom - wa.top - h) / 2;
    let _ = SetWindowPos(hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);

    let region = CreateRoundRectRgn(0, 0, w + 1, h + 1, s(12.0, k), s(12.0, k));
    let _ = SetWindowRgn(hwnd, Some(region), true);
    let corner = 2i32;
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_WINDOW_CORNER_PREFERENCE,
        &corner as *const i32 as *const _,
        std::mem::size_of::<i32>() as u32,
    );
    let dark = if light_now { 0i32 } else { 1i32 };
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_USE_IMMERSIVE_DARK_MODE,
        &dark as *const i32 as *const _,
        std::mem::size_of::<i32>() as u32,
    );
    let frame = COLORREF(0xFFFFFFFE);
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_BORDER_COLOR,
        &frame as *const COLORREF as *const _,
        std::mem::size_of::<COLORREF>() as u32,
    );

    let _ = SetWindowPos(
        hwnd,
        Some(HWND_TOPMOST),
        0,
        0,
        0,
        0,
        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
    );
    let _ = ShowWindow(hwnd, SW_SHOW);
    let _ = SetForegroundWindow(hwnd);
    let _ = UpdateWindow(hwnd);
    hwnd
}

unsafe fn existing() -> Option<HWND> {
    let mut found: Option<HWND> = None;
    unsafe extern "system" fn cb(h: HWND, l: LPARAM) -> windows::core::BOOL {
        let mut buf = [0u16; 64];
        let len = GetClassNameW(h, &mut buf) as usize;
        let name = String::from_utf16_lossy(&buf[..len]);
        if name == "BumDockSettings" && IsWindowVisible(h).as_bool() {
            let out = &mut *(l.0 as *mut Option<HWND>);
            *out = Some(h);
            return windows::core::BOOL(0);
        }
        windows::core::BOOL(1)
    }
    let _ = EnumWindows(Some(cb), LPARAM(&mut found as *mut Option<HWND> as isize));
    found
}
