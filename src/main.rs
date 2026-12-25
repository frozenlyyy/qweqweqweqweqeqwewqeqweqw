#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;
#[cfg(target_os = "windows")]
use std::sync::{Arc, atomic::{AtomicBool, AtomicIsize, Ordering}};

use eframe::egui::{self, Color32, RichText, Vec2};
use hidapi::{HidApi, HidDevice};

#[cfg(target_os = "windows")]
mod desktop;
#[cfg(target_os = "windows")]
mod tray;

const WINDOW_TITLE: &str = "MAD R Desktop Widget";

const VID: u16 = 0x373B;
const WIRELESS_PID: u16 = 0x104D;
const WIRED_PID: u16 = 0x103F;
const POLL_INTERVAL: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug)]
struct Reading {
    percent: u8,
    wired: bool,
}

fn decode_reply(data: &[u8], wired_device: bool) -> Result<Reading, String> {
    if data.len() < 17 || data[0] != 8 || data[1] != 4 || data[2] != 0 {
        return Err("Некорректный ответ мыши".into());
    }
    if data.iter().take(17).fold(0u8, |sum, byte| sum.wrapping_add(*byte)) != 0x55 {
        return Err("Ошибка контрольной суммы".into());
    }
    let percent = data[6];
    if percent > 100 {
        return Err("Некорректный процент заряда".into());
    }
    Ok(Reading { percent, wired: wired_device || data[7] != 0 })
}

fn query(device: &HidDevice, wired_device: bool) -> Result<Reading, String> {
    let mut request = [0u8; 17];
    request[0] = 8;
    request[1] = 4;
    request[16] = 0x49;
    device.write(&request).map_err(|e| e.to_string())?;

    let mut reply = [0u8; 17];
    let size = device.read_timeout(&mut reply, 750).map_err(|e| e.to_string())?;
    decode_reply(&reply[..size], wired_device)
}

fn read_mouse() -> Result<Reading, String> {
    let api = HidApi::new().map_err(|e| e.to_string())?;
    let mut found = false;
    let mut last_error = String::new();
    // Prefer the cable: the wireless receiver can stay visible while the mouse is wired.
    for pid in [WIRED_PID, WIRELESS_PID] {
        for info in api.device_list().filter(|info| {
            info.vendor_id() == VID
                && info.product_id() == pid
                && info.usage_page() == 0xFF02
                && info.usage() == 0x0002
        }) {
            found = true;
            match info.open_device(&api).map_err(|e| e.to_string())
                .and_then(|device| query(&device, pid == WIRED_PID)) {
                Ok(reading) => return Ok(reading),
                Err(error) => last_error = error,
            }
        }
    }
    if found { Err(format!("Мышь не отвечает: {last_error}")) }
    else { Err("VXE MAD R не найдена".into()) }
}

struct Widget {
    updates: Receiver<Result<Reading, String>>,
    reading: Option<Reading>,
    error: Option<String>,
    #[cfg(target_os = "windows")]
    window: Arc<AtomicIsize>,
    #[cfg(target_os = "windows")]
    quitting: Arc<AtomicBool>,
    #[cfg(target_os = "windows")]
    attached: bool,
    #[cfg(target_os = "windows")]
    frames_before_attach: u8,
    #[cfg(target_os = "windows")]
    attach_error: Option<String>,
    #[cfg(target_os = "windows")]
    tray: Option<tray::Tray>,
}

impl Widget {
    fn new() -> Self {
        let (sender, updates) = mpsc::channel();
        thread::spawn(move || loop {
            if sender.send(read_mouse()).is_err() { break; }
            thread::sleep(POLL_INTERVAL);
        });
        #[cfg(target_os = "windows")]
        {
            let window = Arc::new(AtomicIsize::new(0));
            let quitting = Arc::new(AtomicBool::new(false));
            let tray = tray::Tray::new(window.clone(), quitting.clone()).ok();
            return Self {
                updates, reading: None, error: None, window, quitting,
                attached: false, frames_before_attach: 2, attach_error: None, tray,
            };
        }
        #[cfg(not(target_os = "windows"))]
        Self { updates, reading: None, error: None }
    }
}

