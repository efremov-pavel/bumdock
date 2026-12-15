//! Собственное контекстное меню в стиле дока: карточка со скруглением,
//! подсветка пункта под курсором и вложенные подменю. Системное меню не
//! используем, чтобы вид совпадал с остальным интерфейсом.

use std::cell::RefCell;

use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWA_WINDOW_CORNER_PREFERENCE,
};
use windows::Win32::Graphics::Gdi::{
    AlphaBlend, BeginPaint, CreateCompatibleDC, CreateDIBSection, CreateFontW, CreateRoundRectRgn,
    CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, EndPaint, FillRect, FrameRect, GetDC,
    GetTextExtentPoint32W, InvalidateRect, ReleaseDC, SelectObject, SetBkMode, SetTextColor,
    SetWindowRgn, UpdateWindow, AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER,
    BLENDFUNCTION, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DIB_RGB_COLORS,
    DRAW_TEXT_FORMAT, FF_DONTCARE, FW_NORMAL, HDC, HFONT, HGDIOBJ, OUT_DEFAULT_PRECIS, PAINTSTRUCT,
    TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, GetFocus, SetFocus, VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS_NAME: windows::core::PCWSTR = w!("BumDockMenu");

const BG: u32 = 0x2A2A33;
const BORDER: u32 = 0x40404C;
const TEXT: u32 = 0xECECF2;
const HOT: u32 = 0x44444F;

const ITEM_H: f32 = 48.0;
const SEP_H: f32 = 2.0;
const PAD_TOP: f32 = 5.0;

const DT_LEFT_VCENTER: DRAW_TEXT_FORMAT = DRAW_TEXT_FORMAT(0x0000 | 0x0004 | 0x0020);

#[derive(Clone)]
pub enum Entry {
    Item { id: usize, label: String },
    /// Пункт с вложенным меню.
    Submenu { label: String, items: Vec<Entry> },
    Separator,
}

struct MenuState {
    hwnd: HWND,
    /// Масштаб, с которым окно создано (общий для отрисовки и попаданий).
    k: f32,
    entries: Vec<Entry>,
    owner: HWND,
    hot: usize,
    light: bool,
    /// Клиентские координаты пункта, к которому привязано подменю.
    anchor_y: i32,
    anchor_h: i32,
}

/// Палитра меню: тёмная или светлая.
#[derive(Clone, Copy)]
struct Palette {
    bg: u32,
    border: u32,
    text: u32,
    hot: u32,
}

fn palette(light: bool) -> Palette {
    if light {
        Palette { bg: 0xF9F9F9, border: 0xE6E6EA, text: 0x1A1A1A, hot: 0xE9E9EF }
    } else {
        Palette { bg: BG, border: BORDER, text: TEXT, hot: HOT }
    }
}

thread_local! {
    static ROOT: RefCell<Option<MenuState>> = const { RefCell::new(None) };
    static CHILD: RefCell<Option<MenuState>> = const { RefCell::new(None) };
    /// Клик, которым меню открыли, не должен его же закрывать.
    static ARMED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}


fn rgb(v: u32) -> COLORREF {
    COLORREF(((v & 0xFF) << 16) | (v & 0xFF00) | ((v >> 16) & 0xFF))
}


fn s(v: f32, k: f32) -> i32 {
    (v * k).round() as i32
}

fn entry_height(entry: &Entry, k: f32) -> i32 {
    match entry {
        Entry::Separator => s(SEP_H, k),
        _ => s(ITEM_H, k),
    }
}

fn clickable(entry: &Entry) -> bool {
    !matches!(entry, Entry::Separator)
}

/// Пункт меню под координатой y (в клиентских пикселях).
fn item_at(entries: &[Entry], y: i32, k: f32) -> Option<usize> {
    let mut top = s(PAD_TOP, k);
    for (index, entry) in entries.iter().enumerate() {
        let h = entry_height(entry, k);
        if clickable(entry) && y >= top && y < top + h {
            return Some(index);
        }
        top += h;
    }
    None
}

/// Верх пункта с указанным индексом.
fn item_top(entries: &[Entry], index: usize, k: f32) -> i32 {
    let mut top = s(PAD_TOP, k);
    for entry in entries.iter().take(index) {
        top += entry_height(entry, k);
    }
    top
}

unsafe fn make_font(size: i32) -> HFONT {
    CreateFontW(
        -size,
        0,
        0,
        0,
        FW_NORMAL.0 as i32,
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

unsafe fn measure(hdc: HDC, entries: &[Entry], k: f32) -> (i32, i32) {
    // ширина считается по фактическим отступам текста (19 px с каждой стороны)
    let pad = s(19.0, k);
    let font = make_font(s(22.0, k));
    let old = SelectObject(hdc, HGDIOBJ(font.0));
    let mut width = s(219.0, k);
    let has_submenu = entries.iter().any(|e| matches!(e, Entry::Submenu { .. }));
    for entry in entries {
        let label = match entry {
            Entry::Item { label, .. } => label,
            Entry::Submenu { label, .. } => label,
            Entry::Separator => continue,
        };
        let wide: Vec<u16> = label.encode_utf16().collect();
        let mut size = windows::Win32::Foundation::SIZE::default();
        let _ = GetTextExtentPoint32W(hdc, &wide, &mut size);
        let extra = if has_submenu { s(12.0, k) } else { 0 };
        width = width.max(size.cx + pad * 2 + extra);
    }

    SelectObject(hdc, old);
    let _ = DeleteObject(HGDIOBJ(font.0));

    let mut height = s(PAD_TOP, k) * 2;
    for entry in entries {
        height += entry_height(entry, k);
    }
    (width, height)
}

/// Состояние окна по его хэндлу.
fn with_state<T>(hwnd: HWND, f: impl FnOnce(&mut MenuState) -> T) -> Option<T> {
    let mut f = Some(f);
    let mut out = None;
    ROOT.with(|r| {
        let mut r = r.borrow_mut();
        if let Some(state) = r.as_mut() {
            if state.hwnd == hwnd {
                if let Some(func) = f.take() {
                    out = Some(func(state));
                }
            }
        }
    });
    if out.is_none() {
        CHILD.with(|c| {
            let mut c = c.borrow_mut();
            if let Some(state) = c.as_mut() {
                if state.hwnd == hwnd {
                    if let Some(func) = f.take() {
                        out = Some(func(state));
                    }
                }
            }
        });
    }
    out
}

/// Пиксель внутри прямоугольника со скруглёнными углами.
fn in_round_rect(x: f32, y: f32, w: f32, h: f32, r: f32) -> bool {
    if x < 0.0 || y < 0.0 || x > w || y > h {
        return false;
    }
    let r = r.min(w / 2.0).min(h / 2.0);
    let cx = x.clamp(r, w - r);
    let cy = y.clamp(r, h - r);
    let dx = x - cx;
    let dy = y - cy;
    dx * dx + dy * dy <= r * r
}

/// Заливает прямоугольник со скруглёнными углами со сглаживанием: пиксели
/// считаются в 32-битном DIB с альфой (4x4 подвыборки на пиксель) и
/// накладываются через AlphaBlend — края получаются ровными, без ступенек.
pub(crate) unsafe fn fill_round_rect(hdc: HDC, rect: &RECT, radius: i32, color: u32) {
    let w = rect.right - rect.left;
    let h = rect.bottom - rect.top;
    if w <= 0 || h <= 0 {
        return;
    }
    let mem = CreateCompatibleDC(Some(hdc));
    let mut info = BITMAPINFO::default();
    info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    info.bmiHeader.biWidth = w;
    info.bmiHeader.biHeight = -h;
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    info.bmiHeader.biCompression = BI_RGB.0;
    let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
    let Ok(dib) = CreateDIBSection(Some(mem), &info, DIB_RGB_COLORS, &mut bits, None, 0) else {
        let _ = DeleteDC(mem);
        return;
    };
    if bits.is_null() {
        let _ = DeleteObject(HGDIOBJ(dib.0));
        let _ = DeleteDC(mem);
        return;
    }
    let old = SelectObject(mem, HGDIOBJ(dib.0));
    let px = bits as *mut u8;
    let radius = radius.clamp(0, w.min(h) / 2);
    let r = radius as f32;
    let red = (color & 0xff) as f32;
    let green = ((color >> 8) & 0xff) as f32;
    let blue = ((color >> 16) & 0xff) as f32;
    for y in 0..h {
        for x in 0..w {
            let mut inside = 0u32;
            for sy in 0..4 {
                for sx in 0..4 {
                    let fx = x as f32 + (sx as f32 + 0.5) / 4.0;
                    let fy = y as f32 + (sy as f32 + 0.5) / 4.0;
                    if in_round_rect(fx, fy, w as f32, h as f32, r) {
                        inside += 1;
                    }
                }
            }
            if inside == 0 {
                continue;
            }
            let alpha = inside as f32 / 16.0;
            let a = (alpha * 255.0).round() as u8;
            let i = ((y * w + x) * 4) as isize;
            *px.offset(i) = (blue * alpha) as u8;
            *px.offset(i + 1) = (green * alpha) as u8;
            *px.offset(i + 2) = (red * alpha) as u8;
            *px.offset(i + 3) = a;
        }
    }
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    let _ = AlphaBlend(hdc, rect.left, rect.top, w, h, mem, 0, 0, w, h, blend);
    SelectObject(mem, old);
    let _ = DeleteObject(HGDIOBJ(dib.0));
    let _ = DeleteDC(mem);
}

/// Заливает круг со сглаживанием (4x4 подвыборки, 32-битный DIB + AlphaBlend).
pub(crate) unsafe fn fill_circle(hdc: HDC, cx: i32, cy: i32, radius: i32, color: u32) {
    if radius <= 0 {
        return;
    }
    let w = radius * 2 + 1;
    let h = w;
    let mem = CreateCompatibleDC(Some(hdc));
    let mut info = BITMAPINFO::default();
    info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    info.bmiHeader.biWidth = w;
    info.bmiHeader.biHeight = -h;
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    info.bmiHeader.biCompression = BI_RGB.0;
    let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
    let Ok(dib) = CreateDIBSection(Some(mem), &info, DIB_RGB_COLORS, &mut bits, None, 0) else {
        let _ = DeleteDC(mem);
        return;
    };
    if bits.is_null() {
        let _ = DeleteObject(HGDIOBJ(dib.0));
        let _ = DeleteDC(mem);
        return;
    }
    let old = SelectObject(mem, HGDIOBJ(dib.0));
    let px = bits as *mut u8;
    let r = radius as f32;
    let red = (color & 0xff) as f32;
    let green = ((color >> 8) & 0xff) as f32;
    let blue = ((color >> 16) & 0xff) as f32;
    for y in 0..h {
        for x in 0..w {
            let mut inside = 0u32;
            for sy in 0..4 {
                for sx in 0..4 {
                    let fx = x as f32 + (sx as f32 + 0.5) / 4.0 - radius as f32 - 0.5;
                    let fy = y as f32 + (sy as f32 + 0.5) / 4.0 - radius as f32 - 0.5;
                    if fx * fx + fy * fy <= r * r {
                        inside += 1;
                    }
                }
            }
            if inside == 0 {
                continue;
            }
            let alpha = inside as f32 / 16.0;
            let a = (alpha * 255.0).round() as u8;
            let i = ((y * w + x) * 4) as isize;
            *px.offset(i) = (blue * alpha) as u8;
            *px.offset(i + 1) = (green * alpha) as u8;
            *px.offset(i + 2) = (red * alpha) as u8;
            *px.offset(i + 3) = a;
        }
    }
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    let _ = AlphaBlend(hdc, cx - radius, cy - radius, w, h, mem, 0, 0, w, h, blend);
    SelectObject(mem, old);
    let _ = DeleteObject(HGDIOBJ(dib.0));
    let _ = DeleteDC(mem);
}

fn point_in_polygon(x: f32, y: f32, pts: &[(f32, f32)]) -> bool {
    let mut inside = false;
    let n = pts.len();
    let mut j = n - 1;
    for i in 0..n {
        let (xi, yi) = pts[i];
        let (xj, yj) = pts[j];
        if ((yi > y) != (yj > y)) && (x < (xj - xi) * (y - yi) / (yj - yi) + xi) {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Заливает многоугольник со сглаживанием (4x4 подвыборки, 32-битный DIB + AlphaBlend).
pub(crate) unsafe fn fill_polygon(hdc: HDC, pts: &[(f32, f32)], color: u32) {
    if pts.len() < 3 {
        return;
    }
    let minx = pts.iter().map(|p| p.0).fold(f32::INFINITY, f32::min).floor() as i32;
    let maxx = pts.iter().map(|p| p.0).fold(f32::NEG_INFINITY, f32::max).ceil() as i32;
    let miny = pts.iter().map(|p| p.1).fold(f32::INFINITY, f32::min).floor() as i32;
    let maxy = pts.iter().map(|p| p.1).fold(f32::NEG_INFINITY, f32::max).ceil() as i32;
    let w = maxx - minx + 2;
    let h = maxy - miny + 2;
    if w <= 0 || h <= 0 || w > 4096 || h > 4096 {
        return;
    }
    let mem = CreateCompatibleDC(Some(hdc));
    let mut info = BITMAPINFO::default();
    info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    info.bmiHeader.biWidth = w;
    info.bmiHeader.biHeight = -h;
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    info.bmiHeader.biCompression = BI_RGB.0;
    let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
    let Ok(dib) = CreateDIBSection(Some(mem), &info, DIB_RGB_COLORS, &mut bits, None, 0) else {
        let _ = DeleteDC(mem);
        return;
    };
    if bits.is_null() {
        let _ = DeleteObject(HGDIOBJ(dib.0));
        let _ = DeleteDC(mem);
        return;
    }
    let old = SelectObject(mem, HGDIOBJ(dib.0));
    let px = bits as *mut u8;
    let red = (color & 0xff) as f32;
    let green = ((color >> 8) & 0xff) as f32;
    let blue = ((color >> 16) & 0xff) as f32;
    for y in 0..h {
        for x in 0..w {
            let mut inside = 0u32;
            for sy in 0..4 {
                for sx in 0..4 {
                    let fx = (minx - 1) as f32 + x as f32 + (sx as f32 + 0.5) / 4.0;
                    let fy = (miny - 1) as f32 + y as f32 + (sy as f32 + 0.5) / 4.0;
                    if point_in_polygon(fx, fy, pts) {
                        inside += 1;
                    }
                }
            }
            if inside == 0 {
                continue;
            }
            let alpha = inside as f32 / 16.0;
            let a = (alpha * 255.0).round() as u8;
            let i = ((y * w + x) * 4) as isize;
            *px.offset(i) = (blue * alpha) as u8;
            *px.offset(i + 1) = (green * alpha) as u8;
            *px.offset(i + 2) = (red * alpha) as u8;
            *px.offset(i + 3) = a;
        }
    }
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    let _ = AlphaBlend(hdc, minx - 1, miny - 1, w, h, mem, 0, 0, w, h, blend);
    SelectObject(mem, old);
    let _ = DeleteObject(HGDIOBJ(dib.0));
    let _ = DeleteDC(mem);
}

unsafe fn paint(hwnd: HWND) {
    let Some((entries, hot, light, k)) = with_state(hwnd, |state| {
        (state.entries.clone(), state.hot, state.light, state.k)
    }) else {
        return;
    };
    let pal = palette(light);

    let mut ps = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mut client = RECT::default();
    let _ = GetClientRect(hwnd, &mut client);
    let w = client.right;

    let bg = CreateSolidBrush(rgb(pal.bg));
    FillRect(hdc, &client, bg);
    let _ = DeleteObject(HGDIOBJ(bg.0));
    let border = CreateSolidBrush(rgb(pal.border));
    let _ = FrameRect(hdc, &client, border);
    let _ = DeleteObject(HGDIOBJ(border.0));

    let font = make_font(s(22.0, k));
    let old = SelectObject(hdc, HGDIOBJ(font.0));
    let _ = SetBkMode(hdc, TRANSPARENT);

    // Геометрия 1:1 по макету (пересчёт из физических px макета при 150 % DPI).
    let card_l = s(6.0, k);             // выделение: 6 px от края по горизонтали
    let card_r = w - s(6.0, k);
    let text_l = s(19.0, k);            // текст и разделители: 19 px от края
    let text_r = w - s(19.0, k);
    let mut y = s(PAD_TOP, k);
    for (index, entry) in entries.iter().enumerate() {
        match entry {
            Entry::Separator => {
                // линии рисуем вторым проходом поверх, чтобы они не зависели от подсветки
                y += s(SEP_H, k).max(1);
            }
            Entry::Item { label, .. } | Entry::Submenu { label, .. } => {
                let height = s(ITEM_H, k);
                // подсветка: 4 px от краёв и от разделителей, скруглённые углы
                let hot_rect = RECT {
                    left: card_l,
                    top: y + s(4.0, k),
                    right: card_r,
                    bottom: y + height - s(4.0, k),
                };
                if index == hot {
                    fill_round_rect(hdc, &hot_rect, s(8.0, k), rgb(pal.hot).0);
                }
                let is_submenu = matches!(entry, Entry::Submenu { .. });
                let text_right = if is_submenu {
                    text_r - s(12.0, k)
                } else {
                    text_r
                };
                let _ = SetTextColor(hdc, rgb(pal.text));
                let mut text: Vec<u16> = label.encode_utf16().collect();
                // подстрочная часть 8 px вместо 6: поднимаем текст на 2 px
                let descent_fix = s(2.0, k);
                let mut text_rect = RECT {
                    left: text_l,
                    right: text_right,
                    top: y - descent_fix,
                    bottom: y + height - descent_fix,
                };
                DrawTextW(hdc, &mut text, &mut text_rect, DT_LEFT_VCENTER);
                if is_submenu {
                    // стрелка: 6x11 физ. px, прижата к правому отступу текста, чуть ниже центра
                    let arrow_font = make_font(s(36.0, k));
                    let prev_font = SelectObject(hdc, HGDIOBJ(arrow_font.0));
                    let mut arrow: Vec<u16> = "›".encode_utf16().collect();

                    // ширину глифа измеряем и рисуем от левого края с запасом — без обрезки
                    let mut size = windows::Win32::Foundation::SIZE::default();
                    let _ = GetTextExtentPoint32W(hdc, &arrow, &mut size);
                    // по высоте даём всю строку: иначе GDI обрезает глиф сверху и снизу
                    let mut arrow_rect = RECT {
                        left: text_r - size.cx,
                        right: text_r + s(2.0, k),
                        top: y - s(5.0, k),
                        bottom: y + height - s(5.0, k),
                    };
                    DrawTextW(hdc, &mut arrow, &mut arrow_rect, DT_LEFT_VCENTER);
                    SelectObject(hdc, prev_font);
                    let _ = DeleteObject(HGDIOBJ(arrow_font.0));
                }
                y += height;
            }
        }
    }

    SelectObject(hdc, old);
    // второй проход: линии разделителей поверх подсветки, как в макете
    let mut ly = s(PAD_TOP, k);
    for entry in entries.iter() {
        let h = entry_height(entry, k);
        if matches!(entry, Entry::Separator) {
            let thickness = s(SEP_H, k).max(1);
            let brush = CreateSolidBrush(rgb(pal.border));
            let rect = RECT {
                left: text_l,
                top: ly,
                right: text_r,
                bottom: ly + thickness,
            };
            FillRect(hdc, &rect, brush);
            let _ = DeleteObject(HGDIOBJ(brush.0));
        }
        ly += h;
    }

    let _ = DeleteObject(HGDIOBJ(font.0));
    let _ = EndPaint(hwnd, &ps);
}

unsafe fn close_child() {
    let hwnd = CHILD.with(|c| c.borrow_mut().take().map(|s| s.hwnd));
    if let Some(h) = hwnd {
        let _ = DestroyWindow(h);
    }
}

unsafe fn close_all() {
    ARMED.with(|a| a.set(false));
    close_child();
    let hwnd = ROOT.with(|r| r.borrow_mut().take().map(|s| s.hwnd));
    if let Some(h) = hwnd {
        let _ = DestroyWindow(h);
    }
}

unsafe fn register_class() -> windows::core::Result<HINSTANCE> {
    let instance: HINSTANCE = GetModuleHandleW(None)?.into();
    let wc = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(wndproc),
        hInstance: instance,
        hCursor: LoadCursorW(None, IDC_ARROW)?,
        lpszClassName: CLASS_NAME,
        ..Default::default()
    };
    let _ = RegisterClassW(&wc);
    Ok(instance)
}

unsafe fn create_menu_window(
    instance: HINSTANCE,
    owner: HWND,
    entries: Vec<Entry>,
    x: i32,
    y: i32,
    light: bool,
    child_of: Option<HWND>,
    anchor_y: i32,
    anchor_h: i32,
    min_width: i32,
) -> windows::core::Result<HWND> {
    // Меню рисуем в пикселях макета: без масштабирования по DPI,
    // чтобы размер совпадал с макетом 1:1 на любом мониторе.
    let k = 1.0f32;
    let screen_dc = GetDC(None);
    let (mut w, h) = measure(screen_dc, &entries, k);
    if min_width > w {
        w = min_width;
    }
    ReleaseDC(None, screen_dc);

    let hwnd = CreateWindowExW(
        WS_EX_TOOLWINDOW
            | WS_EX_TOPMOST
            | if child_of.is_some() { WS_EX_NOACTIVATE } else { WINDOW_EX_STYLE(0) },
        CLASS_NAME,
        w!(""),
        WS_POPUP,
        x,
        y,
        w,
        h,
        None,
        None,
        Some(instance),
        None,
    )?;

    let region = CreateRoundRectRgn(0, 0, w + 1, h + 1, s(10.0, k), s(10.0, k));
    let _ = SetWindowRgn(hwnd, Some(region), true);

    let corner = 2i32;
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_WINDOW_CORNER_PREFERENCE,
        &corner as *const i32 as *const _,
        std::mem::size_of::<i32>() as u32,
    );
    let border = COLORREF(0xFFFFFFFE); // DWMWA_COLOR_NONE — без системной рамки
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_BORDER_COLOR,
        &border as *const COLORREF as *const _,
        std::mem::size_of::<COLORREF>() as u32,
    );
    let dark = if light { 0i32 } else { 1i32 };
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_USE_IMMERSIVE_DARK_MODE,
        &dark as *const i32 as *const _,
        std::mem::size_of::<i32>() as u32,
    );

    let state = MenuState {
        hwnd,
        k,
        entries,
        owner,
        hot: usize::MAX,
        light,
        anchor_y,
        anchor_h,
    };
    if child_of.is_some() {
        CHILD.with(|c| *c.borrow_mut() = Some(state));
    } else {
        ROOT.with(|r| *r.borrow_mut() = Some(state));
    }

    let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    let _ = UpdateWindow(hwnd);
    if child_of.is_none() {
        // корневое меню берёт фокус, а таймер ловит клик мимо
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(hwnd));
        let _ = SetTimer(Some(hwnd), 1, 25, None);
    }
    Ok(hwnd)
}

/// Открывает подменю для пункта `index` родительского меню.
unsafe fn open_submenu(parent: HWND, index: usize) {
    let Some((entries, owner, light, parent_rect, item_y, item_h, k)) = with_state(parent, |state| {
        let items = match state.entries.get(index) {
            Some(Entry::Submenu { items, .. }) => items.clone(),
            _ => return None,
        };
        let mut rect = RECT::default();
        let _ = GetWindowRect(state.hwnd, &mut rect);
        let k = state.k;
        let item_y = item_top(&state.entries, index, k);
        let item_h = entry_height(&state.entries[index], k);
        Some((items, state.owner, state.light, rect, item_y, item_h, k))
    })
    .flatten() else {
        return;
    };

    // уже открыто на этом же пункте — второй раз не создаём
    let already = CHILD.with(|c| {
        c.borrow()
            .as_ref()
            .map(|s| s.anchor_y == item_y && s.anchor_h == item_h)
            .unwrap_or(false)
    });
    if already {
        return;
    }
    close_child();

    let mut pt = POINT { x: parent_rect.right - s(4.0, k), y: parent_rect.top + item_y };
    // если не влезает справа — раскрываем влево
    let screen_w = GetSystemMetrics(SM_CXSCREEN);
    let Ok(instance) = GetModuleHandleW(None).map(HINSTANCE::from) else { return };
    let dc = GetDC(None);
    let (w, _) = measure(dc, &entries, k);
    ReleaseDC(None, dc);
    if pt.x + w > screen_w {
        pt.x = parent_rect.left - w + s(4.0, k);
    }

    let _ = create_menu_window(
        instance,
        owner,
        entries,
        pt.x,
        pt.y,
        light,
        Some(parent),
        item_y,
        item_h,
        0,
    );
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEMOVE => {
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let _x = (lparam.0 & 0xFFFF) as i16 as i32;
            let (changed, submenu) = with_state(hwnd, |state| {
                let k = state.k;
                let hot = item_at(&state.entries, y, k).unwrap_or(usize::MAX);
                let changed = state.hot != hot;
                state.hot = hot;
                let submenu = match state.entries.get(hot) {
                    Some(Entry::Submenu { .. }) => Some(hot),
                    _ => None,
                };
                (changed, submenu)
            })
            .unwrap_or((false, None));

            // подменю открывает только корневое меню; само подменю ничего не закрывает
            let is_root = ROOT.with(|r| r.borrow().as_ref().map(|s| s.hwnd) == Some(hwnd));
            if is_root {
                match submenu {
                    Some(usize::MAX) => {} // курсор в полосе подменю — оставляем как есть
                    Some(index) => open_submenu(hwnd, index),
                    None => close_child(),
                }
            }
            if changed {
                let _ = InvalidateRect(Some(hwnd), None, true);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let clicked = with_state(hwnd, |state| {
                let k = state.k;
                let index = item_at(&state.entries, y, k)?;
                match &state.entries[index] {
                    Entry::Item { id, .. } => Some((*id, state.owner)),
                    // по пункту с подменю кликаем — только раскрываем
                    Entry::Submenu { .. } => None,
                    Entry::Separator => None,
                }
            })
            .flatten();

            if let Some((id, owner)) = clicked {
                let _ = PostMessageW(Some(owner), WM_COMMAND, WPARAM(id), LPARAM(0));
                close_all();
            } else {
                let is_submenu = with_state(hwnd, |state| {
                    let idx = item_at(&state.entries, y, state.k).unwrap_or(usize::MAX);
                    matches!(state.entries.get(idx), Some(Entry::Submenu { .. }))
                })
                .unwrap_or(false);
                if is_submenu {
                    if let Some(index) = with_state(hwnd, |state| item_at(&state.entries, y, state.k)).flatten() {
                        open_submenu(hwnd, index);
                    }
                } else if CHILD.with(|c| c.borrow().is_none()) {
                    close_all();
                }
            }
            LRESULT(0)
        }
        WM_KILLFOCUS => {
            // фокус ушёл в подменю — родителя не закрываем
            let focused = GetFocus();
            let child_has_focus = CHILD.with(|c| c.borrow().as_ref().map(|s| s.hwnd) == Some(focused));
            if !child_has_focus {
                close_all();
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if wparam.0 == 0x1B {
                close_all();
            }
            LRESULT(0)
        }
        WM_TIMER => {
            let pt = cursor_point();
            let inside = point_inside_any(pt);
            let down = (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0
                || (GetAsyncKeyState(VK_RBUTTON.0 as i32) as u16 & 0x8000) != 0;
            // меню «взводится» только после отпускания кнопки, которой его открыли
            if !down {
                ARMED.with(|a| a.set(true));
            }
            let armed = ARMED.with(|a| a.get());
            if armed && down && !inside {
                close_all();
            }
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => LRESULT(0),
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn cursor_point() -> POINT {
    let mut pt = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut pt);
    }
    pt
}

fn point_inside_any(pt: POINT) -> bool {
    let inside = |hwnd: HWND| unsafe {
        let mut r = RECT::default();
        if GetWindowRect(hwnd, &mut r).is_err() {
            return false;
        }
        pt.x >= r.left && pt.x < r.right && pt.y >= r.top && pt.y < r.bottom
    };
    ROOT.with(|r| r.borrow().as_ref().map(|s| inside(s.hwnd))).unwrap_or(false)
        || CHILD.with(|c| c.borrow().as_ref().map(|s| inside(s.hwnd))).unwrap_or(false)
}


/// Показывает меню так, чтобы его низ был в точке (x, y).
pub unsafe fn show(
    owner: HWND,
    entries: Vec<Entry>,
    x: i32,
    y: i32,
    light: bool,
) -> windows::core::Result<()> {
    if entries.is_empty() {
        return Ok(());
    }
    close_all();
    let instance = register_class()?;
    // Меню рисуем в пикселях макета: без масштабирования по DPI,
    // чтобы размер совпадал с макетом 1:1 на любом мониторе.
    let k = 1.0f32;
    let dc = GetDC(None);
    let (_, h) = measure(dc, &entries, k);
    ReleaseDC(None, dc);
    create_menu_window(instance, owner, entries, x, y - h, light, None, 0, 0, 0)?;
    Ok(())
}

/// Показывает меню так, чтобы его ВЕРХ был в точке (x, y) — для выпадающих списков.
#[allow(dead_code)]
pub unsafe fn show_below(
    owner: HWND,
    entries: Vec<Entry>,
    x: i32,
    y: i32,
    light: bool,
) -> windows::core::Result<()> {
    close_all();
    let instance = register_class()?;
    create_menu_window(instance, owner, entries, x, y, light, None, 0, 0, 0)?;
    Ok(())
}

/// Как `show_below`, но с минимальной шириной — во всю ширину поля.
pub unsafe fn show_below_sized(
    owner: HWND,
    entries: Vec<Entry>,
    x: i32,
    y: i32,
    min_width: i32,
    light: bool,
) -> windows::core::Result<()> {
    close_all();
    let instance = register_class()?;
    create_menu_window(instance, owner, entries, x, y, light, None, 0, 0, min_width)?;
    Ok(())
}


