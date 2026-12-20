//! Linux: Xbox wireless headset over the Windows GIP driver. The xone driver on Linux exposes it as a power_supply device, which upower.rs reads.
use crate::device::PollContext;


pub fn poll(_ctx: &mut PollContext) {}
