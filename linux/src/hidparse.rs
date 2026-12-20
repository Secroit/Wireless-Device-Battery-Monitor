//! HID report descriptor parser. Windows gives every top-level collection a device path of its
//! own with its usage and report lengths (HidP_GetCaps); Linux has one hidraw node per interface
//! holding all of them. This splits a descriptor into its top-level collections and works out what
//! HidP_GetCaps would report for each, so the shared drivers see the same HidColl values.

/// Report kinds, as indexes into the per-collection arrays.
pub const INPUT: usize = 0;
pub const OUTPUT: usize = 1;
pub const FEATURE: usize = 2;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TopCollection {
    pub usage_page: u16,
    pub usage: u16,
    /// (report id, bits) per kind; report id 0 when the descriptor does not number its reports.
    pub reports: [Vec<(u8, u32)>; 3],
    /// Value (non-button) items per kind, like NumberInputValueCaps / NumberFeatureValueCaps.
    pub value_caps: [u16; 3],
}

impl TopCollection {
    /// Report length as Windows gives it: the largest report of the kind in bytes plus the
    /// report-ID byte (always counted, even when reports are not numbered); 0 when there is none.
    pub fn len(&self, kind: usize) -> u16 {
        self.reports[kind].iter().map(|&(_, bits)| bits.div_ceil(8) as u16 + 1).max().unwrap_or(0)
    }
    pub fn has_report(&self, kind: usize, id: u8) -> bool {
        self.reports[kind].iter().any(|&(rid, _)| rid == id)
    }
    pub fn report_ids(&self) -> impl Iterator<Item = u8> + '_ {
        self.reports.iter().flatten().map(|&(id, _)| id)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Descriptor {
    pub collections: Vec<TopCollection>,
    /// Reports carry a leading report ID byte.
    pub numbered: bool,
}

#[derive(Clone, Copy, Default)]
struct Globals {
    usage_page: u32,
    report_size: u32,
    report_count: u32,
    report_id: u8,
}

pub fn parse(d: &[u8]) -> Descriptor {
    let mut out = Descriptor::default();
    let mut g = Globals::default();
    let mut stack: Vec<Globals> = Vec::new();
    let mut usages: Vec<u32> = Vec::new();
    let mut usage_min: Option<u32> = None;
    let mut depth = 0usize;
    let mut cur: Option<TopCollection> = None;
    let mut i = 0;
    while i < d.len() {
        let prefix = d[i];
        if prefix == 0xFE {
            // Long item: skip it.
            let size = *d.get(i + 1).unwrap_or(&0) as usize;
            i += 3 + size;
            continue;
        }
        let size = match prefix & 0x03 {
            3 => 4,
            n => n as usize,
        };
        let Some(data) = d.get(i + 1..i + 1 + size) else { break };
        i += 1 + size;
        let mut v: u32 = 0;
        for (k, b) in data.iter().enumerate() {
            v |= (*b as u32) << (8 * k);
        }
        let tag = prefix & 0xFC;
        match tag {
            // ---- main items
            0x80 | 0x90 | 0xB0 => {
                let kind = match tag {
                    0x80 => INPUT,
                    0x90 => OUTPUT,
                    _ => FEATURE,
                };
                let bits = g.report_size * g.report_count;
                // A collection-less item still belongs to the interface; give it its own entry.
                let c = cur.get_or_insert_with(Default::default);
                match c.reports[kind].iter_mut().find(|(id, _)| *id == g.report_id) {
                    Some(r) => r.1 += bits,
                    None => c.reports[kind].push((g.report_id, bits)),
                }
                let constant = v & 0x01 != 0;
                let variable = v & 0x02 != 0;
                // Buttons are 1-bit variables or any array; everything else is a value.
                if !constant && variable && g.report_size > 1 {
                    c.value_caps[kind] = c.value_caps[kind].saturating_add(1);
                }
                usages.clear();
                usage_min = None;
            }
            0xA0 => {
                // Collection
                if depth == 0 {
                    let u = usages.first().copied().or(usage_min).unwrap_or(0);
                    let (page, id) = if u > 0xFFFF { ((u >> 16) as u16, u as u16) } else { (g.usage_page as u16, u as u16) };
                    if let Some(prev) = cur.take().filter(|c| c.reports.iter().any(|r| !r.is_empty())) {
                        out.collections.push(prev);
                    }
                    cur = Some(TopCollection { usage_page: page, usage: id, ..Default::default() });
                }
                depth += 1;
                usages.clear();
                usage_min = None;
            }
            0xC0 => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    if let Some(c) = cur.take() {
                        out.collections.push(c);
                    }
                }
                usages.clear();
                usage_min = None;
            }
            // ---- global items
            0x04 => g.usage_page = v,
            0x74 => g.report_size = v,
            0x94 => g.report_count = v,
            0x84 => {
                g.report_id = v as u8;
                out.numbered = true;
            }
            0xA4 => stack.push(g),
            0xB4 => {
                if let Some(p) = stack.pop() {
                    g = p;
                }
            }
            // ---- local items
            0x08 => usages.push(if size == 4 { v } else { v }),
            0x18 => usage_min = Some(v),
            _ => {}
        }
    }
    if let Some(c) = cur.take().filter(|c| c.reports.iter().any(|r| !r.is_empty())) {
        out.collections.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Logitech receiver interface: a vendor collection with short (7 byte) and long (20 byte)
    /// HID++ reports, IDs 0x10 / 0x11, in and out.
    const HIDPP: &[u8] = &[
        0x06, 0x00, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x85, 0x10, 0x75, 0x08, 0x95, 0x06, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x09, 0x01, 0x81, 0x00, 0x09,
        0x01, 0x91, 0x00, 0xC0, 0x06, 0x00, 0xFF, 0x09, 0x02, 0xA1, 0x01, 0x85, 0x11, 0x75, 0x08, 0x95, 0x13, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x09,
        0x02, 0x81, 0x00, 0x09, 0x02, 0x91, 0x00, 0xC0,
    ];

    #[test]
    fn splits_top_level_collections_like_windows() {
        let d = parse(HIDPP);
        assert!(d.numbered);
        assert_eq!(d.collections.len(), 2);
        let (short, long) = (&d.collections[0], &d.collections[1]);
        assert_eq!((short.usage_page, short.usage), (0xFF00, 0x01));
        assert_eq!((short.len(INPUT), short.len(OUTPUT), short.len(FEATURE)), (7, 7, 0));
        assert_eq!((long.usage_page, long.usage), (0xFF00, 0x02));
        assert_eq!((long.len(INPUT), long.len(OUTPUT)), (20, 20));
        assert!(long.has_report(OUTPUT, 0x11) && !long.has_report(OUTPUT, 0x10));
    }

    #[test]
    fn unnumbered_mouse() {
        // Generic desktop / mouse with 3 buttons + X/Y (8-bit each) and a vendor feature of 64 bytes.
        let d = parse(&[
            0x05, 0x01, 0x09, 0x02, 0xA1, 0x01, 0x09, 0x01, 0xA1, 0x00, 0x05, 0x09, 0x19, 0x01, 0x29, 0x03, 0x95, 0x03, 0x75, 0x01, 0x81, 0x02,
            0x95, 0x01, 0x75, 0x05, 0x81, 0x01, 0x05, 0x01, 0x09, 0x30, 0x09, 0x31, 0x75, 0x08, 0x95, 0x02, 0x81, 0x06, 0xC0, 0x06, 0x00, 0xFF,
            0x09, 0x01, 0x75, 0x08, 0x96, 0x40, 0x00, 0xB1, 0x02, 0xC0,
        ]);
        assert!(!d.numbered);
        assert_eq!(d.collections.len(), 1);
        let m = &d.collections[0];
        assert_eq!((m.usage_page, m.usage), (0x01, 0x02));
        assert_eq!(m.len(INPUT), 4);
        assert_eq!(m.len(FEATURE), 65);
        assert_eq!(m.value_caps[INPUT], 1);
        assert_eq!(m.value_caps[FEATURE], 1);
    }

    /// The Pulsar eS LINK dongle (3710:5602), interface 1, as its owner's machine reported it.
    #[test]
    fn pulsar_es_link_dongle() {
        let d = parse(&[0x05, 0x01, 0x09, 0x02, 0xA1, 0x01, 0x85, 0x01, 0x09, 0x01, 0xA1, 0x00, 0x05, 0x09, 0x19, 0x01, 0x29, 0x08, 0x15, 0x00, 0x25, 0x01, 0x95, 0x08, 0x75, 0x01, 0x81, 0x02, 0x05, 0x01, 0x16, 0x01, 0x80, 0x26, 0xFF, 0x7F, 0x75, 0x10, 0x95, 0x02, 0x09, 0x30, 0x09, 0x31, 0x81, 0x06, 0x15, 0x81, 0x25, 0x7F, 0x75, 0x08, 0x95, 0x01, 0x09, 0x38, 0x81, 0x06, 0x05, 0x0C, 0x0A, 0x38, 0x02, 0x95, 0x01, 0x81, 0x06, 0xC0, 0xC0, 0x06, 0x00, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x25, 0xFF, 0x75, 0x08, 0x95, 0x3F, 0x85, 0x03, 0x09, 0x01, 0xB1, 0x02, 0xC0, 0x06, 0x05, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x85, 0x0E, 0x09, 0x01, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x95, 0x3F, 0xB1, 0x02, 0xC0, 0x05, 0x0C, 0x09, 0x01, 0xA1, 0x01, 0x85, 0x04, 0x19, 0x00, 0x2A, 0x9C, 0x02, 0x15, 0x00, 0x26, 0x9C, 0x02, 0x75, 0x10, 0x95, 0x01, 0x81, 0x00, 0xC0, 0x05, 0x01, 0x09, 0x80, 0xA1, 0x01, 0x85, 0x05, 0x1A, 0x81, 0x00, 0x2A, 0x83, 0x00, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x03, 0x81, 0x02, 0x95, 0x05, 0x81, 0x01, 0xC0]);
        assert!(d.numbered);
        let pages: Vec<(u16, u16)> = d.collections.iter().map(|c| (c.usage_page, c.usage)).collect();
        assert_eq!(pages, vec![(0x01, 0x02), (0xFF00, 0x01), (0xFF05, 0x01), (0x0C, 0x01), (0x01, 0x80)]);
        let vaxee = &d.collections[2];
        assert_eq!((vaxee.len(INPUT), vaxee.len(OUTPUT), vaxee.len(FEATURE)), (0, 0, 64));
        assert!(vaxee.has_report(FEATURE, 0x0E));
    }
}
