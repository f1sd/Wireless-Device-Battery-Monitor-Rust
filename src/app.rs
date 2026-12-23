//! Главный поток (окна, меню) и поток опроса. Между опросами оба спят в ожидании событий.

use crate::history::{self, Sample};
use crate::devices::{self, detail_ru, level_ru, Device, Kind, Polled};
use crate::protocol::{self, Coll, Io, Proto, Reading};
use crate::settings::{self, wide, AUTO};
use crate::strip::{self, Item};
use crate::{drivers, graph, hid};
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering::SeqCst};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::ProcessStatus::EmptyWorkingSet;
use windows_sys::Win32::System::SystemInformation::GetTickCount;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const KINDS: [Kind; 2] = [Kind::Headset, Kind::Mouse];
const WM_RESULTS: u32 = WM_APP + 1;
const WM_CLICK: u32 = WM_APP + 2;
const WM_BAR_MOVED: u32 = WM_APP + 3;
const T_DEVICES: usize = 1;
const T_PLACE: usize = 2;
const T_GUARD: usize = 3;
/// Никто не трогал ПК: не опрашиваем, чтобы обмен с устройствами не мешал экрану гаснуть.
const IDLE_MS: u32 = 60_000;

struct Choice {
    id: u32,
    name: String,
}

struct Shared {
    ready: bool,
    devices: Vec<Device>,
    unsupported: Vec<String>,
    choices: [Vec<Choice>; 2],
}

static SHARED: Mutex<Shared> = Mutex::new(Shared { ready: false, devices: vec![], unsupported: vec![], choices: [const { Vec::new() }; 2] });
/// Держится, пока идёт обмен с устройствами: опрос и отчёт не должны мешать друг другу.
static TALK: Mutex<()> = Mutex::new(());
static RESCAN: AtomicBool = AtomicBool::new(true);
static WAKE: AtomicIsize = AtomicIsize::new(0);
static MAIN: AtomicIsize = AtomicIsize::new(0);
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

fn shared() -> MutexGuard<'static, Shared> {
    SHARED.lock().unwrap_or_else(|e| e.into_inner())
}

/// Отдаёт системе память, нужную только при запуске или для окна истории.
pub fn trim() {
    unsafe { EmptyWorkingSet(GetCurrentProcess()) };
}

fn refresh(rescan: bool) {
    if rescan {
        RESCAN.store(true, SeqCst);
    }
    unsafe { SetEvent(WAKE.load(SeqCst) as HANDLE) };
}

// ---- поток опроса ----

fn candidates(all: &[Coll], k: Kind) -> Vec<(Proto, Coll)> {
    match settings::device(k) {
        AUTO => protocol::detect(all, k),
        id => protocol::manual(all, k, (id >> 16) as u16, id as u16),
    }
}

fn choices(all: &[Coll], k: Kind) -> Vec<Choice> {
    let mut out: Vec<Choice> = vec![];
    for c in all {
        let id = (c.vid as u32) << 16 | c.pid as u32;
        if out.iter().any(|o| o.id == id) || protocol::manual(all, k, c.vid, c.pid).is_empty() {
            continue;
        }
        let name = match hid::product(c) {
            n if n.is_empty() => protocol::known_name(c.vid, c.pid).unwrap_or("Без названия").to_string(),
            n => n,
        };
        out.push(Choice { id, name: format!("{name}  ({:04X}:{:04X})", c.vid, c.pid) });
    }
    out
}

fn name_of(c: &Coll) -> String {
    if let Some(n) = protocol::known_name(c.vid, c.pid) {
        return n.to_string();
    }
    let n = hid::product(c);
    if n.is_empty() { format!("{:04X}:{:04X}", c.vid, c.pid) } else { n }
}

fn ask(cands: &[(Proto, Coll)]) -> Option<(Reading, usize)> {
    let mut best: Option<(Reading, usize)> = None;
    for (i, (p, c)) in cands.iter().enumerate() {
        let Some(mut d) = hid::Dev::open(c) else { continue };
        if let Some(r) = protocol::query(*p, &mut d) {
            best = Some(match best {
                Some((b, j)) if protocol::better(b, r) == b => (b, j),
                _ => (r, i),
            });
        }
    }
    best
}

