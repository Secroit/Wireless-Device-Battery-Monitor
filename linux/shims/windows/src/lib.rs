//! Linux stand-in for the handful of Win32 items that otherwise portable HID drivers use
//! (aula.rs, mchose_modern.rs: idle time; kraken_v3pro.rs: is Razer Synapse running).
//! Every call here reports "not available", which those drivers already handle.
//!
//! Since 3.0 a few drivers also hold named mutexes (so the taskbar and the dashboard never talk to
//! one device at once) and read QueryPerformanceCounter. BatteryHub for Linux is one process, so
//! a named mutex here is a lock shared by its threads, with Windows' rules: the thread that holds
//! it may take it again, and it is free once every take is released.
#![allow(non_snake_case, non_camel_case_types, clippy::missing_safety_doc)]

pub mod core {
    pub use crate::w;
    use std::ops::Deref;

    /// A UTF-16 name, as the `w!` macro gives it.
    #[derive(Clone, Copy, Debug)]
    pub struct PCWSTR(pub &'static str);

    #[derive(Clone, Debug, Default)]
    pub struct HSTRING(pub String);
    impl From<String> for HSTRING {
        fn from(s: String) -> Self {
            Self(s)
        }
    }
    impl From<&str> for HSTRING {
        fn from(s: &str) -> Self {
            Self(s.to_string())
        }
    }

    /// What CreateMutexW takes as a name.
    pub trait Name {
        fn name(&self) -> String;
    }
    impl Name for PCWSTR {
        fn name(&self) -> String {
            self.0.to_string()
        }
    }
    impl Name for &HSTRING {
        fn name(&self) -> String {
            self.0.clone()
        }
    }

    /// A handle closed on drop.
    pub struct Owned<T: Copy + Into<crate::Win32::Foundation::HANDLE>>(T);
    impl<T: Copy + Into<crate::Win32::Foundation::HANDLE>> Owned<T> {
        pub unsafe fn new(h: T) -> Self {
            Self(h)
        }
    }
    impl<T: Copy + Into<crate::Win32::Foundation::HANDLE>> Deref for Owned<T> {
        type Target = T;
        fn deref(&self) -> &T {
            &self.0
        }
    }
    impl<T: Copy + Into<crate::Win32::Foundation::HANDLE>> Drop for Owned<T> {
        fn drop(&mut self) {
            let _ = unsafe { crate::Win32::Foundation::CloseHandle(self.0.into()) };
        }
    }
}

/// `w!("Local\\Name")`: a wide-string literal.
#[macro_export]
macro_rules! w {
    ($s:literal) => {
        $crate::core::PCWSTR($s)
    };
}

pub mod Win32 {
    pub mod Foundation {
        /// WaitForSingleObject's answers.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub struct WAIT_EVENT(pub u32);
        pub const WAIT_OBJECT_0: WAIT_EVENT = WAIT_EVENT(0);
        pub const WAIT_ABANDONED: WAIT_EVENT = WAIT_EVENT(0x80);
        pub const WAIT_TIMEOUT: WAIT_EVENT = WAIT_EVENT(0x102);

        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        pub struct HANDLE(pub isize);
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        pub struct BOOL(pub i32);
        impl BOOL {
            pub fn as_bool(self) -> bool {
                self.0 != 0
            }
        }
        pub unsafe fn CloseHandle(h: HANDLE) -> Result<(), ()> {
            crate::Win32::System::Threading::close(h);
            Ok(())
        }
    }
    pub mod System {
        pub mod Threading {
            use crate::Win32::Foundation::{HANDLE, WAIT_EVENT, WAIT_OBJECT_0, WAIT_TIMEOUT};
            use std::collections::HashMap;
            use std::sync::{Condvar, Mutex};
            use std::thread::ThreadId;
            use std::time::{Duration, Instant};

            #[derive(Default)]
            struct State {
                next: isize,
                /// handle -> mutex name
                handles: HashMap<isize, String>,
                /// mutex name -> (holder, times taken)
                held: HashMap<String, (ThreadId, u32)>,
            }
            static STATE: Mutex<Option<State>> = Mutex::new(None);
            static FREED: Condvar = Condvar::new();

            fn with<T>(f: impl FnOnce(&mut State) -> T) -> T {
                let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
                f(g.get_or_insert_with(Default::default))
            }

            pub unsafe fn CreateMutexW<N: crate::core::Name>(_attributes: Option<()>, _initial_owner: bool, name: N) -> Result<HANDLE, ()> {
                Ok(with(|s| {
                    s.next += 1;
                    s.handles.insert(s.next, name.name());
                    HANDLE(s.next)
                }))
            }

