//! LGEO RefEDA probe boards (R20261105T2309) – `probe_boards <dir>` writes:
//! * L3b_w0.PcbDoc / L3b_w10.PcbDoc – the probe-P1 board with one PolygonConnect rule (relief conductor 0 / 10 mil);
//! * P1b.PcbDoc – the probe-P1 board with Remove necks 5 mil and one Clearance rule 0.25 mm (the two round pads of
//!   probe P1b are added by the RefEDA script);
//! * P1ca.PcbDoc – probe P1c (a): two 5 × 5 mm squares joined by a 0.10 × 2 mm bridge, one outline, Remove necks 5 mil;
//! * P1cb.PcbDoc – probe P1c (b): a 5 × 5 mm square with a 0.3 mm strip leaving its right side at 25° (4 mm long);
//! * P1d.PcbDoc – probe P1d: an equilateral GND triangle of side 0.85 mm as the pour, Remove necks 15 mil (P1d_ctrl: off);
//! * P3s.PcbDoc – probe P3 outline half: a zero-width slit in the board outline under the P1 square pour;
//! * P1_check.PcbDoc – `write_probe_p1(neck = false, closed = true)` (byte check against the R20261105T0308 file).
use tr_io_refeda::sample::{
    clearance_rule, polygon_connect_rule, write_probe_board, write_probe_outline, write_probe_p1,
    write_probe_p1_rules,
};

fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("output dir"));
    std::fs::create_dir_all(&dir).unwrap();
    for (name, w) in [("L3b_w0", 0.0), ("L3b_w10", 10.0)] {
        let rule = polygon_connect_rule("Relief", w, 4, 90, 10.0);
        write_probe_p1_rules(
            &dir.join(format!("{name}.PcbDoc")),
            false,
            true,
            &[(0x14, rule)],
        )
        .unwrap();
    }
    write_probe_p1_rules(
        &dir.join("P1b.PcbDoc"),
        true,
        true,
        &[(0x00, clearance_rule(0.25 / 0.0254))],
    )
    .unwrap();
    let bridge = [
        (10.0, 10.0),
        (15.0, 10.0),
        (15.0, 12.45),
        (17.0, 12.45),
        (17.0, 10.0),
        (22.0, 10.0),
        (22.0, 15.0),
        (17.0, 15.0),
        (17.0, 12.55),
        (15.0, 12.55),
        (15.0, 15.0),
        (10.0, 15.0),
        (10.0, 10.0),
    ];
    write_probe_outline(&dir.join("P1ca.PcbDoc"), Some(5.0), &bridge, &[]).unwrap();
    // strip: base at (35, 12.5) on the right side, direction 25° from the side (from +y towards +x), 0.3 mm wide
    let (s, c) = 25f64.to_radians().sin_cos();
    let (dx, dy) = (s, c);
    let (nx, ny) = (-c, s); // left of the direction, towards the upper part of the side
    let p0 = (35.0, 12.5);
    let p1 = (p0.0 + 4.0 * dx, p0.1 + 4.0 * dy);
    let p2 = (p1.0 + 0.3 * nx, p1.1 + 0.3 * ny);
    let t = (p2.0 - 35.0) / dx;
    let p3 = (35.0, p2.1 - t * dy);
    let notch = [
        (30.0, 10.0),
        (35.0, 10.0),
        p0,
        p1,
        p2,
        p3,
        (35.0, 15.0),
        (30.0, 15.0),
        (30.0, 10.0),
    ];
    write_probe_outline(&dir.join("P1cb.PcbDoc"), Some(5.0), &notch, &[]).unwrap();
    // probe P1d: an isolated equilateral GND triangle (side 0.85 mm) as the whole pour outline, Remove necks 15 mil
    let h = 0.85 * 3f64.sqrt() / 2.0;
    let tri = [
        (40.0, 40.0),
        (40.85, 40.0),
        (40.425, 40.0 + h),
        (40.0, 40.0),
    ];
    write_probe_outline(&dir.join("P1d.PcbDoc"), Some(15.0), &tri, &[]).unwrap();
    write_probe_outline(&dir.join("P1d_ctrl.PcbDoc"), None, &tri, &[]).unwrap();
    // P1d with a GND via inside (added by the RefEDA script) and a Direct polygon connect rule
    write_probe_outline(
        &dir.join("P1d_via.PcbDoc"),
        Some(15.0),
        &tri,
        &[(0x14, polygon_connect_rule("Direct", 10.0, 4, 90, 10.0))],
    )
    .unwrap();
    // probe P3 (outline half): the board outline runs up a zero-width slit at x = 35 mm from the bottom edge to y = 35
    // and back down; the P1 square pour (10..60 mm) covers it
    let slit = [
        (0.0, 0.0),
        (35.0, 0.0),
        (35.0, 35.0),
        (35.0, 0.0),
        (70.0, 0.0),
        (70.0, 70.0),
        (0.0, 70.0),
        (0.0, 0.0),
    ];
    let sq = [
        (10.0, 10.0),
        (60.0, 10.0),
        (60.0, 60.0),
        (10.0, 60.0),
        (10.0, 10.0),
    ];
    write_probe_board(&dir.join("P3s.PcbDoc"), &slit, None, &sq, &[]).unwrap();
    write_probe_p1(&dir.join("P1_check.PcbDoc"), false, true).unwrap();
}
