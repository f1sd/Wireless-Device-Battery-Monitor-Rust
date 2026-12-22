//! Список устройств: сводит результаты опросов и помнит последний заряд уснувших.

#[derive(Clone, Copy, PartialEq, Eq, Debug, PartialOrd, Ord)]
pub enum Kind {
    Headset,
    Mouse,
    Keyboard,
    Gamepad,
    Speaker,
    Microphone,
    Touchpad,
    Phone,
    Other,
}

impl Kind {
    /// Номер из enum DeviceKind в cpp/devices.h.
    pub fn from_cpp(v: i32) -> Kind {
        use Kind::*;
        [Other, Mouse, Headset, Keyboard, Gamepad, Phone, Microphone, Speaker, Touchpad].get(v as usize).copied().unwrap_or(Other)
    }
}

/// Одно устройство в одном опросе.
#[derive(Clone, Debug)]
pub struct Polled {
    pub key: String,
    pub name: String,
    pub level: String, // словами, если устройство не знает процентов
    pub detail: String,
    pub kind: Kind,
    pub percent: Option<u8>,
    pub charging: bool,
    pub full: bool,
    pub online: bool, // включено и не спит
    pub linked: bool, // приёмник не говорит, что устройство выключено
    pub grace: u64,
    pub vid: u16,
}

#[derive(Clone, Debug)]
pub struct Device {
    pub key: String,
    pub name: String,
    pub level: String,
    pub detail: String,
    pub kind: Kind,
    pub percent: Option<u8>, // последний известный
    pub charging: bool,
    pub full: bool,
    pub online: bool,
    pub linked: bool,
    pub time: u64, // когда получен percent
    pub seen: u64,
    pub grace: u64,
    pub vid: u16,
}

impl Device {
    pub fn known(&self) -> bool {
        self.percent.is_some() || !self.level.is_empty()
    }
    /// Показывать ли: выключенное устройство без единого замера только мешает.
    pub fn shown(&self) -> bool {
        self.known() || self.linked
    }
}

/// Пропавшее устройство остаётся на полоске тусклым хотя бы столько.
const MIN_GRACE: u64 = 180;

impl Polled {
    pub fn fresh(&self) -> bool {
        self.online && (self.percent.is_some() || !self.level.is_empty())
    }
}

pub fn merge(list: &mut Vec<Device>, polled: Vec<Polled>, now: u64) {
    for d in list.iter_mut() {
        d.online = false;
        d.charging = false;
        d.full = false;
    }
    for p in polled {
        let fresh = p.fresh();
        let i = list.iter().position(|d| d.key == p.key).unwrap_or_else(|| {
            list.push(Device {
                key: p.key.clone(), name: String::new(), level: String::new(), detail: String::new(), kind: p.kind, percent: None,
                charging: false, full: false, online: false, linked: false, time: 0, seen: 0, grace: 0, vid: p.vid,
            });
            list.len() - 1
        });
        let d = &mut list[i];
        d.seen = now;
        d.linked = p.linked;
        d.grace = d.grace.max(p.grace);
        if d.name.is_empty() || (fresh && !p.name.is_empty()) {
            d.name = p.name;
        }
        if fresh {
            d.online = true;
            d.kind = p.kind;
            d.percent = p.percent;
            d.level = p.level;
            d.detail = p.detail;
            d.charging = p.charging;
            d.full = p.full;
            d.time = now;
        }
    }
    list.retain(|d| now.saturating_sub(d.seen) <= d.grace.max(MIN_GRACE));
    list.sort_by(|a, b| (a.kind, &a.name, &a.key).cmp(&(b.kind, &b.name, &b.key)));
}

pub fn level_ru(s: &str) -> String {
    match s {
        "Full" => "полный".into(),
        "Good" | "High" => "хороший".into(),
        "Medium" => "средний".into(),
        "Low" => "низкий".into(),
        "Critical" | "Empty" => "почти пуст".into(),
        "charging" | "Charging" => "заряжается".into(),
        o => o.into(),
    }
}

/// «L 80%, R 75%, case 40%» по-русски.
pub fn detail_ru(s: &str) -> String {
    s.split(" \u{B7} AAP").next().unwrap_or("").replace("AAP", "").replace("L ", "левый ").replace("R ", "правый ").replace("case ", "кейс ").trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn p(key: &str, percent: Option<u8>, online: bool) -> Polled {
        Polled {
            key: key.into(), name: key.into(), level: String::new(), detail: String::new(), kind: Kind::Mouse, percent,
            charging: online, full: false, online, linked: true, grace: 1800, vid: 1,
        }
    }
    #[test]
    fn sleeping_keeps_level() {
        let mut l = vec![];
        merge(&mut l, vec![p("a", Some(70), true)], 100);
        merge(&mut l, vec![p("a", None, false)], 160);
        assert_eq!((l[0].percent, l[0].online, l[0].charging, l[0].time), (Some(70), false, false, 100));
        merge(&mut l, vec![], 1900);
        assert_eq!(l.len(), 1, "ещё не прошло полчаса");
        merge(&mut l, vec![], 2000);
        assert!(l.is_empty());
    }
    #[test]
    fn switched_off_without_level_is_hidden() {
        let mut l = vec![];
        let mut x = p("a", None, false);
        x.linked = false;
        merge(&mut l, vec![x], 1);
        assert!(!l[0].shown());
        merge(&mut l, vec![p("a", Some(5), true)], 2);
        assert!(l[0].shown());
    }
    #[test]
    fn words_and_order() {
        let mut l = vec![];
        let mut pad = p("pad", None, true);
        pad.kind = Kind::Gamepad;
        pad.level = "Medium".into();
        let mut h = p("h", Some(1), true);
        h.kind = Kind::Headset;
        merge(&mut l, vec![pad, p("m", Some(2), true), h], 1);
        assert_eq!(l.iter().map(|d| d.key.as_str()).collect::<Vec<_>>(), ["h", "m", "pad"]);
        assert!(l[2].known());
        assert_eq!(level_ru("Medium"), "средний");
        assert_eq!(detail_ru("L 80%, R 75%, case 40% \u{B7} AAP"), "левый 80%, правый 75%, кейс 40%");
        assert_eq!(Kind::from_cpp(2), Kind::Headset);
    }
}
