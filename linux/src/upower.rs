//! Devices the kernel and BlueZ already know the battery of, read through UPower: Logitech
//! (hid-logitech-hidpp), Bluetooth headsets and earbuds (BlueZ Battery1), PlayStation / Xbox /
//! Switch controllers (hid-playstation, hid-sony, xpadneo, xone, hid-nintendo), HID battery
//! usages (hid-input), Wacom pens... Laptop batteries and AC adapters are left out.
//!
//! A device one of BatteryHub's own drivers already reads (same USB vendor / product) is skipped,
//! so it is not listed twice.
use std::collections::HashMap;

use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{OwnedObjectPath, OwnedValue};

use crate::device::{DeviceKind, DeviceStatus};

// UPower device types (UpDeviceKind).
const LINE_POWER: u32 = 1;
const BATTERY: u32 = 2;
const UPS: u32 = 3;
const MONITOR: u32 = 4;
const MOUSE: u32 = 5;
const KEYBOARD: u32 = 6;
const PHONE: u32 = 8;
const TABLET: u32 = 10;
const COMPUTER: u32 = 11;
const GAMING_INPUT: u32 = 12;
const PEN: u32 = 13;
const TOUCHPAD: u32 = 14;
const HEADSET: u32 = 17;
const SPEAKERS: u32 = 18;
const HEADPHONES: u32 = 19;
const OTHER_AUDIO: u32 = 21;

// UpDeviceState
const CHARGING: u32 = 1;
const FULLY_CHARGED: u32 = 4;
const PENDING_CHARGE: u32 = 5;

fn kind_of(t: u32, name: &str) -> DeviceKind {
    match t {
        MOUSE | TOUCHPAD => DeviceKind::Mouse,
        KEYBOARD => DeviceKind::Keyboard,
        GAMING_INPUT => DeviceKind::Gamepad,
        PHONE => DeviceKind::Phone,
        HEADSET | HEADPHONES | OTHER_AUDIO => match crate::util::guess_kind(name) {
            DeviceKind::Earbuds => DeviceKind::Earbuds,
            _ => DeviceKind::Headset,
        },
        SPEAKERS => DeviceKind::Speaker,
        _ => crate::util::guess_kind(name),
    }
}

/// (vid, pid) of a kernel power_supply node backed by a HID device.
fn hid_ids_of_power_supply(native: &str) -> Option<(u16, u16)> {
    let dev = std::fs::canonicalize(format!("/sys/class/power_supply/{native}/device")).ok()?;
    for dir in dev.ancestors().take(4) {
        let Ok(ue) = std::fs::read_to_string(dir.join("uevent")) else { continue };
        if let Some(id) = ue.lines().find_map(|l| l.strip_prefix("HID_ID=")) {
            let mut it = id.split(':').skip(1);
            let vid = u32::from_str_radix(it.next()?, 16).ok()? as u16;
            let pid = u32::from_str_radix(it.next()?, 16).ok()? as u16;
            return Some((vid, pid));
        }
    }
    None
}

fn via_of(native: &str) -> String {
    if native.starts_with("/org/bluez") {
        return "Bluetooth".into();
    }
    let Ok(dev) = std::fs::canonicalize(format!("/sys/class/power_supply/{native}/device")) else { return String::new() };
    let p = dev.display().to_string();
    if p.contains("/bluetooth/") || p.contains(":0005:") || p.contains("/uhid/") {
        "Bluetooth".into()
    } else if native.starts_with("hidpp_battery") {
        "Logitech receiver".into()
    } else if p.contains("/usb") {
        "USB".into()
    } else {
        String::new()
    }
}

fn prop<T: TryFrom<OwnedValue>>(m: &HashMap<String, OwnedValue>, k: &str) -> Option<T> {
    m.get(k).and_then(|v| v.try_clone().ok()).and_then(|v| T::try_from(v).ok())
}

