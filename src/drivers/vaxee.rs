//! VAXEE wireless mice on their 2.4 GHz receivers (VID 3057, e.g. XE V2, #653), and the Pulsar eS
//! mice VAXEE builds for Pulsar (eS Xlite, eS FS-1) on their "Pulsar eS LINK Dongle" (3710:5602).
//! That dongle has VAXEE's layout exactly: interface 1, vendor collection FF05:0001 with the
//! 63-byte feature report 0E (descriptor sent by an eS Xlite owner, 2026-12-20). On its cable the
//! eS Xlite is 3710:9604 ("Pulsar eS Xlite"), with the very same descriptors (interfaces 0 and 1,
//! byte for byte). Both connections share one key, so the history goes
//! on when the cable is plugged in or out, and the dongle borrows the name the cable reports.
//!
//! Protocol of the public VAXEE Control Center, as documented by OpenMouse mouse-protocol
//! (AGPL-3.0, github.com/OpenMouse-Project/mouse-protocol, docs/vaxee-testing.md and
//! src/vaxee/index.ts); implemented here from those facts. Vendor collection FF05:0001, feature
//! report 0E (63 bytes):
//!
//!   request  0E A5 CC 01 01 00 ...     CC = command, 01 = read, 01 = reply length
//!   reply    [0E] A5 CC 03 01 NN VV    after about 100 ms
//!            [0E] A5 CC 01 NN VV       the NP-01S V3 on the 8K receiver (a capture of the Control
//!                                      Center; VV is 0 while the request is only read back)
//!   CC 0B    battery in steps of 5 %
//!   CC 10    non-zero while charging
//!
//! Only these two reads are sent. Not tried on hardware, there or here.
use crate::device::{DeviceKind, DeviceStatus, PollContext};
use crate::hid::{self, HidColl, HidDev};
use crate::util::{hex4, sleep_ms};

const VID: u16 = 0x3057;
/// Pulsar's VID and the eS LINK dongle of the Pulsar x VAXEE eS series.
const PULSAR_VID: u16 = 0x3710;
const PULSAR_ES_LINK: u16 = 0x5602;
const PULSAR_ES_XLITE_CABLE: u16 = 0x9604;
const PULSAR_KEY: &str = "vaxee:pulsar-es";

/// The mouse's own name, as its cable reported it last ("Pulsar eS Xlite").
static PULSAR_NAME: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
/// The receiver ids of the Control Center's list (wired ids are left out).
/// 1011 is the ZYGEN NP-01S V2 on its cable (the original C++ BatteryHub, src/drivers/vaxee.cpp).
const RECEIVERS: [u16; 6] = [0x0005, 0x1001, 0x1002, 0x2001, 0x2002, CABLE];
const CABLE: u16 = 0x1011;
const REPORT: u8 = 0x0E;
const CMD_BATTERY: u8 = 0x0B;
const CMD_CHARGING: u8 = 0x10;
const PAUSE_MS: u64 = 100;

fn request(cmd: u8) -> [u8; 5] {
    [REPORT, 0xA5, cmd, 0x01, 0x01]
}

/// The value byte of the reply to `cmd`, with or without the leading report id.
fn parse(r: &[u8], cmd: u8) -> Option<u8> {
    let r = r.strip_prefix(&[REPORT]).unwrap_or(r);
    if r.len() >= 6 && r[..4] == [0xA5, cmd, 0x03, 0x01] {
        return (r[4] >= 1).then(|| r[5]);
    }
    // The short form: a value of 0 cannot be told from the request read back.
    (r.len() >= 5 && r[..3] == [0xA5, cmd, 0x01] && r[3] >= 1 && r[4] != 0).then(|| r[4])
}

fn ask(d: &HidDev, cmd: u8) -> Option<u8> {
    if !d.set_feature(&request(cmd)) {
        return None;
    }
    // Two VAXEE 8K owners see nothing with a single read after 100 ms: look a few more times.
    (0..6).find_map(|_| {
        sleep_ms(PAUSE_MS);
        parse(&d.get_feature(REPORT)?, cmd)
    })
}

/// (level, charging). A level of 0 counts as no mouse linked, not as an empty battery.
fn read(c: &HidColl) -> Option<(i32, bool)> {
    let d = HidDev::open(c).or_else(|| HidDev::open_feature_only(c))?;
    let steps = ask(&d, CMD_BATTERY).filter(|s| (1..=20).contains(s))?;
    Some((steps as i32 * 5, ask(&d, CMD_CHARGING).is_some_and(|v| v != 0)))
}

