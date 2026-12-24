//! BatteryHub for Linux. The device model and all protocol drivers are the Windows edition's own
//! files (../src/drivers, compiled unchanged through build.rs); this crate swaps the Win32 HID layer
//! for hidraw, adds UPower / BlueZ as a source, and replaces the taskbar UI with a daemon whose
//! JSON a KDE Plasma 6 widget shows (../plasma).
#![cfg(target_os = "linux")]
#![allow(dead_code, unused_imports, clippy::all)]

pub mod device;
// The upstream driver tree, copied by build.rs (Windows-only drivers swapped for src/stubs/).
include!(concat!(env!("OUT_DIR"), "/drivers_mod.rs"));
pub mod hid;
pub mod hidparse;
pub mod upower;
pub mod util;
pub mod config;
/// ../src/history.rs (copied by build.rs without its one Windows-only test).
pub mod history {
    include!(concat!(env!("OUT_DIR"), "/history.rs"));
}
#[path = "../../src/stats.rs"]
pub mod stats;
pub mod notify;
pub mod status;

/// Small stand-ins for the Windows edition's UI-side modules that drivers reach into.
pub mod i18n {
    /// Marks a string for translation (the Windows edition translates at run time; the Plasma
    /// widget is English for now).
    pub const fn n_(english: &'static str) -> &'static str {
        english
    }
    pub fn tr(english: &str) -> String {
        english.to_string()
    }
    pub fn trf(english: &str, args: &[(&str, &str)]) -> String {
        let mut s = english.to_string();
        for (k, v) in args {
            s = s.replace(&format!("{{{k}}}"), v);
        }
        s
    }
    pub fn decimal(x: f64, digits: usize) -> String {
        format!("{x:.digits$}")
    }
}

pub mod report {
    pub fn clean_name(s: &str) -> String {
        let t: String = s.chars().filter(|c| !c.is_control()).collect();
        let t = t.trim();
        if t.chars().any(|c| c.is_alphanumeric()) { t.to_string() } else { String::new() }
    }
}

pub mod install {
    pub const VERSION: &str = env!("BH_VERSION");
    pub struct Edition {
        pub name: &'static str,
        pub short: &'static str,
        /// Section of ~/.config/batteryhub/batteryhub.conf the drivers read their options from.
        pub settings_key: &'static str,
    }
    pub const TASKBAR: Edition = Edition { name: "BatteryHub", short: "Linux", settings_key: "Software\\BatteryHub\\Taskbar" };
    /// The Windows registry's HKCU; on Linux the settings file (config.rs).
    pub const HKCU: () = ();
    /// One section of the settings file (the Windows edition's registry key).
    pub struct Key(String);
    pub fn open(_hive: (), path: &str, _write: bool) -> Option<Key> {
        Some(Key(path.to_string()))
    }
    impl Key {
        pub fn get(&self, name: &str) -> Option<String> {
            crate::util::reg_get_string(&self.0, name)
        }
        pub fn delete_value(&self, name: &str) -> bool {
            crate::util::reg_delete_value(&self.0, name)
        }
    }
    pub fn crc32(data: &[u8]) -> u32 {
        let mut crc = !0u32;
        for &b in data {
            crc ^= b as u32;
            for _ in 0..8 {
                crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
            }
        }
        !crc
    }
}

pub mod audio {
    /// Whether nothing is playing on the device whose name contains `name_part`. Two headset
    /// drivers only ask their (audible) battery query while the headset is silent; without an
    /// answer from PipeWire they assume it may be playing and skip that query.
    pub fn silent(_name_part: &str) -> bool {
        false
    }
}

pub mod ble {
    use std::collections::HashMap;
    use std::time::Instant;
    pub const MAX_ADDRESSES: usize = 64;
    pub fn insert_bounded<V>(m: &mut HashMap<u64, V>, addr: u64, v: V, at: impl Fn(&V) -> Instant, keep_secs: u64, max: usize) {
        m.insert(addr, v);
        m.retain(|_, v| at(v).elapsed().as_secs() < keep_secs);
        while m.len() > max {
            let Some(oldest) = m.iter().min_by_key(|(_, v)| at(v)).map(|(k, _)| *k) else { break };
            m.remove(&oldest);
        }
    }
    pub fn stop_watcher() {}
}

pub mod dashboard {
    #[derive(Clone, Copy, Debug, Default)]
    pub struct Local {
        pub year: u16,
        pub month: u16,
        pub day: u16,
        pub hour: u16,
        pub minute: u16,
        pub second: u16,
        /// 0 = Sunday.
        pub weekday: u16,
    }
    /// Local time of the Unix time `t`.
    pub fn local(t: u64) -> Local {
        let tt = t as libc::time_t;
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        if unsafe { libc::localtime_r(&tt, &mut tm) }.is_null() {
            return Local::default();
        }
        Local {
            year: (tm.tm_year + 1900) as u16,
            month: (tm.tm_mon + 1) as u16,
            day: tm.tm_mday as u16,
            hour: tm.tm_hour as u16,
            minute: tm.tm_min as u16,
            second: tm.tm_sec as u16,
            weekday: tm.tm_wday as u16,
        }
    }
}

pub use device::{DeviceKind, DeviceStatus, poll_all_devices};
