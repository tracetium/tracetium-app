//! Library footprints against the other program's own placed footprints (black box, differential):
//! `kicad_fpcmp <board.kicad_pcb> [-v]` – the board of a project folder whose `fp-lib-table` names footprint
//! libraries inside that folder.
//!
//! For every footprint of the board whose library file is found: the file is turned into a board footprint by
//! this crate (`pcb_lib`), placed on the footprint's own place, side and angle with the editor's operations under
//! the reference `<ref>_L`, and its pads are compared with the pads the other program wrote for the original
//! (name, place, turn, shape, hole, mask values). Then the board with all those copies is saved by the writer
//! (`pcb_write::patch_with`, which reads its own result back). Prints one line of numbers; exit code 1 when a
//! footprint differs for a reason that is not the board's own (see `cause`).

use std::collections::BTreeMap;
use tr_io_kicad::libtable::{LibKind, Place};
use tr_model::{BoardBuilder, Point, Side, TextRole};

fn pads(b: &tr_model::Board, c: tr_model::ComponentId) -> Vec<String> {
    let mut v: Vec<String> = b
        .pads_of(c)
        .map(|p| {
            let mut q = p.clone();
            q.id = tr_model::PadId(0);
            q.component = None;
            q.net = None;
            // 1 nm
            q.position = Point::new(
                (p.position.x + 50).div_euclid(100),
                (p.position.y + 50).div_euclid(100),
            );
            q.rotation = (p.rotation.rem_euclid(360.0) * 1000.0).round() / 1000.0 % 360.0;
            format!("{q:?}")
        })
        .collect();
    v.sort();
    v
}

/// The pads of the two footprints are the same but for their places, and no place is more than a nanometre off:
/// the other program's own rounding on the board (OBSERVED: a demo board of 10.0 keeps a pad of three footprints
/// at 0.509999 / 0.649999 mm where their library file and their twins on the same board say 0.51 / 0.65).
fn a_nanometre_off(
    b: &tr_model::Board,
    x: tr_model::ComponentId,
    y: tr_model::ComponentId,
) -> bool {
    let list = |c: tr_model::ComponentId| {
        let mut v: Vec<(String, Point)> = b
            .pads_of(c)
            .map(|p| {
                let mut q = p.clone();
                q.id = tr_model::PadId(0);
                q.component = None;
                q.net = None;
                q.position = Point::ORIGIN;
                q.rotation = (p.rotation.rem_euclid(360.0) * 1000.0).round() / 1000.0 % 360.0;
                (format!("{}|{q:?}", p.name), p.position)
            })
            .collect();
        v.sort_by(|m, n| (&m.0, m.1.x, m.1.y).cmp(&(&n.0, n.1.x, n.1.y)));
        v
    };
    let (l, r) = (list(x), list(y));
    l.len() == r.len()
        && l.iter().zip(&r).all(|(m, n)| {
            m.0 == n.0 && (m.1.x - n.1.x).abs() <= 105 && (m.1.y - n.1.y).abs() <= 105
        })
}

