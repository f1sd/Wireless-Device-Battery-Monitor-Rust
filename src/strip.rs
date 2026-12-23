//! Полоска слева от трея: дочернее окно панели задач. Перерисовывается только при изменениях.

use crate::devices::Kind;
use crate::settings::{self, wide};
use std::cell::{Cell, RefCell};
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::Accessibility::*;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const BATTERY: u16 = 0xE996;
const BOLT: u16 = 0xE945;
const CHECK: u16 = 0xE73E;

/// Значок из шрифта Windows.
pub fn glyph(k: Kind) -> u16 {
    match k {
        Kind::Headset => 0xE7F6,
        Kind::Mouse => 0xE962,
        Kind::Keyboard => 0xE765,
        Kind::Gamepad => 0xE7FC,
        Kind::Speaker => 0xE7F5,
        Kind::Microphone => 0xE720,
        Kind::Touchpad => 0xEFA5,
        Kind::Phone => 0xE8EA,
        Kind::Other => 0xE772,
    }
}

#[derive(Clone, PartialEq)]
pub struct Item {
    pub glyph: u16,
    pub wired: bool, // провод вместо процента
    pub text: String,
    pub percent: Option<u8>,
    pub charging: bool,
    pub full: bool,
    pub dim: bool,
}

thread_local! {
    static WND: Cell<HWND> = const { Cell::new(null_mut()) };
    static BAR: Cell<HWND> = const { Cell::new(null_mut()) };
    static TRAY: Cell<HWND> = const { Cell::new(null_mut()) };
    static REBAR: Cell<HWND> = const { Cell::new(null_mut()) };
    static TIP: Cell<HWND> = const { Cell::new(null_mut()) };
    static HOOK: Cell<HWINEVENTHOOK> = const { Cell::new(null_mut()) };
    static NOTIFY: Cell<(HWND, u32, u32)> = const { Cell::new((null_mut(), 0, 0)) };
    static HOVER: Cell<bool> = const { Cell::new(false) };
    static SIZE_: Cell<(i32, i32)> = const { Cell::new((0, 0)) };
    static PLACED: Cell<(i32, i32, i32)> = const { Cell::new((0, 0, 0)) };
    static ITEMS: RefCell<Vec<Item>> = const { RefCell::new(Vec::new()) };
    static SPANS: RefCell<Vec<i32>> = const { RefCell::new(Vec::new()) };
}

/// Окно, которому шлются сообщения: `click` (wparam = номер элемента, lparam = 1 для правой кнопки)
/// и `moved`, когда панель задач изменилась.
pub fn init(notify: HWND, click: u32, moved: u32) {
    NOTIFY.set((notify, click, moved));
    unsafe {
        let wc = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: GetModuleHandleW(null()),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: windows_sys::w!("BatteryRustStrip"),
            ..zeroed()
        };
        RegisterClassW(&wc);
        InitCommonControlsEx(&INITCOMMONCONTROLSEX { dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32, dwICC: ICC_TAB_CLASSES });
    }
}

fn find_child(p: HWND, class: &str) -> HWND {
    unsafe { FindWindowExW(p, null_mut(), wide(class).as_ptr(), null()) }
}

/// Панель Explorer: у подделок с тем же классом (док-программы) внутри нет области уведомлений.
fn taskbar() -> HWND {
    let class = wide("Shell_TrayWnd");
    let mut t = null_mut();
    loop {
        t = unsafe { FindWindowExW(null_mut(), t, class.as_ptr(), null()) };
        if t.is_null() || !find_child(t, "TrayNotifyWnd").is_null() {
            return t;
        }
    }
}

