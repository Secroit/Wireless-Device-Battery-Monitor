//! Linux: Reads a named pipe of a Windows companion app. Not on Linux.
use crate::device::PollContext;


pub fn poll(_ctx: &mut PollContext) {}
