//! Linux: Battery Strength usages read through HidP (Windows). The Linux kernel reads those itself (hid-input) and publishes them as power_supply devices, which UPower and upower.rs pick up.
use crate::device::PollContext;


pub fn poll(_ctx: &mut PollContext) {}
