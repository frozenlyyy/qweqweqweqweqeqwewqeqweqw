//! Keep the widget at the bottom of the normal Windows window stack. Parenting
//! a window into Explorer causes a black rectangle on some Parallels desktops.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

type Hwnd = *mut c_void;

#[link(name = "user32")]
extern "system" {
    fn FindWindowW(class_name: *const u16, window_name: *const u16) -> Hwnd;
    fn GetWindowLongPtrW(window: Hwnd, index: i32) -> isize;
    fn SetWindowLongPtrW(window: Hwnd, index: i32, value: isize) -> isize;
    fn SetWindowPos(window: Hwnd, after: Hwnd, x: i32, y: i32, width: i32, height: i32, flags: u32) -> i32;
    fn ShowWindow(window: Hwnd, command: i32) -> i32;
    fn IsWindowVisible(window: Hwnd) -> i32;
    fn IsIconic(window: Hwnd) -> i32;
    fn PostMessageW(window: Hwnd, message: u32, wparam: usize, lparam: isize) -> i32;
}

const GWL_EXSTYLE: i32 = -20;
const WS_EX_TOOLWINDOW: isize = 0x80;
const WS_EX_APPWINDOW: isize = 0x40000;
const SW_HIDE: i32 = 0;
const SW_SHOW: i32 = 5;
const SW_RESTORE: i32 = 9;
const SWP_NOSIZE: u32 = 0x0001;
const SWP_NOMOVE: u32 = 0x0002;
const SWP_NOACTIVATE: u32 = 0x0010;
const SWP_FRAMECHANGED: u32 = 0x0020;
const WM_CLOSE: u32 = 0x0010;
const HWND_BOTTOM: Hwnd = 1usize as Hwnd;
static USER_HIDDEN: AtomicBool = AtomicBool::new(false);

fn wide(text: &str) -> Vec<u16> { text.encode_utf16().chain(Some(0)).collect() }

unsafe fn move_to_bottom(window: Hwnd) {
    SetWindowPos(window, HWND_BOTTOM, 0, 0, 0, 0,
        SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE | SWP_FRAMECHANGED);
}

pub fn attach(title: &str, handle: &AtomicIsize) -> Result<(), &'static str> {
    let title = wide(title);
    unsafe {
        let window = FindWindowW(std::ptr::null(), title.as_ptr());
        if window.is_null() { return Err("Окно виджета не найдено"); }
        let ex_style = GetWindowLongPtrW(window, GWL_EXSTYLE);
        SetWindowLongPtrW(window, GWL_EXSTYLE,
            (ex_style | WS_EX_TOOLWINDOW) & !WS_EX_APPWINDOW);
        move_to_bottom(window);
        handle.store(window as isize, Ordering::Release);
    }
    Ok(())
}

pub fn hide(handle: &AtomicIsize) {
    USER_HIDDEN.store(true, Ordering::Release);
    let window = handle.load(Ordering::Acquire) as Hwnd;
    if !window.is_null() { unsafe { ShowWindow(window, SW_HIDE); } }
}

pub fn show(handle: &AtomicIsize) {
    USER_HIDDEN.store(false, Ordering::Release);
    let window = handle.load(Ordering::Acquire) as Hwnd;
    if !window.is_null() {
        unsafe { ShowWindow(window, SW_SHOW); move_to_bottom(window); }
    }
}

pub fn toggle(handle: &AtomicIsize) {
    let window = handle.load(Ordering::Acquire) as Hwnd;
    if !window.is_null() {
        if unsafe { IsWindowVisible(window) } != 0 { hide(handle); } else { show(handle); }
    }
}

pub fn keep_on_desktop(handle: &AtomicIsize) {
    if USER_HIDDEN.load(Ordering::Acquire) { return; }
    let window = handle.load(Ordering::Acquire) as Hwnd;
    if window.is_null() { return; }
    unsafe {
        if IsIconic(window) != 0 { ShowWindow(window, SW_RESTORE); }
        if IsWindowVisible(window) == 0 { ShowWindow(window, SW_SHOW); }
        move_to_bottom(window);
    }
}

pub fn request_close(handle: &AtomicIsize) {
    let window = handle.load(Ordering::Acquire) as Hwnd;
    if !window.is_null() { unsafe { PostMessageW(window, WM_CLOSE, 0, 0); } }
}
