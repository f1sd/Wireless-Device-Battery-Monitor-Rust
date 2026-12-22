//! Запасные протоколы на Rust: для ревизий ATK и HyperX, которые не нашли драйверы из папки cpp.
//! Здесь нет вызовов Windows, поэтому всё проверяется обычными тестами.
//! Отправляются только запросы чтения, настройки устройств не меняются.
//!
//! Перенесено из BatteryHub (GPL-3.0-or-later), https://github.com/krisgfx9/Wireless-Device-Battery-Monitor:
//! hyperx.cpp, kysona.cpp, atk_bitmouse.cpp.

use crate::devices::Kind;
use std::time::{Duration, Instant};


#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Proto {
    Cloud3,
    Cloud3S,
    BitMouse,
    Holtek,
    Compx,
}

/// HID-коллекция: одно устройство обычно показывает их несколько, отвечает только одна.
#[derive(Clone, Debug, Default)]
pub struct Coll {
    pub path: Vec<u16>,
    pub vid: u16,
    pub pid: u16,
    pub page: u16,
    pub usage: u16,
    pub in_len: u16,
    pub out_len: u16,
    pub feat_len: u16,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reading {
    /// Устройство на связи (не выключено и не спит).
    pub online: bool,
    pub percent: Option<u8>,
    pub charging: bool,
}

/// Открытое устройство. `read` возвращает отчёт без ведущего нулевого ID (как hidapi).
pub trait Io {
    fn write(&mut self, data: &[u8]) -> bool;
    fn set_feature(&mut self, data: &[u8]) -> bool;
    fn read(&mut self, timeout: Duration) -> Option<Vec<u8>>;
    fn flush(&mut self);
}

const HP: u16 = 0x03F0;
const ATK: u16 = 0x373B;
const COMPX: u16 = 0x3554;

fn is_cloud3_layout(c: &Coll) -> bool {
    c.page >= 0xFF00 && c.in_len == 62 && c.out_len == 62
}
fn is_cloud3s_layout(c: &Coll) -> bool {
    c.in_len == 64 && c.out_len == 64
}
fn is_bitmouse_layout(c: &Coll) -> bool {
    c.page == 0xFF05 && c.usage == 1 && c.in_len == 64 && c.out_len == 64
}
fn is_holtek_layout(c: &Coll) -> bool {
    c.page == 0xFF10 && c.usage == 1 && c.feat_len >= 9 && c.in_len >= 11
}
fn is_compx_layout(c: &Coll) -> bool {
    c.page == 0xFF02 && c.usage == 2 && c.in_len >= 17 && c.out_len >= 17
}

/// Автоопределение: какие коллекции и каким протоколом спрашивать.
pub fn detect(all: &[Coll], kind: Kind) -> Vec<(Proto, Coll)> {
    let mut out = Vec::new();
    for c in all {
        let p = match kind {
            Kind::Headset if c.vid == HP => match c.pid {
                0x0FCC | 0x05B7 | 0x0C9D if c.in_len == 62 && c.out_len == 62 => Some(Proto::Cloud3),
                0x06BE | 0x02CC if is_cloud3s_layout(c) => Some(Proto::Cloud3S),
                _ => None,
            },
            // У ATK под одним VID есть и клавиатуры, и наушники: берём только то, что Windows видит как мышь.
            Kind::Mouse if (c.vid == ATK || c.vid == COMPX) && has_mouse(all, c.vid, c.pid) => {
                if is_bitmouse_layout(c) {
                    Some(Proto::BitMouse)
                } else if is_holtek_layout(c) {
                    Some(Proto::Holtek)
                } else if is_compx_layout(c)
                    && !(c.vid == COMPX && matches!(c.pid, 0xFA09 | 0xFB40))
                    && !has_newer_channel(all, c)
                {
                    Some(Proto::Compx)
                } else {
                    None
                }
            }
            _ => None,
        };
        if let Some(p) = p {
            out.push((p, c.clone()));
        }
    }
    out
}

/// Ручной выбор: устройство указал человек, протокол подбирается по размеру отчётов.
pub fn manual(all: &[Coll], kind: Kind, vid: u16, pid: u16) -> Vec<(Proto, Coll)> {
    let mut out = Vec::new();
    for c in all.iter().filter(|c| c.vid == vid && c.pid == pid) {
        match kind {
            Kind::Headset => {
                if is_cloud3_layout(c) {
                    out.push((Proto::Cloud3, c.clone()));
                }
                if is_cloud3s_layout(c) {
                    out.push((Proto::Cloud3S, c.clone()));
                }
            }
            Kind::Mouse => {
                if is_bitmouse_layout(c) {
                    out.push((Proto::BitMouse, c.clone()));
                } else if is_holtek_layout(c) {
                    out.push((Proto::Holtek, c.clone()));
                } else if c.page >= 0xFF00 && c.in_len >= 17 && c.out_len >= 17 {
                    out.push((Proto::Compx, c.clone()));
                }
            }
            _ => {}
        }
    }
    // Обычный канал батареи пробуем первым.
    out.sort_by_key(|(p, c)| *p == Proto::Compx && c.page != 0xFF02);
    out
}

fn has_mouse(all: &[Coll], vid: u16, pid: u16) -> bool {
    all.iter().any(|c| c.vid == vid && c.pid == pid && c.page == 1 && c.usage == 2)
}
fn has_newer_channel(all: &[Coll], c: &Coll) -> bool {
    all.iter().any(|o| o.vid == c.vid && o.pid == c.pid && (is_bitmouse_layout(o) || is_holtek_layout(o)))
}

pub fn known_name(vid: u16, pid: u16) -> Option<&'static str> {
    Some(match (vid, pid) {
        (HP, 0x0FCC | 0x05B7 | 0x0C9D) => "HyperX Cloud III Wireless",
        (HP, 0x06BE | 0x02CC) => "HyperX Cloud III S Wireless",
        (ATK, 0x11D9 | 0x11B6 | 0x1314) => "ATK A9 Ultimate",
        (ATK, 0x1287 | 0x12F1 | 0x127E | 0x1292) => "ATK A9 Ultimate+",
        (ATK, 0x1211) => "ATK A9 Ultimate 3.0",
        (ATK, _) => "ATK (мышь)",
        _ => return None,
    })
}

