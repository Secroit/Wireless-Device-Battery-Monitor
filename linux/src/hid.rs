//! Linux hidraw layer with the same API and buffer conventions as the Windows edition's
//! src/hid.rs, so every driver works unchanged:
//!  * write / set_feature: data[0] is the report ID (0 when the device does not number its reports);
//!    the buffer is zero-padded to the report length.
//!  * read: a leading 0 report ID is stripped, so data[0] is the first payload byte for
//!    unnumbered reports and the report ID for numbered ones.
//!
//! Windows opens every top-level collection on its own; a hidraw node is a whole interface. Each
//! node's report descriptor is split into its top-level collections (hidparse.rs), every one
//! becomes a HidColl, and a HidDev only returns the input reports of its own collection.
//! Paths imitate Windows' (`…#vid_046d&pid_c547&mi_02&col01#…`) because some drivers tell
//! interfaces and collections apart by them; the part before the first `#` is the hidraw node.
use std::ffi::CString;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::{Path, PathBuf};

use crate::device::DeviceKind;
use crate::hidparse::{self, FEATURE, INPUT, OUTPUT, TopCollection};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum WriteStatus {
    NotSent,
    Unconfirmed,
    Complete,
}

/// One HID top-level collection.
#[derive(Clone, Debug, Default)]
pub struct HidColl {
    pub path: String,
    pub vid: u16,
    pub pid: u16,
    /// USB interface number, -1 when unknown.
    pub iface: i32,
    pub usage_page: u16,
    pub usage_id: u16,
    pub input_len: u16,
    pub output_len: u16,
    pub feature_len: u16,
    pub n_input_value_caps: u16,
    pub n_feature_value_caps: u16,
}

impl HidColl {
    pub fn page(&self) -> u16 {
        self.usage_page
    }
    pub fn usage(&self) -> u16 {
        self.usage_id
    }
    pub fn in_len(&self) -> u16 {
        self.input_len
    }
    pub fn out_len(&self) -> u16 {
        self.output_len
    }
    pub fn feat_len(&self) -> u16 {
        self.feature_len
    }
    /// `/dev/hidrawN`
    pub fn node(&self) -> &str {
        self.path.split('#').next().unwrap_or(&self.path)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenFailure {
    /// The node is there but cannot be opened: no permission (see packaging/70-batteryhub.rules)
    /// or another program has it.
    Held,
    /// The device is gone.
    Gone,
}

// ---- sysfs ---------------------------------------------------------------------------------------

/// What sysfs says about one hidraw node.
#[derive(Clone, Debug, Default)]
pub(crate) struct NodeInfo {
    pub node: String,
    pub bus: u16,
    pub vid: u16,
    pub pid: u16,
    pub iface: i32,
    pub hid_name: String,
    pub product: String,
    pub bcd_device: Option<u16>,
    /// sysfs path of the physical device (USB device, or the HID device for Bluetooth): the
    /// "container" receivers are told apart by.
    pub container: String,
    pub ble: bool,
    pub descriptor: hidparse::Descriptor,
}

/// `/sys` and `/dev`; tests point them at an emulated device (BH_SYSFS_ROOT, BH_DEV_ROOT).
fn sys_root() -> PathBuf {
    std::env::var_os("BH_SYSFS_ROOT").map_or_else(|| PathBuf::from("/sys"), PathBuf::from)
}
fn dev_root() -> String {
    std::env::var("BH_DEV_ROOT").unwrap_or_else(|_| "/dev".into())
}

fn read_trim(p: &Path) -> Option<String> {
    std::fs::read_to_string(p).ok().map(|s| s.trim().to_string())
}

fn uevent(dir: &Path) -> Vec<(String, String)> {
    std::fs::read_to_string(dir.join("uevent"))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.split_once('=').map(|(k, v)| (k.to_string(), v.to_string())))
        .collect()
}

fn node_info(name: &str) -> Option<NodeInfo> {
    let class = sys_root().join("class/hidraw").join(name);
    let hid_dir = std::fs::canonicalize(class.join("device")).ok()?;
    let ue = uevent(&hid_dir);
    let get = |k: &str| ue.iter().find(|(key, _)| key == k).map(|(_, v)| v.clone());
    // HID_ID=0003:0000046D:0000C547
    let id = get("HID_ID")?;
    let mut it = id.split(':');
    let bus = u16::from_str_radix(it.next()?, 16).ok()?;
    let vid = u32::from_str_radix(it.next()?, 16).ok()? as u16;
    let pid = u32::from_str_radix(it.next()?, 16).ok()? as u16;
    let descriptor = hidparse::parse(&std::fs::read(hid_dir.join("report_descriptor")).ok()?);
    let mut info = NodeInfo {
        node: format!("{}/{name}", dev_root()),
        bus,
        vid,
        pid,
        iface: -1,
        hid_name: get("HID_NAME").unwrap_or_default(),
        container: hid_dir.display().to_string(),
        ble: hid_dir.components().any(|c| c.as_os_str() == "uhid"),
        descriptor,
        ..Default::default()
    };
    // USB: hid device -> usb interface (bInterfaceNumber) -> usb device (idVendor, product, bcdDevice)
    if bus == 0x03 {
        if let Some(intf) = hid_dir.parent() {
            if let Some(n) = read_trim(&intf.join("bInterfaceNumber")).and_then(|v| i32::from_str_radix(&v, 16).ok()) {
                info.iface = n;
            }
            if let Some(dev) = intf.parent().filter(|d| d.join("idVendor").exists()) {
                info.product = read_trim(&dev.join("product")).unwrap_or_default();
                info.bcd_device = read_trim(&dev.join("bcdDevice")).and_then(|v| u16::from_str_radix(&v, 16).ok());
                info.container = dev.display().to_string();
            }
        }
    }
    if info.product.is_empty() {
        info.product = info.hid_name.clone();
    }
    Some(info)
}

fn hidraw_names() -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(sys_root().join("class/hidraw"))
        .map(|d| d.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect())
        .unwrap_or_default();
    v.sort_by_key(|n| n.trim_start_matches("hidraw").parse::<u32>().unwrap_or(u32::MAX));
    v
}

