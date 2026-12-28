//! Files written by the output writers (tr-out) read back by this crate.

use tr_io_gerber::{read_excellon, read_gerber, DrillHit, GShape};
use tr_model::{mm, Hole, HoleKind, Layer, PadShape, Point, Side};

fn board() -> tr_model::Board {
    let mut b = tr_model::Board::builder(2, mm(1.6));
    let gnd = b.net("GND");
    let sig = b.net("A,B");
    b.add_track(
        Layer::Copper(0),
        Point::mm(1.0, 1.0),
        Point::mm(5.0, 1.0),
        mm(0.25),
        Some(sig),
    );
    b.add_arc(
        Layer::Copper(0),
        Point::mm(5.0, 2.0),
        mm(1.0),
        270.0,
        360.0,
        mm(0.2),
        Some(sig),
    );
    b.add_via(Point::mm(6.0, 2.0), mm(0.6), mm(0.3), Some(sig));
    let c = b.add_component("J1", "X", Point::mm(2.0, 4.0), 0.0, Side::Top);
    let mut slot = Hole::round(mm(0.8), true);
    slot.kind = HoleKind::Slot {
        length: mm(2.0),
        rotation: 0.0,
    };
    b.add_th_pad(
        Some(c),
        "1",
        Point::mm(2.0, 4.0),
        PadShape::rect(mm(1.5), mm(2.6)),
        slot,
        Some(gnd),
    );
    b.add_smd_pad(
        Some(c),
        "2",
        Point::mm(4.0, 4.0),
        Layer::Copper(0),
        PadShape::round(mm(1.0)),
        Some(gnd),
    );
    b.build()
}

#[test]
fn copper_layer_reads_back() {
    let bd = board();
    let mut img = tr_out::image::layer_image(&bd, tr_out::image::OutLayer::Copper(0));
    let bytes =
        tr_out::gerber::write_gerber(&mut img, &bd, &tr_out::gerber::GerberOptions::default());
    let g = read_gerber(&bytes, mm(0.001));
    assert!(g.notes.is_empty(), "{:?}", g.notes);
    assert_eq!(g.file_function.as_deref(), Some("Copper,L1,Top,Signal"));
    assert!(g.has_nets);
    let lines: Vec<_> = g
        .objects
        .iter()
        .filter(|o| matches!(o.shape, GShape::Line { .. }))
        .collect();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].net.as_deref(), Some("A,B"));
    match lines[0].shape {
        GShape::Line { ap, a, b } => {
            assert_eq!((a, b), (Point::mm(1.0, 1.0), Point::mm(5.0, 1.0)));
            assert_eq!(g.apertures[&ap].circle_d(), Some(mm(0.25)));
        }
        _ => unreachable!(),
    }
    let arcs = g
        .objects
        .iter()
        .filter(|o| matches!(o.shape, GShape::Arc { .. }))
        .count();
    assert_eq!(arcs, 1);
    let flashes: Vec<_> = g
        .objects
        .iter()
        .filter(|o| matches!(o.shape, GShape::Flash { .. }))
        .collect();
    assert_eq!(flashes.len(), 3, "via, through pad, SMD pad");
    assert!(flashes
        .iter()
        .all(|o| o.component.as_deref() == o.pad.as_ref().map(|p| p.0.as_str())));
    let pads: Vec<_> = flashes.iter().filter_map(|o| o.pad.clone()).collect();
    assert!(
        pads.contains(&("J1".to_string(), "2".to_string())),
        "{pads:?}"
    );
}

