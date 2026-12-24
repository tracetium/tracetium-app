//! Sizes given in millimetres after save → open of a PcbDoc. The file stores 1e-4 mil steps (254 units = 2.54 nm):
//! the editor puts every length on that grid first (`file_len`), and from then on not one unit may change.
use tr_model::units::{file_len, mm, Point};
use tr_model::{BoardBuilder, Layer};

/// (width, height) of a rectangle and the width of a track, in mm: whole steps of the file and values between them.
const SIZES: [(f64, f64, f64); 6] = [
    (2.54, 1.27, 0.254),
    (5.0, 3.0, 0.25),
    (0.1, 0.05, 0.1),
    (1.6, 0.8, 0.2),
    (12.345, 6.789, 0.333),
    (100.0, 0.15, 0.127),
];

#[test]
fn rectangles_and_tracks_given_in_mm_keep_their_size_after_save_and_open() {
    let dir = std::env::temp_dir().join(format!("tr_mm_rt_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Board.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&path).unwrap();
    let (board, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    let (fills, tracks) = (board.fills().iter().count(), board.tracks().iter().count());
    let template = std::fs::read(&path).unwrap();
    let mut b = BoardBuilder::from_board(board);
    let top = Layer::Copper(0);
    let mut want = Vec::new();
    for (i, (w, h, t)) in SIZES.into_iter().enumerate() {
        let at = Point::new(file_len(mm(3.3)), file_len(mm(10.1 * (i + 1) as f64)));
        let [w, h, t] = [w, h, t].map(|v| {
            // the grid moves a value by half a step at most: 1.27 nm
            assert!((file_len(mm(v)) - mm(v)).abs() <= 127, "{v}");
            file_len(mm(v))
        });
        b.add_fill(top, at, at + Point::new(w, h), 0.0, None);
        b.add_track(top, at, at + Point::new(w, 0), t, None);
        want.push((at, w, h, t));
    }
    tr_io_refeda::pcbwrite::write_pcbdoc(&b.build(), &template, &path).unwrap();
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let got: Vec<_> = back
        .fills()
        .iter()
        .skip(fills)
        .zip(back.tracks().iter().skip(tracks))
        .map(|(f, t)| {
            let size = f.corner2 - f.corner1;
            assert_eq!(
                (t.start, t.end - t.start),
                (f.corner1, Point::new(size.x, 0))
            );
            (f.corner1, size.x, size.y, t.width)
        })
        .collect();
    assert_eq!(got, want);
}
