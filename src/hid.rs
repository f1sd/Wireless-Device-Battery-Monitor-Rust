//! Перечисление HID и обмен отчётами. Устройства открываются только на время опроса.

use crate::protocol::{Coll, Io};
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::time::Duration;
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::*;
use windows_sys::Win32::Devices::HumanInterfaceDevice::*;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::System::IO::*;

const SHARE: u32 = FILE_SHARE_READ | FILE_SHARE_WRITE;

pub fn enumerate() -> Vec<Coll> {
    let mut out = Vec::new();
    unsafe {
        let mut guid = zeroed();
        HidD_GetHidGuid(&mut guid);
        let set = SetupDiGetClassDevsW(&guid, null(), null_mut(), DIGCF_PRESENT | DIGCF_DEVICEINTERFACE);
        if set as isize == -1 {
            return out;
        }
        for i in 0.. {
            let mut ifd: SP_DEVICE_INTERFACE_DATA = zeroed();
            ifd.cbSize = size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;
            if SetupDiEnumDeviceInterfaces(set, null(), &guid, i, &mut ifd) == 0 {
                break;
            }
            let mut need = 0u32;
            SetupDiGetDeviceInterfaceDetailW(set, &ifd, null_mut(), 0, &mut need, null_mut());
            if need < 8 {
                continue;
            }
            // u64 ради выравнивания структуры.
            let mut buf = vec![0u64; need as usize / 8 + 1];
            let det = buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
            (*det).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            if SetupDiGetDeviceInterfaceDetailW(set, &ifd, det, need, null_mut(), null_mut()) == 0 {
                continue;
            }
            let p = (buf.as_ptr() as *const u8).add(std::mem::offset_of!(SP_DEVICE_INTERFACE_DETAIL_DATA_W, DevicePath)) as *const u16;
            let len = (0..).take_while(|&k| *p.add(k) != 0).count();
            let path = std::slice::from_raw_parts(p, len + 1).to_vec();
            if let Some(c) = describe(path) {
                out.push(c);
            }
        }
        SetupDiDestroyDeviceInfoList(set);
    }
    out
}

unsafe fn describe(path: Vec<u16>) -> Option<Coll> {
    // Доступ 0: можно узнать свойства, не мешая самой мыши или клавиатуре.
    let h = CreateFileW(path.as_ptr(), 0, SHARE, null(), OPEN_EXISTING, 0, null_mut());
    if h == INVALID_HANDLE_VALUE {
        return None;
    }
    let mut c = Coll { path, ..Default::default() };
    let mut a: HIDD_ATTRIBUTES = zeroed();
    a.Size = size_of::<HIDD_ATTRIBUTES>() as u32;
    let ok = HidD_GetAttributes(h, &mut a);
    c.vid = a.VendorID;
    c.pid = a.ProductID;
    let mut pp: PHIDP_PREPARSED_DATA = zeroed();
    if HidD_GetPreparsedData(h, &mut pp) {
        let mut caps: HIDP_CAPS = zeroed();
        HidP_GetCaps(pp, &mut caps);
        HidD_FreePreparsedData(pp);
        c.page = caps.UsagePage;
        c.usage = caps.Usage;
        c.in_len = caps.InputReportByteLength;
        c.out_len = caps.OutputReportByteLength;
        c.feat_len = caps.FeatureReportByteLength;
    }
    CloseHandle(h);
    ok.then_some(c)
}

pub fn product(c: &Coll) -> String {
    unsafe {
        let h = CreateFileW(c.path.as_ptr(), 0, SHARE, null(), OPEN_EXISTING, 0, null_mut());
        if h == INVALID_HANDLE_VALUE {
            return String::new();
        }
        let mut b = [0u16; 127];
        let ok = HidD_GetProductString(h, b.as_mut_ptr() as *mut _, (b.len() * 2) as u32);
        CloseHandle(h);
        if !ok {
            return String::new();
        }
        let n = b.iter().position(|v| *v == 0).unwrap_or(b.len());
        String::from_utf16_lossy(&b[..n]).trim().to_string()
    }
}

pub struct Dev {
    h: HANDLE,
    ev: HANDLE,
    c: Coll,
}

impl Dev {
    pub fn open(c: &Coll) -> Option<Dev> {
        unsafe {
            let h = CreateFileW(c.path.as_ptr(), GENERIC_READ | GENERIC_WRITE, SHARE, null(), OPEN_EXISTING, FILE_FLAG_OVERLAPPED, null_mut());
            if h == INVALID_HANDLE_VALUE {
                return None;
            }
            let ev = CreateEventW(null(), 1, 0, null());
            Some(Dev { h, ev, c: c.clone() })
        }
    }

    /// Ждёт конца операции; по таймауту отменяет её и дожидается отмены, чтобы буфер остался цел.
    unsafe fn finish(&self, ov: &OVERLAPPED, started: bool, ms: u32) -> Option<u32> {
        if !started && GetLastError() != ERROR_IO_PENDING {
            return None;
        }
        let mut n = 0;
        if WaitForSingleObject(self.ev, ms) != WAIT_OBJECT_0 {
            CancelIoEx(self.h, ov);
        }
        (GetOverlappedResult(self.h, ov, &mut n, 1) != 0).then_some(n)
    }

    unsafe fn overlapped(&self) -> OVERLAPPED {
        ResetEvent(self.ev);
        let mut ov: OVERLAPPED = zeroed();
        ov.hEvent = self.ev;
        ov
    }
}

fn padded(data: &[u8], len: u16) -> Vec<u8> {
    let mut b = data.to_vec();
    b.resize(len as usize, 0);
    b
}

impl Io for Dev {
    fn write(&mut self, data: &[u8]) -> bool {
        if self.c.out_len == 0 {
            return false;
        }
        let b = padded(data, self.c.out_len);
        unsafe {
            let mut ov = self.overlapped();
            let started = WriteFile(self.h, b.as_ptr(), b.len() as u32, null_mut(), &mut ov) != 0;
            if self.finish(&ov, started, 500).is_some() {
                return true;
            }
            // Часть 8K-приёмников ATK не принимает обычную запись, только SET_REPORT.
            HidD_SetOutputReport(self.h, b.as_ptr() as *const _, b.len() as u32)
        }
    }
    fn set_feature(&mut self, data: &[u8]) -> bool {
        let b = padded(data, self.c.feat_len);
        !b.is_empty() && unsafe { HidD_SetFeature(self.h, b.as_ptr() as *const _, b.len() as u32) }
    }
    fn read(&mut self, timeout: Duration) -> Option<Vec<u8>> {
        let mut b = vec![0u8; self.c.in_len as usize];
        if b.is_empty() {
            return None;
        }
        let n = unsafe {
            let mut ov = self.overlapped();
            let started = ReadFile(self.h, b.as_mut_ptr(), b.len() as u32, null_mut(), &mut ov) != 0;
            self.finish(&ov, started, timeout.as_millis().max(1) as u32)?
        };
        if n == 0 {
            return None;
        }
        b.truncate(n as usize);
        if b[0] == 0 {
            b.remove(0);
        }
        Some(b)
    }
    fn flush(&mut self) {
        unsafe {
            HidD_FlushQueue(self.h);
        }
    }
}

impl Drop for Dev {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.h);
            CloseHandle(self.ev);
        }
    }
}
