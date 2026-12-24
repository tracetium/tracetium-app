//! Sizes given in millimetres after save → open of a `.kicad_pcb`: the file stores millimetres down to 1 nm, so every
//! value a user types comes back unchanged.
use tr_io_kicad::pcb_read::{read_pcb_bytes, BoardFile};
use tr_io_kicad::pcb_write::patch;
use tr_model::units::{mm, Point};
use tr_model::{BoardBuilder, Layer};

fn board() -> BoardFile {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/board7/board.kicad_pcb");
    read_pcb_bytes("board", std::fs::read(p).unwrap()).unwrap()
}

#[test]
fn rectangles_and_tracks_given_in_mm_keep_their_size_after_save_and_open() {
    let f = board();
    let had = f.board.regions().iter().count();
    let mut b = BoardBuilder::from_board(f.board.clone());
    let top = Layer::Copper(0);
    let sizes = [
        (5.0, 3.0, 0.25),
        (0.1, 0.05, 0.1),
        (1.6, 0.8, 0.2),
        (2.54, 1.27, 0.254),
        (12.345, 6.789, 0.333),
        (7.000001, 0.300001, 0.100001),
    ];
    for (i, (w, h, t)) in sizes.into_iter().enumerate() {
        let at = Point::mm(15.1, 10.3 * (i + 1) as f64);
        b.add_fill(top, at, at + Point::mm(w, h), 0.0, None);
        b.add_track(top, at, at + Point::mm(w, 0.0), mm(t), None);
    }
    let text = patch(&f, &b.build()).unwrap().text;
    let again = read_pcb_bytes("board", text.into_bytes()).unwrap().board;
    // a filled rectangle reads back as a region; its bounding box is the rectangle
    assert_eq!(again.regions().iter().count(), had + sizes.len());
    for (i, (w, h, t)) in sizes.into_iter().enumerate() {
        let at = Point::mm(15.1, 10.3 * (i + 1) as f64);
        let rect = again
            .regions()
            .iter()
            .map(|r| r.shape.bbox())
            .find(|r| r.min == at)
            .unwrap_or_else(|| panic!("rectangle {i} at {at:?}"));
        assert_eq!((rect.width(), rect.height()), (mm(w), mm(h)), "{i}");
        let track = again
            .tracks()
            .iter()
            .find(|t| t.start == at)
            .unwrap_or_else(|| panic!("track {i} at {at:?}"));
        assert_eq!((track.end, track.width), (at + Point::mm(w, 0.0), mm(t)));
    }
}
