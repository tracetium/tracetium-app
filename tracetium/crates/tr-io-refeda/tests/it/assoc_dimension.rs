//! QUEUE Q-076 (P-pcb-0415, P-pcb-0416): associative linear dimensions follow the pads / tracks they reference
//! (regenerated, references kept, saved in place of their records), and Properties › Rotation turns a free linear
//! dimension (style kept, line at the same distance from the references' middle). Sample board
//! `Dimensions/Dimensions.PcbDoc` of the sample project.
use tr_io_refeda::pcbdoc::{
    dimension_record_now, follow_associative, new_linear_dimension, read_pcbdoc_bytes,
    rotate_linear_dimension,
};
use tr_io_refeda::pcbwrite::write_pcbdoc;
use tr_model::{mil, BoardBuilder, Layer, ObjectId, Point};

fn sample(tag: &str) -> Vec<u8> {
    let dir = std::env::temp_dir().join(format!("tr_assocdim_{tag}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    tr_io_refeda::sample::write_dimensions_project(&dir).unwrap();
    let b = std::fs::read(dir.join("Dimensions").join("Dimensions.PcbDoc")).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    b
}

fn get(rec: &[(String, String)], k: &str) -> String {
    rec.iter()
        .find(|(kk, _)| kk == k)
        .map(|(_, v)| v.clone())
        .unwrap_or_default()
}

#[test]
fn associative_dimensions_follow_moved_pads_and_tracks() {
    let bytes = sample("follow");
    let (board, _) = read_pcbdoc_bytes("d", &bytes).unwrap();
    assert_eq!(board.dimensions().len(), 2);
    assert!(board.dimension_is_associative(0) && board.dimension_is_associative(1));
    let text =
        |b: &tr_model::Board, k: usize| b.dimensions()[k].text.as_ref().unwrap().text.clone();
    assert_eq!(text(&board, 0), "12.70mm");
    assert_eq!(text(&board, 1), "12.70mm");
    // nothing moved: nothing to follow
    assert!(follow_associative(&board, &board).is_empty());

    // the track's end alone 200 mil left (start stays): the second reference follows the end
    let t = board.tracks().iter().next().unwrap().id;
    let mut bb = BoardBuilder::from_board(board.clone());
    if let Some(tr) = bb.track_mut(t) {
        tr.end = Point::mil(600.0, 300.0);
    }
    let f = follow_associative(&board, &bb.build());
    assert_eq!(f.len(), 1);
    let (d1, r1) = (&f[0].dimension, &f[0].record);
    assert_eq!(f[0].index, 1);
    assert_eq!(d1.text.as_ref().unwrap().text, "7.62mm");
    assert_eq!(get(r1, "REFERENCE0POINTX"), "300mil");
    assert_eq!(get(r1, "REFERENCE1POINTX"), "600mil");
    assert_eq!(get(r1, "REFERENCE1ANCHOR"), "2");

    // pad A2 100 mil right, the whole track 50 mil down: both dimensions follow
    let a2 = board.pads().iter().find(|p| p.name == "A2").unwrap().id;
    let mut bb = BoardBuilder::from_board(board.clone());
    bb.translate(ObjectId::from(a2), Point::new(mil(100.0), 0));
    bb.translate(ObjectId::from(t), Point::new(0, mil(-50.0)));
    let after = bb.build();
    let f = follow_associative(&board, &after);
    assert_eq!(f.len(), 2, "both dimensions follow");
    let (d0, r0) = (&f[0].dimension, &f[0].record);
    assert_eq!(f[0].index, 0);
    assert_eq!(d0.text.as_ref().unwrap().text, "15.24mm");
    assert_eq!(get(r0, "REFERENCE1POINTX"), "900mil");
    assert_eq!(get(r0, "REFERENCE0POINTX"), "300mil");
    assert_eq!(
        get(r0, "REFERENCE1OBJECTSTRING"),
        "Pad",
        "still associative"
    );
    assert_eq!(get(r0, "Y1"), "750mil", "the dimension line stays");
    let (d1, r1) = (&f[1].dimension, &f[1].record);
    assert_eq!(d1.text.as_ref().unwrap().text, "12.70mm");
    assert_eq!(get(r1, "REFERENCE0POINTY"), "250mil");
    assert_eq!(get(r1, "Y1"), "200mil");

    // replaced in the board and saved: the records are written in place and read back equal
    let mut bb = BoardBuilder::from_board(after);
    for f in f {
        assert!(bb.replace_dimension(f.index, f.dimension, f.record));
    }
    let edited = bb.build();
    let out = std::env::temp_dir().join(format!("tr_assocdim_{}.PcbDoc", std::process::id()));
    write_pcbdoc(&edited, &bytes, &out).unwrap();
    let f1 = std::fs::read(&out).unwrap();
    let _ = std::fs::remove_file(&out);
    let (b1, _) = read_pcbdoc_bytes("d", &f1).unwrap();
    assert_eq!(b1.dimensions().len(), 2);
    assert!(b1.dimension_is_associative(0));
    assert_eq!(text(&b1, 0), "15.24mm");
    assert_eq!(text(&b1, 1), "12.70mm");
    assert_eq!(
        b1.dimensions(),
        edited.dimensions(),
        "read back as generated"
    );
    let rec = dimension_record_now(&b1, 0).unwrap();
    assert_eq!(get(&rec, "REFERENCE1POINTX"), "900mil");
}

#[test]
fn rotation_turns_a_free_linear_dimension_and_keeps_its_style() {
    let (board, _) = read_pcbdoc_bytes("d", &sample("rot")).unwrap();
    let mut bb = BoardBuilder::from_board(board.clone());
    // a free dimension (0,0) – (400,300) mil: 400 mil horizontal, line 100 mil below the points' middle
    let (d, r) = new_linear_dimension(
        &board,
        Layer::Mechanical(1),
        Point::mil(0.0, 0.0),
        Point::mil(400.0, 300.0),
        Point::mil(200.0, 50.0),
        0.0,
    )
    .unwrap();
    let k = bb.add_dimension(d, r);
    let b0 = bb.build();
    // precision 1 (a style key the rotation keeps)
    let (dp, rp) =
        tr_io_refeda::pcbdoc::edit_dimension(&b0, k, &[("TEXTPRECISION".into(), "1".into())])
            .unwrap();
    let mut bb = BoardBuilder::from_board(b0);
    bb.replace_dimension(k, dp, rp);
    let b = bb.build();
    let (d90, r90) = rotate_linear_dimension(&b, k, 90.0).expect("vertical");
    assert_eq!(
        d90.text.as_ref().unwrap().text,
        "7.6mm",
        "300 mil along y, precision kept"
    );
    let deg = |r: &[(String, String)], k: &str| get(r, k).trim().parse::<f64>().unwrap();
    assert_eq!(deg(&r90, "ANGLE"), 90.0);
    assert_eq!(deg(&r90, "TEXT1ANGLE"), 90.0);
    assert_eq!(get(&r90, "TEXTPRECISION"), "1");
    // the line keeps its distance (100 mil) from the middle (200, 150): now at x = 300
    assert_eq!(get(&r90, "X1"), "300mil");
    let (d45, r45) = rotate_linear_dimension(&b, k, 45.0).expect("45°");
    let v: f64 = d45
        .text
        .as_ref()
        .unwrap()
        .text
        .trim_end_matches("mm")
        .parse()
        .unwrap();
    assert!((v - 700.0 / 2f64.sqrt() * 0.0254).abs() < 0.06, "{v}");
    assert_eq!(deg(&r45, "TEXT1ANGLE"), 45.0);
    // turned back to 0°: the original measurement
    let mut bb = BoardBuilder::from_board(b.clone());
    bb.replace_dimension(k, d45, r45);
    let b45 = bb.build();
    let (d0, _) = rotate_linear_dimension(&b45, k, 0.0).unwrap();
    assert_eq!(d0.text.as_ref().unwrap().text, "10.2mm");
    // the line through the references' middle at 90° for points on one vertical: no length → refused
    let (dz, rz) = new_linear_dimension(
        &board,
        Layer::Mechanical(1),
        Point::mil(0.0, 0.0),
        Point::mil(400.0, 0.0),
        Point::mil(200.0, 100.0),
        0.0,
    )
    .unwrap();
    let mut bb = BoardBuilder::from_board(board);
    bb.add_dimension(dz, rz);
    let bz = bb.build();
    assert!(rotate_linear_dimension(&bz, bz.dimensions().len() - 1, 90.0).is_none());
}