/// Создаёт полоску, если её нет (первый запуск, перезапуск проводника).
/// Err(код Windows): панель есть, но полоску создать не удалось.
pub fn ensure() -> Result<(), u32> {
    unsafe {
        if !WND.get().is_null() && IsWindow(WND.get()) != 0 && IsWindow(BAR.get()) != 0 {
            return Ok(());
        }
        destroy();
        let bar = taskbar();
        if bar.is_null() {
            return Ok(());
        }
        let inst = GetModuleHandleW(null());
        let w = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_NOACTIVATE,
            windows_sys::w!("BatteryRustStrip"),
            windows_sys::w!("Заряд устройств"),
            WS_CHILD | WS_CLIPSIBLINGS,
            0, 0, 1, 1, bar, null_mut(), inst, null(),
        );
        if w.is_null() {
            return Err(GetLastError());
        }
        WND.set(w);
        BAR.set(bar);
        TRAY.set(find_child(bar, "TrayNotifyWnd"));
        let win11 = !find_child(bar, "Windows.UI.Composition.DesktopWindowContentBridge").is_null();
        REBAR.set(if win11 { null_mut() } else { find_child(bar, "ReBarWindow32") });
        PLACED.set((i32::MIN, 0, 0));

        // Проводник сам сообщает, когда панель или трей сдвинулись, поэтому постоянный опрос не нужен.
        let mut pid = 0;
        let tid = GetWindowThreadProcessId(bar, &mut pid);
        HOOK.set(SetWinEventHook(EVENT_OBJECT_SHOW, EVENT_OBJECT_LOCATIONCHANGE, null_mut(), Some(on_event), pid, tid, WINEVENT_OUTOFCONTEXT));

        let tip = CreateWindowExW(WS_EX_TOPMOST | WS_EX_NOACTIVATE, TOOLTIPS_CLASSW, null(), WS_POPUP | TTS_ALWAYSTIP | TTS_NOPREFIX, 0, 0, 0, 0, null_mut(), null_mut(), inst, null());
        TIP.set(tip);
        SendMessageW(tip, TTM_SETMAXTIPWIDTH, 0, 600);
        SendMessageW(tip, TTM_ADDTOOLW, 0, &tool(windows_sys::w!("") as *mut u16) as *const _ as LPARAM);
        paint();
        Ok(())
    }
}

fn tool(text: *mut u16) -> TTTOOLINFOW {
    let mut t: TTTOOLINFOW = unsafe { zeroed() };
    // Размер без lpReserved: его понимает и старая comctl32 (программа без манифеста).
    t.cbSize = std::mem::offset_of!(TTTOOLINFOW, lpReserved) as u32;
    t.uFlags = TTF_IDISHWND | TTF_SUBCLASS;
    t.hwnd = WND.get();
    t.uId = WND.get() as usize;
    t.lpszText = text;
    t
}

pub fn destroy() {
    unsafe {
        if !HOOK.get().is_null() {
            UnhookWinEvent(HOOK.replace(null_mut()));
        }
        for c in [TIP.replace(null_mut()), WND.replace(null_mut())] {
            if !c.is_null() && IsWindow(c) != 0 {
                DestroyWindow(c);
            }
        }
        // Windows 10: вернуть кнопкам задач всю ширину.
        let bar = BAR.replace(null_mut());
        if !REBAR.replace(null_mut()).is_null() && IsWindow(bar) != 0 {
            let mut r: RECT = zeroed();
            GetClientRect(bar, &mut r);
            PostMessageW(bar, WM_SIZE, 0, ((r.bottom << 16) | (r.right & 0xFFFF)) as LPARAM);
        }
        HOVER.set(false);
    }
}

unsafe extern "system" fn on_event(_: HWINEVENTHOOK, event: u32, h: HWND, obj: i32, _: i32, _: u32, _: u32) {
    if obj == OBJID_WINDOW && (event == EVENT_OBJECT_REORDER || h == BAR.get() || h == TRAY.get() || h == REBAR.get()) {
        let (n, _, moved) = NOTIFY.get();
        PostMessageW(n, moved, 0, 0);
    }
}