#[cfg(feature = "demo")]
fn demo() {
    let d = |key: &str, name: &str, kind, percent, charging| Polled {
        key: key.into(), name: name.into(), level: String::new(), detail: String::new(), kind, percent: Some(percent),
        charging, full: false, online: true, linked: true, wired: false, grace: 0, vid: 0,
    };
    let mut pad = d("xinput", "Xbox controller 1", Kind::Gamepad, 55, false);
    pad.level = "Medium".into();
    let mut s = shared();
    devices::merge(&mut s.devices, vec![
        d("h", "MCHOSE V9 Pro 2", Kind::Headset, 87, false),
        d("m", "WLMouse Beast X 8K", Kind::Mouse, 64, true),
        d("k", "X68HE", Kind::Keyboard, 0, false),
        pad,
    ], &Default::default(), graph::now());
    s.unsupported.push("2.4G Wireless Receiver (1234:5678)".into());
    s.ready = true;
    drop(s);
    unsafe { PostMessageW(MAIN.load(SeqCst) as HWND, WM_RESULTS, 0, 0) };
}

/// Запасные протоколы: только для устройств, которых не нашли основные драйверы.
fn fallback(cands: &[Vec<(Proto, Coll)>; 2], found: &mut Vec<Polled>) {
    for (k, c) in KINDS.iter().zip(cands) {
        let Some((_, first)) = c.first() else { continue };
        let vid = first.vid;
        let taken = found.iter().any(|d| d.vid == vid && d.kind == *k)
            || shared().devices.iter().any(|d| d.vid == vid && d.kind == *k && !d.key.starts_with("rust:"));
        if taken {
            continue;
        }
        if let Some((r, i)) = ask(c) {
            let c = &c[i].1;
            found.push(Polled {
                key: format!("rust:{:04X}:{:04X}", c.vid, c.pid),
                name: name_of(c),
                level: String::new(),
                detail: String::new(),
                kind: *k,
                percent: r.percent,
                charging: r.charging,
                full: r.charging && r.percent == Some(100),
                online: r.online,
                linked: true,
                wired: false,
                grace: 1800,
                vid,
            });
        }
    }
}

/// Полный поиск повторяется так часто: вдруг проснулось то, что раньше молчало.
const FULL_EVERY: Duration = Duration::from_secs(600);

fn worker() {
    #[cfg(feature = "demo")]
    if std::env::args().len() > 1 {
        return demo();
    }
    let file = history::path();
    if let Some(f) = &file {
        history::prune(f, graph::now());
    }
    let memory = file.as_ref().map(|f| history::last(&history::load(f, 0))).unwrap_or_default();
    let mut cands: [Vec<(Proto, Coll)>; 2] = Default::default();
    let mut written: Vec<Sample> = vec![];
    let mut last_full: Option<Instant> = None;
    let mut extra = 0; // сколько ранних полных поисков осталось после запуска или подключения
    let mut forced = true;
    let mut first = true;
    loop {
        let mut retry = None;
        if forced || idle_ms() < IDLE_MS {
            let talk = TALK.lock().unwrap_or_else(|e| e.into_inner());
            let rescan = RESCAN.swap(false, SeqCst);
            if rescan {
                let all = hid::enumerate();
                cands = KINDS.map(|k| candidates(&all, k));
                let ch = KINDS.map(|k| choices(&all, k));
                shared().choices = ch;
                extra = 3;
            }
            let full = rescan || extra > 0 || last_full.is_none_or(|t| t.elapsed() >= FULL_EVERY);
            let mut r = drivers::poll(full, settings::unknown());
            // Приёмник иногда пропускает один запрос: переспрашиваем сразу, чтобы заряд не мигал.
            let lost = shared().devices.iter().any(|d| d.online && !d.wired && !r.devices.iter().any(|p| p.key == d.key && p.fresh()) && !d.key.starts_with("rust:"));
            if lost {
                std::thread::sleep(Duration::from_millis(250));
                for p in drivers::poll(false, settings::unknown()).devices {
                    match r.devices.iter_mut().find(|o| o.key == p.key) {
                        Some(o) if p.fresh() => *o = p,
                        Some(_) => {}
                        None => r.devices.push(p),
                    }
                }
            }
            if full {
                last_full = Some(Instant::now());
                extra = (extra - 1).max(0);
                shared().unsupported = std::mem::take(&mut r.unsupported);
            }
            retry = r.retry_ms;
            fallback(&cands, &mut r.devices);
            drop(talk);

            let now = graph::now();
            let mut s = shared();
            devices::merge(&mut s.devices, r.devices, &memory, now);
            s.ready = true;
            let samples: Vec<Sample> = s
                .devices
                .iter()
                // Уровень словами в график не пишем: его процент условный.
                .filter(|d| d.online && d.level.is_empty())
                .filter_map(|d| Some(Sample { time: now, percent: d.percent?, charging: d.charging || d.full, key: d.key.clone(), name: d.name.clone() }))
                .collect();
            drop(s);
            for x in samples {
                let i = written.iter().position(|w| w.key == x.key);
                if history::worth_writing(i.map(|i| &written[i]), &x) {
                    if let Some(f) = &file {
                        history::append(f, &x);
                    }
                    match i {
                        Some(i) => written[i] = x,
                        None => written.push(x),
                    }
                }
            }
            unsafe { PostMessageW(MAIN.load(SeqCst) as HWND, WM_RESULTS, 0, 0) };
            if first {
                first = false;
                trim();
            }
        }
        // После запуска или подключения дважды ищем повторно через 15 с: мышь могла спать.
        let mut ms = if extra > 0 { 15_000 } else { settings::interval_min() * 60_000 };
        if let Some(r) = retry {
            ms = ms.min(r.max(1000));
        }
        forced = unsafe { WaitForSingleObject(WAKE.load(SeqCst) as HANDLE, ms) } == WAIT_OBJECT_0;
    }
}