/// None: устройство не ответило (спит, выключено или говорит на другом протоколе).
pub fn query(p: Proto, io: &mut dyn Io) -> Option<Reading> {
    match p {
        Proto::Cloud3 => cloud3(io),
        Proto::Cloud3S => cloud3s(io),
        Proto::BitMouse => bitmouse(io),
        Proto::Holtek => holtek(io),
        Proto::Compx => compx(io),
    }
}

fn wait_for(io: &mut dyn Io, ms: u64, ok: impl Fn(&[u8]) -> bool) -> Option<Vec<u8>> {
    let end = Instant::now() + Duration::from_millis(ms);
    loop {
        let left = end.checked_duration_since(Instant::now())?;
        if left.is_zero() {
            return None;
        }
        let r = io.read(left)?;
        if ok(&r) {
            return Some(r);
        }
    }
}

fn level(v: u8) -> Option<u8> {
    (v <= 100).then_some(v)
}

/// 66 <cmd>: 82 -> [2] на связи, 8A -> [2] зарядка, 89 -> [2..3] мВ, [4] %.
fn cloud3(io: &mut dyn Io) -> Option<Reading> {
    let mut q = |cmd: u8| {
        if !io.write(&[0x66, cmd]) {
            return None;
        }
        wait_for(io, 800, |r| r.len() >= 5 && r[0] == 0x66 && r[1] == cmd)
    };
    let online = q(0x82)?[2] != 0;
    if !online {
        return Some(Reading::default());
    }
    let charging = q(0x8A).is_some_and(|r| r[2] == 1);
    let percent = q(0x89).and_then(|r| level(r[4]));
    Some(Reading { online, percent, charging })
}

