//! Native Win32/GDI window. It paints without a GPU surface, which also works
//! when Parallels forwards the mouse and Explorer owns the desktop window.

use std::ffi::c_void;
use std::ptr;
use std::sync::{Arc, Mutex, OnceLock, atomic::{AtomicBool, AtomicIsize, Ordering}, mpsc};
use std::thread;
use std::time::Duration;

use crate::{desktop, read_mouse, tray, Reading};

type Handle = *mut c_void;
const TITLE: &str = "MAD R Desktop Widget";
const WM_DESTROY: u32 = 0x0002;
const WM_PAINT: u32 = 0x000F;
const WM_CLOSE: u32 = 0x0010;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_NCLBUTTONDOWN: u32 = 0x00A1;
const WM_TIMER: u32 = 0x0113;
const HTCAPTION: usize = 2;
const WS_POPUP: u32 = 0x8000_0000;
const WS_VISIBLE: u32 = 0x1000_0000;
const TRANSPARENT: i32 = 1;
const DT_LEFT: u32 = 0;
const DT_RIGHT: u32 = 2;
const DT_SINGLELINE: u32 = 0x20;

#[repr(C)]
#[derive(Clone, Copy)]
struct Rect { left: i32, top: i32, right: i32, bottom: i32 }
#[repr(C)]
#[derive(Clone, Copy)]
struct Point { x: i32, y: i32 }
#[repr(C)]
struct PaintStruct { hdc: Handle, erase: i32, paint: Rect, restore: i32, update: i32, reserved: [u8; 32] }
#[repr(C)]
struct WndClass {
    style: u32,
    proc: Option<unsafe extern "system" fn(Handle, u32, usize, isize) -> isize>,
    class_extra: i32,
    window_extra: i32,
    instance: Handle,
    icon: Handle,
    cursor: Handle,
    background: Handle,
    menu_name: *const u16,
    class_name: *const u16,
}
#[repr(C)]
struct Msg { hwnd: Handle, message: u32, wparam: usize, lparam: isize, time: u32, point: Point, private: u32 }

#[link(name = "user32")]
extern "system" {
    fn RegisterClassW(class: *const WndClass) -> u16;
    fn CreateWindowExW(ex: u32, class: *const u16, title: *const u16, style: u32,
        x: i32, y: i32, width: i32, height: i32, parent: Handle, menu: Handle,
        instance: Handle, param: Handle) -> Handle;
    fn DefWindowProcW(hwnd: Handle, message: u32, wparam: usize, lparam: isize) -> isize;
    fn BeginPaint(hwnd: Handle, paint: *mut PaintStruct) -> Handle;
    fn EndPaint(hwnd: Handle, paint: *const PaintStruct) -> i32;
    fn GetClientRect(hwnd: Handle, rect: *mut Rect) -> i32;
    fn FillRect(hdc: Handle, rect: *const Rect, brush: Handle) -> i32;
    fn DrawTextW(hdc: Handle, text: *const u16, length: i32, rect: *mut Rect, format: u32) -> i32;
    fn SetTimer(hwnd: Handle, id: usize, millis: u32, callback: Handle) -> usize;
    fn KillTimer(hwnd: Handle, id: usize) -> i32;
    fn InvalidateRect(hwnd: Handle, rect: *const Rect, erase: i32) -> i32;
    fn GetMessageW(message: *mut Msg, hwnd: Handle, first: u32, last: u32) -> i32;
    fn TranslateMessage(message: *const Msg) -> i32;
    fn DispatchMessageW(message: *const Msg) -> isize;
    fn PostQuitMessage(exit_code: i32);
    fn ReleaseCapture() -> i32;
    fn SendMessageW(hwnd: Handle, message: u32, wparam: usize, lparam: isize) -> isize;
    fn MessageBoxW(hwnd: Handle, text: *const u16, title: *const u16, flags: u32) -> i32;
}
#[link(name = "kernel32")]
extern "system" { fn GetModuleHandleW(name: *const u16) -> Handle; }
#[link(name = "gdi32")]
extern "system" {
    fn CreateSolidBrush(color: u32) -> Handle;
    fn DeleteObject(object: Handle) -> i32;
    fn SetBkMode(hdc: Handle, mode: i32) -> i32;
    fn SetTextColor(hdc: Handle, color: u32) -> u32;
    fn CreateFontW(height: i32, width: i32, escapement: i32, orientation: i32,
        weight: i32, italic: u32, underline: u32, strikeout: u32, charset: u32,
        out_precision: u32, clip_precision: u32, quality: u32, pitch_and_family: u32,
        face: *const u16) -> Handle;
    fn SelectObject(hdc: Handle, object: Handle) -> Handle;
}