/// (vid, pid, key, name when the dongle's product string names only the dongle, cable)
fn receivers() -> impl Iterator<Item = (u16, u16, String, Option<&'static str>, bool)> {
    RECEIVERS
        .into_iter()
        .map(|pid| (VID, pid, format!("vaxee:{}", hex4(pid)), None, pid == CABLE))
        // The cable first: while it is plugged in, the dongle is not listed a second time.
        .chain([
            (PULSAR_VID, PULSAR_ES_XLITE_CABLE, PULSAR_KEY.to_string(), Some("Pulsar eS Xlite"), true),
            (PULSAR_VID, PULSAR_ES_LINK, PULSAR_KEY.to_string(), Some("Pulsar eS mouse"), false),
        ])
}

pub fn poll(ctx: &mut PollContext) {
    for (vid, pid, key, dongle_name, cable) in receivers() {
        if ctx.is_claimed(vid, pid) || ctx.out.iter().any(|o| o.key == key && o.connected) {
            continue;
        }
        let colls = ctx.find(vid, pid, |c| c.page() == 0xFF05 && c.usage() == 0x0001 && c.feat_len() == 64);
        if colls.is_empty() {
            continue;
        }
        let product = crate::report::clean_name(&hid::product_string(&colls[0]));
        let remembered = PULSAR_NAME.lock().ok().and_then(|n| n.clone());
        let name = match dongle_name {
            // "Pulsar eS LINK Dongle" names the receiver; the eS Xlite and FS-1 share it, so the
            // name the mouse gave on its cable is used, if it has been plugged in.
            Some(n) if product.is_empty() || product.to_lowercase().contains("dongle") => remembered.unwrap_or_else(|| n.to_string()),
            Some(_) => {
                if let Ok(mut m) = PULSAR_NAME.lock() {
                    *m = Some(product.clone());
                }
                product
            }
            None if product.is_empty() || product == "?" => "VAXEE mouse".into(),
            None => product,
        };
        let base = DeviceStatus {
            key,
            name,
            kind: DeviceKind::Mouse,
            via: if cable { "USB cable" } else { "2.4 GHz receiver" }.into(),
            hw: Some((vid, pid)),
            grace_sec: 1800,
            ..Default::default()
        };
        let s = match colls.iter().find_map(read) {
            Some((percent, charging)) => DeviceStatus { percent, charging, ..base },
            // A Pulsar cable that did not answer leaves the key to the dongle (one row per mouse).
            None if cable && vid == PULSAR_VID => {
                ctx.claim(vid, pid);
                continue;
            }
            None => DeviceStatus { connected: false, ..base },
        };
        ctx.add(s, vid, pid);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames() {
        assert_eq!(request(CMD_BATTERY), [0x0E, 0xA5, 0x0B, 0x01, 0x01]);
        assert_eq!(parse(&[0x0E, 0xA5, 0x0B, 0x03, 0x01, 0x01, 17], CMD_BATTERY), Some(17));
        assert_eq!(parse(&[0xA5, 0x10, 0x03, 0x01, 0x01, 1], CMD_CHARGING), Some(1));
        assert_eq!(parse(&request(CMD_BATTERY), CMD_BATTERY), None); // the request read back
        assert_eq!(parse(&[0x0E, 0xA5, 0x10, 0x03, 0x01, 0x01, 1], CMD_BATTERY), None); // another command
        assert_eq!(parse(&[0x0E, 0xA5, 0x0B, 0x03, 0x01, 0x00, 17], CMD_BATTERY), None); // no data
        // NP-01S V3 on 3057:2002, from its owner's capture: 50 %.
        assert_eq!(parse(&[0x0E, 0xA5, 0x0B, 0x01, 0x01, 0x0A, 0, 0], CMD_BATTERY), Some(10));
    }

    #[test]
    fn pulsar_es_link_dongle_keeps_vaxee_keys_apart() {
        let all: Vec<_> = receivers().collect();
        assert!(all.iter().any(|r| r.0 == VID && r.1 == 0x1002 && r.2 == "vaxee:1002"));
        let es = all.iter().position(|r| (r.0, r.1) == (0x3710, 0x5602)).unwrap();
        let cable = all.iter().position(|r| (r.0, r.1) == (0x3710, 0x9604)).unwrap();
        assert!(cable < es, "the cable is read first, so the dongle is not listed twice");
        assert_eq!(all[es].2, PULSAR_KEY);
        assert_eq!(all[cable].2, PULSAR_KEY);
        assert!(all[cable].4 && !all[es].4);
    }
}
