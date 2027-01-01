//! The record of a pad that is new in the file. Older versions wrote a geometry block of 103 bytes; KiCad 7 refuses a
//! whole board for one such pad. The pattern is a new pad the reference tool 26.10.1 saved.
use crate::pad_via_mask_records::{pad_at, read, streams, Tmp, HOLE_PAD, PADS, SMD_PAD};
use tr_io_refeda::blank::blank_pcbdoc_bytes;
use tr_io_refeda::pcblib::{new_pcblib_bytes, read_pcblib_bytes, write_pcblib_footprint};
use tr_model::units::{mil, Point};
use tr_model::{
    Board, BoardBuilder, Expansion, Hole, HoleKind, Layer, Pad, PadShape, PadShapeKind,
};

/// Geometry block of a new free pad 120 x 80 mil with a plated hole of 30 mil, as the reference tool saved it; its
/// two ids are empty here.
const TOOL: &str = concat!(
    "4a0c00ffffffffffffffffffffc0e1e400002d3101804f120000350c00804f12",
    "0000350c00804f120000350c00e0930400010101000000000000000001000000",
    "00000000a08601000400a0860100400d0300400d030000000000000000000000",
    "0000000000010100000000000000000000000f00030100000000000000000000",
    "0000000000000000000000000000000000000000000000000000000000000000",
    "0000ffffff7fffffff7f00011a00000000000000000000000101000000000000",
    "00000000000000000000",
);
/// The two ids of the block; they differ from pad to pad and from board to board.
const IDS: std::ops::Range<usize> = 126..158;

fn tool() -> Vec<u8> {
    let b = TOOL.as_bytes().chunks(2);
    b.map(|c| u8::from_str_radix(std::str::from_utf8(c).unwrap(), 16).unwrap())
        .collect()
}

fn oval(kind: PadShapeKind) -> PadShape {
    PadShape::Simple {
        kind,
        size_x: mil(120.0),
        size_y: mil(80.0),
        offset: Point::ORIGIN,
    }
}

/// Pads of every kind a new record can hold: name, copper layer (`None` = with a hole), shape.
fn add_pads(b: &mut BoardBuilder) {
    let bottom = b.board().copper_count() - 1;
    let rounded = PadShapeKind::RoundedRect { radius_pct: 40 };
    let all = [
        ("H1", None, PadShapeKind::Round),
        ("H2", None, PadShapeKind::Rect),
        ("H3", None, rounded),
        ("S1", Some(0), PadShapeKind::Rect),
        ("S2", Some(bottom), PadShapeKind::Octagon),
        ("S3", Some(bottom), rounded),
    ];
    for (n, (name, layer, kind)) in all.into_iter().enumerate() {
        let at = Point::mil(1500.0 + 300.0 * n as f64, 2000.0);
        let id = match layer {
            Some(l) => b.add_smd_pad(None, name, at, Layer::Copper(l), oval(kind), None),
            None => b.add_th_pad(
                None,
                name,
                at,
                oval(kind),
                Hole::round(mil(30.0), true),
                None,
            ),
        };
        b.pad_mut(id).unwrap().paste_mask = Expansion::FromRules;
    }
}

fn geometry(d: &[u8], k: usize) -> Vec<u8> {
    let g = pad_at(d, k);
    let n = u32::from_le_bytes(d[g - 4..g].try_into().unwrap()) as usize;
    d[g..g + n].to_vec()
}

/// The six records of [`add_pads`] against the pattern; what differs is named here field by field.
fn check(d: &[u8]) {
    for k in 0..6 {
        let mut g = geometry(d, k);
        let mut want = tool();
        assert_eq!(g.len(), 202, "pad {k}");
        assert!(g[126..142].iter().any(|b| *b != 0) && g[142..158].iter().any(|b| *b != 0));
        g[IDS].fill(0);
        want[13..21].copy_from_slice(&g[13..21]); // position, read back by the callers
        want[49..52].fill([1, 2, 1, 2, 3, 1][k]); // the corners of a rounded rectangle are in the per-layer block
        if k >= 3 {
            let (layer, code) = [(1, 0x0100_0001u32), (32, 0x0100_ffff)][usize::from(k > 3)];
            want[0] = layer;
            want[45..49].fill(0); // no hole; the plating stays on, as in every surface pad the tool saved
            want[114..118].copy_from_slice(&code.to_le_bytes());
            want[185] = 3;
        }
        assert_eq!(g, want, "pad {k}");
    }
}

fn pads(b: &Board) -> Vec<Pad> {
    b.pads().iter().cloned().collect()
}

#[test]
fn a_new_pad_on_a_board_has_the_record_of_the_reference_tool() {
    let t = Tmp::new("new_pad");
    let blank = blank_pcbdoc_bytes().unwrap();
    let mut b = BoardBuilder::from_board(read(&blank));
    add_pads(&mut b);
    let b = b.build();
    let out = t.save(&b, &blank).unwrap();
    check(&streams(&out)[PADS]);
    let back = read(&out);
    for (a, b) in pads(&back).iter().zip(pads(&b)) {
        assert_eq!(
            (&a.stack, a.hole, a.position),
            (&b.stack, b.hole, b.position)
        );
        assert_eq!((a.paste_mask, a.solder_mask), (b.paste_mask, b.solder_mask));
    }
}