fn idle_ms() -> u32 {
    unsafe {
        let mut l = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
        if GetLastInputInfo(&mut l) == 0 { 0 } else { GetTickCount().wrapping_sub(l.dwTime) }
    }
}

// ---- главный поток ----

fn title(k: Kind) -> &'static str {
    if k == Kind::Mouse { "Мышь" } else { "Наушники" }
}

fn describe(d: &Device) -> String {
    if d.wired {
        return format!("{}: проводное подключение", d.name);
    }
    let level = match (d.level.is_empty(), d.percent) {
        (false, _) => level_ru(&d.level),
        (true, Some(p)) => format!("{p}%"),
        _ => "заряд неизвестен".into(),
    };
    let detail = Some(detail_ru(&d.detail)).filter(|t| !t.is_empty()).map_or(String::new(), |t| format!(" ({t})"));
    let state = match (d.online, d.full, d.charging) {
        (true, true, _) => ", заряжено",
        (true, _, true) => ", заряжается",
        (true, ..) => "",
        _ => ", спит или выключено",
    };
    let time = if d.time > 0 { format!(" ({})", graph::stamp(d.time)) } else { String::new() };
    format!("{}: {level}{detail}{state}{time}", d.name)
}

fn visible(s: &Shared) -> Vec<&Device> {
    s.devices.iter().filter(|d| d.shown() && !settings::hidden(&d.key)).collect()
}

fn update_strip() {
    let s = shared();
    let vis = visible(&s);
    let mut items: Vec<Item> = vis
        .iter()
        .map(|d| Item {
            glyph: strip::glyph(d.kind),
            wired: d.wired,
            text: if d.wired { String::new() } else { match (d.level.is_empty(), d.percent) {
                (false, _) => level_ru(&d.level),
                (true, Some(p)) => format!("{p}%"),
                _ => "?".into(),
            } },
            percent: d.percent,
            charging: d.charging,
            full: d.full,
            dim: !d.online,
        })
        .collect();
    let mut tip = vis.iter().map(|d| describe(d)).collect::<Vec<_>>().join("\r\n");
    if items.is_empty() {
        // Значок остаётся всегда, иначе меню будет неоткуда открыть.
        let text = if s.ready { "?" } else { "…" };
        items.push(Item { glyph: strip::BATTERY, wired: false, text: text.into(), percent: None, charging: false, full: false, dim: true });
        tip = match (s.ready, s.devices.is_empty()) {
            (false, _) => "Ищу устройства…",
            (_, true) => "Устройства не найдены. Нажмите, чтобы выбрать вручную",
            _ => "Нет данных о заряде. Нажмите, чтобы открыть меню",
        }
        .into();
    }
    drop(s);
    strip::set(items, &tip);
}

