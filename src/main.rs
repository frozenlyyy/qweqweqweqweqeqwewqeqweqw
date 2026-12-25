#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use hidapi::{HidApi, HidDevice};

#[cfg(target_os = "windows")]
mod desktop;
#[cfg(target_os = "windows")]
mod tray;
#[cfg(target_os = "windows")]
mod windows;

const VID: u16 = 0x373B;
const WIRELESS_PID: u16 = 0x104D;
const WIRED_PID: u16 = 0x103F;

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

#[cfg(target_os = "windows")]
fn main() {
    if let Err(error) = windows::run() {
        windows::show_error(&error);
    }
}

#[cfg(not(target_os = "windows"))]
fn main() {
    eprintln!("This widget runs on Windows.");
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
