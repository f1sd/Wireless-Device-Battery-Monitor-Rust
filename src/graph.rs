//! Окно истории заряда. Создаётся по клику и полностью освобождается при закрытии.

use crate::history::{self, Sample};
use crate::settings::{self, wide};
use std::cell::{Cell, RefCell};
use std::mem::zeroed;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime};
use windows_sys::Win32::System::Time::SystemTimeToFileTime;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const RANGES: [(&str, u64); 3] = [("24 часа", 86400), ("7 дней", 7 * 86400), ("30 дней", 30 * 86400)];
/// Дольше этого записей не было: ПК или устройство были выключены, линию не соединяем.
const GAP: u64 = 45 * 60;
const SS: i32 = 3; // линии рисуются втрое крупнее и уменьшаются: сглаживание без GDI+

thread_local! {
    static WND: Cell<HWND> = const { Cell::new(null_mut()) };
    static RANGE: Cell<usize> = const { Cell::new(0) };
    static DATA: RefCell<Vec<Sample>> = const { RefCell::new(Vec::new()) };
}

pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn utc_offset() -> i64 {
    unsafe {
        let (mut l, mut s) = (zeroed(), zeroed());
        GetLocalTime(&mut l);
        GetSystemTime(&mut s);
        let t = |st| {
            let mut f: FILETIME = zeroed();
            SystemTimeToFileTime(st, &mut f);
            ((f.dwHighDateTime as i64) << 32 | f.dwLowDateTime as i64) / 10_000_000
        };
        // Округляем до 15 минут: между двумя вызовами могла смениться секунда.
        ((t(&l) - t(&s)) as f64 / 900.0).round() as i64 * 900
    }
}

/// (день, месяц, часы, минуты) местного времени.
fn local(t: i64) -> (i64, i64, i64, i64) {
    let z = t.div_euclid(86400) + 719468;
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let s = t.rem_euclid(86400);
    (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 }, s / 3600, s % 3600 / 60)
}

pub fn clock(t: u64) -> String {
    let (_, _, h, m) = local(t as i64 + utc_offset());
    format!("{h:02}:{m:02}")
}

/// Время замера; если он не сегодняшний, то с датой.
pub fn stamp(t: u64) -> String {
    let off = utc_offset();
    let ((d, m, ..), (d2, m2, ..)) = (local(t as i64 + off), local(now() as i64 + off));
    if (d, m) == (d2, m2) { clock(t) } else { format!("{d:02}.{m:02} {}", clock(t)) }
}

pub fn open() {
    unsafe {
        reload();
        if !WND.get().is_null() {
            InvalidateRect(WND.get(), null(), 0);
            ShowWindow(WND.get(), SW_RESTORE);
            SetForegroundWindow(WND.get());
            return;
        }
        let inst = GetModuleHandleW(null());
        let class = windows_sys::w!("BatteryRustGraph");
        let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: inst, hCursor: LoadCursorW(null_mut(), IDC_ARROW), lpszClassName: class, ..zeroed() };
        RegisterClassW(&wc);
        let h = CreateWindowExW(0, class, windows_sys::w!("История заряда"), WS_OVERLAPPEDWINDOW, CW_USEDEFAULT, CW_USEDEFAULT, 760, 440, null_mut(), null_mut(), inst, null());
        if h.is_null() {
            return;
        }
        WND.set(h);
        let d = GetDpiForWindow(h).max(96) as i32;
        SetWindowPos(h, null_mut(), 0, 0, 760 * d / 96, 440 * d / 96, SWP_NOMOVE | SWP_NOZORDER);
        let dark = !settings::light_taskbar() as i32;
        DwmSetWindowAttribute(h, 20, &dark as *const i32 as *const _, 4);
        ShowWindow(h, SW_SHOW);
        SetForegroundWindow(h);
    }
}

fn reload() {
    let since = now().saturating_sub(history::KEEP_SECS);
    DATA.set(history::path().map(|p| history::load(&p, since)).unwrap_or_default());
}

/// Устройства в истории: ключ и последнее имя. Скрытые в меню не показываем.
fn series() -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vec![];
    DATA.with_borrow(|d| {
        for s in d {
            match out.iter_mut().find(|o| o.0 == s.key) {
                Some(o) => {
                    if o.1 != s.name {
                        o.1 = s.name.clone();
                    }
                }
                None => out.push((s.key.clone(), s.name.clone())),
            }
        }
    });
    // Одни нули: у устройства нет батареи (так писала версия 0.2.0).
    out.retain(|o| !settings::hidden(&o.0) && DATA.with_borrow(|d| d.iter().any(|s| s.key == o.0 && s.percent > 0)));
    out
}

