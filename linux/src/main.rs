//! `batteryhubd`: BatteryHub for Linux.
//!
//!   batteryhubd [run]        the daemon (started by the systemd user unit): reads every device,
//!                            keeps the 7-day history, sends low-battery notifications and writes
//!                            $XDG_RUNTIME_DIR/batteryhub/status.json for the Plasma widget
//!   batteryhubd status       prints that file (what the widget runs)
//!   batteryhubd refresh      asks the running daemon to read all devices now
//!   batteryhubd json         one read of every device as JSON, no daemon needed (scripts)
//!   batteryhubd set K V      changes a setting in ~/.config/batteryhub/batteryhub.conf
//!   batteryhubd dump         HID collections, for device requests
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use batteryhub::device::{self, DeviceStatus};
use batteryhub::history::{History, gap_limit, now_secs};
use batteryhub::notify::Notifier;
use batteryhub::status::{self, StatusFile};
use batteryhub::{config, install, upower};

/// Bumped with every Linux build handed out, so `batteryhubd --version` tells them apart.
const LINUX_BUILD: u32 = 4;

static STOP: AtomicBool = AtomicBool::new(false);
static REFRESH: AtomicBool = AtomicBool::new(false);

extern "C" fn on_stop(_: libc::c_int) {
    STOP.store(true, Ordering::SeqCst);
}
extern "C" fn on_refresh(_: libc::c_int) {
    REFRESH.store(true, Ordering::SeqCst);
}

fn pid_path() -> std::path::PathBuf {
    status::runtime_dir().join("batteryhubd.pid")
}

fn interval_secs() -> u64 {
    config::get_or("interval", 300u64).clamp(60, 3600)
}

/// Changes whenever a HID node or power supply comes or goes (cheap: directory listings).
fn hotplug_signature() -> Vec<String> {
    let mut v = Vec::new();
    for dir in ["/sys/class/hidraw", "/sys/class/power_supply", "/sys/class/tty"] {
        if let Ok(d) = std::fs::read_dir(dir) {
            v.extend(d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| !n.starts_with("tty") || n.starts_with("ttyACM") || n.starts_with("ttyUSB")));
        }
    }
    v.sort();
    v
}

/// Can the hidraw nodes be opened at all? (No udev rule: nothing but UPower devices shows.)
fn permission_problem() -> bool {
    let Ok(d) = std::fs::read_dir("/dev") else { return false };
    let nodes: Vec<_> = d.flatten().filter(|e| e.file_name().to_string_lossy().starts_with("hidraw")).collect();
    !nodes.is_empty()
        && nodes.iter().all(|e| {
            let c = std::ffi::CString::new(e.path().to_string_lossy().as_bytes()).unwrap();
            unsafe { libc::access(c.as_ptr(), libc::R_OK | libc::W_OK) != 0 }
        })
}

fn warn_of(key: &str) -> i32 {
    config::get(&format!("warn.{key}")).and_then(|v| v.parse().ok()).unwrap_or_else(|| config::get_or("warn", 15))
}

/// Renames and hidden devices from the config.
fn apply_config(list: &mut Vec<DeviceStatus>) {
    list.retain(|d| !config::flag(&format!("hide.{}", d.key), false));
    for d in list.iter_mut() {
        if let Some(n) = config::get(&format!("name.{}", d.key)).filter(|n| !n.is_empty()) {
            d.name = n;
        }
    }
}

struct Daemon {
    history: History,
    history_path: std::path::PathBuf,
    notifier: Notifier,
    /// Every device's latest reading and when it was last seen.
    last: HashMap<String, (DeviceStatus, Instant)>,
    hid: Vec<DeviceStatus>,
    order: Vec<String>,
    last_save: Instant,
}

impl Daemon {
    fn new() -> Self {
        let history_path = History::path(install::TASKBAR.short);
        Self {
            history: History::load(install::TASKBAR.short, install::TASKBAR.settings_key),
            history_path,
            notifier: Notifier::default(),
            last: HashMap::new(),
            hid: Vec::new(),
            order: Vec::new(),
            last_save: Instant::now(),
        }
    }

    fn read_hid(&mut self, rescan: bool) {
        self.hid = device::poll_devices(rescan);
    }

    /// Merges the HID readings with UPower's, keeps devices that stopped answering for their grace
    /// time, records the history, notifies and writes the status file.
    fn publish(&mut self) {
        let mut list = self.hid.clone();
        if config::flag("upower", true) {
            let extra = upower::poll(&list);
            list.extend(extra);
        }
        let now_i = Instant::now();
        for d in &list {
            self.last.insert(d.key.clone(), (d.clone(), now_i));
            if !self.order.contains(&d.key) {
                self.order.push(d.key.clone());
            }
        }
        self.last.retain(|_, (d, seen)| now_i.duration_since(*seen).as_secs() <= u64::from(d.grace_sec.max(60)));
        self.order.retain(|k| self.last.contains_key(k));
        let mut shown: Vec<DeviceStatus> = self.order.iter().filter_map(|k| self.last.get(k).map(|(d, _)| d.clone())).collect();
        apply_config(&mut shown);

        let now = now_secs();
        let gap = gap_limit((interval_secs() / 60).max(1) as u32);
        let notify = config::flag("notify", true);
        let mut out = StatusFile {
            version: install::VERSION,
            daemon: true,
            updated: now,
            interval: interval_secs(),
            permission_problem: permission_problem(),
            devices: Vec::new(),
        };
        for d in &shown {
            let fresh = list.iter().any(|l| l.key == d.key);
            if fresh && d.connected && !d.asleep && d.percent >= 0 {
                self.history.record(&d.key, now, d.percent, d.charging, d.full, gap);
            }
            let warn = warn_of(&d.key);
            let j = status::device_json(d, &self.history, warn, now);
            if notify && fresh && d.connected {
                self.notifier.check(&d.key, &d.name, j.icon, d.percent, d.charging, warn);
            }
            out.devices.push(j);
        }
        if let Err(e) = status::write(&out) {
            eprintln!("batteryhub: cannot write {}: {e}", status::status_path().display());
        }
        if self.last_save.elapsed() >= Duration::from_secs(600) {
            self.save();
        }
    }

