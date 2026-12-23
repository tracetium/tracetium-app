//! Scripted edits for the black-box proof of the board writer:
//! `kicad_pcbedit <board.kicad_pcb> <out.kicad_pcb> <mode>` reads the board, applies one kind of edit with the
//! editor's own operations (tr-edit), saves it with the patch writer and prints one line of numbers. The
//! command-line tool of the other program then has to load the result; its position / drill / netlist exports are
//! compared with the saved board as this crate reads it (`kicad_pcbcmp`) and with the expected change.
//!
//! Modes: `none` (byte for byte), `move` (every footprint, track, track arc and via 1 mm right and 0.5 mm up),
//! `turn` (every footprint a quarter turn counter-clockwise about its own point), `delete` (every via goes),
//! `flip` (every footprint to the other side of the board, about its own point; the footprints the writer refuses by
//! name are left and counted), `flipback` (the same, saved, read again and flipped once more: every footprint is
//! where it was), `moveback` (the move, saved, read again and moved back: `flipped=` counts the moved objects),
//! `add` (a new track of 1 mm with a via at its end, on the net and layer of the first track; and the first
//! footprint's value becomes `EDITED`), `graphics` (beside the board one new line, arc, circle, text, filled
//! polygon, track arc and filled rectangle; the first free text and the first graphic line edited), `zones` (every
//! zone the writer can edit moved 1 mm right and 0.5 mm up, one new zone beside the board), `zonesback` (the zones
//! moved, saved, read again and moved back: the original without its stored zone fills), `footprints` (every
//! footprint once more – the editor's copy and paste – `copies_dx=` mm to the right under a reference `ZZ<n>`, and
//! the first pad that has a net put on the new net `TR_BENCH_NET`).