pub(crate) fn nodes() -> Vec<NodeInfo> {
    hidraw_names().iter().filter_map(|n| node_info(n)).collect()
}

pub(crate) fn node_by_path(path: &str) -> Option<NodeInfo> {
    let node = path.split('#').next()?;
    node_info(node.rsplit('/').next()?)
}

/// The Windows-like path of collection `index` (of `count`) on `n`.
fn coll_path(n: &NodeInfo, index: usize, count: usize) -> String {
    let col = if count > 1 { format!("&col{:02}", index + 1) } else { String::new() };
    let hw = match n.bus {
        0x05 => {
            let service = if n.ble { "00001812" } else { "00001124" };
            format!("{{{service}-0000-1000-8000-00805f9b34fb}}_vid&0002{:04x}_pid&{:04x}{col}", n.vid, n.pid)
        }
        _ => {
            let mi = if n.iface >= 0 { format!("&mi_{:02x}", n.iface) } else { String::new() };
            format!("vid_{:04x}&pid_{:04x}{mi}{col}", n.vid, n.pid)
        }
    };
    let instance = n.container.rsplit('/').next().unwrap_or("").replace('&', "_");
    format!("{}#{hw}#{instance}&{:04}#{{4d1e55b2-f16f-11cf-88cb-001111000030}}", n.node, index)
}

fn colls_of_node(n: &NodeInfo) -> Vec<HidColl> {
    let count = n.descriptor.collections.len();
    n.descriptor
        .collections
        .iter()
        .enumerate()
        .map(|(i, c)| HidColl {
            path: coll_path(n, i, count),
            vid: n.vid,
            pid: n.pid,
            iface: n.iface,
            usage_page: c.usage_page,
            usage_id: c.usage,
            input_len: c.len(INPUT),
            output_len: c.len(OUTPUT),
            feature_len: c.len(FEATURE),
            n_input_value_caps: c.value_caps[INPUT],
            n_feature_value_caps: c.value_caps[FEATURE],
        })
        .collect()
}