/// 0C 02 03 01 00 <cmd>: ответ [5] = cmd, [6] = значение.
fn cloud3s(io: &mut dyn Io) -> Option<Reading> {
    let mut q = |cmd: u8| {
        if !io.write(&[0x0C, 0x02, 0x03, 0x01, 0x00, cmd]) {
            return None;
        }
        wait_for(io, 1000, |r| r.len() >= 7 && r[0] == 0x0C && r[5] == cmd && r[6] != 0xFF)
    };
    if q(0x02)?[6] != 2 {
        return Some(Reading::default());
    }
    let percent = q(0x06).and_then(|r| level(r[6]));
    let charging = q(0x48).is_some_and(|r| r[6] == 1 || r[6] == 2);
    Some(Reading { online: true, percent, charging })
}

fn compx_sum(b: &[u8]) -> u8 {
    b[..16].iter().fold(0x55u8, |s, v| s.wrapping_sub(*v))
}

/// 17 байт: 08 <cmd> 0.. <сумма>. 03 -> [6] на связи; 04 -> [6] %, [7] зарядка.
fn compx(io: &mut dyn Io) -> Option<Reading> {
    let mut q = |cmd: u8| {
        let mut req = [0u8; 17];
        req[0] = 0x08;
        req[1] = cmd;
        req[16] = compx_sum(&req);
        io.flush();
        if !io.write(&req) {
            return None;
        }
        wait_for(io, 500, |r| r.len() >= 17 && r[0] == 0x08 && r[1] == cmd && r[16] == compx_sum(r))
    };
    let link = q(0x03).map(|r| r[6] != 0);
    if link == Some(false) {
        return Some(Reading::default());
    }
    match q(0x04) {
        Some(r) => Some(Reading { online: true, percent: level(r[6]), charging: r[7] != 0 }),
        // Приёмник говорит «на связи», но мышь промолчала: считаем, что спит.
        None => link.map(|_| Reading::default()),
    }
}

/// 64 байта: 08 <сумма> 72 02 00 <цель> <cmd> 01. Цель 1: мышь за приёмником, 0: мышь на кабеле.
fn bitmouse(io: &mut dyn Io) -> Option<Reading> {
    fn q(io: &mut dyn Io, target: u8, cmd: u8) -> Option<u8> {
        let mut req = [0u8; 64];
        req[0] = 0x08;
        req[2] = 0x72;
        req[3] = 0x02;
        req[5] = target;
        req[6] = cmd;
        req[7] = 0x01;
        req[1] = req[2..].iter().fold(0u8, |s, v| s.wrapping_add(*v));
        io.flush();
        if !io.write(&req) {
            return None;
        }
        let r = wait_for(io, 700, |r| r.len() >= 8 && r[0] == 0x08 && r[1] == 0x72 && r[5] == cmd)?;
        // Статус 0 = ответила сама мышь; иначе это старое значение или ошибка.
        (r[2] == 0 && r[6] >= 1).then_some(r[7])
    }
    for target in [1u8, 0] {
        if let Some(p) = q(io, target, 0x07).filter(|p| (1..=100).contains(p)) {
            let charging = matches!(q(io, target, 0x0F), Some(1 | 2)) || (target == 0 && q(io, 0, 0x08) == Some(2));
            return Some(Reading { online: true, percent: Some(p), charging });
        }
    }
    None
}

/// Feature 00 82; ответ 82 .. [8] = % (бит 7 = зарядка), [9] = мышь на связи.
fn holtek(io: &mut dyn Io) -> Option<Reading> {
    io.flush();
    if !io.set_feature(&[0x00, 0x82]) {
        return None;
    }
    let r = wait_for(io, 700, |r| r.len() >= 10 && r[0] == 0x82)?;
    if r[9] == 0 {
        return Some(Reading::default());
    }
    let p = r[8] & 0x7F;
    Some(Reading { online: true, percent: (1..=100).contains(&p).then_some(p), charging: r[8] & 0x80 != 0 })
}