const ID_REFRESH: usize = 1;
const ID_HISTORY: usize = 2;
const ID_AUTOSTART: usize = 3;
const ID_REPORT: usize = 4;
const ID_EXIT: usize = 5;
const ID_UNKNOWN: usize = 6;
const ID_INTERVAL: usize = 100;
const ID_OFFSET: usize = 1000;
const ID_SHOW: usize = 3000;
const ID_DEVICE: usize = 10_000; // + 1000 на вид; 0 = авто, 1.. = устройства

unsafe fn add(m: HMENU, id: usize, text: &str, checked: bool) {
    AppendMenuW(m, MF_STRING | if checked { MF_CHECKED } else { 0 }, id, wide(&text.replace('&', "&&")).as_ptr());
}

unsafe fn device_menu(i: usize) -> HMENU {
    let m = CreatePopupMenu();
    let base = ID_DEVICE + i * 1000;
    let cur = settings::device(KINDS[i]);
    add(m, base, "Определять автоматически", cur == AUTO);
    AppendMenuW(m, MF_SEPARATOR, 0, null());
    let s = shared();
    if s.choices[i].is_empty() {
        AppendMenuW(m, MF_STRING | MF_GRAYED, 0, windows_sys::w!("Подходящих устройств не видно"));
    }
    for (n, c) in s.choices[i].iter().enumerate().take(900) {
        add(m, base + 1 + n, &c.name, cur == c.id);
    }
    m
}

unsafe fn show_menu(h: HWND) {
    // Галочки должны менять то, что человек видел в меню, даже если опрос успел обновить список.
    let mut keys: Vec<String> = vec![];
    let m = {
        let m = CreatePopupMenu();
        let s = shared();
        for d in s.devices.iter().filter(|d| d.shown()).take(100) {
            add(m, ID_SHOW + keys.len(), &describe(d), !settings::hidden(&d.key));
            keys.push(d.key.clone());
        }
        if keys.is_empty() {
            AppendMenuW(m, MF_STRING | MF_GRAYED, 0, if s.ready { windows_sys::w!("Устройства не найдены") } else { windows_sys::w!("Ищу устройства…") });
        }
        let sub = CreatePopupMenu();
        for u in &s.unsupported {
            AppendMenuW(sub, MF_STRING | MF_GRAYED, 0, wide(&format!("Заряд не читается: {}", u.replace('&', "&&"))).as_ptr());
        }
        if !s.unsupported.is_empty() {
            AppendMenuW(sub, MF_SEPARATOR, 0, null());
        }
        drop(s);
        add(sub, ID_UNKNOWN, "Пробовать неизвестные устройства", settings::unknown());
        for i in 0..2 {
            AppendMenuW(sub, MF_POPUP, device_menu(i) as usize, wide(&format!("{} вручную", title(KINDS[i]))).as_ptr());
        }
        AppendMenuW(m, MF_POPUP, sub as usize, windows_sys::w!("Нет моего устройства"));
        AppendMenuW(m, MF_SEPARATOR, 0, null());
        add(m, ID_REFRESH, "Обновить сейчас", false);
        add(m, ID_HISTORY, "История заряда", false);
        let sub = CreatePopupMenu();
        for v in [1, 2, 5, 15] {
            add(sub, ID_INTERVAL + v, &format!("{v} мин"), settings::interval_min() == v as u32);
        }
        AppendMenuW(m, MF_POPUP, sub as usize, windows_sys::w!("Проверять каждые"));
        let sub = CreatePopupMenu();
        for v in [0, 40, 80, 120, 160, 200, 300] {
            let t = if v == 0 { "Вплотную к трею".into() } else { format!("Левее на {v}") };
            add(sub, ID_OFFSET + v, &t, settings::offset() == v as i32);
        }
        AppendMenuW(m, MF_POPUP, sub as usize, windows_sys::w!("Положение"));
        AppendMenuW(m, MF_SEPARATOR, 0, null());
        add(m, ID_AUTOSTART, "Запускать вместе с Windows", settings::autostart());
        add(m, ID_REPORT, "Отчёт об устройствах", false);
        add(m, ID_EXIT, "Выход", false);
        m
    };
    let mut p: POINT = zeroed();
    GetCursorPos(&mut p);
    SetForegroundWindow(h);
    let cmd = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN, p.x, p.y, 0, h, null()) as usize;
    PostMessageW(h, WM_NULL, 0, 0);
    DestroyMenu(m);
    if let Some(k) = cmd.checked_sub(ID_SHOW).and_then(|i| keys.get(i)) {
        settings::set_hidden(k, !settings::hidden(k));
        update_strip();
        graph::refresh();
        return;
    }
    command(h, cmd);
}

