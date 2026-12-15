//! Диалог создания элемента дока: тип, адрес, иконка.
//! Рисуется GDI в стиле окна настроек, без системных контролов.

use std::cell::RefCell;
use std::ffi::c_void;

use windows::core::w;
use windows::Win32::Foundation::{
    COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWA_WINDOW_CORNER_PREFERENCE,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateDIBSection, CreateFontW,
    CreateRoundRectRgn, CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, EndPaint,
    FillRect, GetDIBits, InvalidateRect, SelectObject,
    SetBkColor, SetBkMode, SetStretchBltMode, SetTextColor, SetWindowRgn, StretchBlt, TextOutW,
    UpdateWindow, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS,
    DEFAULT_CHARSET, DIB_RGB_COLORS, DRAW_TEXT_FORMAT, FF_DONTCARE, FW_NORMAL, FW_SEMIBOLD, HDC,
    HFONT, HGDIOBJ, OUT_DEFAULT_PRECIS, PAINTSTRUCT, SRCCOPY, STRETCH_BLT_MODE,
    TRANSPARENT,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OPENFILENAMEW, OFN_FILEMUSTEXIST, OFN_PATHMUSTEXIST,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, GetFocus,
};
use windows::Win32::UI::Shell::{
    SHBrowseForFolderW, SHGetPathFromIDListW, BIF_NEWDIALOGSTYLE, BIF_RETURNONLYFSDIRS, BROWSEINFOW,
};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Команда доку: элемент создан, заберите результат.
pub const CMD_ELEMENT_DONE: u32 = 0x7F01;
/// Команда доку: удалить редактируемый элемент.
pub const CMD_ELEMENT_DELETE: u32 = 0x7F02;

const CLASS: windows::core::PCWSTR = w!("BumDockElement");
const WIN_W: f32 = 575.0;
const WIN_H: f32 = 235.0;


/// Идентификаторы стандартных полей ввода.
const EDIT_ADDR: i32 = 101;
/// Собственное сообщение: обновить подсказки полей после показа окна.
const WM_CTLCOLOREDIT: u32 = 0x0133;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum EKind {
    App,
    File,
    Folder,
    Link,
    Trash,
}

fn tr(lang: &crate::config::Lang, text: &str) -> String {
    crate::i18n::t(lang, text)
}

