//! Linux: AirPods / Beats are read by the Windows edition from Bluetooth LE broadcasts (WinRT). On Linux BlueZ reports their battery to UPower when the kernel/BlueZ supports it; see upower.rs.
use crate::device::PollContext;


pub fn poll(_ctx: &mut PollContext) {}
