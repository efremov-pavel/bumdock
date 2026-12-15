//! Список мониторов и их рабочих областей (для выбора в настройках).

use std::ffi::c_void;
use windows::core::BOOL;
use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
};

pub struct Monitor {
    pub work: RECT,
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
        let index = list.len() + 1;
        let w = info.rcMonitor.right - info.rcMonitor.left;
        let h = info.rcMonitor.bottom - info.rcMonitor.top;
        let primary = (info.dwFlags & 1) != 0; // MONITORINFOF_PRIMARY
        let _ = monitor;
        list.push(Monitor {
            work: info.rcWork,
            label: format!("Монитор {index} ({w}×{h}){}", if primary { " — основной" } else { "" }),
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
    let i = (index as usize).min(all.len() - 1);
    all[i].work
}

pub fn labels() -> Vec<String> {
    list().into_iter().map(|m| m.label).collect()
}
