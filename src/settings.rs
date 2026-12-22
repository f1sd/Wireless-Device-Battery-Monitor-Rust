//! Настройки в HKCU\Software\BatteryRust и автозапуск.

use crate::devices::Kind;
use std::ptr::null_mut;
use windows_sys::Win32::System::Registry::*;

const KEY: &str = "Software\\BatteryRust";
const RUN: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const NAME: &str = "BatteryRust";

pub const AUTO: u32 = 0;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

pub fn read_dword(key: &str, name: &str) -> Option<u32> {
    let (mut v, mut n) = (0u32, 4u32);
    let r = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, wide(key).as_ptr(), wide(name).as_ptr(), RRF_RT_REG_DWORD, null_mut(), &mut v as *mut u32 as *mut _, &mut n)
    };
    (r == 0).then_some(v)
}

fn get(name: &str, default: u32) -> u32 {
    read_dword(KEY, name).unwrap_or(default)
}

fn set(name: &str, v: u32) {
    unsafe {
        RegSetKeyValueW(HKEY_CURRENT_USER, wide(KEY).as_ptr(), wide(name).as_ptr(), REG_DWORD, &v as *const u32 as *const _, 4);
    }
}

fn device_value(k: Kind) -> &'static str {
    if k == Kind::Mouse { "Mouse" } else { "Headset" }
}
/// AUTO или vid << 16 | pid.
pub fn device(k: Kind) -> u32 {
    // 1 означало «не показывать» в версии 0.1
    Some(get(device_value(k), AUTO)).filter(|v| *v > 0xFFFF).unwrap_or(AUTO)
}
pub fn set_device(k: Kind, v: u32) {
    set(device_value(k), v)
}
pub fn interval_min() -> u32 {
    get("IntervalMin", 1).clamp(1, 60)
}
pub fn set_interval_min(v: u32) {
    set("IntervalMin", v)
}
pub fn offset() -> i32 {
    get("Offset", 0).min(2000) as i32
}
pub fn set_offset(v: u32) {
    set("Offset", v)
}

const HIDDEN_KEY: &str = "Software\\BatteryRust\\Hidden";
pub fn hidden(device_key: &str) -> bool {
    read_dword(HIDDEN_KEY, device_key) == Some(1)
}
pub fn set_hidden(device_key: &str, on: bool) {
    let v = on as u32;
    unsafe {
        RegSetKeyValueW(HKEY_CURRENT_USER, wide(HIDDEN_KEY).as_ptr(), wide(device_key).as_ptr(), REG_DWORD, &v as *const u32 as *const _, 4);
    }
}
/// Пробовать устройства, которых нет в списках драйверов (по умолчанию выключено, как в оригинале).
pub fn unknown() -> bool {
    get("Unknown", 0) == 1
}
pub fn set_unknown(on: bool) {
    set("Unknown", on as u32)
}

pub fn light_taskbar() -> bool {
    read_dword("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize", "SystemUsesLightTheme") == Some(1)
}

pub fn autostart() -> bool {
    unsafe { RegGetValueW(HKEY_CURRENT_USER, wide(RUN).as_ptr(), wide(NAME).as_ptr(), RRF_RT_REG_SZ, null_mut(), null_mut(), null_mut()) == 0 }
}

pub fn set_autostart(on: bool) {
    unsafe {
        if !on {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, wide(RUN).as_ptr(), wide(NAME).as_ptr());
            return;
        }
        let Ok(exe) = std::env::current_exe() else { return };
        let v = wide(&format!("\"{}\"", exe.display()));
        RegSetKeyValueW(HKEY_CURRENT_USER, wide(RUN).as_ptr(), wide(NAME).as_ptr(), REG_SZ, v.as_ptr() as *const _, (v.len() * 2) as u32);
    }
}

/// При первом запуске включает автозапуск; потом только обновляет путь, если .exe перенесли.
pub fn init_autostart() {
    if get("Started", 0) == 0 {
        set("Started", 1);
        set_autostart(true);
    } else if autostart() {
        set_autostart(true);
    }
}
