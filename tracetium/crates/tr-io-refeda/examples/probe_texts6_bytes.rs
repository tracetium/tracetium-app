//! Diagnostic (local only, prints no text content): census of selected Texts6 geometry bytes per text –
//! layer byte, TrueType flag (43), bytes 116 / 132 (unknown, format-notes pcb_texts6.md), x / y / height / stroke width
//! (mm), rotation, component flags. `probe_texts6_bytes <file.PcbDoc>`
use std::io::Read;

fn i32_at(g: &[u8], o: usize) -> i32 {
    i32::from_le_bytes([g[o], g[o + 1], g[o + 2], g[o + 3]])
}

fn main() {
    let p = std::env::args().nth(1).expect("PcbDoc");
    let mut c = cfb::open(&p).expect("cfb");
    let mut d = Vec::new();
    c.open_stream("/Texts6/Data")
        .expect("Texts6")
        .read_to_end(&mut d)
        .unwrap();
    let mm = |v: i32| v as f64 * 0.0254 / 10000.0;
    let mut i = 0;
    while i + 5 <= d.len() {
        let len = u32::from_le_bytes([d[i + 1], d[i + 2], d[i + 3], d[i + 4]]) as usize;
        let g = &d[i + 5..i + 5 + len];
        let rot = f64::from_le_bytes(g[27..35].try_into().unwrap());
        println!(
            "layer={}\tcomp={}\ttt={}\tb116={}\tb132={}\tx={:.3}\ty={:.3}\th={:.3}\tw={:.3}\trot={rot}\tmir={}\tc40={}\td41={}",
            g[0],
            u16::from_le_bytes([g[7], g[8]]),
            g[43],
            g[116],
            g[132],
            mm(i32_at(g, 13)),
            mm(i32_at(g, 17)),
            mm(i32_at(g, 21)),
            mm(i32_at(g, 36)),
            g[35],
            g[40],
            g[41]
        );
        i += 5 + len;
        let sl = u32::from_le_bytes([d[i], d[i + 1], d[i + 2], d[i + 3]]) as usize;
        i += 4 + sl;
    }
}
