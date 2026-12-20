//! The status file the Plasma widget reads: `$XDG_RUNTIME_DIR/batteryhub/status.json`, rewritten
//! (atomically) after every read. Fields of the Windows edition's `batteryhub-json` are kept, so
//! scripts written for it work here too; the widget's extras (icon, time left, chart) are added.
use serde::Serialize;

use crate::device::{DeviceKind, DeviceStatus};
use crate::history::{History, Point};
use crate::stats;

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct DeviceJson {
    pub key: String,
    pub name: String,
    pub via: String,
    /// "mouse", "headset", "earbuds", "keyboard", "gamepad", "speaker", "phone", "microphone", "other"
    pub kind: &'static str,
    /// Freedesktop icon name for the kind (Breeze has all of them).
    pub icon: &'static str,
    /// 0..100, -1 unknown.
    pub percent: i32,
    /// Coarse level text when there is no percentage ("Low", "Full").
    pub level: String,
    pub detail: String,
    /// "L 80%  R 75%" for earbuds.
    pub buds: Option<BudsJson>,
    pub charging: bool,
    pub full: bool,
    pub asleep: bool,
    pub connected: bool,
    pub millivolts: i32,
    pub grace_sec: u32,
    pub measured_at: Option<u64>,
    /// "connected, 71%", "disconnected", "asleep, last known level"...
    pub status_text: String,
    /// Warning level of this device in % (0 = no warning).
    pub warn: i32,
    pub low: bool,
    /// Estimated hours until empty (or full, while charging).
    pub hours_left: Option<f64>,
    /// "3 d 13 h left", "about 45 min to full"
    pub time_left: String,
    /// Last 24 hours: [unix time, level, flags (1 charging, 2 starts a stretch, 4 full)].
    pub history: Vec<(u64, u8, u8)>,
}

#[derive(Serialize, Clone, Copy, Debug, Default)]
pub struct BudsJson {
    pub left: i32,
    pub right: i32,
    #[serde(rename = "leftCharging")]
    pub left_charging: bool,
    #[serde(rename = "rightCharging")]
    pub right_charging: bool,
    pub case: Option<i32>,
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct StatusFile {
    pub version: &'static str,
    pub daemon: bool,
    /// Unix time of the read.
    pub updated: u64,
    pub interval: u64,
    /// Set when hidraw nodes could not be opened (missing udev rule).
    pub permission_problem: bool,
    pub devices: Vec<DeviceJson>,
}

pub fn kind_name(k: DeviceKind) -> &'static str {
    match k {
        DeviceKind::Mouse => "mouse",
        DeviceKind::Headset => "headset",
        DeviceKind::Earbuds => "earbuds",
        DeviceKind::Keyboard => "keyboard",
        DeviceKind::Gamepad => "gamepad",
        DeviceKind::Speaker => "speaker",
        DeviceKind::Phone => "phone",
        DeviceKind::Microphone => "microphone",
        _ => "other",
    }
}

pub fn icon_name(k: DeviceKind) -> &'static str {
    match k {
        DeviceKind::Mouse => "input-mouse",
        DeviceKind::Headset => "audio-headset",
        DeviceKind::Earbuds => "audio-headphones",
        DeviceKind::Keyboard => "input-keyboard",
        DeviceKind::Gamepad => "input-gaming",
        DeviceKind::Speaker => "audio-speakers",
        DeviceKind::Phone => "phone",
        DeviceKind::Microphone => "audio-input-microphone",
        _ => "battery",
    }
}

const DAY: u64 = 24 * 3600;

/// The device's history of the last 24 hours, at most one point per 5 minutes plus every
/// change of charging state, so the file stays small.
fn chart(points: &[Point], now: u64) -> Vec<(u64, u8, u8)> {
    let mut out: Vec<(u64, u8, u8)> = Vec::new();
    for p in points.iter().filter(|p| p.t + DAY >= now) {
        if let Some(last) = out.last_mut()
            && p.t < last.0 + 300
            && !p.starts()
            && (last.2 & 1) == (p.flags & 1)
        {
            *last = (last.0, p.level, last.2 | (p.flags & !2));
            continue;
        }
        out.push((p.t, p.level, p.flags));
    }
    out
}

pub fn device_json(d: &DeviceStatus, h: &History, warn: i32, now: u64) -> DeviceJson {
    let series = h.series(&d.key);
    let st = stats::compute(&series, (d.percent >= 0 && d.connected).then_some((d.percent, d.charging)));
    let left = if d.connected && !d.asleep { st.time_left(d.percent, d.charging) } else { None };
    let time_left = match left {
        Some((hours, e)) => {
            let about = if e.early { "about " } else { "" };
            if d.charging { format!("{about}{} to full", stats::fmt_hours(hours)) } else { format!("{about}{} left", stats::fmt_hours(hours)) }
        }
        None => String::new(),
    };
    let detail = if d.detail.is_empty() { d.buds.and_then(|b| b.levels()).unwrap_or_default() } else { d.detail.clone() };
    DeviceJson {
        key: d.key.clone(),
        name: d.name.clone(),
        via: d.via.clone(),
        kind: kind_name(d.kind),
        icon: icon_name(d.kind),
        percent: d.percent,
        level: d.level_text.clone(),
        detail,
        buds: d.buds.map(|b| BudsJson { left: b.left, right: b.right, left_charging: b.left_charging, right_charging: b.right_charging, case: b.case.map(|c| c.0) }),
        charging: d.shows_charging(),
        full: d.shows_full(),
        asleep: d.asleep,
        connected: d.connected,
        millivolts: d.millivolts,
        grace_sec: d.grace_sec,
        measured_at: d.measured_at,
        status_text: d.status_text(),
        warn,
        low: warn > 0 && d.connected && d.percent >= 0 && d.percent <= warn && !d.charging,
        hours_left: left.map(|l| (l.0 * 100.0).round() / 100.0),
        time_left,
        history: chart(&series, now),
    }
}

pub fn runtime_dir() -> std::path::PathBuf {
    let base = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from).unwrap_or_else(|| std::env::temp_dir().join(format!("batteryhub-{}", unsafe { libc::getuid() })));
    base.join("batteryhub")
}

pub fn status_path() -> std::path::PathBuf {
    runtime_dir().join("status.json")
}

pub fn write(s: &StatusFile) -> std::io::Result<()> {
    let dir = runtime_dir();
    std::fs::create_dir_all(&dir)?;
    let tmp = dir.join("status.json.tmp");
    std::fs::write(&tmp, serde_json::to_vec(s).map_err(std::io::Error::other)?)?;
    std::fs::rename(&tmp, status_path())
}