#[test]
fn drill_files_read_back() {
    let bd = board();
    let opts = tr_out::gerber::GerberOptions::default();
    let sets = tr_out::excellon::drill_sets(&bd);
    let pth = tr_out::excellon::write_excellon(&sets[0], 2, &opts);
    let f = read_excellon(&pth);
    assert!(f.notes.is_empty(), "{:?}", f.notes);
    assert_eq!(f.plated(), Some(true));
    assert_eq!(f.span(), Some((1, 2)));
    let drills: Vec<_> = f
        .hits
        .iter()
        .filter(|h| matches!(h, DrillHit::Drill { .. }))
        .collect();
    assert_eq!(drills.len(), 1);
    let slots: Vec<_> = f
        .hits
        .iter()
        .filter(|h| matches!(h, DrillHit::Slot { .. }))
        .collect();
    assert_eq!(slots.len(), 1);
    if let DrillHit::Slot { tool, a, b } = slots[0] {
        assert_eq!(f.tools[tool].diameter, Some(mm(0.8)));
        assert_eq!((a.y, b.y), (mm(4.0), mm(4.0)));
        assert_eq!((b.x - a.x).abs(), mm(1.2));
    }
    let via = f
        .tools
        .values()
        .find(|t| t.diameter == Some(mm(0.3)))
        .unwrap();
    assert!(via.function.as_deref().unwrap().ends_with("ViaDrill"));
}

/// Plain Gerber is the same picture: every object, aperture and polarity of the X2 file, without what the attributes
/// say about them.
#[test]
fn plain_gerber_reads_back_to_the_objects_of_the_x2_file() {
    let bd = tr_out::synth::synth_board(7, 6, 1500);
    let set = |attributes| {
        let opts = tr_out::gerber::GerberOptions {
            attributes,
            ..Default::default()
        };
        tr_out::fabrication_set(&bd, &opts)
    };
    let mut objects = 0;
    for (x2, plain) in set(true).iter().zip(&set(false)) {
        if !x2.name.ends_with(".gbr") {
            continue;
        }
        let mut want = read_gerber(&x2.bytes, mm(0.001));
        let got = read_gerber(&plain.bytes, mm(0.001));
        assert!(got.file_function.is_none() && !got.has_nets, "{}", x2.name);
        want.file_function = None;
        want.has_nets = false;
        want.negative = false;
        for o in &mut want.objects {
            (o.net, o.pad, o.component, o.function) = (None, None, None, None);
        }
        for a in want.apertures.values_mut() {
            a.function = None;
        }
        assert!(got == want, "{}: the plain file differs", x2.name);
        objects += got.objects.len();
    }
    assert!(objects > 5000, "{objects}");
}

/// A drill file that lost its header keeps every hit; what the header said is noted as unknown.
#[test]
fn a_drill_file_without_its_header_keeps_every_hit() {
    let bd = tr_out::synth::synth_board(7, 6, 1500);
    let opts = tr_out::gerber::GerberOptions::default();
    for set in tr_out::excellon::drill_sets(&bd) {
        let bytes = tr_out::excellon::write_excellon(&set, 6, &opts);
        let text = String::from_utf8(bytes).unwrap();
        // the writer always states the units, and every coordinate has its decimal point
        let (header, body) = text.split_once("%\n").unwrap();
        assert!(header.contains("\nMETRIC\n"), "{header}");
        let full = read_excellon(text.as_bytes());
        assert!(full.notes.is_empty(), "{:?}", full.notes);
        if full.hits.is_empty() {
            continue;
        }
        assert!(tr_io_gerber::looks_like_excellon(body.as_bytes()));
        let cut = read_excellon(body.as_bytes());
        assert_eq!(cut.hits.len(), full.hits.len());
        assert!(cut.tools.keys().eq(full.tools.keys()));
        assert!(cut.tools.values().all(|t| t.diameter.is_none()));
        let mut want: Vec<String> = full
            .tools
            .keys()
            .map(|t| {
                let n = full.hits.iter().filter(|h| h.tool() == *t).count();
                let hits = if n == 1 { "hit" } else { "hits" };
                format!("tool T{t} diameter unknown ({n} {hits})")
            })
            .collect();
        want.push("units / format assumed (inch, 2.4 TZ)".into());
        want.sort();
        assert_eq!(cut.notes.lines(), want);
    }
}
