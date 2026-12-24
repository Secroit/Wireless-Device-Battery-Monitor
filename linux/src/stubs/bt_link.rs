//! Linux version of the Windows edition's Bluetooth plumbing (bt_link.rs). The reading cache
//! (`cached`, `Reading`, `status`) is the same code, since HID drivers use it too (evision.rs).
//! RFCOMM sessions and Bluetooth LE GATT reads are not ported yet: `Socket::connect` and
//! `le_battery` give None, so the classic-Bluetooth earbud drivers stay quiet and BlueZ' own
//! battery reading (through UPower) is shown for those devices instead.
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::device::{Buds, DeviceKind, DeviceStatus, PollContext};
use crate::util::Deadline;

/// The standard Serial Port Profile service.
pub(super) const SPP: u128 = 0x00001101_0000_1000_8000_00805F9B34FB;
/// Google Fast Pair's Message Stream.
pub(super) const FAST_PAIR_STREAM: u128 = 0xDF21FE2C_2515_4FDB_8886_F12C4D67927C;

const FIRST_WAIT: Duration = Duration::from_secs(4);

/// An RFCOMM connection (not available on Linux yet).
pub(super) struct Socket(());

/// The error code an unported RFCOMM connection reports (WSAEAFNOSUPPORT, "address family not supported").
const NOT_PORTED: i32 = 10047;

impl Socket {
    pub(super) fn connect(_addr: u64, _service: u128) -> Option<Self> {
        None
    }
    pub(super) fn try_connect(_addr: u64, _service: u128) -> Result<Self, i32> {
        Err(NOT_PORTED)
    }
    pub(super) fn send_result(&self, _data: &[u8]) -> Result<(), i32> {
        Err(NOT_PORTED)
    }
    pub(super) fn recv_result(&self, _ms: u32) -> Result<Vec<u8>, i32> {
        Err(NOT_PORTED)
    }
    /// Data is waiting to be read.
    pub(super) fn waiting(&self) -> bool {
        false
    }
    pub(super) fn send(&self, _data: &[u8]) -> bool {
        false
    }
    pub(super) fn recv(&self, _ms: u32) -> Option<Vec<u8>> {
        None
    }
    pub(super) fn read_until<T>(&self, ms: u64, mut parse: impl FnMut(&[u8]) -> Option<T>) -> Option<T> {
        let end = Deadline::in_ms(ms);
        let mut got = Vec::new();
        while !end.passed() && got.len() < 8192 {
            got.extend(self.recv(end.left_ms())?);
            if let Some(v) = parse(&got) {
                return Some(v);
            }
        }
        None
    }
}

/// A classic Bluetooth device Windows reports as connected.
#[derive(Clone, Debug, Default)]
pub(super) struct Device {
    pub addr: u64,
    pub name: String,
    pub container: String,
    /// Class of Device (major class in bits 8..13), 0 when unknown.
    pub class: u32,
    /// The services Windows made a node for.
    pub services: Vec<u128>,
    /// One of those nodes carries Sony's vendor id.
    pub sony: bool,
}

impl Device {
    pub(super) fn has(&self, service: u128) -> bool {
        self.services.contains(&service)
    }
    /// Audio class, or no class to go by.
    pub(super) fn audio(&self) -> bool {
        self.class == 0 || (self.class >> 8) & 0x1F == 0x04
    }
}

// ---- readings -----------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
pub(super) struct Reading {
    pub percent: i32,
    pub charging: bool,
    pub buds: Option<Buds>,
    pub(super) measured_at: Option<u64>,
}

impl Reading {
    pub(super) fn level(percent: i32, charging: bool) -> Self {
        Self { percent, charging, buds: None, measured_at: None }
    }
    /// Earbuds show their weaker bud; None when neither bud reports.
    pub(super) fn earbuds(buds: Buds) -> Option<Self> {
        let (percent, charging) = buds.weaker()?;
        Some(Self { percent, charging, buds: Some(buds), measured_at: None })
    }
}

#[derive(Default)]
struct Slot {
    tried: Option<Instant>,
    /// Failed reads in a row.
    failures: u32,
    /// The full read (see READS) that last asked for the device.
    seen: Option<u32>,
    running: bool,
    last: Option<(Instant, Reading)>,
    accessed: Option<Instant>,
}

const MAX_SLOTS: usize = 128;
const SLOT_IDLE: Duration = Duration::from_secs(15 * 60);

fn reserve_slot(slots: &mut HashMap<String, Slot>, id: &str, now: Instant) -> bool {
    slots.retain(|key, slot| key == id || slot.running || slot.accessed.is_some_and(|at| now.saturating_duration_since(at) < SLOT_IDLE));
    if slots.len() >= MAX_SLOTS && !slots.contains_key(id) {
        let oldest = slots.iter().filter(|(_, slot)| !slot.running).min_by_key(|(_, slot)| slot.accessed).map(|(key, _)| key.clone());
        let Some(oldest) = oldest else { return false };
        slots.remove(&oldest);
    }
    slots.entry(id.to_string()).or_default().accessed = Some(now);
    true
}

