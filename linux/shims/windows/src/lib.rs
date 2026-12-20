//! Linux stand-in for the handful of Win32 items that otherwise portable HID drivers use
//! (aula.rs, mchose_modern.rs: idle time; kraken_v3pro.rs: is Razer Synapse running).
//! Every call here reports "not available", which those drivers already handle.
#![allow(non_snake_case, non_camel_case_types, clippy::missing_safety_doc)]

pub mod Win32 {
    pub mod Foundation {
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        pub struct HANDLE(pub isize);
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        pub struct BOOL(pub i32);
        impl BOOL {
            pub fn as_bool(self) -> bool {
                self.0 != 0
            }
        }
        pub unsafe fn CloseHandle(_h: HANDLE) -> Result<(), ()> {
            Ok(())
        }
    }
    pub mod System {
        pub mod SystemInformation {
            /// Milliseconds since boot (CLOCK_MONOTONIC), like GetTickCount.
            pub unsafe fn GetTickCount() -> u32 {
                let t = std::fs::read_to_string("/proc/uptime").ok().and_then(|s| s.split_whitespace().next().and_then(|v| v.parse::<f64>().ok()));
                t.map_or(0, |s| (s * 1000.0) as u64 as u32)
            }
        }
        pub mod Diagnostics {
            pub mod ToolHelp {
                use crate::Win32::Foundation::HANDLE;
                pub const TH32CS_SNAPPROCESS: u32 = 2;
                #[derive(Clone, Debug)]
                pub struct PROCESSENTRY32W {
                    pub dwSize: u32,
                    pub szExeFile: [u16; 260],
                }
                impl Default for PROCESSENTRY32W {
                    fn default() -> Self {
                        Self { dwSize: 0, szExeFile: [0; 260] }
                    }
                }
                /// An empty snapshot: there is no Razer Synapse on Linux.
                pub unsafe fn CreateToolhelp32Snapshot(_flags: u32, _pid: u32) -> Result<HANDLE, ()> {
                    Ok(HANDLE(0))
                }
                pub unsafe fn Process32FirstW(_s: HANDLE, _e: *mut PROCESSENTRY32W) -> Result<(), ()> {
                    Err(())
                }
                pub unsafe fn Process32NextW(_s: HANDLE, _e: *mut PROCESSENTRY32W) -> Result<(), ()> {
                    Err(())
                }
            }
        }
    }
    pub mod UI {
        pub mod Input {
            pub mod KeyboardAndMouse {
                use crate::Win32::Foundation::BOOL;
                #[derive(Clone, Copy, Debug, Default)]
                pub struct LASTINPUTINFO {
                    pub cbSize: u32,
                    pub dwTime: u32,
                }
                /// Not available on Wayland without a compositor protocol: the drivers then treat
                /// the user as present, which only means a sleeping keyboard is asked as usual.
                pub unsafe fn GetLastInputInfo(_info: *mut LASTINPUTINFO) -> BOOL {
                    BOOL(0)
                }
            }
        }
    }
}
