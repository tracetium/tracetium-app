//! Slots of pads set in this program, from the saved board file to the drill file: routed from end to end where the
//! drawing of the part has them. The ends are worked out here by hand.
use tr_model::units::mm;
use tr_model::{BoardBuilder, Hole, HoleKind, PadShape, PadShapeKind, Point};
use tr_out::excellon::{drill_sets, write_excellon, Span};

#[test]
fn saved_slots_are_routed_from_end_to_end() {
    let dir = std::env::temp_dir().join(format!("tr_out_saved_slots_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Slots.PcbDoc");
    let blank = tr_io_refeda::blank::blank_pcbdoc_bytes().unwrap();
    let read = |bytes: &[u8]| {
        tr_io_refeda::pcbdoc::read_pcbdoc_bytes("t", bytes)
            .unwrap()
            .0
    };
    let mut b = BoardBuilder::from_board(read(&blank));
    // lengths as the file holds them, in 1/10000 mil
    let len = |v: f64| tr_model::units::file_len(mm(v));
    // 0.6 mm wide, 1.6 mm long: the tool goes 0.5 mm to both sides of the middle
    for (x, pad, slot, plated) in [
        (10.0, 0.0, 90.0, true),
        (20.0, 0.0, 0.0, true),
        (30.0, 90.0, 90.0, true),
        (40.0, 0.0, 90.0, false),
    ] {
        let shape = PadShape::Simple {
            kind: PadShapeKind::Round,
            size_x: len(2.0),
            size_y: len(2.2),
            offset: Point::ORIGIN,
        };
        let hole = Hole {
            kind: HoleKind::Slot {
                length: len(1.6),
                rotation: slot,
            },
            ..Hole::round(len(0.6), plated)
        };
        let id = b.add_th_pad(None, "S", Point::new(len(x), len(20.0)), shape, hole, None);
        b.pad_mut(id).unwrap().rotation = pad;
    }
    std::fs::write(&path, &blank).unwrap();
    tr_io_refeda::pcbwrite::write_pcbdoc(&b.build(), &blank, &path).unwrap();
    let board = read(&std::fs::read(&path).unwrap());
    let _ = std::fs::remove_dir_all(&dir);

    let routed = |span: Span| -> (Vec<String>, Vec<[f64; 4]>) {
        let set = drill_sets(&board).into_iter().find(|s| s.span == span);
        let text = write_excellon(&set.unwrap(), 2, &Default::default());
        let text = String::from_utf8(text).unwrap();
        let place = |l: &str, code: &str| -> Option<[f64; 2]> {
            let (x, y) = l.strip_prefix(code)?.strip_prefix('X')?.split_once('Y')?;
            Some([x.parse().ok()?, y.parse().ok()?])
        };
        let lines: Vec<&str> = text.lines().collect();
        let from = lines.iter().filter_map(|l| place(l, "G00"));
        let to = lines.iter().filter_map(|l| place(l, "G01"));
        let mut ends: Vec<[f64; 4]> = from
            .zip(to)
            .map(|(a, b)| if a <= b { [a, b] } else { [b, a] })
            .map(|[a, b]| [a[0], a[1], b[0], b[1]])
            .collect();
        ends.sort_by(|a, b| a[0].total_cmp(&b[0]));
        let tools = lines
            .iter()
            .filter(|l| l.starts_with('T') && l.contains('C'));
        (tools.map(|l| l.to_string()).collect(), ends)
    };
    let check = |span: Span, want: &[[f64; 4]]| {
        let (tools, ends) = routed(span);
        assert_eq!(tools.len(), 1, "{tools:?}");
        let d: f64 = tools[0].split_once('C').unwrap().1.parse().unwrap();
        assert!((d - 0.6).abs() < 1e-5, "{tools:?}");
        assert_eq!(ends.len(), want.len(), "{ends:?}");
        for (g, w) in ends.iter().flatten().zip(want.iter().flatten()) {
            assert!((g - w).abs() < 1e-5, "{ends:?}");
        }
    };
    check(
        Span::Pth,
        &[
            [10.0, 19.5, 10.0, 20.5],
            [19.5, 20.0, 20.5, 20.0],
            [29.5, 20.0, 30.5, 20.0],
        ],
    );
    check(Span::Npth, &[[40.0, 19.5, 40.0, 20.5]]);
}
