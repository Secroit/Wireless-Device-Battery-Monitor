//! Linux version of the Windows device-tree helpers (SetupAPI / CfgMgr32) that portable drivers use.
use crate::device::PollContext;

/// Present device IDs of an enumerator in the Windows format, for "USB":
/// `USB\VID_046D&PID_C547\<serial or port>`.
pub fn present_ids(enumerator: &str) -> Vec<String> {
    if !enumerator.eq_ignore_ascii_case("USB") {
        return Vec::new();
    }
    let Ok(dir) = std::fs::read_dir("/sys/bus/usb/devices") else { return Vec::new() };
    let mut out: Vec<String> = dir
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let read = |f: &str| std::fs::read_to_string(p.join(f)).ok().map(|s| s.trim().to_ascii_uppercase());
            let (vid, pid) = (read("idVendor")?, read("idProduct")?);
            let tail = read("serial").unwrap_or_else(|| e.file_name().to_string_lossy().to_ascii_uppercase());
            Some(format!("USB\\VID_{vid}&PID_{pid}\\{tail}"))
        })
        .collect();
    out.sort();
    out
}

pub fn node_connected(_instance_id: &str) -> Option<bool> {
    None
}

pub fn forget_containers() {}

/// The physical device behind a HID collection path (its sysfs path), which tells two receivers
/// of the same model apart like Windows' container IDs.
pub fn container_of_interface(path: &str) -> Option<String> {
    crate::hid::container_of(path)
}

pub fn poll(_ctx: &mut PollContext) {}
