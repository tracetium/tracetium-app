//! Q-121 part 2 – hatched and outline-only polygon pours are saved by the PcbDoc writer in the form measured in RefEDA
//! (N-051, tests-local/refeda-session/N051_Polygons6.txt): HATCHSTYLE 90Degree / 45Degree / Vertical / Horizontal /
//! None, TRACKWIDTH (+ GRIDSIZE of a lattice), no region; the copper = Tracks6 records carrying the polygon index
//! (= record index in Polygons6), head flags 0x000C for hatch tracks and 0x000E for border tracks. The reader links
//! such tracks to their pour (`Track::pour`, `pour_outline`); part 3: they move and go with the pour. Synthetic sample.
use std::io::Read;
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_io_refeda::pcbwrite::write_pcbdoc;
use tr_model::{
    mil, Board, BoardBuilder, Contour, HatchLines, Layer, Point, PolygonId, PourFill, PourSettings,
    Shape,
};

fn stream(bytes: &[u8], name: &str) -> Option<Vec<u8>> {
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(bytes)).ok()?;
    let mut s = c.open_stream(name).ok()?;
    let mut v = Vec::new();
    s.read_to_end(&mut v).ok()?;
    Some(v)
}

/// The `Polygons6` text records as strings (NUL dropped).
fn poly_records(bytes: &[u8]) -> Vec<String> {
    let d = stream(bytes, "/Polygons6/Data").unwrap_or_default();
    let (mut i, mut v) = (0, Vec::new());
    while i + 4 <= d.len() {
        let n = u32::from_le_bytes([d[i], d[i + 1], d[i + 2], d[i + 3]]) as usize;
        let body = &d[i + 4..(i + 4 + n).min(d.len())];
        v.push(
            String::from_utf8_lossy(body)
                .trim_end_matches('\0')
                .to_string(),
        );
        i += 4 + n;
    }
    v
}

fn key<'a>(rec: &'a str, k: &str) -> Option<&'a str> {
    rec.split('|')
        .find_map(|kv| kv.strip_prefix(k).and_then(|r| r.strip_prefix('=')))
}

/// Head polygon indices of the records of a binary region stream.
fn poly_refs(d: &[u8]) -> Vec<u16> {
    let (mut i, mut v) = (0, Vec::new());
    while i + 5 <= d.len() {
        let len = u32::from_le_bytes([d[i + 1], d[i + 2], d[i + 3], d[i + 4]]) as usize;
        if len >= 7 && i + 12 <= d.len() {
            let pi = u16::from_le_bytes([d[i + 10], d[i + 11]]);
            if pi != 0xffff {
                v.push(pi);
            }
        }
        i += 5 + len;
    }
    v
}

fn refs_of(bytes: &[u8], pi: u16) -> (usize, usize) {
    let c = |s: &str| {
        poly_refs(&stream(bytes, s).unwrap_or_default())
            .into_iter()
            .filter(|&x| x == pi)
            .count()
    };
    (c("/Regions6/Data"), c("/ShapeBasedRegions6/Data"))
}