#[test]
fn a_new_pad_of_a_footprint_has_the_record_of_the_reference_tool() {
    let dir = std::env::temp_dir().join(format!("tr_new_pad_lib_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("L.PcbLib");
    let lib = new_pcblib_bytes("P").unwrap();
    let fp = read_pcblib_bytes(&lib).unwrap().remove(0);
    let mut b = BoardBuilder::from_board(fp.board.clone());
    add_pads(&mut b);
    let b = b.build();
    write_pcblib_footprint(&lib, &fp, &b, &path).unwrap();
    let out = std::fs::read(&path).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(pads(&read_pcblib_bytes(&out).unwrap()[0].board), pads(&b));
    // the footprint's stream starts with its name; the pads follow in the order they were placed
    let all = streams(&out);
    let d = &all["/P/Data"];
    let name = 4 + u32::from_le_bytes(d[..4].try_into().unwrap()) as usize;
    for k in 0..6 {
        assert_eq!(geometry(&d[name..], k).len(), 202, "pad {k}");
    }
    // pads 0 to 2 and the octagonal and bottom ones use the board's record; the top rectangle has the wizard's form
    let g = geometry(&d[name..], 0);
    let mut want = tool();
    want[13..21].copy_from_slice(&g[13..21]);
    want[IDS].copy_from_slice(&g[IDS]);
    assert_eq!(g, want);
}

#[test]
fn a_copy_of_a_short_record_is_written_whole() {
    let t = Tmp::new("new_pad_copy");
    let sample = t.sample();
    let mut b = BoardBuilder::from_board(read(&sample));
    let was = pads(b.board());
    for k in [HOLE_PAD, SMD_PAD] {
        assert_eq!(geometry(&streams(&sample)[PADS], k).len(), 103);
        b.add_pad_like(&was[k], was[k].position + Point::mil(300.0, 0.0), "9");
    }
    let b = b.build();
    let out = t.save(&b, &sample).unwrap();
    let d = &streams(&out)[PADS];
    for (n, k) in [HOLE_PAD, SMD_PAD].into_iter().enumerate() {
        let (old, new) = (geometry(d, k), geometry(d, was.len() + n));
        assert_eq!((old.len(), new.len()), (103, 202));
        assert_eq!((&old[..13], &old[21..]), (&new[..13], &new[21..103]));
        let (a, b) = (&pads(&read(&out))[was.len() + n], &pads(&b)[was.len() + n]);
        assert_eq!((a.paste_mask, a.solder_mask), (b.paste_mask, b.solder_mask));
    }
}

/// The per-layer block of a new pad with a slot of 30 x 60 mil at 90 degrees, as the reference tool saved it.
#[test]
fn a_new_pad_with_a_slot_has_the_record_of_the_reference_tool() {
    let t = Tmp::new("new_pad_slot");
    let blank = blank_pcbdoc_bytes().unwrap();
    let mut b = BoardBuilder::from_board(read(&blank));
    let hole = Hole {
        kind: HoleKind::Slot {
            length: mil(60.0),
            rotation: 90.0,
        },
        ..Hole::round(mil(30.0), true)
    };
    let at = Point::mil(1500.0, 1700.0);
    let id = b.add_th_pad(None, "H5", at, oval(PadShapeKind::Round), hole, None);
    b.pad_mut(id).unwrap().paste_mask = Expansion::FromRules;
    let out = t.save(&b.build(), &blank).unwrap();
    let d = &streams(&out)[PADS];
    let g = pad_at(d, 0);
    let mut want = tool();
    want[17..21].copy_from_slice(&17_000_000i32.to_le_bytes());
    want[13..17].copy_from_slice(&15_000_000i32.to_le_bytes());
    let mut got = geometry(d, 0);
    got[IDS].fill(0);
    want[IDS].fill(0);
    assert_eq!(got, want);

    let (x, y) = ([0x80, 0x4f, 0x12, 0], [0, 0x35, 0x0c, 0]);
    let mut per = [x.repeat(29), y.repeat(29), vec![1; 29], vec![0]].concat();
    per.extend([2, 0xc0, 0x27, 0x09, 0, 0, 0, 0, 0, 0, 0x80, 0x56, 0x40]);
    per.extend([0; 532 - 275]);
    per.extend([1; 32]);
    per.extend([0; 64]);
    per.extend([1, 0, 0, 0, 15, 0, 0, 0, 4, 0, 0x80, 1, 1]);
    per.extend([x, y].concat());
    per.extend([0x32, 0]);
    assert_eq!(per.len(), 651);
    let end = g + got.len();
    assert_eq!(d[end..end + 4], 651u32.to_le_bytes());
    assert_eq!(d[end + 4..end + 4 + 651], per);
}

/// A surface pad without paste: set by hand, as the tool stores it, not left to the paste rule.
#[test]
fn a_new_surface_pad_without_paste_keeps_its_stencil_closed() {
    let t = Tmp::new("new_pad_paste");
    let blank = blank_pcbdoc_bytes().unwrap();
    let mut b = BoardBuilder::from_board(read(&blank));
    let s = oval(PadShapeKind::Rect);
    let id = b.add_smd_pad(
        None,
        "1",
        Point::mil(1500.0, 1500.0),
        Layer::Copper(0),
        s,
        None,
    );
    b.pad_mut(id).unwrap().paste_mask = Expansion::None;
    let out = t.save(&b.build(), &blank).unwrap();
    let g = geometry(&streams(&out)[PADS], 0);
    assert_eq!(
        (&g[86..90], g[101]),
        (&(-999_989_999i32).to_le_bytes()[..], 2)
    );
    assert_eq!(pads(&read(&out))[0].paste_mask, Expansion::None);
}

fn python(script: &str, args: &[&std::path::Path]) -> std::io::Result<std::process::Output> {
    std::process::Command::new("python3")
        .args(["-I", "-c", script])
        .args(args)
        .output()
}

/// Whether `script` ran and said so. A Python that is not installed can still start: on Windows `python3` may be a
/// stand-in that only names the store and ends with a code of its own.
fn ready(script: &str) -> Result<(), String> {
    let out = python(script, &[]).map_err(|e| e.to_string())?;
    if out.status.success() && String::from_utf8_lossy(&out.stdout).trim_end() == "ready" {
        return Ok(());
    }
    let err = String::from_utf8_lossy(&out.stderr);
    Err(format!("{}: {}", out.status, err.trim_end()))
}

/// KiCad 7 opens the board and has the same pads. Skipped when python3 with its `pcbnew` does not work here, unless
/// TR_IO_REQUIRE_PCBNEW=1; a board it refuses is a failure in any case.
#[test]
fn an_independent_reader_opens_a_board_with_new_pads_and_reads_the_same_pads() {
    const READY: &str = "import sys
sys.path.append('/usr/lib/python3/dist-packages')
import pcbnew
pcbnew.IO_MGR.PluginFind
print('ready')
";
    const LOAD: &str = "import sys
sys.path.append('/usr/lib/python3/dist-packages')
import pcbnew as p
readers = filter(None, map(p.IO_MGR.PluginFind, range(20)))
b = next(r for r in readers if r.GetFileExtension() == 'PcbDoc').Load(sys.argv[1], None)
for q in sorted(b.GetPads(), key=lambda q: q.GetNumber()):
    s, d = q.GetSize(), q.GetDrillSize()
    print(q.GetNumber(), s.x, s.y, d.x, d.y, int(q.IsOnLayer(p.F_Cu)), int(q.IsOnLayer(p.B_Cu)))
";
    if let Err(why) = ready(READY) {
        let need = std::env::var("TR_IO_REQUIRE_PCBNEW").is_ok();
        assert!(!need, "python3 with KiCad's pcbnew does not work: {why}");
        eprintln!("skipped: python3 with KiCad's pcbnew does not work: {why}");
        return;
    }
    let dir = std::env::temp_dir().join(format!("tr_new_pad_kicad_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let blank = blank_pcbdoc_bytes().unwrap();
    let mut b = BoardBuilder::from_board(read(&blank));
    add_pads(&mut b);
    // two slots, 30 mil wide and 60 mil long, along the pad and across it
    for (name, rotation) in [("T1", 0.0), ("T2", 90.0)] {
        let hole = Hole {
            kind: HoleKind::Slot {
                length: mil(60.0),
                rotation,
            },
            ..Hole::round(mil(30.0), true)
        };
        let at = Point::mil(1500.0, if name == "T1" { 1500.0 } else { 1200.0 });
        let id = b.add_th_pad(None, name, at, oval(PadShapeKind::Rect), hole, None);
        b.pad_mut(id).unwrap().paste_mask = Expansion::FromRules;
    }
    let file = dir.join("new.PcbDoc");
    std::fs::write(&file, &blank).unwrap();
    tr_io_refeda::pcbwrite::write_pcbdoc(&b.build(), &blank, &file).unwrap();
    let run = python(LOAD, &[&file]);
    let _ = std::fs::remove_dir_all(&dir);
    let out = run.unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "KiCad refused the board: {err}");
    let hole = "3048000 2032000 762000 762000 1 1";
    let (top, bottom) = ("3048000 2032000 0 0 1 0", "3048000 2032000 0 0 0 1");
    let slots = "T1 3048000 2032000 1524000 762000 1 1\nT2 3048000 2032000 762000 1524000 1 1\n";
    let want =
        format!("H1 {hole}\nH2 {hole}\nH3 {hole}\nS1 {top}\nS2 {bottom}\nS3 {bottom}\n{slots}");
    assert_eq!(String::from_utf8_lossy(&out.stdout), want);
}
