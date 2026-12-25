use std::sync::{Arc, atomic::{AtomicBool, AtomicIsize, Ordering}};

use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tray_icon::menu::{Menu, MenuEvent, MenuItem};

use crate::desktop;

pub struct Tray { icon: TrayIcon }

impl Tray {
    pub fn new(window: Arc<AtomicIsize>, quitting: Arc<AtomicBool>) -> Result<Self, String> {
        let menu = Menu::new();
        let show = MenuItem::new("Показать виджет", true, None);
        let hide = MenuItem::new("Скрыть виджет", true, None);
        let exit = MenuItem::new("Выход", true, None);
        menu.append_items(&[&show, &hide, &exit]).map_err(|e| e.to_string())?;
        let show_id = show.id().clone();
        let hide_id = hide.id().clone();
        let exit_id = exit.id().clone();

        let menu_window = window.clone();
        MenuEvent::set_event_handler(Some(Arc::new(move |event| {
            if event.id == show_id { desktop::show(&menu_window); }
            else if event.id == hide_id { desktop::hide(&menu_window); }
            else if event.id == exit_id {
                quitting.store(true, Ordering::Release);
                desktop::request_close(&menu_window);
            }
        })));
        TrayIconEvent::set_event_handler(Some(move |event| {
            if let TrayIconEvent::Click { button: MouseButton::Left,
                button_state: MouseButtonState::Up, .. } = event {
                desktop::toggle(&window);
            }
        }));

        let icon = TrayIconBuilder::new()
            .with_icon(battery_icon()?)
            .with_menu(Box::new(menu))
            .with_tooltip("VXE MAD R · ожидание данных")
            .build().map_err(|e| e.to_string())?;
        Ok(Self { icon })
    }

    pub fn set_tooltip(&self, text: &str) {
        let _ = self.icon.set_tooltip(Some(text));
    }
}

fn battery_icon() -> Result<Icon, String> {
    let mut rgba = vec![0u8; 32 * 32 * 4];
    for y in 0..32 {
        for x in 0..32 {
            let body = (4..28).contains(&x) && (8..25).contains(&y);
            let cap = (28..31).contains(&x) && (13..20).contains(&y);
            let border = body && (x <= 6 || x >= 25 || y <= 10 || y >= 22);
            let fill = (8..24).contains(&x) && (12..21).contains(&y);
            if border || cap || fill {
                let i = (y * 32 + x) * 4;
                let color = if fill { [105, 220, 166, 255] } else { [235, 239, 244, 255] };
                rgba[i..i + 4].copy_from_slice(&color);
            }
        }
    }
    Icon::from_rgba(rgba, 32, 32).map_err(|e| e.to_string())
}