pub fn set(items: Vec<Item>, tip: &str) {
    if !TIP.get().is_null() {
        let mut t = wide(tip);
        unsafe { SendMessageW(TIP.get(), TTM_UPDATETIPTEXTW, 0, &tool(t.as_mut_ptr()) as *const _ as LPARAM) };
    }
    if ITEMS.with_borrow(|i| *i != items) {
        ITEMS.set(items);
        paint();
    }
}

fn dpi() -> i32 {
    (unsafe { GetDpiForWindow(BAR.get()) }).max(96) as i32
}

/// Ставит полоску вплотную к трею. Дёшево: окно двигается, только если место изменилось.
pub fn place() {
    unsafe {
        let (wnd, bar) = (WND.get(), BAR.get());
        let (w, h) = SIZE_.get();
        if wnd.is_null() || w == 0 {
            return;
        }
        let (mut b, mut t): (RECT, RECT) = (zeroed(), zeroed());
        if GetWindowRect(bar, &mut b) == 0 || GetWindowRect(TRAY.get(), &mut t) == 0 || t.right <= t.left {
            return;
        }
        if b.bottom - b.top != h && b.bottom - b.top > 8 {
            paint(); // сменился размер панели или масштаб; paint() сам вызовет place()
            return;
        }
        let mut edge = t.left;
        // Windows 10: «Погода и новости» стоят прямо перед треем.
        for class in ["ShellFeedsTaskbarViewWindow", "DynamicContent2"] {
            let f = find_child(bar, class);
            let mut r: RECT = zeroed();
            if !f.is_null() && IsWindowVisible(f) != 0 && GetWindowRect(f, &mut r) != 0 && r.right > r.left {
                edge = edge.min(r.left);
            }
        }
        let gap = 2 * dpi() / 96;
        let x = (edge - b.left - w - gap - settings::offset() * dpi() / 96).clamp(0, (b.right - b.left - w).max(0));

        let rebar = REBAR.get();
        let mut r: RECT = zeroed();
        if !rebar.is_null() && GetWindowRect(rebar, &mut r) != 0 && r.right > b.left + x && r.left < b.left + x {
            MoveWindow(rebar, r.left - b.left, r.top - b.top, b.left + x - r.left, r.bottom - r.top, 1);
        }
        if PLACED.get() == (x, w, h) && !covered(wnd) && IsWindowVisible(wnd) != 0 {
            return;
        }
        PLACED.set((x, w, h));
        SetWindowPos(wnd, HWND_TOP, x, 0, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
    }
}

/// Проводник иногда поднимает своё содержимое поверх полоски. Чужие виджеты не трогаем, чтобы не драться за верх.
unsafe fn covered(w: HWND) -> bool {
    let mut explorer = 0;
    GetWindowThreadProcessId(BAR.get(), &mut explorer);
    let mut a = GetWindow(w, GW_HWNDPREV);
    while !a.is_null() {
        let mut pid = 0;
        GetWindowThreadProcessId(a, &mut pid);
        if pid == explorer && pid != GetCurrentProcessId() {
            return true;
        }
        a = GetWindow(a, GW_HWNDPREV);
    }
    false
}

// ---- рисование ----

struct Mask {
    w: i32,
    h: i32,
    a: Vec<u8>,
}

struct Canvas {
    w: i32,
    h: i32,
    px: Vec<u32>, // BGRA с предумноженной прозрачностью
}

impl Canvas {
    fn blend(&mut self, x: i32, y: i32, c: u32, a: u32) {
        if x < 0 || y < 0 || x >= self.w || y >= self.h || a == 0 {
            return;
        }
        let d = &mut self.px[(y * self.w + x) as usize];
        let mut o = 0;
        for s in [0, 8, 16, 24] {
            let src = if s == 24 { 255 } else { (c >> s) & 255 };
            let v = (src * a + ((*d >> s) & 255) * (255 - a) + 127) / 255;
            o |= v << s;
        }
        *d = o;
    }
    fn mask(&mut self, m: &Mask, x: i32, y: i32, c: u32, alpha: u32) {
        for j in 0..m.h {
            for i in 0..m.w {
                self.blend(x + i, y + j, c, m.a[(j * m.w + i) as usize] as u32 * alpha / 255);
            }
        }
    }
}

unsafe fn font(px: i32, faces: &[&str], weight: i32) -> HFONT {
    let mut f: HFONT = null_mut();
    for face in faces {
        if !f.is_null() {
            DeleteObject(f);
        }
        f = CreateFontW(-px, 0, 0, 0, weight, 0, 0, 0, DEFAULT_CHARSET as u32, 0, 0, ANTIALIASED_QUALITY as u32, 0, wide(face).as_ptr());
        let dc = CreateCompatibleDC(null_mut());
        let o = SelectObject(dc, f);
        let mut got = [0u16; 64];
        let n = GetTextFaceW(dc, 64, got.as_mut_ptr()).max(1) as usize;
        SelectObject(dc, o);
        DeleteDC(dc);
        if String::from_utf16_lossy(&got[..n]).trim_end_matches('\0').eq_ignore_ascii_case(face) {
            break;
        }
    }
    f
}

unsafe fn dib(dc: HDC, w: i32, h: i32) -> (HBITMAP, *mut u32) {
    let mut bi: BITMAPINFO = zeroed();
    bi.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..zeroed() };
    let mut bits: *mut std::ffi::c_void = null_mut();
    let b = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
    (b, bits as *mut u32)
}

