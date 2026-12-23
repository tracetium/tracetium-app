//! QUEUE Q-071 – board snap grids and Place › Pad through the PcbDoc writer:
//! - grids (`GR<n>_…` pairs of `Board6`): an unchanged board keeps the record; a changed global step and an added
//!   local grid are saved and read back, the other pairs of the record stay;
//! - a free pad added on a board is saved from (1) an equal free pad, (2) any pad with the same shapes (net adopted)
//!   or (3) a fresh record (a blank board from Add New has no pad at all); on a board with pad unique-id / GUID entries
//!   each added pad gets its entries.
//!
//! Synthetic sample + blank board.
use std::io::Read;
use std::path::PathBuf;
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_io_refeda::pcbwrite::write_pcbdoc;
use tr_model::grid::BoardGrid;
use tr_model::units::{from_refeda, to_refeda};
use tr_model::{mil, mm, Board, BoardBuilder, Coord, Hole, PadShape, Point};

fn tmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("tr_q071_{}_{tag}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn stream(bytes: &[u8], name: &str) -> Option<Vec<u8>> {
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(bytes)).ok()?;
    let mut s = c.open_stream(name).ok()?;
    let mut v = Vec::new();
    s.read_to_end(&mut v).ok()?;
    Some(v)
}

fn f(c: Coord) -> Coord {
    from_refeda(to_refeda(c))
}

fn write(edited: &Board, template: &[u8], tag: &str) -> (Vec<u8>, Board) {
    let out = tmp(tag).join("out.PcbDoc");
    write_pcbdoc(edited, template, &out).unwrap_or_else(|e| panic!("{tag}: {e}"));
    let bytes = std::fs::read(&out).unwrap();
    let (back, _) = read_pcbdoc_bytes("t", &bytes).unwrap();
    (bytes, back)
}

