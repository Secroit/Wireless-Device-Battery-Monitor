//! ATK N9 Pro (VID 373B: dongle 11CB, cable 11CA) and first-generation N9 Ultra (dongle 1204, cable
//! 1203) headsets. They are not read over HID but over the USB virtual COM port the dongle also
//! exposes (9600 baud, 8N1, no flow control), with 64-byte frames:
//!
//!   request  02 CC SS 00 ...            reply  LL CC SS D0 D1 ...   (data = bytes 3..63)
//!   00 04    link status: D1 == 1 when the headset is connected to the dongle
//!   00 03    battery:     D1 bits 0..6 = level %, bit 7 = charging
//!
//! Facts as documented by myfinder-device-battery (github.com/wushuai0802/myfinder-device-battery,
//! engine/upstream-protocols.md, read off ATK's own configuration software "ATK HUB", model
//! "n9-pro") and as used by the original C++ BatteryHub (GPL-3.0, src/drivers/atk_serial.cpp);
//! implemented here from those facts, no code taken. Only these two reads are sent. The headset also
//! pushes unsolicited frames, which are skipped. While ATK's own app holds the port, the headset is
//! not read.
//!
//! Linux version: the same protocol over /dev/ttyACM* (termios) instead of COMn.
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use crate::device::{DeviceKind, DeviceStatus, PollContext};
use crate::util::{Deadline, hex4};

const VID: u16 = 0x373B;
const FRAME: usize = 64;

struct Model {
    pid: u16,
    name: &'static str,
    cable: bool,
}

const MODELS: [Model; 4] = [
    Model { pid: 0x11CB, name: "ATK N9 Pro", cable: false },
    Model { pid: 0x11CA, name: "ATK N9 Pro", cable: true },
    Model { pid: 0x1204, name: "ATK N9 Ultra", cable: false },
    Model { pid: 0x1203, name: "ATK N9 Ultra", cable: true },
];

pub const CMD_BATTERY: (u8, u8) = (0x00, 0x03);
pub const CMD_STATUS: (u8, u8) = (0x00, 0x04);

pub fn request((cmd, sub): (u8, u8)) -> [u8; FRAME] {
    let mut r = [0u8; FRAME];
    r[..3].copy_from_slice(&[0x02, cmd, sub]);
    r
}

/// The data bytes of the reply to `cmd` found in `buf` (whole 64-byte frames; others skipped).
pub fn find_reply(buf: &[u8], (cmd, sub): (u8, u8)) -> Option<&[u8]> {
    buf.as_chunks::<FRAME>().0.iter().find(|f| f[1] == cmd && f[2] == sub).map(|f| &f[3..])
}

/// (level %, charging) from battery data.
pub fn battery(data: &[u8]) -> Option<(i32, bool)> {
    let b = *data.get(1)?;
    let level = (b & 0x7F) as i32;
    (level <= 100).then_some((level, b & 0x80 != 0))
}

/// "USB Serial Device (COM7)" -> "COM7".
pub fn port_from_name(name: &str) -> Option<String> {
    let start = name.rfind("(COM")? + 1;
    let end = start + name[start..].find(')')?;
    let port = &name[start..end];
    port[3..].chars().all(|c| c.is_ascii_digit()).then(|| port.to_string())
}

/// COM ports of the given product, from the USB device nodes' friendly names.
fn ports(pid: u16) -> Vec<String> {
    com_ports(VID, pid)
}

/// Serial ports (/dev/ttyACM*, /dev/ttyUSB*) of the USB product (`vid`, `pid`), from sysfs.
pub(crate) fn com_ports(vid: u16, pid: u16) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(dir) = std::fs::read_dir("/sys/class/tty") else { return out };
    for e in dir.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if !(name.starts_with("ttyACM") || name.starts_with("ttyUSB")) {
            continue;
        }
        let Ok(dev) = std::fs::canonicalize(e.path().join("device")) else { continue };
        // tty -> usb interface -> usb device (ttyUSB has one more level in between)
        let usb = dev.ancestors().find(|p| p.join("idVendor").exists());
        let Some(usb) = usb else { continue };
        let read = |f: &str| std::fs::read_to_string(usb.join(f)).ok().and_then(|s| u16::from_str_radix(s.trim(), 16).ok());
        if read("idVendor") == Some(vid) && read("idProduct") == Some(pid) {
            out.push(format!("/dev/{name}"));
        }
    }
    out.sort();
    out
}

pub(crate) struct Serial(OwnedFd);

fn speed(baud: u32) -> libc::speed_t {
    match baud {
        1200 => libc::B1200,
        2400 => libc::B2400,
        4800 => libc::B4800,
        19200 => libc::B19200,
        38400 => libc::B38400,
        57600 => libc::B57600,
        115200 => libc::B115200,
        230400 => libc::B230400,
        460800 => libc::B460800,
        921600 => libc::B921600,
        _ => libc::B9600,
    }
}

impl Serial {
    /// Opens `port` exclusively at 9600 8N1, DTR and RTS on, no flow control, input purged.
    pub(crate) fn open(port: &str) -> Option<Self> {
        Self::open_at(port, 9600)
    }

