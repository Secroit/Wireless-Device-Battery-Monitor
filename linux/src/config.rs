//! Settings in `$XDG_CONFIG_HOME/batteryhub/batteryhub.conf`: one `key = value` per line, `#`
//! comments. Read again whenever it changes, so edits (or the Plasma widget) take effect at the
//! next read without restarting the daemon.
//!
//! Keys the daemon itself uses:
//!   interval = 300            seconds between full reads (60..3600)
//!   notify = true             desktop notifications for low batteries
//!   warn = 15                 default warning level in %
//!   warn.<device key> = 20    warning level of one device (0 = no notification)
//!   name.<device key> = Name  rename a device
//!   hide.<device key> = true  leave a device out
//!   upower = true             also show devices the kernel / BlueZ report through UPower
//!   WirelessBattery.IgnoreDevices = 046D:C547, ...   never open these HID devices (VID:PID)
//! Driver options use the Windows edition's value names, e.g. `Taskbar.RazerDpi = 0`.
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::SystemTime;

pub fn path() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    base.join("batteryhub").join("batteryhub.conf")
}

struct Cache {
    stamp: Option<SystemTime>,
    values: BTreeMap<String, String>,
}

static CACHE: Mutex<Option<Cache>> = Mutex::new(None);

fn parse(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter_map(|l| {
            let l = l.trim();
            if l.is_empty() || l.starts_with('#') {
                return None;
            }
            let (k, v) = l.split_once('=')?;
            Some((k.trim().to_string(), v.trim().to_string()))
        })
        .collect()
}

fn with<T>(f: impl FnOnce(&BTreeMap<String, String>) -> T) -> T {
    let p = path();
    let stamp = std::fs::metadata(&p).and_then(|m| m.modified()).ok();
    let mut g = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if g.as_ref().is_none_or(|c| c.stamp != stamp) {
        let values = std::fs::read_to_string(&p).map(|t| parse(&t)).unwrap_or_default();
        *g = Some(Cache { stamp, values });
    }
    f(&g.as_ref().unwrap().values)
}

pub fn get(key: &str) -> Option<String> {
    with(|m| m.get(key).cloned())
}

pub fn get_or<T: std::str::FromStr>(key: &str, default: T) -> T {
    get(key).and_then(|v| v.parse().ok()).unwrap_or(default)
}

pub fn flag(key: &str, default: bool) -> bool {
    get(key).map_or(default, |v| matches!(v.to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on"))
}

/// Sets one key, keeping the rest of the file (comments included) as it is.
pub fn set(key: &str, value: &str) -> bool {
    let p = path();
    let text = std::fs::read_to_string(&p).unwrap_or_default();
    let mut found = false;
    let mut lines: Vec<String> = text
        .lines()
        .map(|l| match l.split_once('=') {
            Some((k, _)) if !l.trim_start().starts_with('#') && k.trim() == key => {
                found = true;
                format!("{key} = {value}")
            }
            _ => l.to_string(),
        })
        .collect();
    if !found {
        lines.push(format!("{key} = {value}"));
    }
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = p.with_extension("conf.tmp");
    std::fs::write(&tmp, lines.join("\n") + "\n").and_then(|_| std::fs::rename(&tmp, &p)).is_ok()
}

#[cfg(test)]
mod tests {
    #[test]
    fn parses_keys() {
        let m = super::parse("# c\ninterval = 60\n warn.hid:1 =20\nbad line\n");
        assert_eq!(m.get("interval").map(String::as_str), Some("60"));
        assert_eq!(m.get("warn.hid:1").map(String::as_str), Some("20"));
        assert_eq!(m.len(), 2);
    }
}