struct View { reading: Option<Reading>, status: String }
static VIEW: OnceLock<Mutex<View>> = OnceLock::new();
static WINDOW: OnceLock<Arc<AtomicIsize>> = OnceLock::new();
static QUITTING: OnceLock<Arc<AtomicBool>> = OnceLock::new();

fn wide(text: &str) -> Vec<u16> { text.encode_utf16().chain(Some(0)).collect() }
fn rgb(red: u8, green: u8, blue: u8) -> u32 {
    u32::from(red) | (u32::from(green) << 8) | (u32::from(blue) << 16)
}

unsafe fn label(hdc: Handle, text: &str, rect: Rect, size: i32, weight: i32, color: u32, format: u32) {
    let font = CreateFontW(-size, 0, 0, 0, weight, 0, 0, 0, 1, 0, 0, 5, 0, wide("Segoe UI").as_ptr());
    if font.is_null() { return; }
    let previous = SelectObject(hdc, font);
    SetTextColor(hdc, color);
    let mut rect = rect;
    let text = wide(text);
    DrawTextW(hdc, text.as_ptr(), -1, &mut rect, format | DT_SINGLELINE);
    SelectObject(hdc, previous);
    DeleteObject(font);
}

unsafe fn paint_window(hwnd: Handle) {
    let mut paint: PaintStruct = std::mem::zeroed();
    let hdc = BeginPaint(hwnd, &mut paint);
    if hdc.is_null() { return; }
    let mut bounds = Rect { left: 0, top: 0, right: 280, bottom: 170 };
    GetClientRect(hwnd, &mut bounds);
    let background = CreateSolidBrush(rgb(23, 26, 34));
    FillRect(hdc, &bounds, background);
    DeleteObject(background);
    SetBkMode(hdc, TRANSPARENT);

    label(hdc, &format!("VXE MAD R · {}", env!("CARGO_PKG_VERSION")),
        Rect { left: 18, top: 15, right: bounds.right - 45, bottom: 38 },
        18, 700, rgb(255, 255, 255), DT_LEFT);
    label(hdc, "−", Rect { left: bounds.right - 45, top: 12, right: bounds.right - 18, bottom: 38 },
        21, 400, rgb(230, 235, 240), DT_RIGHT);

    if let Some(view) = VIEW.get() {
        if let Ok(view) = view.lock() {
            let percent = view.reading.map(|r| r.percent);
            let color = if percent.unwrap_or(100) <= 20 { rgb(255, 115, 115) }
                else { rgb(105, 220, 166) };
            label(hdc, &percent.map(|p| format!("{p}%")).unwrap_or_else(|| "—%".into()),
                Rect { left: 18, top: 49, right: bounds.right - 18, bottom: 105 },
                42, 700, if percent.is_some() { color } else { rgb(180, 190, 200) }, DT_LEFT);

            let bar = Rect { left: 18, top: 112, right: bounds.right - 18, bottom: 121 };
            let track = CreateSolidBrush(rgb(50, 56, 67));
            FillRect(hdc, &bar, track);
            DeleteObject(track);
            if let Some(p) = percent {
                let fill = Rect { right: bar.left + (bar.right - bar.left) * i32::from(p) / 100, ..bar };
                let brush = CreateSolidBrush(color);
                FillRect(hdc, &fill, brush);
                DeleteObject(brush);
            }
            label(hdc, &view.status,
                Rect { left: 18, top: 134, right: bounds.right - 18, bottom: 160 },
                14, 400, rgb(190, 195, 205), DT_LEFT);
        }
    }
    EndPaint(hwnd, &paint);
}