unsafe fn command(h: HWND, cmd: usize) {
    match cmd {
        0 => {}
        ID_REFRESH => refresh(true),
        ID_HISTORY => graph::open(),
        ID_UNKNOWN => {
            settings::set_unknown(!settings::unknown());
            refresh(true);
        }
        ID_AUTOSTART => settings::set_autostart(!settings::autostart()),
        ID_REPORT => {
            std::thread::spawn(report);
        }
        ID_EXIT => {
            DestroyWindow(h);
        }
        ID_DEVICE.. => {
            let (i, n) = ((cmd - ID_DEVICE) / 1000, (cmd - ID_DEVICE) % 1000);
            let id = match n {
                0 => AUTO,
                _ => match shared().choices[i].get(n - 1) {
                    Some(c) => c.id,
                    None => return,
                },
            };
            settings::set_device(KINDS[i], id);
            update_strip();
            refresh(true);
        }
        ID_OFFSET.. => {
            settings::set_offset((cmd - ID_OFFSET) as u32);
            strip::place();
        }
        ID_INTERVAL.. => {
            settings::set_interval_min((cmd - ID_INTERVAL) as u32);
            refresh(false);
        }
        _ => {}
    }
}

/// Записывает обмен с устройством для отчёта.
struct Logged<'a> {
    dev: hid::Dev,
    log: &'a mut String,
}
impl Logged<'_> {
    fn line(&mut self, dir: &str, d: &[u8]) {
        let hex: Vec<String> = d.iter().take(20).map(|b| format!("{b:02X}")).collect();
        *self.log += &format!("      {dir} {}\r\n", hex.join(" "));
    }
}
impl Io for Logged<'_> {
    fn write(&mut self, d: &[u8]) -> bool {
        self.line("->", d);
        let ok = self.dev.write(d);
        if !ok {
            *self.log += "      запись не принята\r\n";
        }
        ok
    }
    fn set_feature(&mut self, d: &[u8]) -> bool {
        self.line("=>", d);
        self.dev.set_feature(d)
    }
    fn read(&mut self, t: Duration) -> Option<Vec<u8>> {
        let r = self.dev.read(t);
        match &r {
            Some(d) => self.line("<-", d),
            None => *self.log += "      нет ответа\r\n",
        }
        r
    }
    fn flush(&mut self) {
        self.dev.flush()
    }
}

