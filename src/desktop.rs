//! Windows desktop integration. The widget is a child of Explorer's Progman
//! window, so Win+D and ordinary application windows leave it on the desktop.

use std::ffi::c_void;
use std::sync::atomic::{AtomicIsize, Ordering};

type Hwnd = *mut c_void;

#[repr(C)]
struct Rect { left: i32, top: i32, right: i32, bottom: i32 }

#[repr(C)]
struct Point { x: i32, y: i32 }

#[link(name = "user32")]
extern "system" {
    fn FindWindowW(class_name: *const u16, window_name: *const u16) -> Hwnd;
    fn GetParent(window: Hwnd) -> Hwnd;
    fn SetParent(window: Hwnd, parent: Hwnd) -> Hwnd;
    fn GetWindowRect(window: Hwnd, rect: *mut Rect) -> i32;
    fn ScreenToClient(window: Hwnd, point: *mut Point) -> i32;
    fn GetWindowLongPtrW(window: Hwnd, index: i32) -> isize;
    fn SetWindowLongPtrW(window: Hwnd, index: i32, value: isize) -> isize;
    fn SetWindowPos(window: Hwnd, after: Hwnd, x: i32, y: i32, width: i32, height: i32, flags: u32) -> i32;
    fn ShowWindow(window: Hwnd, command: i32) -> i32;
    fn IsWindowVisible(window: Hwnd) -> i32;
    fn PostMessageW(window: Hwnd, message: u32, wparam: usize, lparam: isize) -> i32;
}

const GWL_STYLE: i32 = -16;
const GWL_EXSTYLE: i32 = -20;
const WS_CHILD: isize = 0x4000_0000;
const WS_POPUP: isize = 0x8000_0000u32 as isize;
const WS_EX_TOOLWINDOW: isize = 0x80;
const WS_EX_APPWINDOW: isize = 0x40000;
const SW_HIDE: i32 = 0;
const SW_SHOW: i32 = 5;
const SWP_NOACTIVATE: u32 = 0x0010;
const SWP_FRAMECHANGED: u32 = 0x0020;
const SWP_SHOWWINDOW: u32 = 0x0040;
const WM_CLOSE: u32 = 0x0010;

fn wide(text: &str) -> Vec<u16> { text.encode_utf16().chain(Some(0)).collect() }

pub fn attach(title: &str, handle: &AtomicIsize) -> Result<(), &'static str> {
    let title = wide(title);
    let class = wide("Progman");
    // SAFETY: All pointers refer to live, NUL-terminated UTF-16 strings or local Win32 structs.
    unsafe {
        let window = FindWindowW(std::ptr::null(), title.as_ptr());
        let desktop = FindWindowW(class.as_ptr(), std::ptr::null());
        if window.is_null() || desktop.is_null() { return Err("Окно рабочего стола не найдено"); }

        let mut rect = Rect { left: 0, top: 0, right: 0, bottom: 0 };
        if GetWindowRect(window, &mut rect) == 0 { return Err("Не удалось определить положение виджета"); }
        let mut point = Point { x: rect.left, y: rect.top };
        if ScreenToClient(desktop, &mut point) == 0 { return Err("Не удалось определить координаты рабочего стола"); }

        SetParent(window, desktop);
        if GetParent(window) != desktop { return Err("Не удалось закрепить виджет на рабочем столе"); }

        let style = GetWindowLongPtrW(window, GWL_STYLE);
        SetWindowLongPtrW(window, GWL_STYLE, (style | WS_CHILD) & !WS_POPUP);
        let ex_style = GetWindowLongPtrW(window, GWL_EXSTYLE);
        SetWindowLongPtrW(window, GWL_EXSTYLE, (ex_style | WS_EX_TOOLWINDOW) & !WS_EX_APPWINDOW);
        SetWindowPos(window, std::ptr::null_mut(), point.x, point.y,
            rect.right - rect.left, rect.bottom - rect.top,
            SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_SHOWWINDOW);
        handle.store(window as isize, Ordering::Release);
    }
    Ok(())
}

pub fn hide(handle: &AtomicIsize) {
    let window = handle.load(Ordering::Acquire) as Hwnd;
    if !window.is_null() { unsafe { ShowWindow(window, SW_HIDE); } }
}

pub fn show(handle: &AtomicIsize) {
    let window = handle.load(Ordering::Acquire) as Hwnd;
    if !window.is_null() { unsafe { ShowWindow(window, SW_SHOW); } }
}

pub fn toggle(handle: &AtomicIsize) {
    let window = handle.load(Ordering::Acquire) as Hwnd;
    if !window.is_null() {
        unsafe { ShowWindow(window, if IsWindowVisible(window) != 0 { SW_HIDE } else { SW_SHOW }); }
    }
}

pub fn request_close(handle: &AtomicIsize) {
    let window = handle.load(Ordering::Acquire) as Hwnd;
    if !window.is_null() { unsafe { PostMessageW(window, WM_CLOSE, 0, 0); } }
}