    fn save(&mut self) {
        self.history.prune(now_secs());
        if self.history.is_dirty()
            && let Some(dir) = self.history_path.parent()
        {
            let _ = std::fs::create_dir_all(dir);
            if let Err(e) = self.history.save_to(&self.history_path) {
                eprintln!("batteryhub: cannot save the history: {e}");
            }
        }
        self.last_save = Instant::now();
    }
}

fn run() {
    unsafe {
        libc::signal(libc::SIGTERM, on_stop as *const () as libc::sighandler_t);
        libc::signal(libc::SIGINT, on_stop as *const () as libc::sighandler_t);
        libc::signal(libc::SIGHUP, on_refresh as *const () as libc::sighandler_t);
        libc::signal(libc::SIGUSR1, on_refresh as *const () as libc::sighandler_t);
    }
    let _ = std::fs::create_dir_all(status::runtime_dir());
    let _ = std::fs::write(pid_path(), std::process::id().to_string());
    eprintln!("batteryhub {} for Linux: status in {}", install::VERSION, status::status_path().display());
    if permission_problem() {
        eprintln!("batteryhub: cannot open /dev/hidraw* - install packaging/70-batteryhub.rules (the AUR / PKGBUILD package does), then replug or reboot");
    }

    let mut d = Daemon::new();
    let mut signature = hotplug_signature();
    d.read_hid(true);
    d.publish();
    let (mut last_hid, mut last_upower, mut last_plug) = (Instant::now(), Instant::now(), Instant::now());
    let mut replug_at: Option<Instant> = None;
    while !STOP.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(500));
        let refresh = REFRESH.swap(false, Ordering::SeqCst);
        if last_plug.elapsed() >= Duration::from_secs(2) {
            last_plug = Instant::now();
            let now_sig = hotplug_signature();
            if now_sig != signature {
                signature = now_sig;
                // Let the kernel finish setting the device up (and udev apply permissions).
                replug_at = Some(Instant::now() + Duration::from_millis(1500));
            }
        }
        let replugged = replug_at.is_some_and(|t| Instant::now() >= t);
        if refresh || replugged || last_hid.elapsed() >= Duration::from_secs(interval_secs()) {
            replug_at = None;
            d.read_hid(refresh || replugged);
            d.publish();
            last_hid = Instant::now();
            last_upower = Instant::now();
        } else if last_upower.elapsed() >= Duration::from_secs(30) {
            // UPower gets its readings pushed by the kernel / BlueZ: cheap to look at often.
            d.publish();
            last_upower = Instant::now();
        }
    }
    d.history.flush();
    d.save();
    let _ = std::fs::remove_file(pid_path());
    let _ = std::fs::write(
        status::status_path(),
        serde_json::to_vec(&StatusFile { version: install::VERSION, daemon: false, ..Default::default() }).unwrap_or_default(),
    );
}

fn print_status() {
    let path = status::status_path();
    let alive = std::fs::read_to_string(pid_path())
        .ok()
        .and_then(|p| p.trim().parse::<i32>().ok())
        .is_some_and(|pid| unsafe { libc::kill(pid, 0) } == 0);
    match std::fs::read_to_string(&path) {
        Ok(text) if alive => println!("{text}"),
        _ => println!("{}", serde_json::to_string(&StatusFile { version: install::VERSION, daemon: false, ..Default::default() }).unwrap()),
    }
}

fn refresh() -> bool {
    let pid = std::fs::read_to_string(pid_path()).ok().and_then(|p| p.trim().parse::<i32>().ok());
    pid.is_some_and(|pid| unsafe { libc::kill(pid, libc::SIGUSR1) } == 0)
}

fn one_shot_json() {
    batteryhub::util::debug_log(|| format!("batteryhubd {} build {LINUX_BUILD}", install::VERSION));
    let mut list = device::poll_all_devices();
    list.extend(upower::poll(&list));
    apply_config(&mut list);
    let h = History::load(install::TASKBAR.short, install::TASKBAR.settings_key);
    let now = now_secs();
    let out: Vec<_> = list.iter().map(|d| status::device_json(d, &h, warn_of(&d.key), now)).collect();
    println!("{}", serde_json::to_string_pretty(&out).unwrap());
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None | Some("run") | Some("daemon") => run(),
        Some("status") => print_status(),
        Some("refresh") => {
            if !refresh() {
                eprintln!("batteryhubd is not running (systemctl --user enable --now batteryhubd)");
                std::process::exit(1);
            }
        }
        Some("json") | Some("--json") => one_shot_json(),
        Some("dump") => print!("{}", device::dump_hid_collections()),
        Some("set") if args.len() >= 3 => {
            let ok = config::set(&args[1], &args[2..].join(" "));
            if ok {
                refresh();
            } else {
                std::process::exit(1);
            }
        }
        Some("--version") | Some("-V") => println!("batteryhubd {} build {LINUX_BUILD} (BatteryHub for Linux)", install::VERSION),
        _ => {
            eprintln!("usage: batteryhubd [run | status | refresh | json | dump | set KEY VALUE | --version]");
            std::process::exit(2);
        }
    }
}