fn slots() -> &'static Mutex<HashMap<String, Slot>> {
    static M: OnceLock<Mutex<HashMap<String, Slot>>> = OnceLock::new();
    M.get_or_init(Default::default)
}

/// Models read this rarely, or more rarely, open a session on the audio link: the original C++
/// BatteryHub 1.1.3 limits those to one in five minutes after a report of videos pausing while it read
/// headphones (cause not confirmed), and backs off from a device that does not answer.
pub(super) const SESSION_EVERY: u64 = 300;
/// Full reads so far, counted by poll(). A device that missed one was away: it is read again at
/// once. Counted in reads, not seconds, so it holds at every refresh interval.
static READS: AtomicU32 = AtomicU32::new(0);

/// Seconds until the next read of a model read every `every` seconds.
fn wait_secs(every: u64, failures: u32) -> u64 {
    match failures {
        0 => every,
        n if every >= SESSION_EVERY => (every << (n - 1).min(3)).min(1800),
        _ => every.min(60),
    }
}

/// The latest answer of the device `id`, at most `keep` seconds old. Starts `read` on a thread of
/// its own when `every` seconds have passed (see wait_secs for failed reads). With
/// `wait_first` the device's first read is waited for a few seconds.
pub(super) fn cached(id: &str, every: u64, keep: u64, wait_first: bool, read: impl FnOnce() -> Option<Reading> + Send + 'static) -> Option<Reading> {
    let mut first = None;
    {
        let mut m = slots().lock().ok()?;
        if !reserve_slot(&mut m, id, Instant::now()) {
            return None;
        }
        let slot = m.get_mut(id)?;
        let reads = READS.load(Ordering::Relaxed);
        if slot.seen.is_some_and(|n| reads.wrapping_sub(n) > 1) {
            (slot.tried, slot.failures) = (None, 0);
        }
        slot.seen = Some(reads);
        let wait = wait_secs(every, slot.failures);
        if !slot.running && slot.tried.is_none_or(|t| t.elapsed().as_secs() >= wait) {
            let (done, rx) = mpsc::channel();
            first = (wait_first && slot.tried.is_none()).then_some(rx);
            slot.running = true;
            slot.tried = Some(Instant::now());
            let id = id.to_string();
            std::thread::spawn(move || {
                let got = read();
                if let Ok(mut m) = slots().lock() {
                    let Some(slot) = m.get_mut(&id) else { return };
                    slot.running = false;
                    slot.failures = if got.is_some() { 0 } else { slot.failures + 1 };
                    if let Some(mut r) = got {
                        // Charging without a level: the last known one stays next to the bolt.
                        if r.percent < 0 {
                            if let Some((_, previous)) = slot.last {
                                r.percent = previous.percent;
                                r.measured_at = previous.measured_at;
                            }
                        } else {
                            r.measured_at = Some(crate::history::now_secs());
                        }
                        slot.last = Some((Instant::now(), r));
                    }
                }
                let _ = done.send(());
            });
        }
    }
    if let Some(rx) = first {
        let _ = rx.recv_timeout(FIRST_WAIT);
    }
    let m = slots().lock().ok()?;
    m.get(id)?.last.filter(|(at, _)| at.elapsed().as_secs() < keep).map(|l| l.1)
}

/// The row of the device with the container `container`.
pub(super) fn status(container: &str, name: String, kind: DeviceKind, r: Reading) -> DeviceStatus {
    let detail = r.buds.map_or_else(String::new, |b| {
        let case = b.case.map(|(p, c)| format!("case {p}%{}", if c { " ⚡" } else { "" })).unwrap_or_default();
        format!("{}  {case}", b.text())
    });
    DeviceStatus {
        key: format!("bt:{container}"),
        name,
        kind: if r.buds.is_some() { DeviceKind::Earbuds } else { kind },
        via: "Bluetooth".into(),
        percent: r.percent,
        measured_at: r.measured_at,
        charging: r.charging,
        buds: r.buds,
        detail,
        grace_sec: 300,
        ..Default::default()
    }
}

/// Classic Bluetooth devices that are connected now (needs RFCOMM, not ported yet).
pub(super) fn connected() -> Vec<Device> {
    Vec::new()
}

/// Bluetooth LE address kinds (WinRT's BluetoothAddressType).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AddressType {
    Public,
    Random,
}

/// Bluetooth LE battery read: not ported yet.
pub(super) fn le_battery(_addr: u64, _kind: AddressType, _settle: bool) -> Option<i32> {
    None
}

pub(super) struct Model {
    pub matches: fn(&Device) -> bool,
    pub read: fn(&Device) -> Option<Reading>,
    /// Without separate buds in the reading.
    pub kind: DeviceKind,
    pub every: u64,
    pub keep: u64,
}

pub fn poll(_ctx: &mut PollContext) {
    READS.fetch_add(1, Ordering::Relaxed);
}