use tr_edit::BoardEditor;
use tr_io_kicad::pcb_write::{flip_refusal, patch};
use tr_model::units::{mm, Point};
use tr_model::{Layer, ObjectId};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() != 4 {
        eprintln!(
            "usage: kicad_pcbedit <board.kicad_pcb> <out.kicad_pcb> <none|move|moveback|turn|flip|flipback|delete|add|redraw|graphics|zones|zonesback|footprints>"
        );
        std::process::exit(2);
    }
    let bytes = std::fs::read(&a[1]).expect("read board");
    let f = match tr_io_kicad::pcb_read::read_pcb_bytes("board", bytes) {
        Ok(f) => f,
        Err(e) => {
            println!("problems=1 read: {e}");
            std::process::exit(1);
        }
    };
    if a[3] == "flipback" || a[3] == "moveback" {
        // there and back in two sessions: edit, save, read the saved text, undo the edit by hand, save
        let flip = a[3] == "flipback";
        let run = |f: &tr_io_kicad::pcb_read::BoardFile, d: Point| {
            let mut ed = BoardEditor::new(f.board.clone());
            let ids: Vec<tr_model::ComponentId> =
                ed.board.components().iter().map(|c| c.id).collect();
            let (mut n, mut no) = (0usize, 0usize);
            if flip {
                for id in ids {
                    if flip_refusal(f, id).is_none() {
                        ed.flip_by(&[id.into()], "Flip");
                        n += 1;
                    } else {
                        no += 1;
                    }
                }
            } else {
                let mut all: Vec<ObjectId> = ids.iter().map(|c| ObjectId::from(*c)).collect();
                all.extend(
                    ed.board
                        .tracks()
                        .iter()
                        .filter(|t| t.component.is_none() && t.layer.is_copper())
                        .map(|t| ObjectId::from(t.id)),
                );
                all.extend(
                    ed.board
                        .arcs()
                        .iter()
                        .filter(|t| t.component.is_none() && t.layer.is_copper())
                        .map(|t| ObjectId::from(t.id)),
                );
                all.extend(ed.board.vias().iter().map(|t| ObjectId::from(t.id)));
                n = all.len();
                ed.move_by(&all, d, "Move");
            }
            patch(f, &ed.board).map(|p| (p.text, p.changed, n, no))
        };
        let d = Point::new(mm(1.0), mm(0.5));
        let result = run(&f, d).and_then(|(text, _, n, _)| {
            let again = tr_io_kicad::pcb_read::read_pcb_bytes("board", text.into_bytes())
                .map_err(|e| vec![format!("the edited board does not read: {e}")])?;
            run(&again, Point::ORIGIN - d).map(|(t, changed, n2, no2)| (t, changed, n, n2, no2))
        });
        match result {
            Ok((text, changed, n, n2, no)) => {
                std::fs::write(&a[2], &text).expect("write");
                println!(
                    "problems={} mode={} same_bytes={} lists_changed={changed} flipped={n} flipped_back={n2} not_flipped={no}",
                    usize::from(n != n2),
                    a[3],
                    text == f.doc.write()
                );
                std::process::exit(i32::from(n != n2));
            }
            Err(why) => {
                println!(
                    "REFUSED {}",
                    why.iter().take(4).cloned().collect::<Vec<_>>().join(" | ")
                );
                println!("problems=1 mode={}", a[3]);
                std::process::exit(1);
            }
        }
    }
    if a[3] == "zonesback" {
        // every zone moved, saved, read, moved back, saved: the original without its stored fills (an edited zone
        // goes out unfilled – the other program fills it again)
        let d = Point::new(mm(1.0), mm(0.5));
        let result = move_zones(&f, d).and_then(|(text, n, no)| {
            let again = tr_io_kicad::pcb_read::read_pcb_bytes("board", text.into_bytes())
                .map_err(|e| vec![format!("the edited board does not read: {e}")])?;
            move_zones(&again, Point::ORIGIN - d).map(|(t, n2, _)| (t, n, n2, no))
        });
        match result {
            Ok((text, n, n2, no)) => {
                std::fs::write(&a[2], &text).expect("write");
                // the outlines are the original's again: every line of the result is a line of the original
                let before = f.doc.write();
                let have: std::collections::HashSet<&str> = before.lines().collect();
                let foreign = text
                    .lines()
                    .filter(|l| !have.contains(l) && !l.trim_start().starts_with("(fill"))
                    .count();
                println!(
                    "problems={} mode=zonesback lists_changed={n} zones={n} zones_back={n2} zones_refused={no} foreign_lines={foreign}",
                    usize::from(n != n2 || foreign > 0),
                );
                std::process::exit(i32::from(n != n2 || foreign > 0));
            }
            Err(why) => {
                println!(
                    "REFUSED {}",
                    why.iter().take(4).cloned().collect::<Vec<_>>().join(" | ")
                );
                println!("problems=1 mode={}", a[3]);
                std::process::exit(1);
            }
        }
    }
    let mut ed = BoardEditor::new(f.board.clone());
    let (mut flipped, mut not_flipped) = (0usize, 0usize);
    let (mut zones, mut zones_refused) = (0usize, 0usize);
    let (mut copies, mut copies_dx) = (0usize, 0);
    let mut lib_refused = 0usize;
    // the footprint libraries of the project folder the board lies in (mode `library`)
    let tables = tr_io_kicad::libtable::read_project_tables(
        std::path::Path::new(&a[1])
            .parent()
            .unwrap_or(std::path::Path::new(".")),
    );
    let library = |nick: &str, name: &str| -> Option<String> {
        let folder = tables.rows.iter().find_map(|r| match (&r.place, r.kind) {
            (
                tr_io_kicad::libtable::Place::Path { path, exists: true },
                tr_io_kicad::libtable::LibKind::Footprints,
            ) if r.name == nick => Some(path.clone()),
            _ => None,
        })?;
        std::fs::read_to_string(tr_io_kicad::pcb_lib::file_of(&folder, name)).ok()
    };
    match a[3].as_str() {
        // one new object of every kind the writer saves (Q-120 part 4) beside the board, and the first free text
        // and the first single graphic line edited
        "graphics" => {
            let bb = ed.board.bbox();
            let o = Point::new(nm_grid(bb.max.x) + mm(5.0), nm_grid(bb.max.y) + mm(5.0));
            let at = |x: f64, y: f64| Point::new(o.x + mm(x), o.y + mm(y));
            let has = |l: Layer| f.layers.iter().any(|r| r.layer == Some(l));
            let silk = [
                Layer::Overlay(tr_model::Side::Top),
                Layer::Overlay(tr_model::Side::Bottom),
                Layer::Mechanical(3),
                Layer::Mechanical(4),
            ]
            .into_iter()
            .find(|l| has(*l));
            let copper = Layer::Copper(0);
            let net = ed.board.nets().iter().next().map(|n| n.id);
            if let Some(silk) = silk {
                ed.add_tracks(
                    &[(silk, at(0.0, 0.0), at(4.0, 0.0), mm(0.2), None)],
                    "Place Line",
                );
                ed.add_arc(
                    silk,
                    at(1.0, 3.0),
                    mm(1.0),
                    180.0,
                    0.0,
                    mm(0.2),
                    None,
                    "Place Arc",
                );
                ed.add_arc(
                    silk,
                    at(6.0, 3.0),
                    mm(1.25),
                    0.0,
                    360.0,
                    mm(0.15),
                    None,
                    "Place Circle",
                );
                let t = ed.add_text(
                    silk,
                    at(0.0, 6.0),
                    mm(1.2),
                    mm(0.18),
                    "Tracetium bench",
                    "Place String",
                );
                ed.edit_with("Rotate", |b| {
                    if let Some(t) = b.text_mut(t) {
                        t.rotation = 90.0;
                    }
                });
                ed.add_region(
                    silk,
                    &[at(10.0, 0.0), at(14.0, 0.0), at(14.0, 3.0)],
                    None,
                    "Place Region",
                );
            }
            ed.add_arc(
                copper,
                at(20.0, 0.0),
                mm(2.0),
                90.0,
                180.0,
                mm(0.25),
                net,
                "Place Arc",
            );
            ed.add_fill(copper, at(24.0, 0.0), at(28.0, 2.0), "Place Fill");
            // edits: the first free text – another string, taller, moved; the first graphic line – wider
            let linked = |id: u64, head: &str| {
                let src = f.doc.src();
                f.links.iter().any(|(i, l)| {
                    i.0 == id
                        && matches!(l, tr_io_kicad::pcb_read::Link::Root(r)
                            if f.doc.root().and_then(|x| x.items().get(*r as usize)).is_some_and(|n| n.is(src, head)))
                })
            };
            let text = f
                .board
                .texts()
                .iter()
                .find(|t| t.component.is_none() && linked(t.id.0, "gr_text"))
                .map(|t| t.id);
            let line = f
                .board
                .tracks()
                .iter()
                .find(|t| t.component.is_none() && linked(t.id.0, "gr_line"))
                .map(|t| t.id);
            ed.edit_with("Edit", |b| {
                if let Some(t) = text.and_then(|t| b.text_mut(t)) {
                    t.text.push_str(" (edited)");
                    t.height += mm(0.5);
                    t.position = t.position + Point::new(mm(1.0), mm(1.0));
                }
                if let Some(t) = line.and_then(|t| b.track_mut(t)) {
                    t.width += mm(0.05);
                }
            });
        }
        // every footprint once more, beside the board (the writer copies the list of the footprint of the same name),
        // and one pad on a net the file does not have (a new row of its net table)
        "footprints" => {
            let bb = ed.board.bbox();
            copies_dx = nm_grid(bb.max.x - bb.min.x) + mm(10.0);
            let ids: Vec<ObjectId> = ed.board.components().iter().map(|c| c.id.into()).collect();
            let before: std::collections::HashSet<u64> =
                ed.board.components().iter().map(|c| c.id.0).collect();
            let clip = ed.copy(&ids);
            ed.paste_special(
                &clip,
                Point::new(copies_dx, 0),
                "Paste",
                tr_edit::PasteOptions {
                    keep_nets: true,
                    ..Default::default()
                },
                |_, _| {},
            );
            let pad = ed
                .board
                .pads()
                .iter()
                .find(|p| p.net.is_some() && p.component.is_some())
                .map(|p| p.id);
            ed.edit_with("References", |b| {
                let new: Vec<tr_model::ComponentId> = b
                    .board()
                    .components()
                    .iter()
                    .filter(|c| !before.contains(&c.id.0))
                    .map(|c| c.id)
                    .collect();
                copies = new.len();
                for (k, id) in new.into_iter().enumerate() {
                    if let Some(c) = b.component_mut(id) {
                        c.designator = format!("ZZ{}", k + 1);
                    }
                }
                let n = b.net("TR_BENCH_NET");
                if let Some(p) = pad.and_then(|p| b.pad_mut(p)) {
                    p.net = Some(n);
                }
            });
        }
        // every footprint whose library file the project's fp-lib-table finds once more FROM THAT FILE, beside
        // the board on its original's side and angle (Q-120 part 5: the writer turns the library's list into a
        // board footprint)
        "library" => {
            let bb = ed.board.bbox();
            copies_dx = nm_grid(bb.max.x - bb.min.x) + mm(10.0);
            let all: Vec<tr_model::Component> = ed.board.components().iter().cloned().collect();
            let lib = &library;
            let file = &f;
            ed.edit_with("Place from library", |b| {
                for c in &all {
                    let Some(text) = lib(&c.library, &c.footprint) else {
                        continue;
                    };
                    let Ok((lb, lc)) = tr_io_kicad::pcb_lib::footprint(file, &text, &c.library)
                    else {
                        lib_refused += 1;
                        continue;
                    };
                    let Some(fp) = tr_conn::sync::Footprint::from_board_with_texts(&lb, lc) else {
                        continue;
                    };
                    copies += 1;
                    let mut comp = fp.component.clone();
                    comp.designator = format!("ZZ{copies}");
                    comp.comment = c.comment.clone();
                    let id = b.add_component_copy(&comp, &fp.parts);
                    let texts: Vec<(tr_model::TextId, tr_model::TextRole)> = b
                        .board()
                        .texts()
                        .iter()
                        .filter(|t| t.component == Some(id))
                        .map(|t| (t.id, t.role))
                        .collect();
                    for (t, role) in texts {
                        let new = match role {
                            tr_model::TextRole::Designator => comp.designator.clone(),
                            tr_model::TextRole::Comment => comp.comment.clone(),
                            _ => continue,
                        };
                        if let Some(x) = b.text_mut(t) {
                            x.text = new;
                        }
                    }
                    let at = Point::new(c.position.x + copies_dx, c.position.y);
                    b.translate(id, at);
                    if c.side == tr_model::Side::Bottom {
                        b.flip_component(id, at.x);
                    }
                    let rot = b.board().component(id).map(|x| x.rotation).unwrap_or(0.0);
                    let turn = (c.rotation - rot).rem_euclid(360.0);
                    if turn != 0.0 {
                        b.rotate_component(id, at, turn);
                    }
                }
            });
        }
        // every zone moved (the ones the writer can edit), and one new zone beside the board
        "zones" => {
            let ids: Vec<tr_model::PolygonId> = ed.board.polygons().iter().map(|z| z.id).collect();
            let d = Point::new(mm(1.0), mm(0.5));
            ed.edit_with("Move zones", |b| {
                for id in &ids {
                    if tr_io_kicad::pcb_write::zone_refusal(&f, *id).is_some() {
                        zones_refused += 1;
                        continue;
                    }
                    zones += 1;
                    if let Some(z) = b.polygon_mut(*id) {
                        z.outline = z.outline.translated(d);
                    }
                }
            });
            let bb = ed.board.bbox();
            let o = Point::new(nm_grid(bb.max.x) + mm(5.0), nm_grid(bb.max.y) + mm(5.0));
            let net = ed.board.polygons().iter().next().and_then(|z| z.net);
            ed.add_polygon(
                Layer::Copper(0),
                &[
                    o,
                    Point::new(o.x + mm(10.0), o.y),
                    Point::new(o.x + mm(10.0), o.y + mm(8.0)),
                    Point::new(o.x, o.y + mm(8.0)),
                ],
                net,
                "Tracetium bench",
                |_, _| None,
                "Place Polygon Pour",
            );
        }
        "move" => {
            let mut ids: Vec<ObjectId> =
                ed.board.components().iter().map(|c| c.id.into()).collect();
            ids.extend(
                ed.board
                    .tracks()
                    .iter()
                    .filter(|t| t.component.is_none() && t.layer.is_copper())
                    .map(|t| ObjectId::from(t.id)),
            );
            ids.extend(
                ed.board
                    .arcs()
                    .iter()
                    .filter(|t| t.component.is_none() && t.layer.is_copper())
                    .map(|t| ObjectId::from(t.id)),
            );
            ids.extend(ed.board.vias().iter().map(|t| ObjectId::from(t.id)));
            ed.move_by(&ids, Point::new(mm(1.0), mm(0.5)), "Move");
        }
        "turn" => {
            let ids: Vec<ObjectId> = ed.board.components().iter().map(|c| c.id.into()).collect();
            for id in ids {
                ed.rotate_by(&[id], 90.0, "Rotate");
            }
        }
        "flip" => {
            // every footprint to the other side, one by one (each about its own point), as the editor does it
            // (the footprints the writer refuses by name stay where they are and are counted)
            let ids: Vec<tr_model::ComponentId> =
                ed.board.components().iter().map(|c| c.id).collect();
            for id in ids {
                match flip_refusal(&f, id) {
                    None => {
                        ed.flip_by(&[id.into()], "Flip");
                        flipped += 1;
                    }
                    Some(why) => {
                        not_flipped += 1;
                        eprintln!("not flipped: {why}");
                    }
                }
            }
        }
        "delete" => {
            let ids: Vec<ObjectId> = ed
                .board
                .vias()
                .iter()
                .map(|t| ObjectId::from(t.id))
                .collect();
            ed.delete(&ids, "Delete");
        }
        // every free copper track and through via deleted and drawn again where it was (what the router does to
        // the objects it drags): the writer gives each new object the list of the deleted one, so nothing changes
        "redraw" => {
            let copper = ed.board.copper_count();
            let tracks: Vec<_> = ed
                .board
                .tracks()
                .iter()
                .filter(|t| t.component.is_none() && t.layer.is_copper())
                .map(|t| (t.id, (t.layer, t.start, t.end, t.width, t.net)))
                .collect();
            let vias: Vec<_> = ed
                .board
                .vias()
                .iter()
                .filter(|v| v.is_through(copper))
                .map(|v| (v.id, v.position, v.diameter, v.hole, v.net))
                .collect();
            let mut ids: Vec<ObjectId> = tracks.iter().map(|t| ObjectId::from(t.0)).collect();
            ids.extend(vias.iter().map(|v| ObjectId::from(v.0)));
            ed.delete(&ids, "Delete");
            // one edit: every single step would keep a copy of the board for undo
            ed.edit_with("Draw again", |b| {
                for (_, (layer, start, end, width, net)) in &tracks {
                    b.add_track(*layer, *start, *end, *width, *net);
                }
                for (_, at, d, h, net) in &vias {
                    b.add_via(*at, *d, *h, *net);
                }
            });
        }
        "add" => {
            let first = ed
                .board
                .tracks()
                .iter()
                .find(|t| t.component.is_none() && t.layer.is_copper() && t.net.is_some())
                .map(|t| (t.layer, t.end, t.width, t.net));
            if let Some((layer, at, w, net)) = first {
                let to = Point::new(at.x + mm(1.0), at.y + mm(1.0));
                ed.add_tracks(&[(layer, at, to, w, net)], "Route");
                ed.add_via(to, mm(0.8), mm(0.4), net, "Place Via");
            }
            if let Some(c) = ed.board.components().iter().next().map(|c| c.id) {
                ed.edit_with("Value", |b| {
                    if let Some(c) = b.component_mut(c) {
                        c.comment = "EDITED".into();
                    }
                });
            }
        }
        _ => {}
    }
    match tr_io_kicad::pcb_write::patch_with(&f, &ed.board, &library) {
        Ok(p) => {
            let before = f.doc.write();
            let (x, y): (Vec<&str>, Vec<&str>) =
                (before.lines().collect(), p.text.lines().collect());
            let mut set = std::collections::HashMap::<&str, i64>::new();
            for l in &x {
                *set.entry(l).or_default() += 1;
            }
            for l in &y {
                *set.entry(l).or_default() -= 1;
            }
            let lines = set
                .values()
                .filter(|v| **v > 0)
                .map(|v| *v as usize)
                .sum::<usize>()
                .max(
                    set.values()
                        .filter(|v| **v < 0)
                        .map(|v| (-*v) as usize)
                        .sum::<usize>(),
                );
            std::fs::write(&a[2], &p.text).expect("write");
            println!(
                "problems=0 mode={} same_bytes={} lists_changed={} added={} deleted={} lines_changed={lines} footprints={} tracks={} vias={} flipped={flipped} not_flipped={not_flipped} zones={zones} zones_refused={zones_refused} library_refused={lib_refused} copies={copies} copies_dx={}",
                a[3],
                before == p.text,
                p.changed,
                p.added,
                p.deleted,
                ed.board.components().len(),
                ed.board.tracks().len(),
                ed.board.vias().len(),
                copies_dx as f64 / 1e8
            );
        }
        Err(why) => {
            println!(
                "REFUSED {}",
                why.iter().take(4).cloned().collect::<Vec<_>>().join(" | ")
            );
            println!("problems=1 mode={}", a[3]);
            std::process::exit(1);
        }
    }
}

/// `c` on the nanometre grid of the files.
fn nm_grid(c: tr_model::units::Coord) -> tr_model::units::Coord {
    (c / 100) * 100
}

/// Every zone the writer can edit moved by `d` (all pours of one zone alike), saved: the text, how many pours moved,
/// how many the writer refuses by name.
fn move_zones(
    f: &tr_io_kicad::pcb_read::BoardFile,
    d: Point,
) -> Result<(String, usize, usize), Vec<String>> {
    let mut ed = BoardEditor::new(f.board.clone());
    let ids: Vec<tr_model::PolygonId> = ed.board.polygons().iter().map(|z| z.id).collect();
    let (mut n, mut no) = (0usize, 0usize);
    ed.edit_with("Move zones", |b| {
        for id in &ids {
            if tr_io_kicad::pcb_write::zone_refusal(f, *id).is_some() {
                no += 1;
                continue;
            }
            n += 1;
            if let Some(z) = b.polygon_mut(*id) {
                z.outline = z.outline.translated(d);
            }
        }
    });
    patch(f, &ed.board).map(|p| (p.text, n, no))
}
