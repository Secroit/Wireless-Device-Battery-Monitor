//! Linux: Bluetooth LE battery read (WinRT GATT). Not available yet; BlueZ' battery shows through UPower.
use crate::device::PollContext;

/// The Xbox wireless adapter the controller uses in BLE mode (kept for xinput.rs).
pub const DONGLE: (u16, u16) = (0x045E, 0x0B12);
pub fn poll(_ctx: &mut PollContext) {}