/// Paths of all present HID collections (sorted): to notice devices coming and going.
pub fn interface_paths() -> Vec<String> {
    let mut out: Vec<String> = enum_hid().into_iter().map(|c| c.path).collect();
    out.sort();
    out
}

pub fn enum_hid() -> Vec<HidColl> {
    nodes().iter().flat_map(colls_of_node).collect()
}

/// The collection `path` names, and whether its node numbers its reports.
fn collection_of(path: &str) -> Option<(TopCollection, bool, Option<u16>)> {
    let n = node_by_path(path)?;
    let count = n.descriptor.collections.len();
    let i = (0..count).find(|&i| coll_path(&n, i, count) == path)?;
    Some((n.descriptor.collections[i].clone(), n.descriptor.numbered, n.bcd_device))
}

// ---- ioctls ----------------------------------------------------------------------------------------

const fn ioc(dir: u64, nr: u64, size: u64) -> u64 {
    (dir << 30) | (size << 16) | ((b'H' as u64) << 8) | nr
}
const RW: u64 = 3;
fn hidiocsfeature(len: usize) -> u64 {
    ioc(RW, 0x06, len as u64)
}
fn hidiocgfeature(len: usize) -> u64 {
    ioc(RW, 0x07, len as u64)
}
fn hidiocginput(len: usize) -> u64 {
    ioc(RW, 0x0A, len as u64)
}
fn hidiocsoutput(len: usize) -> u64 {
    ioc(RW, 0x0B, len as u64)
}

fn ioctl_buf(fd: i32, req: u64, buf: &mut [u8]) -> Option<usize> {
    let r = unsafe { libc::ioctl(fd, req as _, buf.as_mut_ptr()) };
    if r < 0 {
        let e = std::io::Error::last_os_error();
        crate::util::debug_log(|| format!("hidraw ioctl {req:#x} (report {:02X}, {} bytes) failed: {e}", buf.first().copied().unwrap_or(0), buf.len()));
        return None;
    }
    Some(r as usize)
}

fn open_node(path: &str, flags: i32) -> Result<OwnedFd, i32> {
    let node = path.split('#').next().unwrap_or(path);
    let c = CString::new(node).map_err(|_| libc::ENOENT)?;
    let fd = unsafe { libc::open(c.as_ptr(), flags | libc::O_CLOEXEC | libc::O_NONBLOCK) };
    if fd < 0 { Err(std::io::Error::last_os_error().raw_os_error().unwrap_or(libc::EIO)) } else { Ok(unsafe { OwnedFd::from_raw_fd(fd) }) }
}

static PERMISSION_HINT: std::sync::Once = std::sync::Once::new();

fn permission_hint(path: &str) {
    PERMISSION_HINT.call_once(|| {
        eprintln!(
            "batteryhub: no permission to open {} - install the udev rules (packaging/70-batteryhub.rules) and replug the device or reboot",
            path.split('#').next().unwrap_or(path)
        );
    });
}

// ---- HidDev ------------------------------------------------------------------------------------------

/// An open HID collection. Closed on drop.
pub struct HidDev {
    fd: OwnedFd,
    /// Input and output allowed (the Windows edition's overlapped handle).
    overlapped: bool,
    c: HidColl,
    coll: TopCollection,
    numbered: bool,
    bcd_device: Option<u16>,
}

fn read_matching_report<T>(timeout_ms: u64, mut read: impl FnMut(u32) -> Option<Vec<u8>>, parse: impl Fn(&[u8]) -> Option<T>) -> Option<T> {
    let end = crate::util::Deadline::in_ms(timeout_ms);
    while !end.passed() {
        let frame = read(end.left_ms())?;
        if let Some(value) = parse(&frame) {
            return Some(value);
        }
    }
    None
}

