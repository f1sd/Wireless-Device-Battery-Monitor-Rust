//! Главный поток (окна, меню) и поток опроса. Между опросами оба спят в ожидании событий.

use crate::history::{self, Sample};
use crate::protocol::{self, Coll, Io, Kind, Proto, Reading};
use crate::settings::{self, wide, AUTO, HIDDEN};
use crate::strip::{self, Item};
use crate::{graph, hid};
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering::SeqCst};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;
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

struct Slot {
    found: bool,
    now: Reading,
    last: Option<u8>,
    name: String,
    time: u64,
}

struct Choice {
    id: u32,
    name: String,
}

struct Shared {
    ready: bool,
    slots: [Slot; 2],
    choices: [Vec<Choice>; 2],
}

const EMPTY: Slot = Slot { found: false, now: Reading { online: false, percent: None, charging: false }, last: None, name: String::new(), time: 0 };
static SHARED: Mutex<Shared> = Mutex::new(Shared { ready: false, slots: [EMPTY; 2], choices: [const { Vec::new() }; 2] });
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
        HIDDEN => vec![],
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
    let mut s = shared();
    let r = |p, c| Reading { online: true, percent: Some(p), charging: c };
    let t = graph::now();
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "missing") {
        s.slots[1] = EMPTY;
    } else {
        s.slots[1] = Slot { found: true, now: r(64, true), last: Some(64), name: "ATK A9 Ultimate".into(), time: t };
    }
    let low = args.iter().any(|a| a == "low");
    let p = if low { 15 } else { 87 };
    s.slots[0] = Slot { found: true, now: r(p, false), last: Some(p), name: "HyperX Cloud III Wireless".into(), time: t };
    s.ready = true;
    drop(s);
    unsafe { PostMessageW(MAIN.load(SeqCst) as HWND, WM_RESULTS, 0, 0) };
}