/// Текст как маска покрытия, обрезанная по краям букв.
unsafe fn text_mask(s: &[u16], f: HFONT) -> Mask {
    let dc = CreateCompatibleDC(null_mut());
    let of = SelectObject(dc, f);
    let mut sz: SIZE = zeroed();
    GetTextExtentPoint32W(dc, s.as_ptr(), s.len() as i32, &mut sz);
    let (w, h) = (sz.cx + 8, sz.cy + 8);
    let (bmp, bits) = dib(dc, w, h);
    let mut m = Mask { w: 0, h: 0, a: vec![] };
    if !bits.is_null() {
        let ob = SelectObject(dc, bmp);
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, 0xFFFFFF);
        TextOutW(dc, 4, 4, s.as_ptr(), s.len() as i32);
        GdiFlush();
        let px = std::slice::from_raw_parts(bits, (w * h) as usize);
        let at = |x: i32, y: i32| ((px[(y * w + x) as usize] >> 8) & 255) as u8;
        let (mut x0, mut y0, mut x1, mut y1) = (w, h, -1, -1);
        for y in 0..h {
            for x in 0..w {
                if at(x, y) > 0 {
                    (x0, x1, y0, y1) = (x0.min(x), x1.max(x), y0.min(y), y1.max(y));
                }
            }
        }
        if x1 >= 0 {
            m.w = x1 - x0 + 1;
            m.h = y1 - y0 + 1;
            m.a = (y0..=y1).flat_map(|y| (x0..=x1).map(move |x| (x, y))).map(|(x, y)| at(x, y)).collect();
        }
        SelectObject(dc, ob);
        DeleteObject(bmp);
    }
    SelectObject(dc, of);
    DeleteDC(dc);
    m
}

