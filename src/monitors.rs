//! Список мониторов и их рабочих областей (для выбора в настройках).

use std::ffi::c_void;
use windows::core::BOOL;
use windows::Win32::Foundation::{LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, MonitorFromPoint, HDC, HMONITOR, MONITORINFO,
    MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};

pub struct Monitor {
    pub work: RECT,
    pub full: RECT,
    pub primary: bool,
    pub label: String,
}

unsafe extern "system" fn callback(
    monitor: HMONITOR,
    _hdc: HDC,
    _rect: *mut RECT,
    data: LPARAM,
) -> BOOL {
    let list = &mut *(data.0 as *mut Vec<Monitor>);
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if GetMonitorInfoW(monitor, &mut info).as_bool() {
        let primary = (info.dwFlags & 1) != 0; // MONITORINFOF_PRIMARY
        let _ = monitor;
        // Порядок EnumDisplayMonitors не гарантирован и после сна/выхода из
        // системы может поменяться: номер присваиваем уже после сортировки.
        list.push(Monitor {
            work: info.rcWork,
            full: info.rcMonitor,
            primary,
            label: String::new(),
        });
    }
    BOOL(1)
}

pub fn list() -> Vec<Monitor> {
    let mut monitors: Vec<Monitor> = Vec::new();
    unsafe {
        let ptr = &mut monitors as *mut Vec<Monitor> as *mut c_void;
        let _ = EnumDisplayMonitors(None, None, Some(callback), LPARAM(ptr as isize));
    }
    // Основной — всегда первый (индекс 0), остальные — слева направо, сверху вниз:
    // тогда config.monitor не «перескакивает» на другой монитор при пере-enumeration.
    monitors.sort_by(|a, b| {
        b.primary
            .cmp(&a.primary)
            .then(a.work.left.cmp(&b.work.left))
            .then(a.work.top.cmp(&b.work.top))
    });
    for (i, m) in monitors.iter_mut().enumerate() {
        let w = m.full.right - m.full.left;
        let h = m.full.bottom - m.full.top;
        m.label = format!(
            "Монитор {} ({w}×{h}){}",
            i + 1,
            if m.primary { " — основной" } else { "" }
        );
    }
    if monitors.is_empty() {
        // запасной вариант — рабочий стол целиком
        let mut work = RECT::default();
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::SystemParametersInfoW(
                windows::Win32::UI::WindowsAndMessaging::SPI_GETWORKAREA,
                0,
                Some(&mut work as *mut _ as *mut c_void),
                windows::Win32::UI::WindowsAndMessaging::SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            );
        }
        monitors.push(Monitor {
            work,
            full: work,
            primary: true,
            label: "Основной монитор".to_string(),
        });
    }
    monitors
}

pub fn work_of(index: u32) -> RECT {
    let all = list();
    if all.is_empty() {
        return RECT::default();
    }
    // Вне диапазона (монитор отключили) — на основной, а не на последний в списке.
    let i = if (index as usize) < all.len() { index as usize } else { 0 };
    all[i].work
}

pub fn labels() -> Vec<String> {
    list().into_iter().map(|m| m.label).collect()
}

/// DPI (96 * масштаб) монитора с данным индексом: нужен до создания окна,
/// иначе оно создаётся с DPI основного и на вторичном обрезается по старому региону.
pub fn dpi_of(index: u32) -> u32 {
    let wa = work_of(index);
    let center = POINT {
        x: (wa.left + wa.right) / 2,
        y: (wa.top + wa.bottom) / 2,
    };
    unsafe {
        let monitor = MonitorFromPoint(center, MONITOR_DEFAULTTONEAREST);
        let mut dx = 0u32;
        let mut dy = 0u32;
        if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy).is_ok() && dx > 0 {
            dx
        } else {
            96
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn dump_monitors() {
        let all = super::list();
        for (i, m) in all.iter().enumerate() {
            println!(
                "{i}: primary={} work={:?} label={}",
                m.primary, m.work, m.label
            );
        }
        assert!(all.first().map(|m| m.primary).unwrap_or(false));
    }
}