unsafe extern "system" fn window_proc(hwnd: Handle, message: u32, wparam: usize, lparam: isize) -> isize {
    match message {
        WM_PAINT => { paint_window(hwnd); 0 }
        WM_LBUTTONDOWN => {
            let x = lparam as u16 as i16 as i32;
            let y = (lparam >> 16) as u16 as i16 as i32;
            let mut bounds = Rect { left: 0, top: 0, right: 280, bottom: 170 };
            GetClientRect(hwnd, &mut bounds);
            if y < 43 && x > bounds.right - 48 {
                if let Some(window) = WINDOW.get() { desktop::hide(window); }
            } else if y < 43 {
                ReleaseCapture();
                SendMessageW(hwnd, WM_NCLBUTTONDOWN, HTCAPTION, 0);
            }
            0
        }
        WM_CLOSE => {
            if QUITTING.get().is_some_and(|flag| flag.load(Ordering::Acquire)) {
                DefWindowProcW(hwnd, message, wparam, lparam)
            } else {
                if let Some(window) = WINDOW.get() { desktop::hide(window); }
                0
            }
        }
        WM_DESTROY => { KillTimer(hwnd, 1); PostQuitMessage(0); 0 }
        WM_TIMER => {
            if let Some(window) = WINDOW.get() { desktop::keep_on_desktop(window); }
            0
        }
        _ => DefWindowProcW(hwnd, message, wparam, lparam),
    }
}

pub fn show_error(error: &str) {
    let title = wide("VXE MAD R Widget");
    let text = wide(error);
    unsafe { MessageBoxW(ptr::null_mut(), text.as_ptr(), title.as_ptr(), 0x10); }
}

pub fn run() -> Result<(), String> {
    VIEW.set(Mutex::new(View { reading: None, status: "Поиск мыши…".into() }))
        .map_err(|_| "Виджет уже запущен".to_string())?;
    let window = Arc::new(AtomicIsize::new(0));
    let quitting = Arc::new(AtomicBool::new(false));
    WINDOW.set(window.clone()).map_err(|_| "Ошибка окна".to_string())?;
    QUITTING.set(quitting.clone()).map_err(|_| "Ошибка окна".to_string())?;

    let class_name = wide("MadRWidgetNativeWindow");
    let title = wide(TITLE);
    let instance = unsafe { GetModuleHandleW(ptr::null()) };
    let class = WndClass { style: 0, proc: Some(window_proc), class_extra: 0, window_extra: 0,
        instance, icon: ptr::null_mut(), cursor: ptr::null_mut(), background: ptr::null_mut(),
        menu_name: ptr::null(), class_name: class_name.as_ptr() };
    if unsafe { RegisterClassW(&class) } == 0 { return Err("Не удалось создать класс окна".into()); }
    let hwnd = unsafe { CreateWindowExW(0, class_name.as_ptr(), title.as_ptr(), WS_POPUP | WS_VISIBLE,
        32, 32, 280, 170, ptr::null_mut(), ptr::null_mut(), instance, ptr::null_mut()) };
    if hwnd.is_null() { return Err("Не удалось открыть окно виджета".into()); }
    window.store(hwnd as isize, Ordering::Release);
    let tray = tray::Tray::new(window.clone(), quitting.clone()).ok();
    if let Err(error) = desktop::attach(TITLE, &window) {
        if let Some(view) = VIEW.get() {
            if let Ok(mut view) = view.lock() { view.status = error.into(); }
        }
    }
    unsafe { SetTimer(hwnd, 1, 1000, ptr::null_mut()); }

    let (sender, updates) = mpsc::channel();
    thread::spawn(move || loop {
        if sender.send(read_mouse()).is_err() { break; }
        thread::sleep(Duration::from_secs(10));
    });
    let mut message: Msg = unsafe { std::mem::zeroed() };
    loop {
        let result = unsafe { GetMessageW(&mut message, ptr::null_mut(), 0, 0) };
        if result <= 0 { break; }
        unsafe { TranslateMessage(&message); DispatchMessageW(&message); }
        while let Ok(update) = updates.try_recv() {
            if let Some(view) = VIEW.get() {
                if let Ok(mut view) = view.lock() {
                    match update {
                        Ok(reading) => {
                            view.reading = Some(reading);
                            view.status = match (reading.wired, reading.percent) {
                                (true, 100) => "Кабель подключён · 100%".into(),
                                (true, _) => "Кабель подключён · зарядка".into(),
                                (false, _) => "Беспроводное подключение".into(),
                            };
                            if let Some(tray) = &tray { tray.set_tooltip(&format!("VXE MAD R · {}%", reading.percent)); }
                        }
                        Err(error) => {
                            view.reading = None;
                            view.status = error;
                            if let Some(tray) = &tray { tray.set_tooltip("VXE MAD R · нет связи"); }
                        }
                    }
                }
            }
            unsafe { InvalidateRect(hwnd, ptr::null(), 0); }
        }
    }
    Ok(())
}