fn report() {
    let mut log = format!("BatteryRust {}\r\n", env!("CARGO_PKG_VERSION"));
    log += &format!("\r\n{}\r\n", strip::state());
    let talk = TALK.lock().unwrap_or_else(|e| e.into_inner());
    let all = hid::enumerate();
    log += "HID-устройства (VID:PID, страница:назначение, вход/выход/feature):\r\n";
    for c in &all {
        log += &format!("  {:04X}:{:04X}  {:04X}:{:04X}  {}/{}/{}  {}\r\n", c.vid, c.pid, c.page, c.usage, c.in_len, c.out_len, c.feat_len, hid::product(c));
    }
    log += "\r\nНайдено:\r\n";
    {
        let s = shared();
        for d in &s.devices {
            log += &format!("  {}  [{}]\r\n", describe(d), d.key);
        }
        for u in &s.unsupported {
            log += &format!("  заряд не читается: {u}\r\n");
        }
    }
    log += "\r\nЗапасные протоколы:";
    for k in KINDS {
        log += &format!("\r\n{} (настройка {:08X}):\r\n", title(k), settings::device(k));
        for (p, c) in candidates(&all, k) {
            log += &format!("  {:04X}:{:04X} {:04X}:{:04X} протокол {p:?}\r\n", c.vid, c.pid, c.page, c.usage);
            match hid::Dev::open(&c) {
                Some(dev) => {
                    let r = protocol::query(p, &mut Logged { dev, log: &mut log });
                    log += &format!("    итог: {r:?}\r\n");
                }
                None => log += "    не открывается (занято другой программой?)\r\n",
            }
        }
    }
    drop(talk);
    let Some(f) = history::folder().map(|p| p.join("devices.txt")) else { return };
    if let Some(d) = f.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if std::fs::write(&f, format!("\u{FEFF}{log}")).is_ok() {
        let _ = std::process::Command::new("notepad.exe").arg(&f).spawn();
    }
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_RESULTS => {
            update_strip();
            graph::refresh();
        }
        WM_CLICK => {
            let any = !visible(&shared()).is_empty();
            if lp == 0 && any {
                graph::open();
            } else {
                show_menu(h);
            }
        }
        // Событий бывает много подряд: ставим полоску один раз, когда всё успокоится.
        WM_BAR_MOVED => {
            SetTimer(h, T_PLACE, 60, None);
        }
        WM_TIMER => match wp {
            T_DEVICES => {
                KillTimer(h, T_DEVICES);
                refresh(true);
            }
            T_PLACE => {
                KillTimer(h, T_PLACE);
                strip::place();
            }
            _ => {
                let _ = strip::ensure();
                strip::place();
            }
        },
        // Подключили кабель или приёмник: сразу перечитываем устройства, индикатор зарядки не ждёт минуту.
        WM_DEVICECHANGE => {
            SetTimer(h, T_DEVICES, 1500, None);
            return 1;
        }
        WM_POWERBROADCAST if wp == PBT_APMRESUMEAUTOMATIC as usize => {
            SetTimer(h, T_DEVICES, 3000, None);
        }
        WM_SETTINGCHANGE | WM_DISPLAYCHANGE | WM_THEMECHANGED => strip::paint(),
        WM_DESTROY => {
            strip::destroy();
            // Закрываем сеансы с AirPods; если идёт опрос, ждать его не будем.
            if TALK.try_lock().is_ok() {
                drivers::shutdown();
            }
            PostQuitMessage(0);
        }
        _ if msg != 0 && msg == TASKBAR_CREATED.load(SeqCst) => {
            let _ = strip::ensure();
            strip::paint();
        }
        _ => {}
    }
    DefWindowProcW(h, msg, wp, lp)
}

unsafe fn message(text: &str) {
    MessageBoxW(null_mut(), wide(text).as_ptr(), windows_sys::w!("BatteryRust"), MB_OK | MB_ICONWARNING);
}

/// Новый запуск заменяет уже работающую копию: так обновление .exe не требует диспетчера задач.
unsafe fn single_instance() -> bool {
    for _ in 0..50 {
        let m = CreateMutexW(null(), 0, windows_sys::w!("BatteryRustSingleInstance"));
        if !m.is_null() && GetLastError() != ERROR_ALREADY_EXISTS {
            return true;
        }
        if !m.is_null() {
            CloseHandle(m);
        }
        let old = FindWindowW(windows_sys::w!("BatteryRustMain"), null());
        if !old.is_null() {
            PostMessageW(old, WM_CLOSE, 0, 0);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

pub fn run() {
    unsafe {
        if !single_instance() {
            message("Старая копия программы не закрывается. Завершите BatteryRust в диспетчере задач и запустите снова.");
            return;
        }
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        settings::init_autostart();
        let inst = GetModuleHandleW(null());
        let class = windows_sys::w!("BatteryRustMain");
        let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: inst, lpszClassName: class, ..zeroed() };
        RegisterClassW(&wc);
        TASKBAR_CREATED.store(RegisterWindowMessageW(windows_sys::w!("TaskbarCreated")), SeqCst);
        // Обычное скрытое окно, не message-only: иначе не придут TaskbarCreated и смена темы.
        let h = CreateWindowExW(WS_EX_TOOLWINDOW, class, windows_sys::w!("BatteryRust"), WS_POPUP, 0, 0, 0, 0, null_mut(), null_mut(), inst, null());
        if h.is_null() {
            return;
        }
        MAIN.store(h as isize, SeqCst);
        WAKE.store(CreateEventW(null(), 0, 0, null()) as isize, SeqCst);
        strip::init(h, WM_CLICK, WM_BAR_MOVED);
        if let Err(code) = strip::ensure() {
            message(&format!("Не удалось добавить полоску на панель задач (ошибка Windows {code})."));
        }
        update_strip();
        // Страховка раз в 5 с, если проводник перезапустился или перекрыл полоску. Windows объединяет её с другими таймерами.
        SetCoalescableTimer(h, T_GUARD, 5000, None, 1000);
        std::thread::Builder::new().spawn(worker).ok();

        let mut m: MSG = zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
}