/// Из нескольких ответов (кабель и приёмник одной мыши) выбирает самый полный.
pub fn better(a: Reading, b: Reading) -> Reading {
    let score = |r: &Reading| (r.percent.is_some(), r.charging, r.online);
    if score(&b) > score(&a) { b } else { a }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    /// Устройство, которое отвечает на запрос заранее заданными кадрами.
    struct Fake<F: Fn(&[u8]) -> Vec<Vec<u8>>> {
        f: F,
        q: VecDeque<Vec<u8>>,
        sent: Vec<Vec<u8>>,
    }
    impl<F: Fn(&[u8]) -> Vec<Vec<u8>>> Io for Fake<F> {
        fn write(&mut self, d: &[u8]) -> bool {
            self.sent.push(d.to_vec());
            let r = (self.f)(d);
            self.q.extend(r);
            true
        }
        fn set_feature(&mut self, d: &[u8]) -> bool {
            self.write(d)
        }
        fn read(&mut self, _: Duration) -> Option<Vec<u8>> {
            self.q.pop_front()
        }
        fn flush(&mut self) {
            self.q.clear()
        }
    }
    fn fake<F: Fn(&[u8]) -> Vec<Vec<u8>>>(f: F) -> Fake<F> {
        Fake { f, q: VecDeque::new(), sent: vec![] }
    }
    fn coll(vid: u16, pid: u16, page: u16, usage: u16, i: u16, o: u16, f: u16) -> Coll {
        Coll { path: vec![], vid, pid, page, usage, in_len: i, out_len: o, feat_len: f }
    }

    #[test]
    fn compx_capture() {
        // Запрос и ответ с настоящей мыши (описание nordic52 в mouse_tray): 35%, без зарядки.
        let reply = vec![0x08, 0x04, 0, 0, 0, 0x02, 0x23, 0, 0x0e, 0x94, 0, 0, 0, 0, 0, 0, 0x82];
        let mut d = fake(|r| if r[1] == 4 { vec![vec![1, 2, 3], reply.clone()] } else { vec![] });
        assert_eq!(query(Proto::Compx, &mut d), Some(Reading { online: true, percent: Some(35), charging: false }));
        assert_eq!(d.sent[1][16], 0x49);
    }
    #[test]
    fn compx_bad_checksum_and_sleep() {
        let mut d = fake(|_| vec![vec![0x08, 4, 0, 0, 0, 2, 0x23, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]]);
        assert_eq!(query(Proto::Compx, &mut d), None);
        let mut d = fake(|r| {
            let mut v = vec![0u8; 17];
            v[0] = 8;
            v[1] = r[1];
            v[16] = compx_sum(&v);
            vec![v]
        });
        assert_eq!(query(Proto::Compx, &mut d), Some(Reading::default()));
        assert_eq!(d.sent.len(), 1, "спящую мышь второй раз не спрашиваем");
    }
    #[test]
    fn cloud3_states() {
        let dev = |on: u8, chg: u8| {
            move |r: &[u8]| {
                vec![match r[1] {
                    0x82 => vec![0x66, 0x82, on, 0, 0],
                    0x8A => vec![0x66, 0x8A, chg, 0, 0],
                    _ => vec![0x66, 0x89, 0x0F, 0xA0, 87],
                }]
            }
        };
        assert_eq!(query(Proto::Cloud3, &mut fake(dev(1, 1))), Some(Reading { online: true, percent: Some(87), charging: true }));
        assert_eq!(query(Proto::Cloud3, &mut fake(dev(1, 0))), Some(Reading { online: true, percent: Some(87), charging: false }));
        assert_eq!(query(Proto::Cloud3, &mut fake(dev(0, 0))), Some(Reading::default()));
        assert_eq!(query(Proto::Cloud3, &mut fake(|_| vec![])), None);
    }
    #[test]
    fn bitmouse_targets() {
        // За приёмником: цель 1. Кадр из описания nordic54: 100%.
        let mut d = fake(|r| match (r[5], r[6]) {
            (1, 7) => vec![vec![0x08, 0x72, 0, 0x3A, 0, 7, 1, 0x64, 0x16, 0x11]],
            (1, 0x0F) => vec![vec![0x08, 0x72, 0, 1, 0, 0x0F, 1, 0]],
            _ => vec![],
        });
        assert_eq!(query(Proto::BitMouse, &mut d), Some(Reading { online: true, percent: Some(100), charging: false }));
        // На кабеле: цель 1 отдаёт старое значение со статусом 1, цель 0 свежее.
        let mut d = fake(|r| match (r[5], r[6]) {
            (1, c) => vec![vec![0x08, 0x72, 1, 0, 0, c, 1, 50]],
            (0, 7) => vec![vec![0x08, 0x72, 0, 0, 0, 7, 1, 88]],
            (0, 0x0F) => vec![vec![0x08, 0x72, 0, 0, 0, 0x0F, 1, 1]],
            _ => vec![],
        });
        assert_eq!(query(Proto::BitMouse, &mut d), Some(Reading { online: true, percent: Some(88), charging: true }));
    }
    #[test]
    fn holtek_charging_bit() {
        let mut d = fake(|_| vec![vec![0x12, 0, 0, 0, 0, 0, 0, 0, 0, 0], vec![0x82, 0, 0, 0, 0, 0, 0, 0, 0x80 | 64, 1]]);
        assert_eq!(query(Proto::Holtek, &mut d), Some(Reading { online: true, percent: Some(64), charging: true }));
    }
    #[test]
    fn detection() {
        let all = vec![
            coll(ATK, 0x11D9, 1, 2, 8, 0, 0),
            coll(ATK, 0x11D9, 0xFF02, 2, 17, 17, 0),
            coll(ATK, 0x11D9, 0xFF03, 2, 17, 17, 0),
            coll(HP, 0x0C9D, 0xFF90, 1, 62, 62, 0),
            coll(HP, 0x0C9D, 0x0C, 1, 5, 0, 0),
            coll(ATK, 0x1012, 0xFF02, 2, 17, 17, 0), // клавиатура ATK: нет мышиной коллекции
        ];
        let m = detect(&all, Kind::Mouse);
        assert_eq!(m.len(), 1);
        assert_eq!((m[0].0, m[0].1.pid), (Proto::Compx, 0x11D9));
        let h = detect(&all, Kind::Headset);
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].0, Proto::Cloud3);
        let v = vec![coll(ATK, 0x1314, 1, 2, 8, 0, 0), coll(ATK, 0x1314, 0xFF02, 2, 17, 17, 0), coll(ATK, 0x1314, 0xFF05, 1, 64, 64, 0)];
        let m = detect(&v, Kind::Mouse);
        assert_eq!((m.len(), m[0].0), (1, Proto::BitMouse));
    }
    #[test]
    fn manual_order() {
        let v = vec![coll(1, 2, 0xFF03, 2, 17, 17, 0), coll(1, 2, 0xFF02, 2, 17, 17, 0), coll(1, 3, 0xFF02, 2, 17, 17, 0)];
        let m = manual(&v, Kind::Mouse, 1, 2);
        assert_eq!(m.len(), 2);
        assert_eq!(m[0].1.page, 0xFF02);
    }
    #[test]
    fn cable_beats_dongle() {
        let cable = Reading { online: true, percent: Some(60), charging: true };
        assert_eq!(better(Reading::default(), cable), cable);
        assert_eq!(better(cable, Reading { online: true, percent: Some(60), charging: false }), cable);
    }
}
