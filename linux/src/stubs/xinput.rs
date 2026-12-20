//! Linux: XInput controllers. On Linux xpad / xpadneo / xone / hid-playstation publish controller batteries as power_supply devices, which upower.rs reads.
use crate::device::PollContext;


pub fn poll(_ctx: &mut PollContext) {}