fn read(conn: &Connection) -> zbus::Result<Vec<(DeviceStatus, Option<(u16, u16)>)>> {
    let up = Proxy::new(conn, "org.freedesktop.UPower", "/org/freedesktop/UPower", "org.freedesktop.UPower")?;
    let paths: Vec<OwnedObjectPath> = up.call("EnumerateDevices", &())?;
    let mut out = Vec::new();
    for path in paths {
        let props = Proxy::new(conn, "org.freedesktop.UPower", path.as_str(), "org.freedesktop.DBus.Properties")?;
        let m: HashMap<String, OwnedValue> = match props.call("GetAll", &("org.freedesktop.UPower.Device",)) {
            Ok(m) => m,
            Err(_) => continue,
        };
        let t: u32 = prop(&m, "Type").unwrap_or(0);
        let power_supply: bool = prop(&m, "PowerSupply").unwrap_or(false);
        if power_supply || matches!(t, LINE_POWER | BATTERY | UPS | MONITOR | COMPUTER | TABLET) {
            continue;
        }
        if !prop::<bool>(&m, "IsPresent").unwrap_or(true) {
            continue;
        }
        let native: String = prop(&m, "NativePath").unwrap_or_default();
        let model: String = prop(&m, "Model").unwrap_or_default();
        let vendor: String = prop(&m, "Vendor").unwrap_or_default();
        let serial: String = prop(&m, "Serial").unwrap_or_default();
        let pct: f64 = prop(&m, "Percentage").unwrap_or(-1.0);
        let state: u32 = prop(&m, "State").unwrap_or(0);
        let level: u32 = prop(&m, "BatteryLevel").unwrap_or(0);
        let name = if model.is_empty() {
            vendor.clone()
        } else if !vendor.is_empty() && !model.to_lowercase().contains(&vendor.to_lowercase()) {
            format!("{vendor} {model}")
        } else {
            model.clone()
        };
        let name = crate::report::clean_name(&name);
        if name.is_empty() && pct < 0.0 {
            continue;
        }
        // Coarse levels (UpDeviceLevel): 3 low, 4 critical, 6 normal, 7 high, 8 full.
        let level_text = match level {
            3 => "Low",
            4 => "Critical",
            6 => "Normal",
            7 => "High",
            8 => "Full",
            _ => "",
        };
        let ids = if native.starts_with('/') { None } else { hid_ids_of_power_supply(&native) };
        let ident = if !serial.is_empty() { serial.to_ascii_lowercase() } else { native.rsplit('/').next().unwrap_or(&native).to_string() };
        let s = DeviceStatus {
            key: format!("upower:{ident}"),
            name: if name.is_empty() { "Wireless device".into() } else { name.clone() },
            via: via_of(&native),
            kind: kind_of(t, &name),
            percent: if pct >= 0.0 { pct.round() as i32 } else { -1 },
            level_text: level_text.into(),
            charging: matches!(state, CHARGING | PENDING_CHARGE),
            full: state == FULLY_CHARGED,
            connected: true,
            grace_sec: 120,
            vid: ids.map_or(0, |i| i.0),
            ..Default::default()
        };
        out.push((s, ids));
    }
    Ok(out)
}

/// UPower's peripherals, minus those `already` (read by BatteryHub's own drivers) covers.
pub fn poll(already: &[DeviceStatus]) -> Vec<DeviceStatus> {
    thread_local! {
        static CONN: std::cell::RefCell<Option<Connection>> = const { std::cell::RefCell::new(None) };
    }
    let result = CONN.with(|c| {
        let mut c = c.borrow_mut();
        if c.is_none() {
            *c = Connection::system().ok();
        }
        let r = c.as_ref().map(read);
        if matches!(r, Some(Err(_))) {
            *c = None; // reconnect next time (UPower or the bus restarted)
        }
        r
    });
    let Some(Ok(list)) = result else { return Vec::new() };
    let hw: Vec<(u16, u16)> = already.iter().filter_map(|d| d.hw).collect();
    let names: Vec<String> = already.iter().map(|d| d.name.to_lowercase()).collect();
    // A device paired to a receiver has its own product ID in the kernel (Logitech: 046D:4099 on
    // the C547 receiver), so a driver's device of the same vendor and kind counts as the same.
    let vendor_kind: Vec<(u16, DeviceKind)> = already.iter().filter_map(|d| d.hw.map(|h| (if d.vid != 0 { d.vid } else { h.0 }, d.kind))).collect();
    list.into_iter()
        .filter(|(s, ids)| {
            ids.is_none_or(|i| !hw.contains(&i) && !vendor_kind.contains(&(i.0, s.kind))) && !names.contains(&s.name.to_lowercase())
        })
        .map(|(s, _)| s)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds() {
        assert_eq!(kind_of(MOUSE, "MX Master 3"), DeviceKind::Mouse);
        assert_eq!(kind_of(HEADSET, "Galaxy Buds2 Pro"), DeviceKind::Earbuds);
        assert_eq!(kind_of(HEADPHONES, "WH-1000XM5"), DeviceKind::Headset);
        assert_eq!(kind_of(GAMING_INPUT, "DualSense Wireless Controller"), DeviceKind::Gamepad);
        assert_eq!(kind_of(PEN, "Wacom pen"), DeviceKind::Other);
    }
}
