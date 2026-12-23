//! RefEDA round-trip set (REFEDA_STANDING S2): every SchDoc / PcbDoc of a project folder tree is opened, edited with the
//! product's own editors (tr-edit – the same commands File › Save follows in the app) and written by the product's
//! writers exactly like File › Save does (schdoc::write_schdoc / pcbwrite::write_pcbdoc with the original file as the
//! template). One typical edit per document:
//! - SchDoc: the component with the most child objects is dragged by (+200 mil, −100 mil) – wires attached to its pins
//!   stretch (tr-edit keep-connections drag), pins / designator / parameters move along;
//! - PcbDoc: the component with the most pads is moved by (+40 mil, −20 mil) and rotated 90°, one free track moved by
//!   (+5 mil, 0).
//!
//! Writes `<out>/<project>/<file>` + `<out>/expected.tsv` (doc, kind, designator, x mil, y mil, rotation, extra) and
//! prints one summary line per document. Local only when run on private files – the output is private data.
//!
//! Usage: `cargo run -p tr-ui --example roundtrip_set -- <corpus root> <out dir>`
use std::fmt::Write as _;
use std::path::Path;
use tr_edit::{BoardEditor, SheetEditor};
use tr_model::sch::SchKind;
use tr_model::units::{Point, UNITS_PER_MIL};

fn mil(c: i64) -> f64 {
    c as f64 / UNITS_PER_MIL as f64
}

fn sheet(src: &Path, out: &Path, tsv: &mut String, doc: &str) -> Result<String, String> {
    let bytes = std::fs::read(src).map_err(|e| e.to_string())?;
    let s = tr_io_refeda::schdoc::read_schdoc(src).map_err(|e| e.to_string())?;
    let mut ed = SheetEditor::new(s);
    let comp = ed
        .sheet
        .objects
        .iter()
        .filter(|o| o.kind == SchKind::Component && !o.deleted)
        .max_by_key(|o| ed.with_descendants(&[o.id]).len())
        .map(|o| o.id);
    let Some(c) = comp else {
        // no component (front page / concept sheet): write unchanged – still proves the writer's output opens
        tr_io_refeda::schdoc::write_schdoc(&ed.sheet, Some(&bytes), out)
            .map_err(|e| e.to_string())?;
        writeln!(
            tsv,
            "{doc}\tsch_unchanged\t-\t-\t-\t-\tno component on the sheet"
        )
        .unwrap();
        return Ok("no component – written unchanged".into());
    };
    let des = ed
        .sheet
        .objects
        .iter()
        .find(|o| o.owner == Some(c) && o.kind == SchKind::Designator)
        .map(|o| o.text.clone())
        .unwrap_or_default();
    let before = ed
        .sheet
        .objects
        .iter()
        .find(|o| o.id == c)
        .unwrap()
        .location;
    let wires_before: Vec<_> = ed
        .sheet
        .objects
        .iter()
        .filter(|o| o.kind == SchKind::Wire)
        .map(|o| o.points.clone())
        .collect();
    ed.move_by(&[c], Point::mil(200.0, -100.0), "round-trip set");
    let after = ed
        .sheet
        .objects
        .iter()
        .find(|o| o.id == c)
        .unwrap()
        .location;
    let stretched = ed
        .sheet
        .objects
        .iter()
        .filter(|o| o.kind == SchKind::Wire)
        .zip(&wires_before)
        .filter(|(o, w)| &o.points != *w)
        .count();
    tr_io_refeda::schdoc::write_schdoc(&ed.sheet, Some(&bytes), out).map_err(|e| e.to_string())?;
    // read back with the product's reader: the moved part is where we put it
    let back = tr_io_refeda::schdoc::read_schdoc(out).map_err(|e| e.to_string())?;
    let ok = back
        .objects
        .iter()
        .any(|o| o.kind == SchKind::Component && o.location == after);
    writeln!(
        tsv,
        "{doc}\tsch_component\t{des}\t{:.4}\t{:.4}\t-\tfrom {:.4},{:.4}; wires stretched {stretched}",
        mil(after.x),
        mil(after.y),
        mil(before.x),
        mil(before.y)
    )
    .unwrap();
    Ok(format!(
        "{des} {:.0},{:.0} → {:.0},{:.0} mil, {stretched} wires stretched, read back {ok}",
        mil(before.x),
        mil(before.y),
        mil(after.x),
        mil(after.y)
    ))
}