            pub unsafe fn WaitForSingleObject(h: HANDLE, timeout_ms: u32) -> WAIT_EVENT {
                let me = std::thread::current().id();
                let end = Instant::now() + Duration::from_millis(timeout_ms as u64);
                let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
                loop {
                    let s = g.get_or_insert_with(Default::default);
                    let Some(name) = s.handles.get(&h.0).cloned() else { return WAIT_TIMEOUT };
                    match s.held.get_mut(&name) {
                        None => {
                            s.held.insert(name, (me, 1));
                            return WAIT_OBJECT_0;
                        }
                        Some((owner, n)) if *owner == me => {
                            *n += 1;
                            return WAIT_OBJECT_0;
                        }
                        Some(_) => {
                            let left = end.saturating_duration_since(Instant::now());
                            if left.is_zero() {
                                return WAIT_TIMEOUT;
                            }
                            g = FREED.wait_timeout(g, left).unwrap_or_else(|e| e.into_inner()).0;
                        }
                    }
                }
            }

            pub unsafe fn ReleaseMutex(h: HANDLE) -> Result<(), ()> {
                let me = std::thread::current().id();
                let ok = with(|s| {
                    let Some(name) = s.handles.get(&h.0).cloned() else { return false };
                    match s.held.get_mut(&name) {
                        Some((owner, n)) if *owner == me => {
                            *n -= 1;
                            if *n == 0 {
                                s.held.remove(&name);
                            }
                            true
                        }
                        _ => false,
                    }
                });
                FREED.notify_all();
                if ok { Ok(()) } else { Err(()) }
            }

            pub(crate) fn close(h: HANDLE) {
                with(|s| s.handles.remove(&h.0));
            }

            #[cfg(test)]
            mod tests {
                use super::*;
                #[test]
                fn a_named_mutex_is_shared_by_threads_and_reentrant() {
                    unsafe {
                        let a = CreateMutexW(None, false, crate::w!("Local\\T")).unwrap();
                        assert_eq!(WaitForSingleObject(a, 0), WAIT_OBJECT_0);
                        assert_eq!(WaitForSingleObject(a, 0), WAIT_OBJECT_0);
                        let other = std::thread::spawn(|| {
                            let b = CreateMutexW(None, false, crate::w!("Local\\T")).unwrap();
                            WaitForSingleObject(b, 20)
                        });
                        assert_eq!(other.join().unwrap(), WAIT_TIMEOUT);
                        ReleaseMutex(a).unwrap();
                        ReleaseMutex(a).unwrap();
                        let other = std::thread::spawn(|| {
                            let b = CreateMutexW(None, false, crate::w!("Local\\T")).unwrap();
                            WaitForSingleObject(b, 20)
                        });
                        assert_eq!(other.join().unwrap(), WAIT_OBJECT_0);
                    }
                }
            }
        }
        pub mod Performance {
            /// CLOCK_MONOTONIC in nanoseconds; the frequency is 1 GHz.
            pub unsafe fn QueryPerformanceCounter(at: *mut i64) -> Result<(), ()> {
                let mut t: libc::timespec = unsafe { std::mem::zeroed() };
                unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut t) };
                unsafe { *at = t.tv_sec as i64 * 1_000_000_000 + t.tv_nsec as i64 };
                Ok(())
            }
            pub unsafe fn QueryPerformanceFrequency(per: *mut i64) -> Result<(), ()> {
                unsafe { *per = 1_000_000_000 };
                Ok(())
            }
        }
        pub mod SystemInformation {
            #[derive(Clone, Copy, Debug, Default)]
            pub struct SYSTEMTIME {
                pub wYear: u16,
                pub wMonth: u16,
                pub wDayOfWeek: u16,
                pub wDay: u16,
                pub wHour: u16,
                pub wMinute: u16,
                pub wSecond: u16,
                pub wMilliseconds: u16,
            }
            /// The local time, like GetLocalTime.
            pub unsafe fn GetLocalTime() -> SYSTEMTIME {
                let mut tv: libc::timeval = unsafe { std::mem::zeroed() };
                unsafe { libc::gettimeofday(&mut tv, std::ptr::null_mut()) };
                let mut tm: libc::tm = unsafe { std::mem::zeroed() };
                unsafe { libc::localtime_r(&tv.tv_sec, &mut tm) };
                SYSTEMTIME {
                    wYear: (tm.tm_year + 1900) as u16,
                    wMonth: (tm.tm_mon + 1) as u16,
                    wDayOfWeek: tm.tm_wday as u16,
                    wDay: tm.tm_mday as u16,
                    wHour: tm.tm_hour as u16,
                    wMinute: tm.tm_min as u16,
                    wSecond: tm.tm_sec as u16,
                    wMilliseconds: (tv.tv_usec / 1000) as u16,
                }
            }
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