impl HidDev {
    fn open_with(c: &HidColl, flags: i32, overlapped: bool) -> Result<Self, OpenFailure> {
        crate::util::debug_log(|| format!("open {:04X}:{:04X} {:04X}:{:04X} {}", c.vid, c.pid, c.usage_page, c.usage_id, c.path));
        let fd = open_node(&c.path, flags).map_err(|e| {
            crate::util::debug_log(|| format!("  open failed: {}", std::io::Error::from_raw_os_error(e)));
            e
        }).map_err(|e| match e {
            libc::EACCES | libc::EPERM | libc::EBUSY => {
                permission_hint(&c.path);
                OpenFailure::Held
            }
            _ => OpenFailure::Gone,
        })?;
        let (coll, numbered, bcd_device) = collection_of(&c.path).ok_or(OpenFailure::Gone)?;
        Ok(Self { fd, overlapped, c: c.clone(), coll, numbered, bcd_device })
    }

    /// Read/write.
    pub fn open(c: &HidColl) -> Option<Self> {
        Self::open_checked(c).ok()
    }

    pub fn open_checked(c: &HidColl) -> Result<Self, OpenFailure> {
        Self::open_with(c, libc::O_RDWR, true)
    }

    /// The collection's descriptor has report `id` in both directions.
    pub fn supports_io_report(&self, id: u8) -> bool {
        (self.c.in_len() == 0 || self.coll.has_report(INPUT, id)) && (self.c.out_len() == 0 || self.coll.has_report(OUTPUT, id))
    }

    /// The USB revision (bcdDevice) is `revision` and the collection has feature report `id`.
    pub(crate) fn supports_feature_report(&self, revision: u16, id: u8) -> bool {
        self.bcd_device == Some(revision) && self.coll.has_report(FEATURE, id)
    }

    /// Read only: for push-only collections.
    pub fn open_read_only(c: &HidColl) -> Option<Self> {
        Self::open_with(c, libc::O_RDONLY, true).ok()
    }

    /// For feature reports only (no input / output reports), as on Windows.
    pub fn open_feature_only(c: &HidColl) -> Option<Self> {
        Self::open_with(c, libc::O_RDWR, false).or_else(|_| Self::open_with(c, libc::O_RDONLY, false)).ok()
    }

    pub fn coll(&self) -> &HidColl {
        &self.c
    }

    /// Length of report `id` of `kind` as Windows pads it (the largest of that kind when the
    /// descriptor does not list the ID).
    fn report_len(&self, kind: usize, id: u8) -> usize {
        let max = match kind {
            INPUT => self.c.in_len(),
            OUTPUT => self.c.out_len(),
            _ => self.c.feat_len(),
        } as usize;
        let rid = if self.numbered { id } else { 0 };
        self.coll.reports[kind].iter().find(|&&(r, _)| r == rid).map_or(max, |&(_, bits)| bits.div_ceil(8) as usize + 1)
    }

    fn padded(&self, kind: usize, data: &[u8]) -> Vec<u8> {
        let len = self.report_len(kind, data[0]).max(1);
        let mut buf = vec![0u8; len];
        let n = data.len().min(len);
        buf[..n].copy_from_slice(&data[..n]);
        buf
    }

    pub fn write(&self, data: &[u8]) -> bool {
        self.write_timeout(data, 500)
    }

    pub fn write_timeout(&self, data: &[u8], timeout_ms: u32) -> bool {
        self.write_status(data, timeout_ms) == WriteStatus::Complete
    }

    pub(crate) fn write_status(&self, data: &[u8], timeout_ms: u32) -> WriteStatus {
        if !self.overlapped || self.c.out_len() == 0 || data.is_empty() {
            return WriteStatus::NotSent;
        }
        let buf = self.padded(OUTPUT, data);
        let end = crate::util::Deadline::in_ms(timeout_ms as u64);
        loop {
            let r = unsafe { libc::write(self.fd.as_raw_fd(), buf.as_ptr().cast(), buf.len()) };
            if r >= 0 {
                return WriteStatus::Complete;
            }
            let e = std::io::Error::last_os_error().raw_os_error();
            if e != Some(libc::EAGAIN) || end.passed() {
                crate::util::debug_log(|| format!("  write of report {:02X} ({} bytes) failed: {}", buf[0], buf.len(), std::io::Error::from_raw_os_error(e.unwrap_or(0))));
                return if e == Some(libc::ETIMEDOUT) { WriteStatus::Unconfirmed } else { WriteStatus::NotSent };
            }
            crate::util::sleep_ms(2);
        }
    }