fn board(src: &Path, out: &Path, tsv: &mut String, doc: &str) -> Result<String, String> {
    let bytes = std::fs::read(src).map_err(|e| e.to_string())?;
    let (b, _) = tr_io_refeda::pcbdoc::read_pcbdoc_bytes(doc, &bytes).map_err(|e| e.to_string())?;
    let mut ed = BoardEditor::new(b);
    let comp = ed
        .board
        .components()
        .iter()
        .filter(|c| !c.locked)
        .max_by_key(|c| {
            ed.board
                .pads()
                .iter()
                .filter(|p| p.component == Some(c.id))
                .count()
        })
        .map(|c| (c.id, c.designator.clone(), c.position));
    if let Some((cid, ..)) = &comp {
        let oid = tr_model::ObjectId(cid.0);
        ed.move_by(&[oid], Point::mil(40.0, -20.0), "round-trip set");
        ed.rotate_by(&[oid], 90.0, "round-trip set");
    }
    let track = ed
        .board
        .tracks()
        .iter()
        .find(|t| t.component.is_none() && !t.flags.locked && !t.flags.polygon_fill)
        .map(|t| (t.id, t.start, t.end));
    if let Some((tid, ..)) = track {
        ed.move_by(
            &[tr_model::ObjectId(tid.0)],
            Point::mil(5.0, 0.0),
            "round-trip set",
        );
    }
    let st =
        tr_io_refeda::pcbwrite::write_pcbdoc(&ed.board, &bytes, out).map_err(|e| e.to_string())?;
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc_bytes(
        doc,
        &std::fs::read(out).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let mut msg = String::new();
    if let Some((cid, des, at)) = &comp {
        let c = ed
            .board
            .components()
            .iter()
            .find(|c| c.id == *cid)
            .unwrap()
            .clone();
        let ok = back
            .components()
            .iter()
            .any(|x| &x.designator == des && x.position == c.position && x.rotation == c.rotation);
        writeln!(
            tsv,
            "{doc}\tpcb_component\t{des}\t{:.4}\t{:.4}\t{}\tfrom {:.4},{:.4}; RefEDA dump prints X div 10000 (mil, truncated)",
            mil(c.position.x),
            mil(c.position.y),
            c.rotation,
            mil(at.x),
            mil(at.y)
        )
        .unwrap();
        msg = format!(
            "{des} moved + rotated to {:.2},{:.2} mil rot {}, read back {ok}; ",
            mil(c.position.x),
            mil(c.position.y),
            c.rotation
        );
    } else {
        msg.push_str("no unlocked component (only the free track moved); ");
    }
    if let Some((_, s, e)) = track {
        writeln!(
            tsv,
            "{doc}\tpcb_free_track\t-\t{:.4}\t{:.4}\t-\twas start {:.4},{:.4} end {:.4},{:.4}; moved +5 mil X",
            mil(s.x) + 5.0,
            mil(s.y),
            mil(s.x),
            mil(s.y),
            mil(e.x),
            mil(e.y)
        )
        .unwrap();
    }
    let tr_ok = track.is_none_or(|(tid, s, e)| {
        back.tracks().iter().any(|t| {
            t.start == s + Point::mil(5.0, 0.0)
                && t.end == e + Point::mil(5.0, 0.0)
                && t.id.0 == tid.0
        })
    });
    if comp.is_none() && track.is_none() {
        return Err("neither an unlocked component nor a free track to edit".into());
    }
    Ok(format!(
        "{msg}free track moved: {}, read back {tr_ok}, patched {}",
        track.is_some(),
        st.patched
    ))
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (root, out) = (Path::new(&a[0]), Path::new(&a[1]));
    let mut tsv = String::from("doc\tkind\tdesignator\tx_mil\ty_mil\trotation\tnote\n");
    let mut projects: Vec<_> = std::fs::read_dir(root)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    projects.sort();
    let (mut ok, mut bad) = (0, 0);
    for p in projects {
        let mut files: Vec<_> = std::fs::read_dir(&p)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .collect();
        files.sort();
        for f in files {
            let ext = f
                .extension()
                .map(|e| e.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            if ext != "schdoc" && ext != "pcbdoc" {
                continue;
            }
            let proj = p.file_name().unwrap().to_string_lossy().to_string();
            let name = f.file_name().unwrap().to_string_lossy().to_string();
            let doc = format!("{proj}/{name}");
            std::fs::create_dir_all(out.join(&proj)).unwrap();
            let dst = out.join(&proj).join(&name);
            let r = if ext == "schdoc" {
                sheet(&f, &dst, &mut tsv, &doc)
            } else {
                board(&f, &dst, &mut tsv, &doc)
            };
            match r {
                Ok(m) => {
                    ok += 1;
                    println!("OK   {doc}: {m}");
                }
                Err(e) => {
                    bad += 1;
                    println!("FAIL {doc}: {e}");
                }
            }
        }
    }
    std::fs::write(out.join("expected.tsv"), tsv).unwrap();
    println!("{ok} written, {bad} failed");
}