impl EKind {
    fn titles() -> [(&'static str, EKind); 4] {
        [
            ("Application", EKind::App),
            ("Folder", EKind::Folder),
            ("Shortcut", EKind::Link),
            ("Trash", EKind::Trash),
        ]
    }

    fn label(self, lang: &crate::config::Lang) -> String {
        let base = Self::titles()
            .iter()
            .find(|(_, k)| *k == self)
            .map(|(label, _)| *label)
            .unwrap_or("Application");
        tr(lang, base)
    }
}

#[derive(Clone)]
pub struct Element {
    pub kind: EKind,
    pub address: String,
    pub icon: String,
    /// Вторая иконка корзины (полная).
    pub icon_full: String,
}

struct State {
    owner: HWND,
    light: bool,
    lang: crate::config::Lang,
    kind: EKind,
    icon: String,
    icon_full: String,
    /// true — форма открыта для редактирования.
    editing: bool,
    /// true — в поле сейчас показана подсказка, а не значение.
    hint: [bool; 2],
    /// Пиксмап предпросмотра иконки.
    /// true — для корзины выбрана «Полная» (иначе «Пустая»).
    trash_full: bool,
    /// true — открыт встроенный список вариантов корзины.
    menu_open: bool,
    preview: Option<tiny_skia::Pixmap>,
}

thread_local! {
    /// Окно-владелец: нужно, чтобы разблокировать док даже при вложенном DestroyWindow.
    static OWNER: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
    static STATE: RefCell<Option<Box<State>>> = const { RefCell::new(None) };
    static RESULT: RefCell<Option<Element>> = const { RefCell::new(None) };
    static INK: RefCell<std::collections::HashMap<(String, i32), (i32, i32)>> =
        RefCell::new(std::collections::HashMap::new());
}

/// Забирает созданный элемент (если пользователь нажал «Создать»).
pub fn take() -> Option<Element> {
    RESULT.with(|r| r.borrow_mut().take())
}

// ---------------------------------------------------------------- палитра

#[derive(Clone, Copy)]
struct Pal {
    bg: u32,
    card: u32,
    text: u32,
    dim: u32,
    accent: u32,

}

fn pal(light: bool) -> Pal {
    if light {
        Pal { bg: 0xF7F7FA, card: 0xFFFFFF, text: 0x1B1B21, dim: 0x6A6A78, accent: 0x059C93 }
    } else {
        Pal { bg: 0x1E1E24, card: 0x2A2A33, text: 0xECECF2, dim: 0x9A9AA8, accent: 0x059C93 }
    }
}

fn rgb(c: u32) -> COLORREF {
    COLORREF(((c & 0xFF) << 16) | (c & 0xFF00) | ((c >> 16) & 0xFF))
}

fn s(v: f32, k: f32) -> i32 {
    (v * k).round() as i32
}

unsafe fn fill_round(hdc: HDC, x: i32, y: i32, w: i32, h: i32, r: i32, color: u32) {
    // сглаженные края: 4x4 подвыборки в DIB + AlphaBlend
    crate::menu::fill_round_rect(hdc, &RECT { left: x, top: y, right: x + w, bottom: y + h }, r, rgb(color).0);
}

unsafe fn rect_fill(hdc: HDC, x: i32, y: i32, w: i32, h: i32, color: u32) {
    fill_round(hdc, x, y, w, h, 0, color);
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

/// Границы «чернил» строки: (смещение сверху, высота).
unsafe fn ink_metrics(hdc: HDC, font: HFONT, txt: &str, size: i32) -> (i32, i32) {
    if let Some(v) = INK.with(|c| c.borrow().get(&(txt.to_string(), size)).copied()) {
        return v;
    }
    let w = 600;
    let h = 120;
    let mem = CreateCompatibleDC(Some(hdc));
    let bmp = windows::Win32::Graphics::Gdi::CreateBitmap(w, h, 1, 32, None);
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

/// Текст в прямоугольнике: 0 — по центру, 1 — слева, 2 — справа.
unsafe fn draw_text(hdc: HDC, rect: RECT, txt: &str, size: i32, color: u32, bold: bool, align: i32) {
    let font = make_font(size, bold);
    let old = SelectObject(hdc, HGDIOBJ(font.0));
    let _ = SetBkMode(hdc, TRANSPARENT);
    let _ = SetTextColor(hdc, rgb(color));
    let (cap_top, cap_h) = ink_metrics(hdc, font, "Н", size);
    let y = rect.top + ((rect.bottom - rect.top) - cap_h) / 2 - cap_top;
    let mut r = RECT { left: rect.left, top: y, right: rect.right, bottom: rect.bottom };
    let format: DRAW_TEXT_FORMAT = match align {
        1 => DRAW_TEXT_FORMAT(0x0000 | 0x0020 | 0x2000),
        2 => DRAW_TEXT_FORMAT(0x0002 | 0x0020 | 0x2000),
        _ => DRAW_TEXT_FORMAT(0x0001 | 0x0020 | 0x2000),
    };
    let mut buf: Vec<u16> = txt.encode_utf16().collect();
    DrawTextW(hdc, &mut buf, &mut r, format);
    SelectObject(hdc, old);
    let _ = DeleteObject(HGDIOBJ(font.0));
}

fn rc(x: i32, y: i32, w: i32, h: i32) -> RECT {
    RECT { left: x, top: y, right: x + w, bottom: y + h }
}


/// Коэффициент масштаба окна.
fn k_of(hwnd: HWND) -> f32 {
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    if dpi > 0 {
        dpi as f32 / 96.0
    } else {
        1.0
    }
}

/// Разблокирует окно-владельца.
unsafe fn release_owner() {
    let raw = OWNER.with(|c| c.replace(0));
    if raw != 0 {
        let hwnd = HWND(raw as *mut c_void);
        let _ = EnableWindow(hwnd, true);
    }
}

/// Системный выбор файла.
unsafe fn pick_file(title: &str, filter: &str, owner: HWND, start: Option<&str>) -> Option<String> {
    let mut buf = [0u16; 1024];
    let title_w: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
    let filter_w: Vec<u16> = filter.encode_utf16().collect();
    // начинаем с места, где лежит текущая иконка/программа, а не с «Документов»
    let start_dir: Vec<u16> = start
        .map(|s| {
            let p = std::path::Path::new(s);
            let dir = if p.is_dir() { p } else { p.parent().unwrap_or(p) };
            dir.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>()
        })
        .unwrap_or_default();
    if let Some(s) = start {
        if std::path::Path::new(s).is_file() {
            let wide: Vec<u16> = s.encode_utf16().collect();
            let n = wide.len().min(buf.len() - 1);
            buf[..n].copy_from_slice(&wide[..n]);
        }
    }
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFile: windows::core::PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        lpstrTitle: windows::core::PCWSTR(title_w.as_ptr()),
        lpstrFilter: windows::core::PCWSTR(filter_w.as_ptr()),
        lpstrInitialDir: if start_dir.is_empty() { windows::core::PCWSTR::null() } else { windows::core::PCWSTR(start_dir.as_ptr()) },
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST,
        ..Default::default()
    };
    if GetOpenFileNameW(&mut ofn).as_bool() {
        let len = buf.iter().position(|c| *c == 0).unwrap_or(0);
        Some(String::from_utf16_lossy(&buf[..len]))
    } else {
        None
    }
}


// Геометрия снята с макета попиксельно (единицы = логические px при 100 %).
// Координаты с макета, делённые на 1.5 (макет был увеличен) — логические px при 100 %.
fn window_size(k: f32) -> (i32, i32) {
    (s(WIN_W, k), s(WIN_H, k))
}

fn preview_rect(k: f32) -> (i32, i32, i32, i32) {
    (s(44.0, k), s(35.0, k), s(114.0, k), s(114.0, k))
}

fn change_rect(k: f32) -> (i32, i32, i32, i32) {
    (s(45.0, k), s(173.0, k), s(108.0, k), s(32.0, k))
}


fn field_rect(index: usize, k: f32) -> (i32, i32, i32, i32) {
    if index == 0 {
        (s(202.0, k), s(48.0, k), s(349.0, k), s(32.0, k))
    } else {
        let (bx, _, _, _) = browse_rect(1, k);
        let x = s(202.0, k);
        let w = (bx - s(10.0, k) - x).max(s(120.0, k));
        (x, s(111.0, k), w, s(32.0, k))
    }
}

fn label_rect(index: usize, k: f32) -> (i32, i32, i32, i32) {
    if index == 0 {
        (s(202.0, k), s(28.0, k), s(349.0, k), s(13.0, k))
    } else {
        (s(202.0, k), s(89.0, k), s(246.0, k), s(13.0, k))
    }
}

fn browse_rect(_index: usize, k: f32) -> (i32, i32, i32, i32) {
    // кнопка по ширине текста, правый край фиксирован
    let right = s(548.0, k);
    let measured = BROWSE_W.with(|c| c.get());
    let w = measured.max(s(87.0, k));
    (right - w, s(111.0, k), w, s(32.0, k))
}

fn buttons(k: f32) -> [(i32, i32, i32, i32); 3] {
    [
        (s(202.0, k), s(173.0, k), s(108.0, k), s(32.0, k)),
        (s(321.0, k), s(173.0, k), s(108.0, k), s(32.0, k)),
        (s(443.0, k), s(173.0, k), s(109.0, k), s(32.0, k)),
    ]
}

// ---------------------------------------------------------------- поля ввода

thread_local! {
    /// Кисть фона для WM_CTLCOLOREDIT.
    static EDIT_BRUSH: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
    /// Ширина кнопки «Обзор…» под текущий язык.
    static BROWSE_W: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
}

/// Ширина строки в пикселях для шрифта диалога.
unsafe fn text_width(k: f32, text: &str) -> i32 {
    let dc = windows::Win32::Graphics::Gdi::GetDC(None);
    let font = make_font(s(15.0, k), false);
    let old = SelectObject(dc, HGDIOBJ(font.0));
    let wide: Vec<u16> = text.encode_utf16().collect();
    let mut size = windows::Win32::Foundation::SIZE::default();
    let _ = windows::Win32::Graphics::Gdi::GetTextExtentPoint32W(dc, &wide, &mut size);
    SelectObject(dc, old);
    let _ = DeleteObject(HGDIOBJ(font.0));
    let _ = windows::Win32::Graphics::Gdi::ReleaseDC(None, dc);
    size.cx
}

fn card_color(light: bool) -> u32 {
    // тот же цвет, что и у карточки поля — иначе EDIT рисует тёмную полосу
    if light { 0xFFFFFF } else { 0x2A2A33 }
}

fn text_color(light: bool) -> u32 {
    if light { 0x1B1B21 } else { 0xECECF2 }
}


/// Прямоугольник ввода для строки idx (без кнопки «Обзор…»).
fn input_rect(kind: EKind, idx: usize, k: f32) -> (i32, i32, i32, i32) {
    let (fx, fy, fw, fh) = field_rect(idx, k);
    let right = if idx == 1 && kind != EKind::Link {
        let (bx, _, _, _) = browse_rect(idx, k);
        bx - s(12.0, k)
    } else {
        fx + fw
    };
    let text_h = s(24.0, k);
    let y = fy + (fh - text_h) / 2;
    let w = (right - fx - s(24.0, k)).max(s(20.0, k));
    (fx + s(12.0, k), y, w, text_h)
}

unsafe fn ensure_edit(parent: HWND, id: i32, k: f32, light: bool) -> HWND {
    if let Ok(h) = GetDlgItem(Some(parent), id) {
        if !h.0.is_null() {
            return h;
        }
    }
    let style = WS_CHILD | WS_VISIBLE | WINDOW_STYLE(0x0080);
    let h = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        w!("EDIT"),
        w!(""),
        style,
        0,
        0,
        10,
        10,
        Some(parent),
        Some(HMENU(id as isize as *mut c_void)),
        GetModuleHandleW(None).ok().map(|m| HINSTANCE(m.0)),
        None,
    )
    .unwrap_or_default();
    let font = make_font(s(15.0, k), false);
    SendMessageW(h, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
    let _ = SetWindowTextW(h, w!(""));
    let _ = light;
    h
}

unsafe fn set_edit_text(hwnd: HWND, id: i32, value: &str) {
    let Ok(h) = GetDlgItem(Some(hwnd), id) else {
        return;
    };
    if h.0.is_null() {
        return;
    }
    let wide: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
    let _ = SetWindowTextW(h, windows::core::PCWSTR(wide.as_ptr()));
}


unsafe fn layout_fields(
    hwnd: HWND,
    k: f32,
    kind: EKind,
    light: bool,
    v1: &str,
    v2: &str,
    refresh_text: bool,
) {
    let edits = [
        (EDIT_ADDR, ensure_edit(hwnd, EDIT_ADDR, k, light)),
    ];
    for (id, h) in edits {
        let idx = 1usize;
        let (x, y, w, hh) = input_rect(kind, idx, k);
        let _ = SetWindowPos(h, None, x, y, w, hh, SWP_NOZORDER | SWP_NOACTIVATE);
        let _ = ShowWindow(h, if kind == EKind::Trash { SW_HIDE } else { SW_SHOW });
        if refresh_text {
            let value = if id == EDIT_ADDR { v1 } else { v2 };
            if !value.is_empty() {
                let wide: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
                let _ = SetWindowTextW(h, windows::core::PCWSTR(wide.as_ptr()));
            }
        }
    }
}


/// Читает текст поля.
unsafe fn edit_value(hwnd: HWND, id: i32) -> String {
    let Ok(h) = GetDlgItem(Some(hwnd), id) else {
        return String::new();
    };
    if h.0.is_null() {
        return String::new();
    }
    let len = GetWindowTextLengthW(h);
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; len as usize + 1];
    let n = GetWindowTextW(h, &mut buf);
    String::from_utf16_lossy(&buf[..n as usize])
}

/// Маленький треугольник-шеврон справа в поле «Тип».
unsafe fn draw_glyph(hdc: HDC, x: i32, y: i32, size: i32, color: u32) {
    // сглаженный треугольник по центру (cx, cy), r = size
    let pts = [
        (x as f32 - size as f32, y as f32 - size as f32 / 2.0),
        (x as f32 + size as f32, y as f32 - size as f32 / 2.0),
        (x as f32, y as f32 + size as f32),
    ];
    crate::menu::fill_polygon(hdc, &pts, rgb(color).0);
}

unsafe fn pick_folder(owner: HWND, lang: &crate::config::Lang) -> Option<String> {
    let mut display = [0u16; 260];
    let title: Vec<u16> = tr(lang, "Choose a folder")
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut bi = BROWSEINFOW {
        hwndOwner: owner,
        pszDisplayName: windows::core::PWSTR(display.as_mut_ptr()),
        lpszTitle: windows::core::PCWSTR(title.as_ptr()),
        ulFlags: BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE,
        ..Default::default()
    };
    let pidl = SHBrowseForFolderW(&mut bi);
    if pidl.is_null() {
        return None;
    }
    let mut path = [0u16; 260];
    let ok = SHGetPathFromIDListW(pidl, &mut path).as_bool();
    CoTaskMemFree(Some(pidl as *const c_void));
    if !ok {
        return None;
    }
    let len = path.iter().position(|c| *c == 0).unwrap_or(0);
    let text = String::from_utf16_lossy(&path[..len]);
    if text.is_empty() { None } else { Some(text) }
}

/// Рисует пиксмап, растягивая его в прямоугольник.
unsafe fn draw_pixmap(hdc: HDC, dst: (i32, i32, i32, i32), pix: &tiny_skia::Pixmap) {
    let w = pix.width() as i32;
    let h = pix.height() as i32;
    if w <= 0 || h <= 0 {
        return;
    }
    let info = BITMAPINFO {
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
    let mut bits: *mut c_void = std::ptr::null_mut();
    let Ok(dib) = CreateDIBSection(Some(hdc), &info, DIB_RGB_COLORS, &mut bits, None, 0) else {
        return;
    };
    if bits.is_null() {
        let _ = DeleteObject(HGDIOBJ(dib.0));
        return;
    }
    let buf = std::slice::from_raw_parts_mut(bits as *mut u8, (w * h * 4) as usize);
    for (i, px) in pix.pixels().iter().enumerate() {
        let c = px.demultiply();
        buf[i * 4] = c.blue();
        buf[i * 4 + 1] = c.green();
        buf[i * 4 + 2] = c.red();
        buf[i * 4 + 3] = 255;
    }
    let mem = CreateCompatibleDC(Some(hdc));
    let old = SelectObject(mem, HGDIOBJ(dib.0));
    let _ = SetStretchBltMode(hdc, STRETCH_BLT_MODE(4));
    let _ = StretchBlt(hdc, dst.0, dst.1, dst.2, dst.3, Some(mem), 0, 0, w, h, SRCCOPY);
    SelectObject(mem, old);
    let _ = DeleteDC(mem);
    let _ = DeleteObject(HGDIOBJ(dib.0));
}

/// Пересобирает предпросмотр иконки.
unsafe fn refresh_preview(hwnd: HWND) {
    let (kind, icon, icon_full, full, light) = STATE.with(|s| {
        let b = s.borrow();
        match b.as_ref() {
            Some(st) => (st.kind, st.icon.clone(), st.icon_full.clone(), st.trash_full, st.light),
            None => (EKind::App, String::new(), String::new(), false, true),
        }
    });
    let result = refresh_preview_with(hwnd, kind, &icon, &icon_full, full, light);
    STATE.with(|s| {
        if let Some(st) = s.borrow_mut().as_mut() {
            st.preview = result;
        }
    });
}

/// Пересобирает предпросмотр по переданным значениям.
unsafe fn refresh_preview_with(
    hwnd: HWND,
    kind: EKind,
    icon: &str,
    icon_full: &str,
    full: bool,
    light: bool,
) -> Option<tiny_skia::Pixmap> {
    let icon = icon.to_string();
    let icon_full = icon_full.to_string();
    let address = edit_value(hwnd, EDIT_ADDR);
    let address_copy = address.clone();
    let (source, open_icon) = if kind == EKind::Trash {
        let custom = if full { icon_full } else { icon };
        (custom, false)
    } else if !icon.is_empty() {
        (icon, false)
    } else {
        (address, false)
    };
    // относительный путь иконки считается от папки дока
    let source = if !source.is_empty() && !std::path::Path::new(&source).is_absolute() {
        crate::config::data_dir().join(&source).to_string_lossy().into_owned()
    } else {
        source
    };
    let mut result = None;
    // для корзины без своей иконки берём встроенную, а не системную
    let mut loaded = if kind == EKind::Trash && source.is_empty() {
        crate::icon::load_builtin_trash(full, 114)
    } else if source.is_empty() {
        None
    } else if open_icon {
        crate::icon::load_open(&source, 114)
    } else {
        crate::icon::load_file(&source, 114).or_else(|| crate::icon::load(&source, 114))
    };
    // своя картинка не нашлась (удалена/переименована) — показываем иконку программы
    if loaded.is_none() && !address_copy.is_empty() {
        loaded = crate::icon::load_file(&address_copy, 114)
            .or_else(|| crate::icon::load(&address_copy, 114));
    }
    if let Some(icon_pix) = loaded {
        if let Some(mut canvas) = tiny_skia::Pixmap::new(114, 114) {
            let bg = if light { 0xF7F7FAu32 } else { 0x1E1E24u32 };
            let color = tiny_skia::Color::from_rgba8(
                ((bg >> 16) & 0xFF) as u8,
                ((bg >> 8) & 0xFF) as u8,
                (bg & 0xFF) as u8,
                255,
            );
            canvas.fill(color);
            let sw = icon_pix.width() as f32;
            let sh = icon_pix.height() as f32;
            let scale = (114.0 / sw).min(114.0 / sh);
            let tw = sw * scale;
            let th = sh * scale;
            let ox = (114.0 - tw) / 2.0;
            let oy = (114.0 - th) / 2.0;
            let paint = tiny_skia::PixmapPaint {
                quality: tiny_skia::FilterQuality::Bilinear,
                ..Default::default()
            };
            canvas.draw_pixmap(
                ox as i32,
                oy as i32,
                icon_pix.as_ref(),
                &paint,
                tiny_skia::Transform::from_scale(scale, scale),
                None,
            );
            result = Some(canvas);
        }
    }
    result
}

unsafe fn paint(hwnd: HWND, st: &State) {
    let k = k_of(hwnd);
    let p = pal(st.light);
    // ширина кнопки «Обзор…» под текущий язык
    let bw = text_width(k, &tr(&st.lang, "Browse…")) + s(28.0, k);
    BROWSE_W.with(|c| c.set(bw));
    let (w, h) = window_size(k);

    let mut ps = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mem = CreateCompatibleDC(Some(hdc));
    let canvas = CreateCompatibleBitmap(hdc, w, h);
    let old_bmp = SelectObject(mem, HGDIOBJ(canvas.0));
    rect_fill(mem, 0, 0, w, h, p.bg);

    // предпросмотр иконки (без подложки)
    let (px0, py0, pw, ph) = preview_rect(k);
    if let Some(pix) = &st.preview {
        draw_pixmap(mem, (px0, py0, pw, ph), pix);
    }

    // подписи
    let row_labels: [String; 2] = if st.kind == EKind::Trash {
        [tr(&st.lang, "Type"), tr(&st.lang, "Icon")]
    } else {
        [tr(&st.lang, "Type"), tr(&st.lang, "Address")]
    };
    for (i, label) in row_labels.iter().enumerate() {
        let (lx, ly, lw, lh) = label_rect(i, k);
        draw_text(mem, rc(lx, ly, lw, lh), label, s(13.0, k), p.dim, false, 1);
    }

    // поле «Тип»
    let (tx, ty, tw, th) = field_rect(0, k);
    fill_round(mem, tx, ty, tw, th, s(8.0, k), p.card);
    draw_text(
        mem,
        rc(tx + s(12.0, k), ty, tw - s(48.0, k), th),
        &st.kind.label(&st.lang),
        s(16.0, k),
        p.text,
        false,
        1,
    );
    draw_glyph(mem, tx + tw - s(18.0, k), ty + th / 2, s(6.0, k), p.dim);

    // поле «Адрес» — текст рисует стандартный EDIT
    // поле «Адрес» (или выбор иконки корзины)
    let (ax, ay, aw, ah) = field_rect(1, k);
    let full_w = s(WIN_W, k) - s(202.0, k) - s(23.0, k);
    let row_w = if st.kind == EKind::Trash { full_w } else { aw };
    fill_round(mem, ax, ay, row_w, ah, s(8.0, k), p.card);
    if st.kind == EKind::Trash {
        let label = if st.trash_full { tr(&st.lang, "Full bin") } else { tr(&st.lang, "Empty bin") };
        draw_text(
            mem,
            rc(ax + s(12.0, k), ay, row_w - s(48.0, k), ah),
            &label,
            s(16.0, k),
            p.text,
            false,
            1,
        );
        draw_glyph(mem, ax + row_w - s(18.0, k), ay + ah / 2, s(6.0, k), p.dim);
    } else {
        let id = EDIT_ADDR;
        let edit = GetDlgItem(Some(hwnd), id).unwrap_or_default();
        let has_focus = !edit.0.is_null() && GetFocus() == edit;
        if has_focus {
            fill_round(mem, ax - 1, ay - 1, aw + 2, ah + 2, s(9.0, k), p.accent);
            fill_round(mem, ax, ay, aw, ah, s(8.0, k), p.card);
        }
    }

    // кнопка «Обзор…» (у корзины её нет)
    if st.kind != EKind::Trash {
        let (bx, by, bw, bh) = browse_rect(1, k);
        fill_round(mem, bx, by, bw, bh, s(8.0, k), p.card);
        draw_text(mem, rc(bx, by, bw, bh), &tr(&st.lang, "Browse…"), s(16.0, k), p.text, false, 0);
    }

    // «Изменить»
    let (cx, cy, cw, ch) = change_rect(k);
    fill_round(mem, cx, cy, cw, ch, s(8.0, k), p.card);
    draw_text(mem, rc(cx, cy, cw, ch), &tr(&st.lang, "Change"), s(16.0, k), p.text, false, 0);

    // нижние кнопки
    let b = buttons(k);
    let (del, cancel, ok) = (b[0], b[1], b[2]);
    if st.editing {
        fill_round(mem, del.0, del.1, del.2, del.3, s(8.0, k), p.card);
        draw_text(mem, rc(del.0, del.1, del.2, del.3), &tr(&st.lang, "Remove"), s(16.0, k), p.text, false, 0);
    }
    fill_round(mem, cancel.0, cancel.1, cancel.2, cancel.3, s(8.0, k), p.card);
    draw_text(mem, rc(cancel.0, cancel.1, cancel.2, cancel.3), &tr(&st.lang, "Cancel"), s(16.0, k), p.text, false, 0);
    fill_round(mem, ok.0, ok.1, ok.2, ok.3, s(8.0, k), p.accent);
    let ok_label = if st.editing { tr(&st.lang, "Save") } else { tr(&st.lang, "Create") };
    draw_text(mem, rc(ok.0, ok.1, ok.2, ok.3), &ok_label, s(16.0, k), 0xFFFFFF, false, 0);

    // встроенный список вариантов корзины
    if st.menu_open && st.kind == EKind::Trash {
        let (ax, ay, _aw, ah) = field_rect(1, k);
        let fw = s(WIN_W, k) - s(202.0, k) - s(23.0, k);
        let ih = s(32.0, k);
        let my = ay + ah + s(4.0, k);
        fill_round(mem, ax, my, fw, ih * 2 + s(8.0, k), s(8.0, k), p.card);
        draw_text(
            mem,
            rc(ax + s(12.0, k), my + s(4.0, k), fw - s(24.0, k), ih),
            &tr(&st.lang, "Empty bin"),
            s(16.0, k),
            p.text,
            false,
            1,
        );
        draw_text(
            mem,
            rc(ax + s(12.0, k), my + s(4.0, k) + ih, fw - s(24.0, k), ih),
            &tr(&st.lang, "Full bin"),
            s(16.0, k),
            p.text,
            false,
            1,
        );
    }

    let _ = BitBlt(hdc, 0, 0, w, h, Some(mem), 0, 0, SRCCOPY);
    SelectObject(mem, old_bmp);
    let _ = DeleteObject(HGDIOBJ(canvas.0));
    let _ = DeleteDC(mem);
    let _ = EndPaint(hwnd, &ps);
}

unsafe fn commit(hwnd: HWND, state: &State) {
    let mut addr = edit_value(hwnd, EDIT_ADDR);
    if state.hint[0] {
        addr = String::new();
    }
    let el = if state.kind == EKind::Trash {
        Element {
            kind: state.kind,
            address: String::new(),
            icon: state.icon.clone(),
            icon_full: state.icon_full.clone(),
        }
    } else {
        Element {
            kind: state.kind,
            address: addr,
            icon: state.icon.clone(),
            icon_full: state.icon_full.clone(),
        }
    };
    RESULT.with(|r| *r.borrow_mut() = Some(el));
    let _ = PostMessageW(
        Some(state.owner),
        WM_COMMAND,
        WPARAM(CMD_ELEMENT_DONE as usize),
        LPARAM(0),
    );
    release_owner();
    let _ = DestroyWindow(hwnd);
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let mut st = STATE.with(|s| s.borrow_mut().take());
    let result = match msg {
        WM_PAINT => {
            if let Some(st) = st.as_ref() {
                paint(hwnd, st);
            }
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_LBUTTONDOWN => {
            let k = k_of(hwnd);
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let Some(state) = st.as_mut() else {
                return LRESULT(0);
            };
            let inside = |r: (i32, i32, i32, i32)| {
                x >= r.0 && x <= r.0 + r.2 && y >= r.1 && y <= r.1 + r.3
            };
            // тип
            if inside(field_rect(0, k)) {
                let items: Vec<crate::menu::Entry> = EKind::titles()
                    .iter()
                    .enumerate()
                    .map(|(i, (t, _))| crate::menu::Entry::Item {
                        id: i,
                        label: tr(&state.lang, t),
                    })
                    .collect();
                let (tx, ty, tw, th) = field_rect(0, k);
                let mut pt = POINT { x: tx, y: ty + th + s(4.0, k) };
                let _ = windows::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut pt);
                let _ = crate::menu::show_below_sized(hwnd, items, pt.x, pt.y, tw, state.light);
                STATE.with(|s| *s.borrow_mut() = st.take());
                return LRESULT(0);
            }
            // для корзины поле — встроенный выбор варианта
            // для корзины поле — встроенный выбор варианта
            if state.kind == EKind::Trash {
                let f = field_rect(1, k);
                let fw = s(WIN_W, k) - s(202.0, k) - s(23.0, k);
                let on_field = inside((f.0, f.1, fw, f.3));
                if state.menu_open {
                    let ih = s(32.0, k);
                    let my = f.1 + f.3 + s(4.0, k);
                    let first = (f.0, my + s(4.0, k), fw, ih);
                    let second = (f.0, my + s(4.0, k) + ih, fw, ih);
                    if inside(first) || inside(second) {
                        state.trash_full = inside(second);
                        state.menu_open = false;
                    { let (kd, ic, fl, lt) = (state.kind, state.icon.clone(), state.icon_full.clone(), state.light); state.preview = refresh_preview_with(hwnd, kd, &ic, &fl, state.trash_full, lt); }
                        let _ = InvalidateRect(Some(hwnd), None, false);
                        STATE.with(|s| *s.borrow_mut() = st.take());
                        return LRESULT(0);
                    }
                    state.menu_open = false;
                    let _ = InvalidateRect(Some(hwnd), None, false);
                    if on_field {
                        STATE.with(|s| *s.borrow_mut() = st.take());
                        return LRESULT(0);
                    }
                    // иначе — закрыли список и обрабатываем клик дальше (кнопки)
                } else if on_field {
                    state.menu_open = true;
                    let _ = InvalidateRect(Some(hwnd), None, false);
                    STATE.with(|s| *s.borrow_mut() = st.take());
                    return LRESULT(0);
                }
            }
            // «Обзор…»
            if inside(browse_rect(1, k)) {
                let picked = if state.kind == EKind::Folder {
                    pick_folder(hwnd, &state.lang)
                } else {
                    let filter = "Программы\0*.exe;*.lnk;*.url\0Все файлы\0*.*\0\0";
                    let start = edit_value(hwnd, EDIT_ADDR);
                    pick_file(&tr(&state.lang, "Choose an item"), filter, hwnd, Some(&start))
                };
                if let Some(path) = picked {
                    state.hint[0] = false;
                    set_edit_text(hwnd, EDIT_ADDR, &path);
                    { let (kd, ic, fl, lt) = (state.kind, state.icon.clone(), state.icon_full.clone(), state.light); state.preview = refresh_preview_with(hwnd, kd, &ic, &fl, state.trash_full, lt); }
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
                STATE.with(|s| *s.borrow_mut() = st.take());
                return LRESULT(0);
            }
            // «Изменить»
            if inside(change_rect(k)) {
                let filter = "Иконки\0*.png;*.ico;*.bmp;*.jpg\0Программы\0*.exe;*.dll\0Все файлы\0*.*\0\0";
                // открываем папку иконок дока, а не папку программы
                let icons_dir = crate::config::data_dir().join("icons");
                let _ = std::fs::create_dir_all(&icons_dir);
                let start = icons_dir.to_string_lossy().into_owned();
                if let Some(path) = pick_file(&tr(&state.lang, "Choose an icon"), filter, hwnd, Some(&start)) {
                    if state.kind == EKind::Trash {
                        if state.trash_full {
                            state.icon_full = path;
                        } else {
                            state.icon = path;
                        }
                    } else {
                        state.icon = path;
                    }
                    { let (kd, ic, fl, lt) = (state.kind, state.icon.clone(), state.icon_full.clone(), state.light); state.preview = refresh_preview_with(hwnd, kd, &ic, &fl, state.trash_full, lt); }
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
                STATE.with(|s| *s.borrow_mut() = st.take());
                return LRESULT(0);
            }
            // кнопки
            let b = buttons(k);
            if state.editing && inside(b[0]) {
                let _ = PostMessageW(
                    Some(state.owner),
                    WM_COMMAND,
                    WPARAM(CMD_ELEMENT_DELETE as usize),
                    LPARAM(0),
                );
                release_owner();
                let _ = DestroyWindow(hwnd);
                STATE.with(|s| *s.borrow_mut() = st.take());
                return LRESULT(0);
            }
            if inside(b[1]) {
                let _ = DestroyWindow(hwnd);
                STATE.with(|s| *s.borrow_mut() = st.take());
                return LRESULT(0);
            }
            if inside(b[2]) {
                commit(hwnd, state);
                STATE.with(|s| *s.borrow_mut() = st.take());
                return LRESULT(0);
            }
            LRESULT(0)
        }
        WM_CTLCOLOREDIT => {
            let light = st.as_ref().map(|s| s.light).unwrap_or(true);
            let hdc = HDC(wparam.0 as *mut c_void);
            let _ = SetTextColor(hdc, rgb(text_color(light)));
            let _ = SetBkColor(hdc, rgb(card_color(light)));
            let _ = SetBkMode(hdc, windows::Win32::Graphics::Gdi::OPAQUE);
            let prev = EDIT_BRUSH.with(|c| c.get());
            if prev != 0 {
                let _ = DeleteObject(HGDIOBJ(prev as *mut c_void));
            }
            let brush = CreateSolidBrush(rgb(card_color(light)));
            EDIT_BRUSH.with(|c| c.set(brush.0 as isize));
            LRESULT(brush.0 as isize)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as usize;
            if let Some(state) = st.as_mut() {
                if id == 10 || id == 11 {
                    state.trash_full = id == 11;
                    { let (kd, ic, fl, lt) = (state.kind, state.icon.clone(), state.icon_full.clone(), state.light); state.preview = refresh_preview_with(hwnd, kd, &ic, &fl, state.trash_full, lt); }
                    let _ = InvalidateRect(Some(hwnd), None, false);
                    STATE.with(|s| *s.borrow_mut() = st.take());
                    return LRESULT(0);
                }
                if let Some((_, kind)) = EKind::titles().get(id) {
                    state.kind = *kind;
                    let k = k_of(hwnd);
                    let (kind2, light) = (state.kind, state.light);
                    layout_fields(hwnd, k, kind2, light, "", "", false);
                    { let (kd, ic, fl, lt) = (state.kind, state.icon.clone(), state.icon_full.clone(), state.light); state.preview = refresh_preview_with(hwnd, kd, &ic, &fl, state.trash_full, lt); }
                }
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if wparam.0 == 0x1B {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            release_owner();
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    };
    STATE.with(|s| *s.borrow_mut() = st);
    result
}

unsafe extern "system" fn close_old_cb(hwnd: HWND, _l: LPARAM) -> windows::core::BOOL {
    let mut class = [0u16; 64];
    let len = GetClassNameW(hwnd, &mut class);
    if String::from_utf16_lossy(&class[..len as usize]) == "BumDockElement" {
        let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
    true.into()
}

unsafe fn close_existing() {
    let _ = EnumWindows(Some(close_old_cb), LPARAM(0));
}

pub unsafe fn show_create(
    owner: HWND,
    light: bool,
    lang: crate::config::Lang,
) -> windows::core::Result<()> {
    show_edit(owner, light, lang, EKind::App, "", "", "", false)
}

pub unsafe fn show_edit(
    owner: HWND,
    light: bool,
    lang: crate::config::Lang,
    kind: EKind,
    address: &str,
    icon: &str,
    icon_full: &str,
    editing: bool,
) -> windows::core::Result<()> {
    let _ = windows::Win32::System::Com::CoInitializeEx(
        None,
        windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
    );
    close_existing();
    let instance = GetModuleHandleW(None)?;
    let wc = WNDCLASSW {
        lpfnWndProc: Some(wndproc),
        hInstance: HINSTANCE(instance.0),
        hCursor: LoadCursorW(None, IDC_ARROW)?,
        lpszClassName: CLASS,
        ..Default::default()
    };
    let _ = RegisterClassW(&wc);

    let k = {
        let dpi = GetDpiForWindow(owner);
        if dpi > 0 { dpi as f32 / 96.0 } else { 1.0 }
    };
    // ширина кнопки «Обзор…» под текущий язык
    let bw = unsafe { text_width(k, &tr(&lang, "Browse…")) } + s(28.0, k);
    BROWSE_W.with(|c| c.set(bw));
    let (w, h) = window_size(k);
    let mut host = RECT::default();
    let _ = GetWindowRect(owner, &mut host);
    let x = host.left + (host.right - host.left - w) / 2;
    let y = host.top - h - s(12.0, k);

    let hwnd = CreateWindowExW(
        WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
        CLASS,
        w!(""),
        WS_POPUP,
        x,
        y,
        w,
        h,
        Some(owner),
        None,
        Some(HINSTANCE(instance.0)),
        None,
    )?;

    let white: u32 = 0xFFFFFF;
    let _ = SetWindowRgn(hwnd, Some(CreateRoundRectRgn(0, 0, w + 1, h + 1, s(16.0, k), s(16.0, k))), true);
    let _ = white;
    let border = COLORREF(0xFFFFFFFE);
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_BORDER_COLOR,
        &border as *const COLORREF as *const _,
        std::mem::size_of::<COLORREF>() as u32,
    );
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_WINDOW_CORNER_PREFERENCE,
        &2i32 as *const i32 as *const _,
        std::mem::size_of::<i32>() as u32,
    );
    let dark = if light { 0i32 } else { 1i32 };
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_USE_IMMERSIVE_DARK_MODE,
        &dark as *const i32 as *const _,
        std::mem::size_of::<i32>() as u32,
    );

    STATE.with(|s| {
        *s.borrow_mut() = Some(Box::new(State {
            owner,
            light,
            lang: lang.clone(),
            kind,
            icon: icon.to_string(),
            icon_full: icon_full.to_string(),
            editing,
            hint: [false, false],
            trash_full: false,
            menu_open: false,
            preview: None,
        }))
    });

    let bw = text_width(k, &tr(&lang, "Browse…")) + s(28.0, k);
    BROWSE_W.with(|c| c.set(bw));
    layout_fields(hwnd, k, kind, light, address, icon, true);
    refresh_preview(hwnd);
    OWNER.with(|c| c.set(owner.0 as isize));
    let _ = EnableWindow(owner, false);
    let _ = ShowWindow(hwnd, SW_SHOW);
    let _ = SetForegroundWindow(hwnd);
    let _ = UpdateWindow(hwnd);
    Ok(())
}