/// Провод со штекером USB. Нарисован сам: подходящего значка в шрифтах Windows нет.
fn cable_mask(size: i32) -> Mask {
    // Координаты в сетке 16x16.
    let curve = |t: f32| {
        let (a, b, c, d) = ((1.0 - t).powi(3), 3.0 * t * (1.0 - t).powi(2), 3.0 * t * t * (1.0 - t), t.powi(3));
        (0.8 * a + 6.5 * b + 2.5 * c + 8.0 * d, 12.6 * a + 12.6 * b + 8.0 * c + 8.0 * d)
    };
    let cord: Vec<(f32, f32)> = (0..=24).map(|i| curve(i as f32 / 24.0)).collect();
    let inside = |x: f32, y: f32| {
        let body = (7.6..=11.8).contains(&x) && (5.0..=11.0).contains(&y);
        let tip = (11.8..=15.4).contains(&x) && (6.2..=9.8).contains(&y);
        let hollow = (11.8..=14.3).contains(&x) && (7.3..=8.7).contains(&y);
        body || (tip && !hollow) || cord.iter().any(|(cx, cy)| (x - cx).powi(2) + (y - cy).powi(2) <= 0.42)
    };
    let mut m = Mask { w: size, h: size, a: vec![] };
    for j in 0..size {
        for i in 0..size {
            let hits = (0..16).filter(|k| {
                let at = |v: i32, s: i32| (v as f32 + (s as f32 + 0.5) / 4.0) * 16.0 / size as f32;
                inside(at(i, k % 4), at(j, k / 4))
            });
            m.a.push((hits.count() * 255 / 16) as u8);
        }
    }
    m
}

pub fn paint() {
    unsafe {
        let (wnd, bar) = (WND.get(), BAR.get());
        if wnd.is_null() {
            return;
        }
        let mut r: RECT = zeroed();
        GetWindowRect(bar, &mut r);
        let h = r.bottom - r.top;
        let px = |v: i32| (v * dpi() + 48) / 96;
        if h <= 0 {
            return;
        }
        let light = settings::light_taskbar();
        let fg = if light { 0x1A1A1A } else { 0xFFFFFF };
        let (red, blue, green) = if light { (0xC42B1C, 0x0067C0, 0x0F7B0F) } else { (0xFF6B60, 0x4CC2FF, 0x6CCB5F) };

        let icons = font(px(16), &["Segoe Fluent Icons", "Segoe MDL2 Assets"], 400);
        let marks = font(px(11), &["Segoe Fluent Icons", "Segoe MDL2 Assets"], 400);
        let text = font(px(12), &["Segoe UI Variable Text", "Segoe UI"], 600);

        struct Piece {
            m: Mask,
            x: i32,
            y: i32,
            c: u32,
            a: u32,
        }
        let mut out: Vec<Piece> = vec![];
        let mut bars = vec![];
        let mut spans = vec![];
        let mut x = px(8);
        let (bar_h, bar_gap) = (px(2).max(2), px(3));
        ITEMS.with_borrow(|items| {
            for (i, it) in items.iter().enumerate() {
                if i > 0 {
                    x += px(12);
                }
                let a = if it.dim { 115 } else { 255 };
                let low = it.percent.is_some_and(|p| p <= 20) && !it.charging;
                let m = text_mask(&[it.glyph], icons);
                let w = m.w;
                out.push(Piece { y: (h - m.h) / 2, m, x, c: fg, a });
                x += w + px(6);

                if it.wired {
                    let m = cable_mask(px(16));
                    let w = m.w;
                    out.push(Piece { y: (h - m.h) / 2, m, x, c: fg, a });
                    x += w;
                    spans.push(x + px(6));
                    continue;
                }
                let m = text_mask(&it.text.encode_utf16().collect::<Vec<_>>(), text);
                let (w, th) = (m.w, m.h);
                let with_bar = it.percent.is_some();
                let y = (h - th - if with_bar { bar_h + bar_gap } else { 0 }) / 2;
                out.push(Piece { m, x, y, c: if low { red } else { fg }, a });
                if let Some(p) = it.percent {
                    let c = if low { red } else if it.charging { blue } else { fg };
                    bars.push((x, y + th + bar_gap, w, (p as i32 * w + 50) / 100, c, a));
                }
                x += w;
                if it.charging || it.full {
                    let full = it.full || it.percent == Some(100);
                    let m = text_mask(&[if full { CHECK } else { BOLT }], marks);
                    x += px(4);
                    let w = m.w;
                    out.push(Piece { y: (h - m.h) / 2, m, x, c: if full { green } else { blue }, a });
                    x += w;
                }
                spans.push(x + px(6));
            }
        });
        for f in [icons, marks, text] {
            DeleteObject(f);
        }
        let w = x + px(8);
        SPANS.set(spans);

        // Почти прозрачный фон, чтобы вся полоска ловила мышь.
        let mut cv = Canvas { w, h, px: vec![0x0100_0000; (w * h) as usize] };
        if HOVER.get() {
            let (inset, r) = (px(4), px(4));
            for y in inset..h - inset {
                for x in 0..w {
                    let dx = (r - x).max(x - (w - r - 1)).max(0);
                    let dy = (inset + r - y).max(y - (h - inset - r - 1)).max(0);
                    if dx * dx + dy * dy <= r * r {
                        cv.blend(x, y, fg, 24);
                    }
                }
            }
        }
        for p in &out {
            cv.mask(&p.m, p.x, p.y, p.c, p.a);
        }
        for (bx, by, bw, fill, c, a) in bars {
            for y in by..by + bar_h {
                for i in 0..bw {
                    let on = i < fill;
                    cv.blend(bx + i, y, if on { c } else { fg }, if on { a } else { 45 * a / 255 });
                }
            }
        }

        let screen = GetDC(null_mut());
        let mem = CreateCompatibleDC(screen);
        let (bmp, bits) = dib(mem, w, h);
        if !bits.is_null() {
            std::ptr::copy_nonoverlapping(cv.px.as_ptr(), bits, cv.px.len());
            let ob = SelectObject(mem, bmp);
            let bf = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
            UpdateLayeredWindow(wnd, screen, null(), &SIZE { cx: w, cy: h }, mem, &POINT { x: 0, y: 0 }, 0, &bf, ULW_ALPHA);
            SelectObject(mem, ob);
            DeleteObject(bmp);
        }
        DeleteDC(mem);
        ReleaseDC(null_mut(), screen);
        SIZE_.set((w, h));
        place();
    }
}