/// The copper of the pads of `c`, layer by layer, as areas – and what else a pad is (name, hole, mask values).
fn copper(
    b: &tr_model::Board,
    c: tr_model::ComponentId,
) -> Vec<(String, Vec<tr_geom::boolean::Shapes>)> {
    let n = b.copper_count();
    let mut v: Vec<(String, Vec<tr_geom::boolean::Shapes>)> = b
        .pads_of(c)
        .map(|p| {
            let mut q = p.clone();
            q.id = tr_model::PadId(0);
            q.component = None;
            q.net = None;
            q.rotation = 0.0;
            q.position = Point::new(
                (p.position.x + 50).div_euclid(100),
                (p.position.y + 50).div_euclid(100),
            );
            if let Some(h) = &mut q.hole {
                // where the hole really is
                let (sn, cs) = p.rotation.to_radians().sin_cos();
                let (ox, oy) = (h.offset.x as f64, h.offset.y as f64);
                h.offset = Point::new(
                    ((ox * cs - oy * sn) / 100.0).round() as tr_model::Coord,
                    ((ox * sn + oy * cs) / 100.0).round() as tr_model::Coord,
                );
                if let tr_model::HoleKind::Slot { rotation, .. } = &mut h.kind {
                    *rotation = ((*rotation + p.rotation).rem_euclid(180.0) * 1000.0).round()
                        / 1000.0
                        % 180.0;
                }
            }
            let shapes = (0..n)
                .map(|i| match p.shape_on(i, n) {
                    Some(s) => tr_geom::boolean::to_polys(
                        &tr_geom::model::pad_shape(
                            s,
                            tr_geom::shape::Pt::new(p.position.x, p.position.y),
                            p.rotation,
                        ),
                        100,
                        false,
                    ),
                    None => Vec::new(),
                })
                .collect();
            // the stack itself is compared as copper
            q.stack = tr_model::PadStack::Smd {
                layer: tr_model::Layer::Copper(0),
                shape: tr_model::PadShape::Simple {
                    kind: tr_model::PadShapeKind::Round,
                    size_x: 0,
                    size_y: 0,
                    offset: Point::ORIGIN,
                },
            };
            (format!("{}|{q:?}", p.is_smd()), shapes)
        })
        .collect();
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v
}

