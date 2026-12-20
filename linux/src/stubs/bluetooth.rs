//! Linux: the Windows edition reads the battery Windows' Bluetooth stack reports per paired
//! device (SetupAPI). On Linux that is BlueZ' org.bluez.Battery1, read through UPower (upower.rs).
use crate::device::PollContext;

pub fn any_connected() -> bool {
    false
}
pub fn forget_paired() {}
pub fn poll(_ctx: &mut PollContext) {}
