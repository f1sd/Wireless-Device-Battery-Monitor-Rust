//! История заряда: %LOCALAPPDATA%\BatteryRust\history2.csv,
//! строка = «unix-время;процент;0|1;ключ;имя». Файл читается, только когда открыто окно.

use std::io::Write;
use std::path::{Path, PathBuf};

pub const KEEP_SECS: u64 = 30 * 86400;
const EVERY_SECS: u64 = 30 * 60;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sample {
    pub time: u64,
    pub percent: u8,
    pub charging: bool,
    pub key: String,
    pub name: String,
}

pub fn folder() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("BatteryRust"))
}
pub fn path() -> Option<PathBuf> {
    Some(folder()?.join("history2.csv"))
}

pub fn parse(line: &str) -> Option<Sample> {
    let mut p = line.trim_end().splitn(5, ';');
    Some(Sample {
        time: p.next()?.parse().ok()?,
        percent: p.next()?.parse().ok().filter(|v| *v <= 100)?,
        charging: match p.next()? {
            "0" => false,
            "1" => true,
            _ => return None,
        },
        key: p.next()?.to_string(),
        name: p.next()?.to_string(),
    })
}

pub fn format(s: &Sample) -> String {
    let clean = |t: &str| t.replace([';', '\n', '\r'], " ");
    format!("{};{};{};{};{}\n", s.time, s.percent, s.charging as u8, clean(&s.key), clean(&s.name))
}

/// Пишем, когда изменился процент или зарядка, иначе раз в полчаса.
pub fn worth_writing(last: Option<&Sample>, s: &Sample) -> bool {
    last.is_none_or(|l| l.percent != s.percent || l.charging != s.charging || s.time.saturating_sub(l.time) >= EVERY_SECS)
}

pub fn append(file: &Path, s: &Sample) {
    if let Some(d) = file.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(file) {
        let _ = f.write_all(format(s).as_bytes());
    }
}

pub fn load(file: &Path, since: u64) -> Vec<Sample> {
    let text = std::fs::read_to_string(file).unwrap_or_default();
    text.lines().filter_map(parse).filter(|s| s.time >= since).collect()
}

/// Последний ненулевой заряд каждого устройства.
pub fn last(samples: &[Sample]) -> crate::devices::Memory {
    samples.iter().filter(|s| s.percent > 0).map(|s| (s.key.clone(), (s.percent, s.time))).collect()
}

/// Раз за запуск выбрасывает записи старше 30 дней.
pub fn prune(file: &Path, now: u64) {
    let Ok(text) = std::fs::read_to_string(file) else { return };
    let since = now.saturating_sub(KEEP_SECS);
    if text.lines().next().and_then(parse).is_some_and(|s| s.time >= since) {
        return;
    }
    let kept: String = text.lines().filter_map(parse).filter(|s| s.time >= since).map(|s| format(&s)).collect();
    let tmp = file.with_extension("tmp");
    if std::fs::write(&tmp, kept).is_ok() {
        let _ = std::fs::rename(&tmp, file);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn s(time: u64, percent: u8, charging: bool) -> Sample {
        Sample { time, percent, charging, key: "wlmouse:A883".into(), name: "WLMouse Beast X".into() }
    }
    #[test]
    fn round_trip() {
        let a = s(1_790_000_000, 77, true);
        assert_eq!(parse(&format(&a)), Some(a.clone()));
        let odd = Sample { name: "a;b".into(), ..a };
        assert_eq!(parse(&format(&odd)).unwrap().name, "a b");
        assert_eq!(parse("1;101;0;k;n"), None);
        assert_eq!(parse("179"), None);
    }
    #[test]
    fn write_rules() {
        let a = s(1000, 50, false);
        assert!(worth_writing(None, &a));
        assert!(!worth_writing(Some(&a), &s(1060, 50, false)));
        assert!(worth_writing(Some(&a), &s(1060, 49, false)));
        assert!(worth_writing(Some(&a), &s(1060, 50, true)));
        assert!(worth_writing(Some(&a), &s(1000 + 1800, 50, false)));
    }
    #[test]
    fn prune_old() {
        let f = std::env::temp_dir().join(format!("hist-test-{}.csv", std::process::id()));
        let now = 100 * 86400;
        for x in [s(1, 90, false), s(now - 10, 80, false)] {
            append(&f, &x);
        }
        prune(&f, now);
        assert_eq!(load(&f, 0), vec![s(now - 10, 80, false)]);
        let _ = std::fs::remove_file(&f);
    }
}
