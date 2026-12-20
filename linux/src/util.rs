//! Helpers shared by drivers (Linux version of ../src/util.rs: the same functions, with the
//! registry replaced by ~/.config/batteryhub/batteryhub.conf).
use std::time::{Duration, Instant};

use crate::device::DeviceKind;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

pub fn hex4(v: u16) -> String {
    format!("{v:04X}")
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02X}")).collect::<Vec<_>>().join(" ")
}

pub fn clamp100(v: i32) -> i32 {
    v.clamp(0, 100)
}

/// Linear map lo..hi -> 0..100, clamped.
pub fn map_to_100(v: i32, lo: i32, hi: i32) -> i32 {
    if hi <= lo {
        return clamp100(v);
    }
    clamp100((v - lo) * 100 / (hi - lo))
}

/// Piecewise-linear interpolation through (mv[i], pct[i]); tables sorted by descending voltage.
pub fn interpolate(mv: i32, mv_table: &[i32], pct_table: &[i32]) -> i32 {
    if mv >= mv_table[0] {
        return pct_table[0];
    }
    for i in 1..mv_table.len() {
        if mv >= mv_table[i] {
            let span = (mv_table[i - 1] - mv_table[i]).max(1);
            return pct_table[i] + (pct_table[i - 1] - pct_table[i]) * (mv - mv_table[i]) / span;
        }
    }
    *pct_table.last().unwrap()
}

pub fn guess_kind(name: &str) -> DeviceKind {
    let n = name.to_lowercase();
    let has = |s: &str| n.contains(s);
    if has("mouse") || has("mice") || has("trackball") {
        return DeviceKind::Mouse;
    }
    if has("keyboard") || has("keys") {
        return DeviceKind::Keyboard;
    }
    if has("controller") || has("gamepad") || has("xbox") || has("dualsense") || has("dualshock") || has("joy-con") {
        return DeviceKind::Gamepad;
    }
    if !has("max") && ["buds", "pods", "wf-", "earphone", "in-ear"].iter().any(|s| has(s)) {
        return DeviceKind::Earbuds;
    }
    if has("speaker") {
        return DeviceKind::Speaker;
    }
    if ["head", "buds", "pods", "ear", "wh-", "wf-", "audio", "arctis", "cloud", "void", "virtuoso"].iter().any(|s| has(s)) {
        return DeviceKind::Headset;
    }
    DeviceKind::Other
}

pub struct Deadline(Instant);

impl Deadline {
    pub fn in_ms(ms: u64) -> Self {
        Self(Instant::now() + Duration::from_millis(ms))
    }
    pub fn left_ms(&self) -> u32 {
        self.0.saturating_duration_since(Instant::now()).as_millis() as u32
    }
    pub fn passed(&self) -> bool {
        Instant::now() >= self.0
    }
}

pub fn sleep_ms(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

/// BH_DEBUG is set: drivers log to stderr (the journal, for the systemd service).
pub fn debug_on() -> bool {
    std::env::var_os("BH_DEBUG").is_some()
}

pub fn debug_log(msg: impl FnOnce() -> String) {
    if debug_on() {
        eprintln!("[debug] {}", msg());
    }
}

pub fn fnv1a(s: &str) -> u32 {
    let mut h: u32 = 2166136261;
    for ch in s.encode_utf16() {
        h ^= ch as u32;
        h = h.wrapping_mul(16777619);
    }
    h
}

// ---- settings (the Windows edition keeps these in HKCU) ------------------------------------------

/// Last path component of a registry key: "Software\BatteryHub\Taskbar" -> "Taskbar".
fn conf_key(subkey: &str, value: &str) -> String {
    let section = subkey.rsplit('\\').next().unwrap_or(subkey);
    format!("{section}.{value}")
}

pub fn reg_get_string(subkey: &str, value: &str) -> Option<String> {
    crate::config::get(&conf_key(subkey, value))
}

pub fn reg_get_dword(subkey: &str, value: &str) -> Option<u32> {
    let v = reg_get_string(subkey, value)?;
    let v = v.trim();
    v.strip_prefix("0x").map_or_else(|| v.parse().ok(), |h| u32::from_str_radix(h, 16).ok())
}

pub fn reg_get_binary(_subkey: &str, _value: &str) -> Option<Vec<u8>> {
    None
}

pub fn reg_set_binary(_subkey: &str, _value: &str, _data: &[u8]) -> bool {
    false
}

pub fn reg_set_string(subkey: &str, value: &str, data: &str) -> bool {
    crate::config::set(&conf_key(subkey, value), data)
}

pub fn reg_delete_value(_subkey: &str, _value: &str) -> bool {
    true
}

/// `$XDG_DATA_HOME/batteryhub/<edition>` (~/.local/share/batteryhub/Linux): the battery history.
pub fn data_dir(edition: &str) -> std::path::PathBuf {
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".local/share")))
        .unwrap_or_else(std::env::temp_dir);
    base.join("batteryhub").join(edition)
}

/// rename(2) is atomic on one filesystem.
pub fn replace_file(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    std::fs::rename(from, to)
}
