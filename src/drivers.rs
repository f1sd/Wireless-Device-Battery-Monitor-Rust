//! Вызов драйверов BatteryHub (C++, папка cpp).

use crate::devices::{Kind, Polled};

/// Раскладка повторяет BridgeDevice в cpp/bridge.cpp.
#[repr(C)]
#[derive(Clone, Copy)]
struct Raw {
    key: [u16; 128],
    name: [u16; 96],
    level: [u16; 32],
    detail: [u16; 128],
    kind: i32,
    percent: i32,
    grace: i32,
    retry_ms: u32,
    vid: u16,
    charging: u8,
    full: u8,
    asleep: u8,
    connected: u8,
    unsupported: u8,
    wired: u8,
}

extern "C" {
    fn bridge_poll(full: i32, unknown: i32, out: *mut Raw, cap: i32) -> i32;
    fn bridge_size() -> i32;
    fn bridge_shutdown();
}

pub struct Result {
    pub devices: Vec<Polled>,
    pub unsupported: Vec<String>,
    /// Драйвер просит спросить ещё раз через столько мс.
    pub retry_ms: Option<u32>,
}

fn text(s: &[u16]) -> String {
    let n = s.iter().position(|c| *c == 0).unwrap_or(s.len());
    String::from_utf16_lossy(&s[..n]).trim().to_string()
}

/// Приёмник ATK называет себя, а не мышь: «Wireless mouse 8k dongle-L».
fn name(s: String) -> String {
    if s.to_lowercase().starts_with("wireless mouse 8k dongle") { "Мышь ATK".into() } else { s }
}

/// `full`: искать все известные устройства; иначе опросить только уже найденные.
pub fn poll(full: bool, unknown: bool) -> Result {
    const CAP: usize = 32;
    let mut out = Result { devices: vec![], unsupported: vec![], retry_ms: None };
    if unsafe { bridge_size() } as usize != std::mem::size_of::<Raw>() {
        return out;
    }
    let mut buf: Vec<Raw> = Vec::with_capacity(CAP);
    unsafe {
        let n = bridge_poll(full as i32, unknown as i32, buf.as_mut_ptr(), CAP as i32);
        buf.set_len(n.clamp(0, CAP as i32) as usize);
    }
    for r in &buf {
        if r.unsupported != 0 {
            out.unsupported.push(text(&r.name));
            continue;
        }
        if r.retry_ms > 0 {
            out.retry_ms = Some(out.retry_ms.map_or(r.retry_ms, |v| v.min(r.retry_ms)));
        }
        out.devices.push(Polled {
            key: text(&r.key),
            name: name(text(&r.name)),
            level: text(&r.level),
            detail: text(&r.detail),
            kind: Kind::from_cpp(r.kind),
            percent: u8::try_from(r.percent).ok().filter(|v| *v <= 100),
            charging: r.charging != 0,
            full: r.full != 0,
            online: r.connected != 0 && r.asleep == 0 && r.retry_ms == 0,
            linked: r.connected != 0,
            wired: r.wired != 0,
            grace: r.grace.max(0) as u64,
            vid: r.vid,
        });
    }
    out
}

pub fn shutdown() {
    unsafe { bridge_shutdown() }
}