fn sample(tag: &str) -> Vec<u8> {
    // one folder per test: the tests run in parallel
    let p = tmp(&format!("sample_{tag}")).join("Demo.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&p).unwrap();
    std::fs::read(&p).unwrap()
}

fn grid_contract(bytes: &[u8], tag: &str) {
    let (board, _) = read_pcbdoc_bytes("t", bytes).unwrap();
    // unchanged: the board record stays byte for byte
    let (w, back) = write(&board, bytes, &format!("{tag}_same"));
    assert_eq!(stream(&w, "/Board6/Data"), stream(bytes, "/Board6/Data"));
    assert_eq!(back.grids(), board.grids());
    // a 0.5 mm global grid + a local 25 mil grid
    let mut g = board.grids_or_default();
    g[0].step_x = mm(0.5);
    g[0].step_y = mm(0.5);
    g[0].metric = true;
    let mut l = BoardGrid::local("Local 1", Point::new(f(mm(5.0)), f(mm(5.0))), false);
    l.step_x = mil(25.0);
    l.step_y = mil(25.0);
    g.push(l);
    let mut b = BoardBuilder::from_board(board.clone());
    b.set_grids(g.clone());
    let (w2, back) = write(&b.build(), bytes, &format!("{tag}_grid"));
    assert_eq!(back.grids(), g.as_slice(), "{tag}");
    // outside the local grid (5 mm ± 1000 mil) the 0.5 mm global grid applies, inside the 25 mil one
    assert_eq!(back.snap(Point::new(mm(40.26), mm(-40.74)), false), {
        let p = Point::new(mm(40.5), mm(-40.5));
        Point::new(f(p.x), f(p.y))
    });
    assert_eq!(
        back.snap(
            Point::new(f(mm(5.0)) + mil(13.0), f(mm(5.0)) - mil(13.0)),
            false
        ),
        {
            let p = Point::new(f(mm(5.0)) + mil(25.0), f(mm(5.0)) - mil(25.0));
            Point::new(f(p.x), f(p.y))
        }
    );
    // every other pair of the board record is kept
    let props = |b: &[u8]| {
        let d = stream(b, "/Board6/Data").unwrap();
        let n = u32::from_le_bytes([d[0], d[1], d[2], d[3]]) as usize;
        tr_io_refeda::records::parse_props(&d[4..4 + n])
            .0
            .into_iter()
            .filter(|(k, _)| !k.starts_with("GR") || !k.contains('_'))
            .filter(|(k, _)| !k.starts_with("SNAPGRIDSIZE"))
            .collect::<Vec<_>>()
    };
    assert_eq!(props(&w2), props(bytes), "{tag}");
    // and back to the original grids: the record is the original one again when it had grid pairs
    let mut b = BoardBuilder::from_board(back);
    b.set_grids(board.grids().to_vec());
    let (w3, _) = write(&b.build(), &w2, &format!("{tag}_back"));
    if !board.grids().is_empty() {
        assert_eq!(props(&w3), props(bytes), "{tag}");
    }
}

#[test]
fn grids_on_the_sample_and_a_blank_board() {
    grid_contract(&sample("g"), "sample");
    grid_contract(&tr_io_refeda::blank::blank_pcbdoc_bytes().unwrap(), "blank");
}

/// Add pads the three ways; the re-read board has them with their nets.
fn pad_contract(bytes: &[u8], tag: &str) {
    let (board, _) = read_pcbdoc_bytes("t", bytes).unwrap();
    let n0 = board.pads().len();
    let net = board.nets().iter().next().map(|n| n.id);
    let mut b = BoardBuilder::from_board(board.clone());
    let mut want: Vec<(String, Option<tr_model::NetId>)> = Vec::new();
    // (2) a copy of an existing pad's shapes on another net (when the board has pads)
    if let Some(t) = board
        .pads()
        .iter()
        .find(|p| p.flags == Default::default())
        .cloned()
    {
        let id = b.add_pad_like(&t, Point::new(f(mm(3.0)), f(mm(3.0))), "Q1");
        if let Some(p) = b.pad_mut(id) {
            p.net = net;
            p.flags = Default::default();
        }
        want.push(("Q1".into(), net));
    }
    // (3) a fresh round through-hole pad, no net, and one on a net
    for (k, nn) in [(0, None), (1, net)] {
        let name = format!("F{k}");
        b.add_th_pad(
            None,
            &name,
            Point::new(f(mm(6.0 + k as f64)), f(mm(4.0))),
            PadShape::round(f(mm(1.7))),
            Hole::round(f(mm(0.9)), true),
            nn,
        );
        want.push((name, nn));
    }
    let edited = b.build();
    let (w, back) = write(&edited, bytes, &format!("{tag}_pads"));
    assert_eq!(back.pads().len(), n0 + want.len(), "{tag}");
    for (name, nn) in &want {
        let p = back
            .pads()
            .iter()
            .find(|p| &p.name == name && p.component.is_none())
            .unwrap_or_else(|| panic!("{tag}: pad {name} missing"));
        assert_eq!(
            back.net_name(p.net),
            edited.net_name(*nn),
            "{tag}: pad {name}"
        );
    }
    // header counts the records
    let h = stream(&w, "/Pads6/Header").unwrap();
    assert_eq!(
        u32::from_le_bytes([h[0], h[1], h[2], h[3]]) as usize,
        back.pads().len()
    );
    // unique ids: one entry per pad when the file keeps them, each index once
    if let Some(u) = stream(bytes, "/UniqueIDPrimitiveInformation/Data") {
        let t = String::from_utf8_lossy(&u).to_string();
        if t.contains("PRIMITIVEOBJECTID=Pad") {
            let t2 =
                String::from_utf8_lossy(&stream(&w, "/UniqueIDPrimitiveInformation/Data").unwrap())
                    .to_string();
            let mut ix: Vec<usize> = t2
                .split("PRIMITIVEINDEX=")
                .skip(1)
                .filter_map(|s| s.split(['|', '\0']).next()?.parse().ok())
                .collect();
            ix.sort();
            assert_eq!(ix, (0..back.pads().len()).collect::<Vec<_>>(), "{tag}");
            let uids: std::collections::HashSet<&str> = t2
                .split("UNIQUEID=")
                .skip(1)
                .filter_map(|s| s.split(['|', '\0']).next())
                .collect();
            assert_eq!(
                uids.len(),
                back.pads().len(),
                "{tag}: unique ids not unique"
            );
        }
    }
    if let Some(g) = stream(&w, "/PrimitiveGuids/Data") {
        let pads = g
            .as_chunks::<24>()
            .0
            .iter()
            .filter(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]) == 0x0E02)
            .count();
        if pads > 0 {
            assert_eq!(pads, back.pads().len(), "{tag}: pad GUID entries");
        }
    }
}

#[test]
fn place_pad_on_the_sample_and_a_blank_board() {
    pad_contract(&sample("p"), "sample");
    pad_contract(&tr_io_refeda::blank::blank_pcbdoc_bytes().unwrap(), "blank");
}