    fn strip(tmp: &[u8]) -> Option<Vec<u8>> {
        if tmp.is_empty() {
            return None;
        }
        let off = if tmp[0] == 0 { 1 } else { 0 };
        Some(tmp[off..].to_vec())
    }

    /// One input report of this collection. None on timeout / error.
    pub fn read(&self, timeout_ms: u32) -> Option<Vec<u8>> {
        Self::strip(&self.read_raw(timeout_ms)?)
    }

    /// Waits up to `ms` for the node to have data.
    fn wait_readable(&self, ms: u32) -> bool {
        let mut p = libc::pollfd { fd: self.fd.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        unsafe { libc::poll(&mut p, 1, ms as i32) > 0 && p.revents & libc::POLLIN != 0 }
    }

    fn read_one(&self) -> Option<Vec<u8>> {
        let mut buf = vec![0u8; 4096];
        let n = unsafe { libc::read(self.fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
        if n <= 0 {
            return None;
        }
        buf.truncate(n as usize);
        Some(buf)
    }

    /// Like `read`, but keeps a leading zero byte: [report ID or 0, data...], padded to in_len.
    pub fn read_raw(&self, timeout_ms: u32) -> Option<Vec<u8>> {
        let len = self.c.in_len() as usize;
        if !self.overlapped || len == 0 {
            return None;
        }
        let end = crate::util::Deadline::in_ms(timeout_ms as u64);
        loop {
            if !self.wait_readable(end.left_ms()) {
                return None;
            }
            let Some(got) = self.read_one() else {
                if end.passed() {
                    return None;
                }
                continue;
            };
            let mut frame = if self.numbered {
                // Reports of the interface's other collections are not this handle's on Windows.
                if !self.coll.has_report(INPUT, got[0]) {
                    if end.passed() {
                        return None;
                    }
                    continue;
                }
                got
            } else {
                let mut f = Vec::with_capacity(got.len() + 1);
                f.push(0);
                f.extend_from_slice(&got);
                f
            };
            if frame.len() < len {
                frame.resize(len, 0);
            }
            return Some(frame);
        }
    }

    /// No IOCTLs of Windows drivers here.
    pub fn control(&self, _code: u32) -> bool {
        false
    }

    /// Sends `data` as an output report over the control pipe (HIDIOCSOUTPUT; a plain write on
    /// kernels before 5.11) and returns the first input report after it.
    pub fn set_output_and_read(&self, data: &[u8], timeout_ms: u32) -> Option<Vec<u8>> {
        if !self.overlapped || self.c.in_len() == 0 || self.c.out_len() == 0 || data.is_empty() {
            return None;
        }
        let mut out = self.padded(OUTPUT, data);
        let sent = ioctl_buf(self.fd.as_raw_fd(), hidiocsoutput(out.len()), &mut out).is_some()
            || unsafe { libc::write(self.fd.as_raw_fd(), out.as_ptr().cast(), out.len()) } >= 0;
        if !sent {
            return None;
        }
        self.read(timeout_ms)
    }

    pub fn ask<T>(&self, data: &[u8], timeout_ms: u64, parse: impl Fn(&[u8]) -> Option<T>) -> Option<T> {
        self.flush();
        if !self.write(data) {
            return None;
        }
        self.listen(timeout_ms, parse)
    }

    pub(crate) fn listen<T>(&self, timeout_ms: u64, parse: impl Fn(&[u8]) -> Option<T>) -> Option<T> {
        read_matching_report(timeout_ms, |ms| self.read(ms), parse)
    }

    /// Discards queued input reports.
    pub fn flush(&self) {
        while self.wait_readable(0) && self.read_one().is_some() {}
    }

    pub fn set_feature(&self, data: &[u8]) -> bool {
        if self.c.feat_len() == 0 || data.is_empty() {
            return false;
        }
        let mut buf = self.padded(FEATURE, data);
        ioctl_buf(self.fd.as_raw_fd(), hidiocsfeature(buf.len()), &mut buf).is_some()
    }

    /// Sends exactly `data.len()` bytes.
    pub fn set_feature_exact(&self, data: &[u8]) -> bool {
        if data.is_empty() {
            return false;
        }
        let mut buf = data.to_vec();
        ioctl_buf(self.fd.as_raw_fd(), hidiocsfeature(buf.len()), &mut buf).is_some()
    }

    /// Exactly `len` bytes of one feature report, out[0] = report ID.
    pub fn get_feature_exact(&self, report_id: u8, len: usize) -> Option<Vec<u8>> {
        if len == 0 {
            return None;
        }
        let mut out = vec![0u8; len];
        out[0] = report_id;
        ioctl_buf(self.fd.as_raw_fd(), hidiocgfeature(len), &mut out)?;
        Some(out)
    }

    /// out[0] = report ID, padded to feat_len.
    pub fn get_feature(&self, report_id: u8) -> Option<Vec<u8>> {
        let len = self.c.feat_len() as usize;
        if len == 0 {
            return None;
        }
        let mut out = vec![0u8; len];
        out[0] = report_id;
        ioctl_buf(self.fd.as_raw_fd(), hidiocgfeature(len), &mut out)?;
        Some(out)
    }

    /// Current input report via the control pipe (kernel 5.11+); out[0] = report ID.
    pub fn get_input_report(&self, report_id: u8) -> Option<Vec<u8>> {
        let len = self.c.in_len() as usize;
        if len == 0 {
            return None;
        }
        let mut out = vec![0u8; len];
        out[0] = report_id;
        ioctl_buf(self.fd.as_raw_fd(), hidiocginput(len), &mut out)?;
        Some(out)
    }
}

pub fn product_string(c: &HidColl) -> String {
    node_by_path(&c.path).map(|n| n.product.trim_end().to_string()).unwrap_or_default()
}

/// sysfs path of the physical device behind a collection (the Windows edition's container ID).
pub fn container_of(path: &str) -> Option<String> {
    node_by_path(path).map(|n| n.container)
}

/// Device type from the top-level collections a device exposes (mouse > gamepad > keyboard).
pub fn kind_from_collections(all: &[HidColl], vid: u16, pid: u16) -> DeviceKind {
    let (mut mouse, mut pad, mut kbd) = (false, false, false);
    for c in all.iter().filter(|c| c.vid == vid && c.pid == pid && c.page() == 0x01) {
        mouse |= c.usage() == 0x02;
        pad |= c.usage() == 0x04 || c.usage() == 0x05;
        kbd |= c.usage() == 0x06;
    }
    if mouse {
        DeviceKind::Mouse
    } else if pad {
        DeviceKind::Gamepad
    } else if kbd {
        DeviceKind::Keyboard
    } else {
        DeviceKind::Other
    }
}

#[cfg(test)]
mod tests {
    use super::read_matching_report;

    #[test]
    fn skips_unrelated_frames_but_stops_on_read_failure() {
        let mut frames = [Some(vec![0]), Some(vec![7]), None, Some(vec![8])].into_iter();
        let mut read = |_| frames.next().unwrap();
        let parse = |frame: &[u8]| frame.first().copied().filter(|&v| v > 0);
        assert_eq!(read_matching_report(60_000, &mut read, parse), Some(7));
        assert_eq!(read_matching_report(60_000, &mut read, parse), None);
        assert_eq!(frames.next(), Some(Some(vec![8])));
    }

    #[test]
    fn ioctl_numbers_match_linux_hidraw_h() {
        // HIDIOCGFEATURE(64) from <linux/hidraw.h>
        assert_eq!(super::hidiocgfeature(64), 0xC040_4807);
        assert_eq!(super::hidiocsfeature(64), 0xC040_4806);
    }
}