/// После нового замера обновляет открытое окно.
pub fn refresh() {
    if !WND.get().is_null() {
        reload();
        unsafe { InvalidateRect(WND.get(), null(), 0) };
    }
}

fn tab_rect(i: usize, px: &dyn Fn(i32) -> i32) -> RECT {
    let x = px(20) + i as i32 * px(88);
    RECT { left: x, top: px(14), right: x + px(80), bottom: px(42) }
}

unsafe fn put(dc: HDC, s: &str, mut r: RECT, c: u32, flags: u32) {
    let w = wide(s);
    SetTextColor(dc, c);
    DrawTextW(dc, w.as_ptr(), -1, &mut r, flags | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_NOCLIP);
}

unsafe fn fill(dc: HDC, r: RECT, c: u32) {
    let b = CreateSolidBrush(c);
    FillRect(dc, &r, b);
    DeleteObject(b);
}

unsafe fn draw(h: HWND, out: HDC) {
    let mut c: RECT = zeroed();
    GetClientRect(h, &mut c);
    let d = GetDpiForWindow(h).max(96) as i32;
    let px = |v: i32| v * d / 96;
    let dark = !settings::light_taskbar();
    // Цвета GDI: 0x00BBGGRR.
    let (bg, fg, grid, tab) = if dark { (0x202020, 0xF0F0F0, 0x3A3A3A, 0x3C3C3C) } else { (0xFFFFFF, 0x202020, 0xE4E4E4, 0xE6E6E6) };
    let muted = if dark { 0xA0A0A0 } else { 0x6A6A6A };
    // Мышь и наушники почти всегда первые две линии; цвета различимы на обоих фонах.
    const DARK: [u32; 6] = [0x50A8FF, 0xFFB060, 0xE080D0, 0x60E0F0, 0xD0D060, 0xC0C0C0];
    const LIGHT: [u32; 6] = [0x1060D0, 0xC46A00, 0x9A3090, 0x108898, 0x808000, 0x606060];
    let color = |i: usize| (if dark { DARK } else { LIGHT })[i % 6];
    let names = series();
    let green = if dark { 0x60D070 } else { 0x2C8A20 };

    let dc = CreateCompatibleDC(out);
    let bmp = CreateCompatibleBitmap(out, c.right.max(1), c.bottom.max(1));
    let ob = SelectObject(dc, bmp);
    fill(dc, c, bg);
    SetBkMode(dc, TRANSPARENT as i32);
    let font = CreateFontW(-px(13), 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET as u32, 0, 0, CLEARTYPE_QUALITY as u32, 0, windows_sys::w!("Segoe UI"));
    let of = SelectObject(dc, font);

    let plot = RECT { left: px(56), top: px(60), right: c.right - px(24), bottom: c.bottom - px(74) };
    let (pw, ph) = (plot.right - plot.left, plot.bottom - plot.top);
    let end = now();
    let span = RANGES[RANGE.get()].1;
    let start = end - span;

    if pw > px(40) && ph > px(40) {
        // Линии: сначала крупно, потом уменьшение.
        let big = CreateCompatibleDC(out);
        let bb = CreateCompatibleBitmap(out, pw * SS, ph * SS);
        let obb = SelectObject(big, bb);
        fill(big, RECT { left: 0, top: 0, right: pw * SS, bottom: ph * SS }, bg);
        let yy = |p: i32| ((100 - p) * (ph - 1) * SS) / 100;
        for p in [0, 25, 50, 75, 100] {
            let y = yy(p).min((ph - 1) * SS);
            fill(big, RECT { left: 0, top: y, right: pw * SS, bottom: y + SS }, grid);
        }
        DATA.with_borrow(|data| {
            for (k, (key, _)) in names.iter().enumerate() {
                let pts: Vec<&Sample> = data.iter().filter(|s| s.key == *key && s.time >= start && s.time <= end).collect();
                let pos = |s: &Sample| (((s.time - start) as i64 * (pw as i64 * SS as i64) / span as i64) as i32, yy(s.percent as i32));
                for (i, s) in pts.iter().enumerate() {
                    let c = if s.charging { green } else { color(k) };
                    let (x, y) = pos(s);
                    if i > 0 && s.time - pts[i - 1].time <= GAP {
                        let pen = CreatePen(PS_SOLID, px(2) * SS, if pts[i - 1].charging { green } else { color(k) });
                        let op = SelectObject(big, pen);
                        let (x0, y0) = pos(pts[i - 1]);
                        MoveToEx(big, x0, y0, null_mut());
                        LineTo(big, x, y);
                        SelectObject(big, op);
                        DeleteObject(pen);
                    } else {
                        let b = CreateSolidBrush(c);
                        let (o, op) = (SelectObject(big, b), SelectObject(big, GetStockObject(NULL_PEN)));
                        let r = px(2) * SS;
                        Ellipse(big, x - r, y - r, x + r, y + r);
                        SelectObject(big, op);
                        SelectObject(big, o);
                        DeleteObject(b);
                    }
                }
            }
        });
        SetStretchBltMode(dc, HALFTONE);
        SetBrushOrgEx(dc, 0, 0, null_mut());
        StretchBlt(dc, plot.left, plot.top, pw, ph, big, 0, 0, pw * SS, ph * SS, SRCCOPY);
        SelectObject(big, obb);
        DeleteObject(bb);
        DeleteDC(big);

        for p in [0, 25, 50, 75, 100] {
            let y = plot.top + (100 - p) * (ph - 1) / 100;
            put(dc, &format!("{p}%"), RECT { left: 0, top: y - px(10), right: plot.left - px(8), bottom: y + px(10) }, muted, DT_RIGHT);
        }
        // Подписи времени: каждые 4 часа, сутки или 5 суток, по местной полуночи.
        let step = [4 * 3600, 86400, 5 * 86400][RANGE.get()] as i64;
        let off = utc_offset();
        let mut t = (start as i64 + off).div_euclid(step) * step + step;
        while t - off <= end as i64 {
            let x = plot.left + ((t - off - start as i64) * pw as i64 / span as i64) as i32;
            let (day, mon, hour, min) = local(t);
            let s = if RANGE.get() == 0 { format!("{hour:02}:{min:02}") } else { format!("{day:02}.{mon:02}") };
            if x > plot.left + px(14) && x < plot.right - px(14) {
                put(dc, &s, RECT { left: x - px(40), top: plot.bottom + px(8), right: x + px(40), bottom: plot.bottom + px(28) }, muted, DT_CENTER);
            }
            t += step;
        }
        let empty = DATA.with_borrow(|v| !v.iter().any(|s| s.time >= start));
        if empty {
            put(dc, "Пока нет данных: история копится, пока программа запущена", plot, muted, DT_CENTER);
        }
    }
    for (i, (name, _)) in RANGES.iter().enumerate() {
        let r = tab_rect(i, &px);
        if i == RANGE.get() {
            fill(dc, r, tab);
        }
        put(dc, name, r, fg, DT_CENTER);
    }
    // Подписи линий под графиком.
    let mut x = plot.left;
    let y = c.bottom - px(38);
    let green_name = [("Зарядка".to_string(), green)];
    for (name, col) in names.iter().enumerate().map(|(i, (_, n))| (n.clone(), color(i))).chain(green_name) {
        let w16: Vec<u16> = name.encode_utf16().collect();
        let mut sz: SIZE = zeroed();
        GetTextExtentPoint32W(dc, w16.as_ptr(), w16.len() as i32, &mut sz);
        if x + px(18) + sz.cx > c.right {
            break;
        }
        fill(dc, RECT { left: x, top: y + px(12), right: x + px(12), bottom: y + px(15) }, col);
        put(dc, &name, RECT { left: x + px(18), top: y, right: x + px(18) + sz.cx, bottom: y + px(28) }, fg, DT_LEFT);
        x += px(18) + sz.cx + px(20);
    }
    BitBlt(out, 0, 0, c.right, c.bottom, dc, 0, 0, SRCCOPY);
    SelectObject(dc, of);
    DeleteObject(font);
    SelectObject(dc, ob);
    DeleteObject(bmp);
    DeleteDC(dc);
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = zeroed();
            let dc = BeginPaint(h, &mut ps);
            draw(h, dc);
            EndPaint(h, &ps);
            return 0;
        }
        WM_ERASEBKGND => return 1,
        WM_SIZE => {
            InvalidateRect(h, null(), 0);
        }
        WM_LBUTTONDOWN => {
            let d = GetDpiForWindow(h).max(96) as i32;
            let (x, y) = ((lp & 0xFFFF) as i16 as i32, ((lp >> 16) & 0xFFFF) as i16 as i32);
            for i in 0..RANGES.len() {
                let r = tab_rect(i, &|v| v * d / 96);
                if x >= r.left && x < r.right && y >= r.top && y < r.bottom {
                    RANGE.set(i);
                    InvalidateRect(h, null(), 0);
                }
            }
        }
        WM_GETMINMAXINFO => {
            let m = &mut *(lp as *mut MINMAXINFO);
            m.ptMinTrackSize = POINT { x: 620, y: 300 };
        }
        WM_DPICHANGED => {
            let r = &*(lp as *const RECT);
            SetWindowPos(h, null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
        }
        WM_DESTROY => {
            WND.set(null_mut());
            DATA.set(Vec::new());
            crate::app::trim();
        }
        _ => {}
    }
    DefWindowProcW(h, msg, wp, lp)
}
