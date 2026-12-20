//! Linux: HID battery usages through HidP (Windows). The kernel exposes them as power_supply devices on Linux; see upower.rs.
use crate::device::PollContext;


pub fn poll(_ctx: &mut PollContext) {}