fn worker() {
    #[cfg(feature = "demo")]
    if std::env::args().len() > 1 {
        return demo();
    }
    let file = history::path();
    if let Some(f) = &file {
        history::prune(f, graph::now());
    }
    let mut cands: [Vec<(Proto, Coll)>; 2] = Default::default();
    let mut written: [Option<Sample>; 2] = [None; 2];
    let mut quick = 0;
    let mut forced = true;
    let mut first = true;
    loop {
        if forced || idle_ms() < IDLE_MS {
            let talk = TALK.lock().unwrap_or_else(|e| e.into_inner());
            // Список устройств перечитывается, только когда Windows сообщила об изменении.
            if RESCAN.swap(false, SeqCst) {
                let all = hid::enumerate();
                cands = KINDS.map(|k| candidates(&all, k));
                let ch = KINDS.map(|k| choices(&all, k));
                shared().choices = ch;
                quick = 0;
            }
            let mut waiting = false;
            for i in 0..2 {
                let was_online = shared().slots[i].now.online;
                let mut r = ask(&cands[i]);
                if r.is_none() && was_online && !cands[i].is_empty() {
                    std::thread::sleep(Duration::from_millis(250));
                    r = ask(&cands[i]);
                }
                let name = cands[i].get(r.map_or(0, |v| v.1)).map(|c| name_of(&c.1)).unwrap_or_default();
                let mut s = shared();
                let slot = &mut s.slots[i];
                if slot.name != name {
                    slot.last = None; // другое устройство: старый процент к нему не относится
                }
                slot.name = name;
                slot.found = !cands[i].is_empty();
                slot.now = r.map(|v| v.0).unwrap_or_default();
                if let Some(p) = slot.now.percent {
                    slot.last = Some(p);
                    slot.time = graph::now();
                    let sample = Sample { time: slot.time, kind: KINDS[i], percent: p, charging: slot.now.charging };
                    drop(s);
                    if history::worth_writing(written[i].as_ref(), &sample) {
                        if let Some(f) = &file {
                            history::append(f, &sample);
                        }
                        written[i] = Some(sample);
                    }
                } else {
                    waiting |= slot.found && slot.last.is_none();
                }
            }
            drop(talk);
            shared().ready = true;
            unsafe { PostMessageW(MAIN.load(SeqCst) as HWND, WM_RESULTS, 0, 0) };
            quick = if waiting { quick + 1 } else { 0 };
            if first {
                first = false;
                trim();
            }
        }
        // Мышь спала при запуске: несколько раз спросим чаще, потом обычный интервал.
        let ms = if (1..=6).contains(&quick) { 10_000 } else { settings::interval_min() * 60_000 };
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

fn describe(k: Kind, s: &Slot, ready: bool) -> String {
    let t = title(k);
    if !ready {
        return format!("{t}: ищу…");
    }
    if !s.found {
        return format!("{t}: не найдено, нажмите, чтобы выбрать");
    }
    let level = s.last.map_or("заряд неизвестен".into(), |p| format!("{p}%"));
    let state = match (s.now.online, s.now.charging, s.now.percent) {
        (true, true, Some(100)) => ", заряжено",
        (true, true, _) => ", заряжается",
        (true, false, _) => "",
        _ => ", спит или выключено",
    };
    let time = if s.time > 0 { format!(" ({})", graph::clock(s.time)) } else { String::new() };
    format!("{}: {level}{state}{time}", s.name)
}

/// Какие устройства сейчас на полоске, слева направо.
fn visible() -> Vec<usize> {
    (0..2).filter(|i| settings::device(KINDS[*i]) != HIDDEN).collect()
}

fn update_strip() {
    let s = shared();
    let vis = visible();
    let mut items: Vec<Item> = vis
        .iter()
        .map(|&i| {
            let sl = &s.slots[i];
            Item {
                glyph: if KINDS[i] == Kind::Mouse { strip::MOUSE } else { strip::HEADPHONE },
                text: if !s.ready { "…".into() } else { sl.last.filter(|_| sl.found).map_or("?".into(), |p| format!("{p}%")) },
                percent: sl.last.filter(|_| sl.found),
                charging: sl.now.charging,
                dim: !sl.now.online,
            }
        })
        .collect();
    let mut tip = vis.iter().map(|&i| describe(KINDS[i], &s.slots[i], s.ready)).collect::<Vec<_>>().join("\r\n");
    drop(s);
    if items.is_empty() {
        // Всё скрыто: оставляем значок, иначе меню будет неоткуда открыть.
        items.push(Item { glyph: 0xE996, text: "?".into(), percent: None, charging: false, dim: true });
        tip = "Устройства скрыты. Правая кнопка: меню".into();
    }
    strip::set(items, &tip);
}

const ID_REFRESH: usize = 1;
const ID_HISTORY: usize = 2;
const ID_AUTOSTART: usize = 3;
const ID_REPORT: usize = 4;
const ID_EXIT: usize = 5;
const ID_INTERVAL: usize = 100;
const ID_OFFSET: usize = 1000;
const ID_DEVICE: usize = 10_000; // + 1000 на вид; 0 = авто, 1 = скрыть, 2.. = устройства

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
        add(m, base + 2 + n, &c.name, cur == c.id);
    }
    drop(s);
    AppendMenuW(m, MF_SEPARATOR, 0, null());
    add(m, base + 1, "Не показывать", cur == HIDDEN);
    m
}

unsafe fn show_menu(h: HWND, only: Option<usize>) {
    let m = if let Some(i) = only {
        device_menu(i)
    } else {
        let m = CreatePopupMenu();
        for i in 0..2 {
            let text = if settings::device(KINDS[i]) == HIDDEN {
                format!("{}: не показывается", title(KINDS[i]))
            } else {
                let s = shared();
                describe(KINDS[i], &s.slots[i], s.ready).replace(", нажмите, чтобы выбрать", "")
            };
            AppendMenuW(m, MF_POPUP, device_menu(i) as usize, wide(&text.replace('&', "&&")).as_ptr());
        }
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
    command(h, cmd);
}

unsafe fn command(h: HWND, cmd: usize) {
    match cmd {
        0 => {}
        ID_REFRESH => refresh(true),
        ID_HISTORY => graph::open(),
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
                1 => HIDDEN,
                _ => match shared().choices[i].get(n - 2) {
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
    let Some(f) = history::path().map(|p| p.with_file_name("devices.txt")) else { return };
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
            let slot = visible().get(wp).copied();
            let found = slot.is_some_and(|i| shared().slots[i].found);
            match slot {
                Some(_) if lp == 0 && found => graph::open(),
                Some(i) if lp == 0 => show_menu(h, Some(i)),
                _ => show_menu(h, None),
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
        std::thread::Builder::new().stack_size(128 * 1024).spawn(worker).ok();

        let mut m: MSG = zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
}
