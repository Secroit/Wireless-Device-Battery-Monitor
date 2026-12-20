//! Linux: Bluetooth LE (WinRT). Through BlueZ / UPower on Linux.
use crate::device::PollContext;

pub const DONGLE: (u16, u16) = (0x3537, 0x1015);
pub fn poll(_ctx: &mut PollContext) {}