struct Tmp(std::path::PathBuf);
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn tmp(tag: &str) -> Tmp {
    let d = std::env::temp_dir().join(format!("tr_q121h_{tag}_{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    Tmp(d)
}

fn save(t: &Tmp, name: &str, edited: &Board, src: &[u8]) -> Result<Vec<u8>, String> {
    let p = t.0.join(name);
    write_pcbdoc(edited, src, &p).map_err(|e| e.to_string())?;
    Ok(std::fs::read(&p).unwrap())
}

fn sample(t: &Tmp) -> Vec<u8> {
    let p = t.0.join("Demo.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&p).unwrap();
    std::fs::read(p).unwrap()
}

fn pt(x: f64, y: f64) -> Point {
    Point::new(mil(x), mil(y))
}

/// Head flags of the `Tracks6` records that carry polygon index `pi`.
fn track_flags(bytes: &[u8], pi: u16) -> Vec<u16> {
    let d = stream(bytes, "/Tracks6/Data").unwrap_or_default();
    let (mut i, mut v) = (0, Vec::new());
    while i + 5 <= d.len() {
        let len = u32::from_le_bytes([d[i + 1], d[i + 2], d[i + 3], d[i + 4]]) as usize;
        if len >= 7 && i + 12 <= d.len() && u16::from_le_bytes([d[i + 10], d[i + 11]]) == pi {
            v.push(u16::from_le_bytes([d[i + 6], d[i + 7]]));
        }
        i += 5 + len;
    }
    v
}

fn hatch(lines: HatchLines, hatch_45: bool) -> PourFill {
    PourFill::Hatched {
        track_width: mil(10.0),
        grid: mil(50.0),
        hatch_45,
        lines,
    }
}

/// The sample plus one saved solid pour without a net (polygon index 1).
fn with_free_pour(t: &Tmp) -> (Vec<u8>, PolygonId) {
    let bytes0 = sample(t);
    let (board, _) = read_pcbdoc_bytes("t", &bytes0).unwrap();
    let mut b = BoardBuilder::from_board(board);
    let id = b.add_polygon(
        "FREE_POUR",
        Layer::Copper(0),
        Contour::from_points([
            pt(200.0, 600.0),
            pt(600.0, 600.0),
            pt(600.0, 900.0),
            pt(200.0, 900.0),
        ]),
        None,
        PourSettings::default(),
    );
    b.polygon_mut(id).unwrap().fill = Some(vec![Shape::new(Contour::from_points([
        pt(210.0, 890.0),
        pt(590.0, 890.0),
        pt(590.0, 610.0),
        pt(210.0, 610.0),
    ]))]);
    let bytes1 = save(t, "one.PcbDoc", &b.build(), &bytes0).unwrap();
    let (b1, _) = read_pcbdoc_bytes("t", &bytes1).unwrap();
    let id = b1.polygons().iter().nth(1).unwrap().id;
    (bytes1, id)
}

/// Take away the pour's tracks and give it `border` border tracks plus `inner` hatch tracks (10 mil, no net).
fn retrack(b: &mut BoardBuilder, id: PolygonId, border: usize, inner: usize) {
    let old: Vec<_> = b
        .board()
        .tracks()
        .iter()
        .filter(|t| t.pour == Some(id))
        .map(|t| t.id)
        .collect();
    for t in old {
        b.remove(t);
    }
    let frame = [
        (pt(205.0, 605.0), pt(595.0, 605.0)),
        (pt(595.0, 605.0), pt(595.0, 895.0)),
        (pt(595.0, 895.0), pt(205.0, 895.0)),
        (pt(205.0, 895.0), pt(205.0, 605.0)),
    ];
    for k in 0..border + inner {
        let (s, e) = if k < border {
            frame[k % 4]
        } else {
            let x = 255.0 + 50.0 * (k - border) as f64;
            (pt(x, 605.0), pt(x, 895.0))
        };
        let tid = b.add_track(Layer::Copper(0), s, e, mil(10.0), None);
        let x = b.track_mut(tid).unwrap();
        x.flags.polygon_fill = true;
        x.flags.pour_outline = k < border;
        x.pour = Some(id);
    }
}

fn set_fill(b: &mut BoardBuilder, id: PolygonId, fill: PourFill) {
    let p = b.polygon_mut(id).unwrap();
    p.settings.fill = fill;
    p.settings.outline_width = mil(10.0);
    p.fill = None;
}

#[test]
fn hatched_pour_is_saved_as_tracks_with_its_polygon_index() {
    let t = tmp("h90");
    let (bytes1, id) = with_free_pour(&t);
    let (b1, _) = read_pcbdoc_bytes("t", &bytes1).unwrap();
    let free_tracks = b1.tracks().iter().filter(|t| t.pour.is_none()).count();
    let mut b = BoardBuilder::from_board(b1);
    set_fill(&mut b, id, hatch(HatchLines::Both, false));
    retrack(&mut b, id, 4, 2);
    let out = save(&t, "h90.PcbDoc", &b.build(), &bytes1).unwrap();
    let rec = &poly_records(&out)[1];
    assert_eq!(key(rec, "HATCHSTYLE"), Some("90Degree"), "{rec}");
    assert_eq!(key(rec, "TRACKWIDTH"), Some("10mil"), "{rec}");
    assert_eq!(key(rec, "GRIDSIZE"), Some("50mil"), "{rec}");
    // no region of the pour any more; its copper = 4 border tracks 0x000E + 2 hatch tracks 0x000C (N-051)
    assert_eq!(refs_of(&out, 1), (0, 0));
    let mut flags = track_flags(&out, 1);
    flags.sort();
    assert_eq!(flags, vec![0x000C, 0x000C, 0x000E, 0x000E, 0x000E, 0x000E]);
    let (back, _) = read_pcbdoc_bytes("t", &out).unwrap();
    let p = back.polygons().iter().nth(1).unwrap();
    assert_eq!(p.settings.fill, hatch(HatchLines::Both, false));
    assert!(p.fill.is_none());
    let linked: Vec<_> = back
        .tracks()
        .iter()
        .filter(|t| t.pour == Some(p.id))
        .collect();
    assert_eq!(linked.len(), 6);
    assert!(linked.iter().all(|t| t.flags.polygon_fill));
    assert_eq!(linked.iter().filter(|t| t.flags.pour_outline).count(), 4);
    assert_eq!(
        back.tracks().iter().filter(|t| t.pour.is_none()).count(),
        free_tracks
    );

    // saved again with other copper: the old tracks of the pour leave, the new ones come
    let pid = p.id;
    let mut b = BoardBuilder::from_board(back);
    retrack(&mut b, pid, 4, 5);
    let out2 = save(&t, "h90b.PcbDoc", &b.build(), &out).unwrap();
    assert_eq!(track_flags(&out2, 1).len(), 9);
    let (back2, _) = read_pcbdoc_bytes("t", &out2).unwrap();
    assert_eq!(
        back2.tracks().iter().filter(|t| t.pour.is_none()).count(),
        free_tracks
    );
}

#[test]
fn every_fill_mode_word_is_written_as_measured() {
    let t = tmp("words");
    let (bytes1, id) = with_free_pour(&t);
    for (fill, word, grid) in [
        (hatch(HatchLines::Both, true), "45Degree", Some("50mil")),
        (
            hatch(HatchLines::Horizontal, false),
            "Horizontal",
            Some("50mil"),
        ),
        (
            hatch(HatchLines::Vertical, false),
            "Vertical",
            Some("50mil"),
        ),
        (PourFill::None, "None", None),
    ] {
        let (b1, _) = read_pcbdoc_bytes("t", &bytes1).unwrap();
        let mut b = BoardBuilder::from_board(b1);
        set_fill(&mut b, id, fill);
        retrack(&mut b, id, 4, if fill == PourFill::None { 0 } else { 3 });
        let out =
            save(&t, "w.PcbDoc", &b.build(), &bytes1).unwrap_or_else(|e| panic!("{word}: {e}"));
        let rec = &poly_records(&out)[1];
        assert_eq!(key(rec, "HATCHSTYLE"), Some(word), "{rec}");
        assert_eq!(key(rec, "TRACKWIDTH"), Some("10mil"), "{rec}");
        if let Some(g) = grid {
            assert_eq!(key(rec, "GRIDSIZE"), Some(g), "{rec}");
        }
        let (back, _) = read_pcbdoc_bytes("t", &out).unwrap();
        assert_eq!(
            back.polygons().iter().nth(1).unwrap().settings.fill,
            fill,
            "{word}"
        );
    }
}

#[test]
fn added_hatched_pour_is_saved_with_its_tracks() {
    let t = tmp("new");
    let bytes0 = sample(&t);
    let (board, _) = read_pcbdoc_bytes("t", &bytes0).unwrap();
    let mut b = BoardBuilder::from_board(board);
    let id = b.add_polygon(
        "HATCHED",
        Layer::Copper(0),
        Contour::from_points([
            pt(200.0, 600.0),
            pt(600.0, 600.0),
            pt(600.0, 900.0),
            pt(200.0, 900.0),
        ]),
        None,
        PourSettings::default(),
    );
    set_fill(&mut b, id, hatch(HatchLines::Vertical, false));
    retrack(&mut b, id, 4, 7);
    let out = save(&t, "new.PcbDoc", &b.build(), &bytes0).unwrap();
    let rec = &poly_records(&out)[1];
    assert_eq!(key(rec, "HATCHSTYLE"), Some("Vertical"), "{rec}");
    assert_eq!(key(rec, "GRIDSIZE"), Some("50mil"), "{rec}");
    assert_eq!(track_flags(&out, 1).len(), 11);
    assert_eq!(refs_of(&out, 1), (0, 0));
}

#[test]
fn hatched_pour_back_to_solid_drops_its_tracks() {
    let t = tmp("solid");
    let (bytes0, id) = with_free_pour(&t);
    // a second solid pour on the same layer: its fill record is the template of the solid fill written back (a
    // layer without any pour fill record refuses a repoured fill – writer limit older than Q-121)
    let (b0, _) = read_pcbdoc_bytes("t", &bytes0).unwrap();
    let mut b = BoardBuilder::from_board(b0);
    let keep = b.add_polygon(
        "KEEP",
        Layer::Copper(0),
        Contour::from_points([
            pt(700.0, 600.0),
            pt(900.0, 600.0),
            pt(900.0, 900.0),
            pt(700.0, 900.0),
        ]),
        None,
        PourSettings::default(),
    );
    b.polygon_mut(keep).unwrap().fill = Some(vec![Shape::new(Contour::from_points([
        pt(710.0, 890.0),
        pt(890.0, 890.0),
        pt(890.0, 610.0),
        pt(710.0, 610.0),
    ]))]);
    let bytes1 = save(&t, "keep.PcbDoc", &b.build(), &bytes0).unwrap();
    let (b1, _) = read_pcbdoc_bytes("t", &bytes1).unwrap();
    let id = b1.polygons().iter().nth(1).map(|p| p.id).unwrap_or(id);
    let mut b = BoardBuilder::from_board(b1);
    set_fill(&mut b, id, hatch(HatchLines::Both, false));
    retrack(&mut b, id, 4, 2);
    let out = save(&t, "h.PcbDoc", &b.build(), &bytes1).unwrap();
    let (back, _) = read_pcbdoc_bytes("t", &out).unwrap();
    let id = back.polygons().iter().nth(1).unwrap().id;
    let mut b = BoardBuilder::from_board(back);
    retrack(&mut b, id, 0, 0);
    {
        let p = b.polygon_mut(id).unwrap();
        p.settings.fill = PourFill::Solid;
        p.fill = Some(vec![Shape::new(Contour::from_points([
            pt(210.0, 890.0),
            pt(590.0, 890.0),
            pt(590.0, 610.0),
            pt(210.0, 610.0),
        ]))]);
    }
    let out2 = save(&t, "s.PcbDoc", &b.build(), &out).unwrap();
    assert_eq!(key(&poly_records(&out2)[1], "HATCHSTYLE"), Some("Solid"));
    assert!(track_flags(&out2, 1).is_empty());
    assert_eq!(refs_of(&out2, 1), (1, 1));
}

#[test]
fn hatched_pour_with_areas_or_foreign_tracks_is_refused() {
    let t = tmp("refuse");
    let (bytes1, id) = with_free_pour(&t);
    let (b1, _) = read_pcbdoc_bytes("t", &bytes1).unwrap();
    // a hatched pour that still holds its copper as areas (not in the file form)
    let mut b = BoardBuilder::from_board(b1.clone());
    b.polygon_mut(id).unwrap().settings.fill = hatch(HatchLines::Both, false);
    b.polygon_mut(id).unwrap().settings.outline_width = mil(10.0);
    let e = save(&t, "r1.PcbDoc", &b.build(), &bytes1).unwrap_err();
    assert!(e.contains("holds it as areas"), "{e}");
    // a hatch track on another net than its pour
    let mut b = BoardBuilder::from_board(b1.clone());
    set_fill(&mut b, id, hatch(HatchLines::Both, false));
    retrack(&mut b, id, 4, 1);
    let net = b.board().nets().iter().next().unwrap().id;
    let tid = b
        .board()
        .tracks()
        .iter()
        .find(|t| t.pour == Some(id))
        .unwrap()
        .id;
    b.track_mut(tid).unwrap().net = Some(net);
    let e = save(&t, "r2.PcbDoc", &b.build(), &bytes1).unwrap_err();
    assert!(e.contains("layer and the net of its pour"), "{e}");
    // a hatch track of a solid pour
    let mut b = BoardBuilder::from_board(b1.clone());
    retrack(&mut b, id, 1, 0);
    let e = save(&t, "r3.PcbDoc", &b.build(), &bytes1).unwrap_err();
    assert!(e.contains("solid pour keeps its copper as regions"), "{e}");
    // one track width for lattice and outline
    let mut b = BoardBuilder::from_board(b1);
    set_fill(&mut b, id, hatch(HatchLines::Both, false));
    b.polygon_mut(id).unwrap().settings.outline_width = mil(8.0);
    let e = save(&t, "r4.PcbDoc", &b.build(), &bytes1).unwrap_err();
    assert!(e.contains("one track width"), "{e}");
}

/// Q-121 part 3: the lattice tracks of a hatched pour read from a file are the pour's copper – they move with the pour
/// (like its fill would) and go when the pour is removed (as one change; a component's primitives behave the same).
#[test]
fn lattice_tracks_of_a_file_pour_move_and_go_with_it() {
    let t = tmp("lattice");
    let (bytes1, id) = with_free_pour(&t);
    let (b1, _) = read_pcbdoc_bytes("t", &bytes1).unwrap();
    let mut b = BoardBuilder::from_board(b1);
    set_fill(&mut b, id, hatch(HatchLines::Both, false));
    retrack(&mut b, id, 4, 2);
    let out = save(&t, "lat.PcbDoc", &b.build(), &bytes1).unwrap();
    let (back, _) = read_pcbdoc_bytes("t", &out).unwrap();
    let p = back.polygons().iter().nth(1).unwrap().id;
    let linked = |b: &Board| -> Vec<(Point, Point)> {
        b.tracks()
            .iter()
            .filter(|t| t.pour == Some(p))
            .map(|t| (t.start, t.end))
            .collect()
    };
    let before = linked(&back);
    assert_eq!(before.len(), 6);
    let others = back.tracks().len() - before.len();
    // moved: every lattice track by the same offset, the free tracks stay
    let d = pt(100.0, -50.0);
    let mut m = BoardBuilder::from_board(back.clone());
    assert!(m.translate(p, d));
    let moved = m.build();
    let want: Vec<(Point, Point)> = before.iter().map(|(s, e)| (*s + d, *e + d)).collect();
    assert_eq!(linked(&moved), want);
    let free = |b: &Board| -> Vec<(Point, Point)> {
        b.tracks()
            .iter()
            .filter(|t| t.pour.is_none())
            .map(|t| (t.start, t.end))
            .collect()
    };
    assert_eq!(free(&moved), free(&back));
    // removed: the pour and its 6 tracks, nothing else
    let mut r = BoardBuilder::from_board(back.clone());
    assert_eq!(r.remove(p), Some(tr_model::ObjKind::Polygon));
    let gone = r.build();
    assert!(gone.polygon(p).is_none());
    assert!(linked(&gone).is_empty());
    assert_eq!(gone.tracks().len(), others);
    // saved again without the pour: no track carries its index any more
    let out2 = save(&t, "lat2.PcbDoc", &gone, &out).unwrap();
    let (back2, _) = read_pcbdoc_bytes("t", &out2).unwrap();
    assert_eq!(back2.polygons().len(), back.polygons().len() - 1);
    assert_eq!(back2.tracks().len(), others);
    assert!(back2.tracks().iter().all(|t| t.pour.is_none()));
}
