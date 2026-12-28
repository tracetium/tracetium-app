//! Verification (a): every produced Gerber/drill file is parsed by gerbonara (Apache-2.0, independent reader)
//! and counts, attributes and exact coordinate sums are compared with the model.
//! Skipped when python3 + gerbonara are missing, unless TR_OUT_REQUIRE_GERBONARA=1.

use std::collections::HashMap;
use std::process::Command;

use tr_out::excellon::{drill_sets, Hit, Span};
use tr_out::gerber::Prim;
use tr_out::image::{layer_image, OutLayer};
use tr_out::{fabrication_set, gerber_layers, synth::synth_board};

#[derive(Debug, Default, PartialEq)]
struct Stat {
    flash: i64,
    line: i64,
    arc: i64,
    region: i64,
    region_pts: i64,
    sum: i64,
    with_net: i64,
    with_pin: i64,
    clear: i64,
}

fn have_gerbonara() -> bool {
    Command::new("python3")
        .args(["-I", "-c", "import gerbonara"])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

#[test]
fn gerbonara_roundtrip() {
    if !have_gerbonara() {
        assert!(
            std::env::var("TR_OUT_REQUIRE_GERBONARA").is_err(),
            "gerbonara required but not installed"
        );
        eprintln!("SKIP: python3 -m pip install gerbonara to run the independent-reader check");
        return;
    }
    let board = synth_board(7, 6, 4000);
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("gerbonara_roundtrip");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let files = fabrication_set(&board, &Default::default());
    for f in &files {
        std::fs::write(dir.join(&f.name), &f.bytes).unwrap();
    }
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/gerbonara_check.py");
    let out = Command::new("python3")
        .arg("-I")
        .arg(script)
        .arg(&dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let mut got: HashMap<String, (Stat, String)> = HashMap::new();
    for l in String::from_utf8(out.stdout).unwrap().lines() {
        let v: Vec<&str> = l.split(' ').collect();
        let n = |i: usize| v[i].parse::<i64>().unwrap();
        got.insert(
            v[0].to_string(),
            (
                Stat {
                    flash: n(1),
                    line: n(2),
                    arc: n(3),
                    region: n(4),
                    region_pts: n(5),
                    sum: n(6),
                    with_net: n(7),
                    with_pin: n(8),
                    clear: n(9),
                },
                v[10].to_string(),
            ),
        );
    }
    assert_eq!(got.len(), files.len());

    let mut regions_seen = 0;
    let mut planes = 0;
    let mut region_arcs = 0;
    for (layer, name) in gerber_layers(&board) {
        // the image exactly as the fabrication set writes it: the base layer image plus the writer's own post-steps
        // (mask / paste openings of fills flashed, NPTH pads flashed, pour holes split into clear regions)
        let mut img = layer_image(&board, layer);
        tr_out::image::flash_mask_paste_fills(&mut img, &board, layer);
        let before_npth = img.prims.len();
        tr_out::image::flash_npth_pads(&mut img, &board, layer);
        let npth_flashes = img.prims.len() - before_npth;
        tr_out::image::split_pour_holes(&mut img, &board, layer);
        let mut e = Stat::default();
        let mut dark = true;
        // the writer writes a full circle (two half arcs in the image) as ONE arc with start = end
        let merged = tr_out::image::merge_full_circles(&img.prims);
        for p in merged.iter() {
            if let Prim::Polarity { dark: d } = p {
                dark = *d;
                continue;
            }
            if !dark {
                e.clear += 1;
            }
            match p {
                Prim::Polarity { .. } => unreachable!(),
                Prim::Flash { at, pad, .. } => {
                    e.flash += 1;
                    e.sum += at.x + at.y;
                    if pad.is_some() && img.copper {
                        e.with_pin += 1;
                    }
                }
                Prim::Line { a, b, .. } if a == b => {
                    e.flash += 1;
                    e.sum += a.x + a.y;
                }
                Prim::Line { a, b, .. } => {
                    e.line += 1;
                    e.sum += a.x + a.y + b.x + b.y;
                }
                Prim::Arc {
                    start, end, center, ..
                } => {
                    e.arc += 1;
                    e.sum += start.x
                        + start.y
                        + end.x
                        + end.y
                        + (center.x - start.x)
                        + (center.y - start.y);
                }
                Prim::Region { pts, .. } => {
                    e.region += 1;
                    e.region_pts += pts.len() as i64;
                    e.sum += pts.iter().map(|v| v.p.x + v.p.y).sum::<i64>();
                    region_arcs += pts.iter().filter(|v| v.arc.is_some()).count();
                }
            }
            // gerbonara 1.6 does not keep object attributes on regions (its Region.attrs is unset), so only
            // non-region objects are counted; region `.N` is covered by the exact-text unit tests.
            if img.copper && !matches!(p, Prim::Region { .. }) {
                e.with_net += 1;
            }
        }
        regions_seen += e.region;
        let (g, funcs) = &got[&name];
        assert_eq!(*g, e, "{name}");
        if let OutLayer::Copper(i) = layer {
            if board.stackup().copper_kind(i) == Some(tr_model::CopperKind::Plane) {
                // plane: dark outline + clear anti-pads / reliefs + dark spokes
                assert!(
                    e.clear > 100,
                    "{name}: plane must have clear objects ({e:?})"
                );
                // functions: the relief spokes (Conductor) plus, when the writer flashes them on this layer, the
                // copper pads swallowed by an unplated hole (`image::flash_npth_pads`, ComponentPad on every copper
                // layer like RefEDA's released Gerber X2) – nothing else
                let npth_pad = npth_flashes > 0;
                let want = if npth_pad {
                    "ComponentPad;Conductor"
                } else {
                    "Conductor"
                };
                assert_eq!(
                    funcs, want,
                    "{name}: only the relief spokes (and flashed NPTH pads) carry a function"
                );
                planes += 1;
            } else {
                for f in ["Conductor", "ViaPad", "ComponentPad"] {
                    assert!(funcs.contains(f), "{name}: {funcs}");
                }
            }
        }
        if layer == OutLayer::Profile {
            assert_eq!(funcs, "Profile");
            assert!(e.arc >= 4, "outline corners as arcs");
        }
    }
    assert!(regions_seen > 0, "synthetic board must exercise regions");
    assert_eq!(planes, 1, "synthetic board must exercise a plane layer");
    assert!(
        region_arcs > 0,
        "synthetic board must exercise arcs inside regions"
    );

    let sets = drill_sets(&board);
    assert!(sets.iter().any(|s| matches!(s.span, Span::Blind(..))));
    assert!(sets.iter().any(|s| matches!(s.span, Span::Buried(..))));
    for set in &sets {
        let name = set.span.file_name();
        let mut e = Stat::default();
        for (_, hits) in &set.tools {
            for h in hits {
                match h {
                    Hit::Drill(p) => {
                        e.flash += 1;
                        e.sum += p.x + p.y;
                    }
                    Hit::Slot(a, b) => {
                        e.line += 1;
                        e.sum += a.x + a.y + b.x + b.y;
                    }
                }
            }
        }
        assert!(e.flash > 0, "{name} must have hits");
        if set.span == Span::Pth {
            assert!(e.line > 0, "{name} must have slots");
        }
        assert_eq!(got[&name].0, e, "{name}");
    }
}

/// Analytic bounding box (w, h) in nm of an aperture, independent of the macro text.
fn ap_bbox(s: tr_out::gerber::ApShape, outlines: &[Vec<Vec<tr_out::geom::Pt>>]) -> (f64, f64) {
    use tr_out::gerber::ApShape::*;
    let rad = |r: i32| (r as f64 / 1000.0).to_radians();
    let rot_box = |w: f64, h: f64, a: f64| {
        (
            w * a.cos().abs() + h * a.sin().abs(),
            w * a.sin().abs() + h * a.cos().abs(),
        )
    };
    match s {
        Circle(d) | Donut { outer: d, .. } => (d as f64, d as f64),
        Rect(w, h) | Obround(w, h) => (w as f64, h as f64),
        RotRect { w, h, rot } => rot_box(w as f64, h as f64, rad(rot)),
        RotObround { w, h, rot } => {
            let (cw, ch) = rot_box((w - h) as f64, 0.0, rad(rot));
            (cw + h as f64, ch + h as f64)
        }
        RoundRect { w, h, r, rot } => {
            let (cw, ch) = rot_box((w - 2 * r) as f64, (h - 2 * r) as f64, rad(rot));
            (cw + 2.0 * r as f64, ch + 2.0 * r as f64)
        }
        Outline(k) => {
            let c = &outlines[k as usize][0];
            let xs = c.iter().map(|p| p.x);
            let ys = c.iter().map(|p| p.y);
            (
                (xs.clone().max().unwrap() - xs.min().unwrap()) as f64,
                (ys.clone().max().unwrap() - ys.min().unwrap()) as f64,
            )
        }
    }
}

/// Every aperture shape (incl. the RoundRect / RotRect / RotObround macros) renders in gerbonara with the
/// analytically expected extent (±2 nm for float rounding).
#[test]
fn gerbonara_aperture_extents() {
    if !have_gerbonara() {
        assert!(
            std::env::var("TR_OUT_REQUIRE_GERBONARA").is_err(),
            "gerbonara required but not installed"
        );
        return;
    }
    let board = synth_board(11, 4, 3000);
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("gerbonara_apbbox");
    std::fs::create_dir_all(&dir).unwrap();
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/gerbonara_apbbox.py");
    let mut macros = 0;
    let mut outlines = 0;
    for layer in [
        OutLayer::Copper(0),
        OutLayer::Mask(tr_model::Side::Top),
        OutLayer::Copper(3),
    ] {
        let mut img = layer_image(&board, layer);
        let bytes = tr_out::gerber::write_gerber(&mut img, &board, &Default::default());
        let path = dir.join("l.gbr");
        std::fs::write(&path, bytes).unwrap();
        let out = Command::new("python3")
            .arg("-I")
            .arg(script)
            .arg(&path)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        for l in String::from_utf8(out.stdout).unwrap().lines() {
            let v: Vec<&str> = l.split(' ').collect();
            let d: usize = v[0][1..].parse().unwrap();
            let (w, h): (f64, f64) = (v[1].parse().unwrap(), v[2].parse().unwrap());
            let (shape, _) = img.apertures.list[d - 10];
            if matches!(
                shape,
                tr_out::gerber::ApShape::RoundRect { .. }
                    | tr_out::gerber::ApShape::RotRect { .. }
                    | tr_out::gerber::ApShape::RotObround { .. }
            ) {
                macros += 1;
            }
            if matches!(shape, tr_out::gerber::ApShape::Outline(_)) {
                outlines += 1;
            }
            let (ew, eh) = ap_bbox(shape, &img.apertures.outlines);
            assert!(
                (w - ew).abs() <= 2.0 && (h - eh).abs() <= 2.0,
                "D{d} {shape:?}: got {w}x{h}, expected {ew}x{eh}"
            );
        }
    }
    assert!(macros >= 3, "all three macros must be exercised");
    assert!(
        outlines >= 3,
        "chamfered, octagon and custom outline macros must be exercised"
    );
}

/// IPC-D-356A: gerbonara's reader recovers every pad and via with full net names (aliases resolved), designator,
/// pin, position (µm), hole, plating and access layer – compared with values computed from the model here.
#[test]
fn gerbonara_ipc356() {
    if !have_gerbonara() {
        assert!(
            std::env::var("TR_OUT_REQUIRE_GERBONARA").is_err(),
            "gerbonara required but not installed"
        );
        return;
    }
    let board = synth_board(5, 6, 3000);
    let out = tr_out::netlist::ipc356(&board);
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("gerbonara_ipc");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("netlist.ipc");
    std::fs::write(&path, &out.bytes).unwrap();
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/gerbonara_ipc.py");
    let o = Command::new("python3")
        .arg("-I")
        .arg(script)
        .arg(&path)
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let mut got: Vec<String> = String::from_utf8(o.stdout)
        .unwrap()
        .lines()
        .map(|l| l.to_string())
        .collect();

    let um = |c: tr_model::Coord| ((c as f64) / 100_000.0).round() as i64;
    let n = board.copper_count();
    // a net of one pad or via is N/C
    let mut points = std::collections::HashMap::new();
    let pads = board.pads().iter().map(|p| p.net);
    for id in pads.chain(board.vias().iter().map(|v| v.net)).flatten() {
        *points.entry(id).or_insert(0) += 1;
    }
    let name = |id: Option<tr_model::NetId>| {
        let joined = id.filter(|i| points[i] > 1);
        joined.and_then(|_| board.net_name(id)).unwrap_or("N/C")
    };
    let mut want: Vec<String> = Vec::new();
    for p in board.pads().iter() {
        let net = name(p.net);
        let des = p
            .component
            .and_then(|c| board.component(c))
            .map(|c| c.designator.as_str())
            .unwrap_or("");
        let (x, y, hole, plated, access) = match &p.hole {
            Some(h) => {
                let c = p.position + h.offset.rotated(tr_model::Point::ORIGIN, p.rotation);
                (
                    c.x,
                    c.y,
                    um(h.diameter).to_string(),
                    if h.plated { "P" } else { "U" },
                    0,
                )
            }
            None => {
                let tr_model::PadStack::Smd {
                    layer: tr_model::Layer::Copper(li),
                    shape,
                } = &p.stack
                else {
                    unreachable!()
                };
                let off = match shape {
                    tr_model::PadShape::Simple { offset, .. } => *offset,
                    _ => tr_model::Point::ORIGIN,
                };
                let c = p.position + off.rotated(tr_model::Point::ORIGIN, p.rotation);
                (c.x, c.y, String::new(), "-", li + 1)
            }
        };
        want.push(format!(
            "{net}|{des}|{}|{}|{}|{hole}|{plated}|{access}",
            p.name,
            um(x),
            um(y)
        ));
    }
    for v in board.vias().iter() {
        let net = name(v.net);
        let (a, b) = (v.from.min(v.to), v.from.max(v.to));
        let access = if v.is_through(n) {
            0
        } else if a == 0 {
            1
        } else if b + 1 == n {
            n
        } else {
            a + 1
        };
        want.push(format!(
            "{net}|VIA||{}|{}|{}|P|{access}",
            um(v.position.x),
            um(v.position.y),
            um(v.hole)
        ));
    }
    // Compare the first 8 fields (size / rotation / mask are covered by the exact-text unit test).
    for g in &mut got {
        *g = g.split('|').take(8).collect::<Vec<_>>().join("|");
    }
    got.sort();
    want.sort();
    assert_eq!(got.len(), want.len());
    assert!(
        got.iter().any(|l| l.starts_with("A,B*C|")),
        "net name with special characters via alias"
    );
    assert_eq!(got, want);
    assert!(out.clamped.is_empty(), "{:?}", out.clamped);
}

/// Plane semantics through the independent reader: gerbonara renders the plane Gerber (polarity runs, donut
/// relief, anti-pad, pull-back) to SVG; tests/plane_svg_probe.py samples it at known board points.
#[test]
fn plane_rendered_by_gerbonara() {
    if !have_gerbonara() {
        assert!(std::env::var("TR_OUT_REQUIRE_GERBONARA").is_err());
        return;
    }
    let b = tr_out::synth::plane_test_board();
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("plane_svg");
    std::fs::create_dir_all(&dir).unwrap();
    let f = fabrication_set(&b, &Default::default())
        .into_iter()
        .find(|f| f.name == "copper_l2.gbr")
        .unwrap();
    let path = dir.join(&f.name);
    std::fs::write(&path, &f.bytes).unwrap();
    // (x, y, expected b/w): relief r_in 0.658 / r_out 0.912 mm with 0.254 mm spokes at 45/135/225/315°,
    // anti-pad r 0.658 mm, pull-back 0.508 mm.
    let probes = [
        (5.0, 5.0, 'b'),
        (5.8, 5.0, 'w'),
        (5.55, 5.55, 'b'),
        (5.56, 4.44, 'b'),
        (5.28, 5.78, 'w'),
        (6.5, 5.0, 'b'),
        (15.0, 5.0, 'w'),
        (15.4, 5.0, 'w'),
        (16.0, 5.0, 'b'),
        (0.2, 5.0, 'w'),
        (1.0, 5.0, 'b'),
        (10.0, 9.8, 'w'),
    ];
    let out = Command::new("python3")
        .arg("-I")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/plane_svg_probe.py"
        ))
        .arg(&path)
        .args(probes.iter().map(|(x, y, _)| format!("{x},{y}")))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let got: Vec<char> = String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .map(|s| s.chars().next().unwrap())
        .collect();
    let want: Vec<char> = probes.iter().map(|p| p.2).collect();
    assert_eq!(got, want, "probes {probes:?}");
}