/// The same pads as copper: every pad's area on every layer differs by less than a thousandth.
fn same_copper(b: &tr_model::Board, x: tr_model::ComponentId, y: tr_model::ComponentId) -> bool {
    let (a, c) = (copper(b, x), copper(b, y));
    a.len() == c.len()
        && a.iter().zip(&c).all(|(p, q)| {
            p.0 == q.0
                && p.1.iter().zip(&q.1).all(|(s, t)| {
                    let whole = tr_geom::boolean::area(s).max(tr_geom::boolean::area(t));
                    tr_geom::boolean::area(&tr_geom::boolean::xor(s, t)) <= whole * 1e-3
                })
        })
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 2 {
        eprintln!("usage: kicad_fpcmp <board.kicad_pcb> [-v]");
        std::process::exit(2);
    }
    let verbose = a.iter().any(|x| x == "-v");
    let path = std::path::Path::new(&a[1]);
    let dir = path.parent().unwrap_or(std::path::Path::new("."));
    let file =
        match tr_io_kicad::pcb_read::read_pcb_bytes("board", std::fs::read(path).expect("read")) {
            Ok(f) => f,
            Err(e) => {
                println!("problems=1 read: {e}");
                std::process::exit(1);
            }
        };
    let tables = tr_io_kicad::libtable::read_project_tables(dir);
    let folder = |nick: &str| {
        tables.rows.iter().find_map(|r| match (&r.place, r.kind) {
            (Place::Path { path, exists: true }, LibKind::Footprints) if r.name == nick => {
                Some(path.clone())
            }
            _ => None,
        })
    };
    let text = |nick: &str, name: &str| {
        let f = tr_io_kicad::pcb_lib::file_of(&folder(nick)?, name);
        std::fs::read_to_string(f).ok()
    };
    let mut b = BoardBuilder::from_board(file.board.clone());
    let (mut found, mut same, mut refused, mut same_as_copper) = (0usize, 0usize, 0usize, 0usize);
    let mut differ: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut placed: Vec<(tr_model::ComponentId, tr_model::ComponentId)> = Vec::new();
    for c in file.board.components().iter() {
        let Some(t) = text(&c.library, &c.footprint) else {
            continue;
        };
        found += 1;
        let (lb, lc) = match tr_io_kicad::pcb_lib::footprint(&file, &t, &c.library) {
            Ok(x) => x,
            Err(e) => {
                refused += 1;
                if verbose {
                    println!(
                        "REFUSED {} {}:{} – {e}",
                        c.designator, c.library, c.footprint
                    );
                }
                continue;
            }
        };
        let Some(fp) = tr_conn::sync::Footprint::from_board_with_texts(&lb, lc) else {
            continue;
        };
        let mut comp = fp.component.clone();
        comp.designator = format!("{}_L", c.designator);
        comp.comment = c.comment.clone();
        let id = b.add_component_copy(&comp, &fp.parts);
        let texts: Vec<(tr_model::TextId, TextRole)> = b
            .board()
            .texts()
            .iter()
            .filter(|t| t.component == Some(id))
            .map(|t| (t.id, t.role))
            .collect();
        for (t, role) in texts {
            let new = match role {
                TextRole::Designator => comp.designator.clone(),
                TextRole::Comment => comp.comment.clone(),
                _ => continue,
            };
            if let Some(x) = b.text_mut(t) {
                x.text = new;
            }
        }
        b.translate(id, c.position);
        if c.side == Side::Bottom {
            b.flip_component(id, c.position.x);
        }
        let rot = b.board().component(id).map(|x| x.rotation).unwrap_or(0.0);
        let turn = (c.rotation - rot).rem_euclid(360.0);
        if turn != 0.0 {
            b.rotate_component(id, c.position, turn);
        }
        placed.push((c.id, id));
    }
    let edited = b.build();
    for (orig, copy) in &placed {
        let (po, pc) = (pads(&edited, *orig), pads(&edited, *copy));
        if po == pc {
            same += 1;
            continue;
        }
        let c = edited.component(*orig).unwrap();
        // why: other pad count / names = the board's footprint is not the library's any more
        let names = |v: tr_model::ComponentId| {
            let mut n: Vec<String> = edited.pads_of(v).map(|p| p.name.clone()).collect();
            n.sort();
            n
        };
        let cause = if names(*orig) != names(*copy) {
            "other pads (board footprint edited or library changed)"
        } else if same_copper(&edited, *orig, *copy) {
            same_as_copper += 1;
            continue;
        } else if a_nanometre_off(&edited, *orig, *copy) {
            "a pad of the board's footprint is a nanometre off its library's place (the board's own rounding)"
        } else {
            "same pad names, other values"
        };
        let mut line = format!("{} {}:{}", c.designator, c.library, c.footprint);
        if verbose {
            if let Some((x, y)) = po.iter().zip(&pc).find(|(x, y)| x != y) {
                line.push_str(&format!("\n   tool {x}\n   ours {y}"));
            }
        }
        differ.entry(cause.to_string()).or_default().push(line);
    }
    // the writer: every copy saved from its library file, read back by `patch_with` itself
    let saved = tr_io_kicad::pcb_write::patch_with(&file, &edited, &|n, f| text(n, f));
    let write = match &saved {
        Ok(_) => "ok".to_string(),
        Err(why) => format!(
            "REFUSED {}",
            why.iter().take(3).cloned().collect::<Vec<_>>().join(" | ")
        ),
    };
    if let (Ok(p), Some(out)) = (
        &saved,
        a.iter().position(|x| x == "-o").and_then(|k| a.get(k + 1)),
    ) {
        std::fs::write(out, &p.text).expect("write");
    }
    let hard = differ
        .get("same pad names, other values")
        .map_or(0, Vec::len);
    for (cause, list) in &differ {
        println!("DIFFER {cause}: {}", list.len());
        if verbose {
            for l in list.iter().take(6) {
                println!("  {l}");
            }
        }
    }
    let problems = hard + usize::from(saved.is_err());
    println!(
        "footprints={} with library file={found} refused={refused} same pads={same} same copper (turn spelled otherwise)={same_as_copper} differ={} | saved: {write} | problems={problems}",
        file.board.components().len(),
        placed.len() - same - same_as_copper,
    );
    std::process::exit(i32::from(problems > 0));
}
