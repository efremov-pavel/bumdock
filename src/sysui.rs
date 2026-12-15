//! Системные вещи: светлая/тёмная тема Windows и автозапуск при входе.

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_DWORD, REG_SZ,
};

const PERSONALIZE: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const RUN_VALUE: PCWSTR = w!("bumdock");

unsafe fn query_dword(path: PCWSTR, name: PCWSTR) -> Option<u32> {
    let mut key = HKEY::default();
    if RegOpenKeyExW(HKEY_CURRENT_USER, path, Some(0), KEY_QUERY_VALUE, &mut key) != ERROR_SUCCESS {
        return None;
    }
    let mut kind = REG_DWORD;
    let mut data = [0u8; 4];
    let mut len = data.len() as u32;
    let status = RegQueryValueExW(
        key,
        name,
        None,
        Some(&mut kind),
        Some(data.as_mut_ptr()),
        Some(&mut len),
    );
    let _ = RegCloseKey(key);
    if status != ERROR_SUCCESS {
        return None;
    }
    Some(u32::from_le_bytes([data[0], data[1], data[2], data[3]]))
}

/// Система просит светлый интерфейс?
pub fn system_light() -> bool {
    unsafe { query_dword(PERSONALIZE, w!("AppsUseLightTheme")) == Some(1) }
}

fn utf16(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Путь к текущему exe в кавычках — так его можно писать в Run.
fn exe_command() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    Some(format!("\"{}\"", exe.display()))
}

pub fn autostart_enabled() -> bool {
    unsafe {
        let Some(command) = exe_command() else { return false };
        let mut key = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY, Some(0), KEY_QUERY_VALUE, &mut key)
            != ERROR_SUCCESS
        {
            return false;
        }
        let mut kind = REG_SZ;
        let mut len = 0u32;
        let status = RegQueryValueExW(key, RUN_VALUE, None, Some(&mut kind), None, Some(&mut len));
        if status != ERROR_SUCCESS || len == 0 {
            let _ = RegCloseKey(key);
            return false;
        }
        let mut data = vec![0u8; len as usize];
        let mut kind2 = REG_SZ;
        let status = RegQueryValueExW(
            key,
            RUN_VALUE,
            None,
            Some(&mut kind2),
            Some(data.as_mut_ptr()),
            Some(&mut len),
        );
        let _ = RegCloseKey(key);
        if status != ERROR_SUCCESS {
            return false;
        }
        let wide: Vec<u16> = data
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let value = String::from_utf16_lossy(&wide);
        value.trim_end_matches('\0') == command
    }
}

pub fn set_autostart(on: bool) -> bool {
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY, Some(0), KEY_SET_VALUE, &mut key)
            != ERROR_SUCCESS
        {
            return false;
        }
        let status = if on {
            match exe_command() {
                Some(command) => {
                    let wide = utf16(&command);
                    RegSetValueExW(
                        key,
                        RUN_VALUE,
                        Some(0),
                        REG_SZ,
                        Some(std::slice::from_raw_parts(
                            wide.as_ptr() as *const u8,
                            wide.len() * 2,
                        )),
                    )
                }
                None => windows::Win32::Foundation::WIN32_ERROR(87),
            }
        } else {
            RegDeleteValueW(key, RUN_VALUE)
        };
        let _ = RegCloseKey(key);
        status == ERROR_SUCCESS
    }
}
