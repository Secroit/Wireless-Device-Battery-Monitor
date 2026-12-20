//! Low-battery notifications through the desktop's notification service
//! (org.freedesktop.Notifications: Plasma shows them like any other).
use std::collections::{HashMap, HashSet};

use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::Value;

#[derive(Default)]
pub struct Notifier {
    conn: Option<Connection>,
    /// Devices already warned about, until they charge or rise 5 % above their level.
    warned: HashSet<String>,
}

impl Notifier {
    pub fn send(&mut self, summary: &str, body: &str, icon: &str, critical: bool) {
        if self.conn.is_none() {
            self.conn = Connection::session().ok();
        }
        let Some(conn) = &self.conn else { return };
        let Ok(p) = Proxy::new(conn, "org.freedesktop.Notifications", "/org/freedesktop/Notifications", "org.freedesktop.Notifications") else { return };
        let mut hints: HashMap<&str, Value> = HashMap::new();
        hints.insert("urgency", Value::U8(if critical { 2 } else { 1 }));
        hints.insert("desktop-entry", Value::from("batteryhub"));
        let actions: Vec<&str> = Vec::new();
        let r: zbus::Result<u32> = p.call("Notify", &("BatteryHub", 0u32, icon, summary, body, actions, hints, -1i32));
        if r.is_err() {
            self.conn = None;
        }
    }

    /// Called after every read with each device's (key, name, icon, level, charging, warn level).
    pub fn check(&mut self, key: &str, name: &str, icon: &str, percent: i32, charging: bool, warn: i32) {
        if percent < 0 {
            return;
        }
        if charging || warn <= 0 || percent > warn + 5 {
            self.warned.remove(key);
            return;
        }
        if percent <= warn && self.warned.insert(key.to_string()) {
            let body = format!("{name} is at {percent}%. Time to charge it.");
            self.send(&format!("{name}: battery low"), &body, icon, percent <= 5);
        }
    }
}