fn item_at(x: i32) -> usize {
    SPANS.with_borrow(|s| s.iter().position(|e| x < *e).unwrap_or(s.len().saturating_sub(1)))
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let (n, click, _) = NOTIFY.get();
    match msg {
        WM_MOUSEMOVE if !HOVER.get() => {
            HOVER.set(true);
            let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
            TrackMouseEvent(&mut t);
            paint();
        }
        WM_MOUSELEAVE => {
            HOVER.set(false);
            paint();
        }
        WM_LBUTTONUP | WM_RBUTTONUP => {
            PostMessageW(n, click, item_at((lp & 0xFFFF) as i16 as i32), (msg == WM_RBUTTONUP) as LPARAM);
            return 0;
        }
        WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
        _ => {}
    }
    DefWindowProcW(h, msg, wp, lp)
}

/// Состояние полоски для отчёта.
pub fn state() -> String {
    unsafe {
        let (mut b, mut t, mut w): (RECT, RECT, RECT) = (zeroed(), zeroed(), zeroed());
        let bar = taskbar();
        let strip = FindWindowExW(bar, null_mut(), windows_sys::w!("BatteryRustStrip"), null());
        GetWindowRect(bar, &mut b);
        GetWindowRect(find_child(bar, "TrayNotifyWnd"), &mut t);
        GetWindowRect(strip, &mut w);
        let f = |r: &RECT| format!("{},{} {}x{}", r.left, r.top, r.right - r.left, r.bottom - r.top);
        format!(
            "Панель: {} ({})\r\nТрей: {}\r\nПолоска: {} ({}, видна: {})\r\n",
            f(&b), if bar.is_null() { "нет" } else { "есть" }, f(&t), f(&w),
            if strip.is_null() { "нет" } else { "есть" }, IsWindowVisible(strip) != 0
        )
    }
}