impl eframe::App for Widget {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        #[cfg(target_os = "windows")]
        {
            // Let the renderer create and paint its surface before changing the HWND parent.
            if self.frames_before_attach > 0 {
                self.frames_before_attach -= 1;
                ctx.request_repaint();
            } else if !self.attached {
                match desktop::attach(WINDOW_TITLE, &self.window) {
                    Ok(()) => { self.attached = true; self.attach_error = None; }
                    Err(error) => self.attach_error = Some(error.into()),
                }
            }
            if ctx.input(|input| input.viewport().close_requested())
                && !self.quitting.load(Ordering::Acquire) {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                desktop::hide(&self.window);
            }
        }
        while let Ok(update) = self.updates.try_recv() {
            match update {
                Ok(reading) => {
                    #[cfg(target_os = "windows")]
                    if let Some(tray) = &self.tray {
                        tray.set_tooltip(&format!("VXE MAD R · {}%", reading.percent));
                    }
                    self.reading = Some(reading); self.error = None;
                }
                Err(error) => {
                    #[cfg(target_os = "windows")]
                    if let Some(tray) = &self.tray { tray.set_tooltip("VXE MAD R · нет связи"); }
                    self.reading = None; self.error = Some(error);
                }
            }
        }
        ctx.request_repaint_after(Duration::from_secs(1));

        egui::CentralPanel::default().frame(egui::Frame::none()
            .fill(Color32::from_rgb(23, 26, 34))
            .inner_margin(egui::Margin::same(18.0)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let drag = ui.add(egui::Label::new(RichText::new("VXE MAD R")
                        .strong().color(Color32::WHITE)).sense(egui::Sense::drag()));
                    if drag.drag_started() { ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag); }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("−").on_hover_text("Скрыть в трей").clicked() {
                            #[cfg(target_os = "windows")]
                            desktop::hide(&self.window);
                            #[cfg(not(target_os = "windows"))]
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    });
                });
                ui.add_space(12.0);
                if let Some(reading) = self.reading {
                    let color = if reading.percent <= 20 { Color32::from_rgb(255, 115, 115) }
                        else { Color32::from_rgb(105, 220, 166) };
                    ui.label(RichText::new(format!("{}%", reading.percent)).size(39.0).strong().color(color));
                    ui.add(egui::ProgressBar::new(reading.percent as f32 / 100.0)
                        .fill(color).desired_width(ui.available_width()));
                    ui.add_space(5.0);
                    let state = match (reading.wired, reading.percent) {
                        (true, 100) => "Кабель подключён · 100%",
                        (true, _) => "Кабель подключён · зарядка",
                        (false, _) => "Беспроводное подключение",
                    };
                    ui.label(RichText::new(state).color(Color32::LIGHT_GRAY));
                } else {
                    ui.label(RichText::new("—%").size(39.0).color(Color32::LIGHT_GRAY));
                    ui.label(self.error.as_deref().unwrap_or("Поиск мыши…"));
                }
                #[cfg(target_os = "windows")]
                if let Some(error) = &self.attach_error {
                    ui.label(RichText::new(error).small().color(Color32::from_rgb(255, 170, 105)));
                }
            });
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Glow,
        viewport: egui::ViewportBuilder::default()
            .with_title(WINDOW_TITLE)
            .with_inner_size(Vec2::new(280.0, 170.0))
            .with_position(egui::pos2(32.0, 32.0))
            .with_resizable(false)
            .with_decorations(false),
        ..Default::default()
    };
    eframe::run_native(WINDOW_TITLE, options, Box::new(|_| Ok(Box::new(Widget::new()))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_battery_reply() {
        let mut reply = [0u8; 17];
        reply[0] = 8;
        reply[1] = 4;
        reply[6] = 62;
        reply[7] = 1;
        reply[16] = (0x55u8).wrapping_sub(reply[..16].iter().fold(0u8, |s, b| s.wrapping_add(*b)));
        let reading = decode_reply(&reply, false).unwrap();
        assert_eq!(reading.percent, 62);
        assert!(reading.wired);
        reply[6] = 101;
        reply[16] = (0x55u8).wrapping_sub(reply[..16].iter().fold(0u8, |s, b| s.wrapping_add(*b)));
        assert!(decode_reply(&reply, false).is_err());
    }
}
