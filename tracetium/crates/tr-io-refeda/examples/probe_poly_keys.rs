//! Local probe (never commit output): key order of every Polygons6 record of the given PcbDocs, vertex keys folded,
//! NAME / NET values masked.
use std::io::Read;
fn main() {
    for path in std::env::args().skip(1) {
        let Ok(mut c) = cfb::open(&path) else {
            println!("{path}: not a compound file");
            continue;
        };
        let mut d = Vec::new();
        if c.open_stream("/Polygons6/Data")
            .and_then(|mut s| s.read_to_end(&mut d))
            .is_err()
        {
            println!("{path}: no Polygons6");
            continue;
        }
        let mut g = Vec::new();
        if c.open_stream("/PrimitiveGuids/Data")
            .and_then(|mut s| s.read_to_end(&mut g))
            .is_ok()
        {
            let mut kinds: std::collections::BTreeMap<u32, usize> = Default::default();
            let mut order: Vec<u32> = Vec::new();
            for e in g.chunks(24) {
                if e.len() < 4 {
                    break;
                }
                let k = u32::from_le_bytes(e[..4].try_into().unwrap());
                *kinds.entry(k).or_default() += 1;
                if order.last() != Some(&k) {
                    order.push(k);
                }
            }
            println!(
                "guids {} entries kinds {:x?} order {:x?}",
                g.len() / 24,
                kinds,
                order
            );
        }
        let mut h = Vec::new();
        let _ = c
            .open_stream("/Polygons6/Header")
            .and_then(|mut s| s.read_to_end(&mut h));
        println!("Polygons6/Header {:?}", h);
        let mut o = 0usize;
        let mut n = 0;
        println!(
            "== {} ({} bytes)",
            path.rsplit('/').next().unwrap_or(""),
            d.len()
        );
        while o + 4 <= d.len() {
            let l = u32::from_le_bytes(d[o..o + 4].try_into().unwrap()) as usize;
            let t = String::from_utf8_lossy(&d[o + 4..(o + 4 + l).min(d.len())]).to_string();
            o += 4 + l;
            let mut out = Vec::new();
            let mut nv = 0;
            for kv in t
                .trim_end_matches('\0')
                .split('|')
                .filter(|s| !s.is_empty())
            {
                let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
                let base = k.trim_end_matches(|c: char| c.is_ascii_digit());
                if base != k && ["VX", "VY", "KIND", "CX", "CY", "SA", "EA", "R"].contains(&base) {
                    if base == "KIND" {
                        nv += 1;
                    }
                    continue;
                }
                let v = if k == "NAME" || k == "NET" || k == "UNIQUEID" {
                    "<m>"
                } else {
                    v
                };
                out.push(format!("{k}={v}"));
            }
            println!(
                "#{n} verts={nv} tail_nul={} | {}",
                t.ends_with('\0'),
                out.join("|")
            );
            n += 1;
        }
    }
}
