//! РРєРѕРЅРєРё СЏСЂР»С‹РєРѕРІ С‡РµСЂРµР· РѕР±РѕР»РѕС‡РєСѓ Windows (IShellItemImageFactory) вЂ” СЃСЂР°Р·Сѓ РєСЂСѓРїРЅС‹Рµ,
//! СЃ Р°Р»СЊС„РѕР№, РґР»СЏ Р»СЋР±РѕРіРѕ .exe/.lnk/.dll РёР»Рё AUMID.

use tiny_skia::{IntSize, Pixmap};
use windows::core::HSTRING;
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, SelectObject, BITMAP,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HGDIOBJ,
};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF, SIIGBF_ICONONLY,
    SIIGBF_RESIZETOFIT,
};

pub fn load(path: &str, px: u32) -> Option<Pixmap> {
    load_variant(path, px, false)
}

/// Иконка «открытого» состояния (например, полная корзина).
pub fn load_open(path: &str, px: u32) -> Option<Pixmap> {
    load_variant(path, px, true)
}

fn load_variant(path: &str, px: u32, open: bool) -> Option<Pixmap> {
    unsafe {
        let factory: IShellItemImageFactory =
            SHCreateItemFromParsingName(&HSTRING::from(path), None).ok()?;
        let mut raw = (SIIGBF_ICONONLY | SIIGBF_RESIZETOFIT).0;
        if open {
            raw |= 0x4; // SIIGBF_OPENICON
        }
        let flags = SIIGBF(raw);
        let hbmp = factory
            .GetImage(
                SIZE {
                    cx: px as i32,
                    cy: px as i32,
                },
                flags,
            )
            .ok()?;
        let result = bitmap_to_pixmap(hbmp);
        let _ = DeleteObject(HGDIOBJ(hbmp.0));
        result
    }
}

unsafe fn bitmap_to_pixmap(hbmp: HBITMAP) -> Option<Pixmap> {
    let mut bmp = BITMAP::default();
    GetObjectW(
        HGDIOBJ(hbmp.0),
        std::mem::size_of::<BITMAP>() as i32,
        Some(&mut bmp as *mut BITMAP as *mut _),
    );
    let w = bmp.bmWidth;
    let h = bmp.bmHeight;
    if w <= 0 || h <= 0 {
        return None;
    }

    let hdc = CreateCompatibleDC(None);
    let old = SelectObject(hdc, HGDIOBJ(hbmp.0));

    let mut info = BITMAPINFO {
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

    let mut buf = vec![0u8; (w * h * 4) as usize];
    let lines = GetDIBits(
        hdc,
        hbmp,
        0,
        h as u32,
        Some(buf.as_mut_ptr() as *mut _),
        &mut info,
        DIB_RGB_COLORS,
    );

    SelectObject(hdc, old);
    let _ = DeleteDC(hdc);

    if lines == 0 {
        return None;
    }

    // РћР±РѕР»РѕС‡РєР° РѕС‚РґР°С‘С‚ BGRA; Р°Р»СЊС„Р° РјРѕР¶РµС‚ Р±С‹С‚СЊ РєР°Рє РїСЂСЏРјР°СЏ, С‚Р°Рє Рё РїСЂРµРґСѓРјРЅРѕР¶РµРЅРЅР°СЏ.
    let premultiplied = buf
        .chunks_exact(4)
        .all(|p| p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3]);

    let mut rgba = Vec::with_capacity(buf.len());
    for p in buf.chunks_exact(4) {
        let (b, g, r, a) = (p[0], p[1], p[2], p[3]);
        if premultiplied {
            rgba.extend_from_slice(&[r, g, b, a]);
        } else if a == 0 {
            rgba.extend_from_slice(&[0, 0, 0, 0]);
        } else {
            let scale = |v: u8| ((v as u16 * a as u16 + 127) / 255) as u8;
            rgba.extend_from_slice(&[scale(r), scale(g), scale(b), a]);
        }
    }

    let size = IntSize::from_wh(w as u32, h as u32)?;
    Pixmap::from_vec(rgba, size)
}


/// Загружает свою иконку из файла (PNG/ICO/BMP/JPEG) и переводит в
/// предумноженную альфу, как того ждёт tiny-skia.
pub fn load_file(path: &str, px: u32) -> Option<Pixmap> {
    let img = image::open(path).ok()?;
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    if w == 0 || h == 0 {
        return None;
    }
    let mut data = rgba.into_raw();
    for p in data.chunks_exact_mut(4) {
        let a = p[3] as u16;
        if a < 255 {
            for c in &mut p[..3] {
                *c = ((*c as u16 * a + 127) / 255) as u8;
            }
        }
    }
    let size = IntSize::from_wh(w, h)?;
    let _ = px;
    Pixmap::from_vec(data, size)
}

/// Иконка корзины по умолчанию (встроена в бинарник), чтобы не брать системную.
pub fn load_builtin_trash(full: bool, px: u32) -> Option<Pixmap> {
    let bytes: &[u8] = if full {
        include_bytes!("../assets/trash_full.png")
    } else {
        include_bytes!("../assets/trash_empty.png")
    };
    let img = image::load_from_memory(bytes).ok()?;
    let img = if img.width() > px || img.height() > px {
        img.resize_exact(px, px, image::imageops::FilterType::Lanczos3)
    } else {
        img
    };
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    if w == 0 || h == 0 {
        return None;
    }
    let mut data = rgba.into_raw();
    for p in data.chunks_exact_mut(4) {
        let a = p[3] as u16;
        if a < 255 {
            for c in &mut p[..3] {
                *c = ((*c as u16 * a + 127) / 255) as u8;
            }
        }
    }
    let size = IntSize::from_wh(w, h)?;
    Pixmap::from_vec(data, size)
}

/// Быстрая иконка из ресурсов exe/dll/ico (без shell/COM).
pub fn load_extracted(path: &str, px: u32) -> Option<Pixmap> {
    use windows::Win32::UI::Shell::SHDefExtractIconW;
    use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, ICONINFO};
    unsafe {
        let wide = HSTRING::from(path);
        let mut icon = windows::Win32::UI::WindowsAndMessaging::HICON::default();
        let size = ((px as u32) << 16) | (px as u32);
        let hr = SHDefExtractIconW(
            windows::core::PCWSTR(wide.as_ptr()),
            0,
            0,
            Some(&mut icon),
            None,
            size,
        );
        if hr.is_err() || icon.is_invalid() {
            return None;
        }
        let mut info = ICONINFO::default();
        let mut result = None;
        if GetIconInfo(icon, &mut info).is_ok() {
            result = bitmap_to_pixmap(info.hbmColor);
            let _ = DeleteObject(HGDIOBJ(info.hbmColor.0));
            let _ = DeleteObject(HGDIOBJ(info.hbmMask.0));
        }
        let _ = DestroyIcon(icon);
        result
    }
}