    /// `open` at another baud rate.
    pub(crate) fn open_at(port: &str, baud: u32) -> Option<Self> {
        let c = std::ffi::CString::new(port).ok()?;
        let fd = unsafe { libc::open(c.as_ptr(), libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC) };
        if fd < 0 {
            return None;
        }
        let s = Serial(unsafe { OwnedFd::from_raw_fd(fd) });
        unsafe {
            // Exclusive, like the Windows edition's unshared open: fails while another app has it.
            if libc::ioctl(fd, libc::TIOCEXCL) < 0 || libc::flock(fd, libc::LOCK_EX | libc::LOCK_NB) < 0 {
                return None;
            }
            let mut t: libc::termios = std::mem::zeroed();
            if libc::tcgetattr(fd, &mut t) < 0 {
                return None;
            }
            libc::cfmakeraw(&mut t);
            t.c_cflag |= libc::CLOCAL | libc::CREAD;
            t.c_cflag &= !(libc::CRTSCTS | libc::CSTOPB | libc::PARENB);
            t.c_iflag &= !(libc::IXON | libc::IXOFF | libc::IXANY);
            // read() returns what came within 0.3 s (like ReadTotalTimeoutConstant: 300).
            t.c_cc[libc::VMIN] = 0;
            t.c_cc[libc::VTIME] = 3;
            libc::cfsetispeed(&mut t, speed(baud));
            libc::cfsetospeed(&mut t, speed(baud));
            if libc::tcsetattr(fd, libc::TCSANOW, &t) < 0 {
                return None;
            }
            let bits: libc::c_int = libc::TIOCM_DTR | libc::TIOCM_RTS;
            libc::ioctl(fd, libc::TIOCMBIS, &bits);
            libc::tcflush(fd, libc::TCIOFLUSH);
        }
        Some(s)
    }

    pub(crate) fn write_all(&self, data: &[u8]) -> bool {
        let n = unsafe { libc::write(self.0.as_raw_fd(), data.as_ptr().cast(), data.len()) };
        n >= 0 && n as usize == data.len()
    }

    /// Whatever arrived (waits up to 0.3 s).
    pub(crate) fn read_some(&self) -> Option<Vec<u8>> {
        let mut chunk = [0u8; 128];
        let n = unsafe { libc::read(self.0.as_raw_fd(), chunk.as_mut_ptr().cast(), chunk.len()) };
        (n >= 0).then(|| chunk[..n as usize].to_vec())
    }

    fn command(&self, cmd: (u8, u8)) -> Option<Vec<u8>> {
        if !self.write_all(&request(cmd)) {
            return None;
        }
        let mut buf = Vec::new();
        let end = Deadline::in_ms(800);
        while !end.passed() {
            buf.extend(self.read_some()?);
            if let Some(d) = find_reply(&buf, cmd) {
                return Some(d.to_vec());
            }
        }
        None
    }
}

pub fn poll(ctx: &mut PollContext) {
    let present = ctx.products(VID);
    for m in &MODELS {
        // The dongle's HID interfaces show it is plugged in; only then are serial ports looked up.
        if ctx.is_claimed(VID, m.pid) || !present.contains(&(VID, m.pid)) {
            continue;
        }
        for port in ports(m.pid) {
            let Some(s) = Serial::open(&port) else { continue };
            let Some(status) = s.command(CMD_STATUS) else { continue };
            let base = DeviceStatus {
                key: format!("atk-serial:{}", hex4(m.pid)),
                name: m.name.into(),
                kind: DeviceKind::Headset,
                via: if m.cable { "USB cable".into() } else { "2.4 GHz receiver".into() },
                hw: Some((VID, m.pid)),
                grace_sec: 60,
                ..Default::default()
            };
            let st = if status.get(1) != Some(&1) {
                DeviceStatus { connected: false, ..base }
            } else {
                match s.command(CMD_BATTERY).as_deref().and_then(battery) {
                    Some((level, charging)) => DeviceStatus { percent: level, charging, ..base },
                    None => DeviceStatus { percent: -1, ..base },
                }
            };
            ctx.add(st, VID, m.pid);
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(cmd: u8, sub: u8, d1: u8) -> Vec<u8> {
        let mut f = vec![0u8; FRAME];
        f[..5].copy_from_slice(&[0x03, cmd, sub, 0x00, d1]);
        f
    }

    #[test]
    fn request_frames() {
        let r = request(CMD_BATTERY);
        assert_eq!(&r[..3], &[0x02, 0x00, 0x03]);
        assert!(r[3..].iter().all(|&b| b == 0));
        assert_eq!(&request(CMD_STATUS)[..3], &[0x02, 0x00, 0x04]);
    }

    #[test]
    fn replies() {
        let mut buf = frame(0x01, 0x07, 0x55); // an unsolicited frame first
        buf.extend(frame(0x00, 0x03, 0x80 | 64));
        let d = find_reply(&buf, CMD_BATTERY).unwrap();
        assert_eq!(battery(d), Some((64, true)));
        assert_eq!(battery(find_reply(&frame(0x00, 0x03, 90), CMD_BATTERY).unwrap()), Some((90, false)));
        assert_eq!(find_reply(&frame(0x00, 0x04, 1), CMD_BATTERY), None);
        assert_eq!(find_reply(&frame(0x00, 0x03, 50)[..40], CMD_BATTERY), None); // incomplete frame
        assert_eq!(battery(&[0x00, 0x7F]), None); // 127 %
    }

    #[test]
    fn port_names() {
        assert_eq!(port_from_name("USB Serial Device (COM7)").as_deref(), Some("COM7"));
        assert_eq!(port_from_name("Silicon Labs CP210x (COM12)").as_deref(), Some("COM12"));
        assert_eq!(port_from_name("USB Serial Device"), None);
        assert_eq!(port_from_name("Thing (COMX)"), None);
    }
}
