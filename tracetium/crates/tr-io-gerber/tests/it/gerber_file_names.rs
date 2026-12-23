//! Every Gerber file's name matches the layer it contains, for any copper count and any order of signal and plane
//! layers in the stack: the file function read back from `copper_l<i>.gbr` is copper layer i (Top / Inr / Bot,
//! Signal / Plane), the file holds the track drawn on that layer and no other, and the mask / paste / legend files of
//! each side hold that side's objects only. The Gerber job file lists each file with the same function.

use tr_io_gerber::{read_gerber, GShape, Image};
use tr_model::{mm, Board, CopperKind, Layer, PadShape, Point, Rect, Side, StackEntry, Stackup};
use tr_out::gerber::GerberOptions;
use tr_out::OutFile;

/// `planes` = 0-based copper indices made plane layers.
fn board(n: u8, planes: &[u8]) -> Board {
    let mut st = Stackup::simple(n, mm(1.6));
    let mut i = 0u8;
    for e in st.entries.iter_mut() {
        if let StackEntry::Copper { kind, .. } = e {
            if planes.contains(&i) {
                *kind = CopperKind::Plane;
            }
            i += 1;
        }
    }
    let mut b = Board::builder(n, mm(1.6));
    b.stackup(st);
    b.outline_rect(Rect::new(Point::ORIGIN, Point::mm(40.0, 30.0)));
    let s = b.net("S");
    for i in 0..n {
        if !planes.contains(&i) {
            // one track per signal layer, at y = layer number (mm)
            let y = (i + 1) as f64;
            b.add_track(
                Layer::Copper(i),
                Point::mm(2.0, y),
                Point::mm(6.0, y),
                mm(0.2),
                Some(s),
            );
        }
    }
    let top = b.add_component("U1", "X", Point::mm(20.0, 15.0), 0.0, Side::Top);
    b.add_smd_pad(
        Some(top),
        "1",
        Point::mm(20.0, 15.0),
        Layer::Copper(0),
        PadShape::rect(mm(1.0), mm(1.0)),
        Some(s),
    );
    if n > 1 {
        let bot = b.add_component("U2", "X", Point::mm(30.0, 15.0), 0.0, Side::Bottom);
        b.add_smd_pad(
            Some(bot),
            "1",
            Point::mm(30.0, 15.0),
            Layer::Copper(n - 1),
            PadShape::rect(mm(1.0), mm(1.0)),
            Some(s),
        );
    }
    b.add_text(
        Layer::Overlay(Side::Top),
        Point::mm(20.0, 25.0),
        mm(1.0),
        "TOP",
    );
    b.add_text(
        Layer::Overlay(Side::Bottom),
        Point::mm(30.0, 25.0),
        mm(1.0),
        "BOT",
    );
    b.build()
}

fn read(files: &[OutFile], name: &str) -> Image {
    let f = files
        .iter()
        .find(|f| f.name == name)
        .unwrap_or_else(|| panic!("{name} not written"));
    read_gerber(&f.bytes, mm(0.001))
}

/// y (mm, rounded) of every line in the file.
fn track_ys(img: &Image) -> Vec<i64> {
    img.objects
        .iter()
        .filter_map(|o| match o.shape {
            GShape::Line { a, b, .. } if a.y == b.y => {
                Some((a.y as f64 / mm(1.0) as f64).round() as i64)
            }
            _ => None,
        })
        .collect()
}

/// Whether any object of the file lies within 3 mm of x (mm).
fn has_object_near_x(img: &Image, x: f64) -> bool {
    let near = |p: Point| (p.x - mm(x)).abs() < mm(3.0);
    img.objects.iter().any(|o| match &o.shape {
        GShape::Flash { at, .. } => near(*at),
        GShape::Line { a, .. } | GShape::Arc { start: a, .. } => near(*a),
        GShape::Region(c) => c.vertices.first().is_some_and(|v| near(v.p)),
    })
}

fn check(n: u8, planes: &[u8]) -> Vec<String> {
    let bd = board(n, planes);
    let files = tr_out::fabrication_set(&bd, &GerberOptions::default());
    let mut bad = Vec::new();
    let tag = format!("{n} layers, planes {planes:?}");
    for i in 0..n {
        let name = format!("copper_l{}.gbr", i + 1);
        let img = read(&files, &name);
        let pos = if i == 0 {
            "Top"
        } else if i + 1 == n {
            "Bot"
        } else {
            "Inr"
        };
        let kind = if planes.contains(&i) {
            "Plane"
        } else {
            "Signal"
        };
        let want = format!("Copper,L{},{pos},{kind}", i + 1);
        if img.file_function.as_deref() != Some(want.as_str()) {
            bad.push(format!(
                "{tag}: {name} has function {:?}, expected {want}",
                img.file_function
            ));
        }
        if !planes.contains(&i) {
            let ys = track_ys(&img);
            if ys != [i as i64 + 1] {
                bad.push(format!(
                    "{tag}: {name} holds the tracks of layers {ys:?}, expected [{}]",
                    i + 1
                ));
            }
        }
    }
    let sides: &[(Side, &str, &str, f64, f64)] = if n > 1 {
        &[
            (Side::Top, "top", "Top", 20.0, 30.0),
            (Side::Bottom, "bot", "Bot", 30.0, 20.0),
        ]
    } else {
        &[(Side::Top, "top", "Top", 20.0, 30.0)]
    };
    for &(_, file, side, own_x, other_x) in sides {
        for (prefix, function) in [
            ("mask", "Soldermask"),
            ("paste", "Paste"),
            ("silk", "Legend"),
        ] {
            let name = format!("{prefix}_{file}.gbr");
            let img = read(&files, &name);
            let want = format!("{function},{side}");
            if img.file_function.as_deref() != Some(want.as_str()) {
                bad.push(format!(
                    "{tag}: {name} has function {:?}, expected {want}",
                    img.file_function
                ));
            }
            if !has_object_near_x(&img, own_x) {
                bad.push(format!("{tag}: {name} misses its own side's object"));
            }
            if n > 1 && has_object_near_x(&img, other_x) {
                bad.push(format!("{tag}: {name} holds the other side's object"));
            }
        }
    }
    if read(&files, "profile.gbr").file_function.as_deref() != Some("Profile,NP") {
        bad.push(format!("{tag}: profile.gbr is not the profile"));
    }
    // the job file names every layer file with the function that file declares
    let job = tr_out::gbrjob::gerber_job(&bd, &files, &GerberOptions::default());
    let job = String::from_utf8_lossy(&job.bytes).into_owned();
    for f in files.iter().filter(|f| f.name.ends_with(".gbr")) {
        let Some(ff) = read_gerber(&f.bytes, mm(0.001)).file_function else {
            continue;
        };
        let Some(at) = job.find(&format!("\"{}\"", f.name)) else {
            bad.push(format!("{tag}: job file does not list {}", f.name));
            continue;
        };
        // the FileFunction of the entry follows its path within the same object
        let entry = &job[at..job[at..].find('}').map_or(job.len(), |e| at + e)];
        if !entry.contains(&format!("\"{ff}\"")) {
            bad.push(format!(
                "{tag}: job entry of {} lacks its function {ff}: {entry}",
                f.name
            ));
        }
    }
    bad
}

#[test]
fn every_gerber_file_name_matches_the_layer_it_contains() {
    let mut bad = Vec::new();
    for (n, planes) in [
        (1u8, &[][..]),
        (2, &[]),
        (4, &[1, 2]),
        (6, &[1, 4]),
        (6, &[2]),
        (8, &[1, 3, 6]),
    ] {
        bad.extend(check(n, planes));
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
