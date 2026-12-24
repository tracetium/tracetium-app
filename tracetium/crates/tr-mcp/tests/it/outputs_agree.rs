//! Every fabrication output of ONE board, over every way to write it (menu, output job, order package, MCP), read back
//! from the files: the holes and slots, their lands, the mask, the drill drawings, the test points and the placed parts
//! agree – also when the board has an origin of its own. A set may count from another origin than the next set, but
//! everything in one set counts from the same one.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde_json::json;
use tr_io_gerber::{read_excellon, read_gerber, DrillHit, GShape, Image, Template};
use tr_mcp::Server;
use tr_model::{mm, BoardBuilder, Hole, HoleKind, PadShape, Point};
use tr_ui::{OutputKind, TracetiumApp};

const DOC: &str = "Demo.PcbDoc";

/// Position (µm). Files round to 0.1 µm or 1 µm, so positions within [`NEAR`] are the same.
type Um = (f64, f64);
const NEAR: f64 = 1.5;

fn um(p: Point) -> Um {
    (p.x as f64 / mm(0.001) as f64, p.y as f64 / mm(0.001) as f64)
}

fn near(a: Um, b: Um) -> bool {
    (a.0 - b.0).abs() <= NEAR && (a.1 - b.1).abs() <= NEAR
}

/// A drilled hole or a slot: its middle, the diameter, the way from one end's centre to the other (0 / 0 = round), and
/// whether its wall is plated.
#[derive(Clone, Copy, Debug)]
struct Drilled {
    at: Um,
    diameter: f64,
    way: Um,
    plated: bool,
}

impl Drilled {
    fn between(a: Um, b: Um, diameter: f64, plated: bool) -> Drilled {
        let (mut a, mut b) = (a, b);
        if (b.0 - a.0, b.1 - a.1) < (-NEAR, 0.0) || ((b.0 - a.0).abs() <= NEAR && b.1 < a.1) {
            std::mem::swap(&mut a, &mut b);
        }
        Drilled {
            at: ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0),
            diameter,
            way: (b.0 - a.0, b.1 - a.1),
            plated,
        }
    }

    fn is(&self, o: &Drilled) -> bool {
        let size = (self.diameter - o.diameter).abs() <= NEAR;
        near(self.at, o.at) && near(self.way, o.way) && size && self.plated == o.plated
    }
}

/// `list` counted from `origin`.
fn from(list: &[Drilled], origin: Um) -> Vec<Drilled> {
    let mut out = list.to_vec();
    for d in &mut out {
        d.at = (d.at.0 - origin.0, d.at.1 - origin.1);
    }
    out
}

#[track_caller]
fn same_holes(what: &str, got: &[Drilled], want: &[Drilled]) {
    assert_eq!(got.len(), want.len(), "{what}: {got:#?}");
    for w in want {
        assert!(got.iter().any(|g| g.is(w)), "{what}: no {w:?} in {got:#?}");
    }
}

/// The files of a folder, by name.
fn files(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let list = std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
    list.map(|f| f.unwrap().path())
        .filter(|f| f.is_file())
        .map(|f| {
            let name = f.file_name().unwrap().to_string_lossy().to_string();
            (name, std::fs::read(f).unwrap())
        })
        .collect()
}

fn excellon(set: &BTreeMap<String, Vec<u8>>) -> Vec<Drilled> {
    let mut out = Vec::new();
    for (_, bytes) in set.iter().filter(|(n, _)| n.ends_with(".drl")) {
        let file = read_excellon(bytes);
        let plated = file.plated().unwrap();
        for h in &file.hits {
            let diameter =
                file.tools[&h.tool()].diameter.expect("a diameter") as f64 / mm(0.001) as f64;
            let (a, b) = match h {
                DrillHit::Drill { at, .. } => (*at, *at),
                DrillHit::Slot { a, b, .. } => (*a, *b),
            };
            out.push(Drilled::between(um(a), um(b), diameter, plated));
        }
    }
    out
}

/// The Gerber image of a set whose `.FileFunction` begins with `function`.
fn images(set: &BTreeMap<String, Vec<u8>>, function: &str) -> Vec<Image> {
    let gerber = set.iter().filter(|(n, _)| n.ends_with(".gbr"));
    gerber
        .map(|(_, bytes)| read_gerber(bytes, mm(0.0001)))
        .filter(|i| {
            i.file_function
                .as_deref()
                .is_some_and(|f| f.starts_with(function))
        })
        .collect()
}

fn image(set: &BTreeMap<String, Vec<u8>>, function: &str) -> Image {
    let mut found = images(set, function);
    assert_eq!(found.len(), 1, "{function} in {:?}", set.keys());
    found.remove(0)
}

fn flashes(i: &Image) -> Vec<Um> {
    let at = |s: &GShape| match s {
        GShape::Flash { at, .. } => Some(um(*at)),
        _ => None,
    };
    i.objects.iter().filter_map(|o| at(&o.shape)).collect()
}

/// The holes of the drill files in Gerber format.
fn gerber_drill(set: &BTreeMap<String, Vec<u8>>) -> Vec<Drilled> {
    let mut out = Vec::new();
    let of = |function: &str, plated| images(set, function).into_iter().map(move |i| (i, plated));
    for (i, plated) in of("Plated,", true).chain(of("NonPlated,", false)) {
        for o in &i.objects {
            let (ap, a, b) = match &o.shape {
                GShape::Flash { ap, at } => (ap, *at, *at),
                GShape::Line { ap, a, b } => (ap, *a, *b),
                s => panic!("{s:?} in a drill file"),
            };
            let Template::Circle { d, .. } = i.apertures[ap].template else {
                panic!("{:?} in a drill file", i.apertures[ap]);
            };
            let diameter = d as f64 / mm(0.001) as f64;
            out.push(Drilled::between(um(a), um(b), diameter, plated));
        }
    }
    out
}

/// The value of `name="…"` in the text of an XML element.
fn attr(element: &str, name: &str) -> f64 {
    let (_, rest) = element
        .split_once(&format!(" {name}=\""))
        .unwrap_or_else(|| panic!("{name}: {element}"));
    rest.split('"').next().unwrap().parse().unwrap()
}

fn ipc2581(xml: &str) -> Vec<Drilled> {
    let point = |e: &str| (attr(e, "x") * 1000.0, attr(e, "y") * 1000.0);
    let mut out = Vec::new();
    for e in xml.split("<Hole ").skip(1) {
        let e = format!(" {}", e.split('>').next().unwrap());
        out.push(Drilled::between(
            point(&e),
            point(&e),
            attr(&e, "diameter") * 1000.0,
            !e.contains("\"NONPLATED\""),
        ));
    }
    for e in xml.split("<SlotCavity ").skip(1) {
        let e = e.split("</SlotCavity>").next().unwrap();
        let part = |tag: &str| e.split(tag).nth(1).and_then(|t| t.split('>').next());
        let at = point(part("<Location").unwrap());
        let oval = part("<Oval").unwrap();
        let turn = part("<Xform")
            .map_or(0.0, |x| attr(x, "rotation"))
            .to_radians();
        let half = (attr(oval, "width") - attr(oval, "height")) * 500.0;
        let (dx, dy) = (half * turn.cos(), half * turn.sin());
        out.push(Drilled::between(
            (at.0 - dx, at.1 - dy),
            (at.0 + dx, at.1 + dy),
            attr(oval, "height") * 1000.0,
            !e.contains("\"NONPLATED\""),
        ));
    }
    out
}

/// The text files of an ODB++ job (`.tgz`): name → text.
fn odb(bytes: &[u8]) -> BTreeMap<String, String> {
    let mut tar = Vec::new();
    flate2::read::GzDecoder::new(bytes)
        .read_to_end(&mut tar)
        .unwrap();
    let text = |b: &[u8]| {
        String::from_utf8_lossy(b)
            .trim_end_matches('\0')
            .to_string()
    };
    let (mut out, mut at) = (BTreeMap::new(), 0);
    while at + 512 <= tar.len() && tar[at] != 0 {
        let head = &tar[at..at + 512];
        let field = |from: usize, to: usize| {
            text(&head[from..to])
                .split('\0')
                .next()
                .unwrap()
                .to_string()
        };
        let size = usize::from_str_radix(field(124, 136).trim(), 8).unwrap();
        out.insert(field(0, 100), text(&tar[at + 512..at + 512 + size]));
        at += 512 + size.div_ceil(512) * 512;
    }
    out
}

fn odb_holes(job: &BTreeMap<String, String>) -> Vec<Drilled> {
    let mut out = Vec::new();
    let drill = |n: &str| n.contains("/layers/drill_") && n.ends_with("/features");
    for (name, text) in job.iter().filter(|(n, _)| drill(n)) {
        let plated = !name.contains("non-plated");
        let mut tools = BTreeMap::new();
        for l in text.lines() {
            let f: Vec<&str> = l.split(';').next().unwrap().split_whitespace().collect();
            let at = |i: usize| {
                (
                    f[i].parse::<f64>().unwrap() * 1000.0,
                    f[i + 1].parse::<f64>().unwrap() * 1000.0,
                )
            };
            match f.first() {
                Some(t) if t.starts_with('$') => {
                    let round = f[1].strip_prefix('r').expect("a round tool");
                    tools.insert(t[1..].to_string(), round.parse::<f64>().unwrap());
                }
                Some(&"P") => out.push(Drilled::between(at(1), at(1), tools[f[3]], plated)),
                Some(&"L") => out.push(Drilled::between(at(1), at(3), tools[f[5]], plated)),
                _ => {}
            }
        }
    }
    out
}

/// Middles of the pads of a layer in an IPC-2581 document.
fn ipc2581_pads(xml: &str, layer: &str) -> Vec<Um> {
    let start = format!("<LayerFeature layerRef=\"{layer}\">");
    let (_, rest) = xml.split_once(&start).unwrap_or_else(|| panic!("{layer}"));
    let own = rest.split("</LayerFeature>").next().unwrap();
    let at = |pad: &str| {
        let e = pad.split("<Location").nth(1).unwrap();
        (attr(e, "x") * 1000.0, attr(e, "y") * 1000.0)
    };
    own.split("<Pad>").skip(1).map(at).collect()
}

/// Middles of the pads of a layer in an ODB++ job.
fn odb_pads(job: &BTreeMap<String, String>, layer: &str) -> Vec<Um> {
    let end = format!("/layers/{layer}/features");
    let (_, text) = job.iter().find(|(n, _)| n.ends_with(&end)).unwrap();
    let pads = text.lines().filter_map(|l| l.strip_prefix("P "));
    pads.map(|l| {
        let mut at = l.split(' ').map(|v| v.parse::<f64>().unwrap() * 1000.0);
        (at.next().unwrap(), at.next().unwrap())
    })
    .collect()
}

/// Both lists have the same positions, `got` counted from `origin`.
#[track_caller]
fn same_places(what: &str, got: &[Um], want: &[Um], origin: Um) {
    assert_eq!(got.len(), want.len(), "{what}: {got:?}, not {want:?}");
    for w in want {
        let w = (w.0 - origin.0, w.1 - origin.1);
        assert!(
            got.iter().any(|g| near(*g, w)),
            "{what}: no {w:?} in {got:?}"
        );
    }
}

/// The corners of the box around `points`: lower left, upper right.
fn corners(points: &[Um]) -> [Um; 2] {
    let end = |f: &dyn Fn(&Um) -> f64| points.iter().map(f).fold(f64::MIN, f64::max);
    [
        (-end(&|p| -p.0), -end(&|p| -p.1)),
        (end(&|p| p.0), end(&|p| p.1)),
    ]
}

/// The outline of the board: 40 mm × 30 mm from 0 / 0.
const OUTLINE: [Um; 2] = [(0.0, 0.0), (40_000.0, 30_000.0)];

/// Every hole stands in the middle of its symbol in the drill drawing.
#[track_caller]
fn drawn(what: &str, drawing: &Image, holes: &[Drilled]) {
    let mut ends = Vec::new();
    for o in &drawing.objects {
        match &o.shape {
            GShape::Line { a, b, .. } => ends.extend([um(*a), um(*b)]),
            GShape::Arc { start, center, .. } => {
                let (s, c) = (um(*start), um(*center));
                let r = (s.0 - c.0).hypot(s.1 - c.1);
                ends.extend([(c.0 - r, c.1 - r), (c.0 + r, c.1 + r)]);
            }
            _ => {}
        }
    }
    for h in holes {
        // a symbol reaches 0.508 mm to each side; the holes of the board are further apart than that
        let own = ends.iter().map(|e| (e.0 - h.at.0, e.1 - h.at.1));
        let own: Vec<Um> = own
            .filter(|e| e.0.abs() < 520.0 && e.1.abs() < 520.0)
            .collect();
        assert!(own.len() >= 2, "{what}: nothing drawn at {h:?}");
        let side = |f: &dyn Fn(&Um) -> f64| own.iter().map(f).fold(f64::MIN, f64::max);
        let (left, right) = (side(&|e| -e.0), side(&|e| e.0));
        let (down, up) = (side(&|e| -e.1), side(&|e| e.1));
        assert!(
            near((left, down), (right, up)),
            "{what}: beside {h:?}: {own:?}"
        );
    }
}

/// Every hole has its cross in the drill guide, as wide and as high as the diameter; there is no other line.
#[track_caller]
fn guided(what: &str, guide: &Image, holes: &[Drilled]) {
    let line = |s: &GShape| match s {
        GShape::Line { a, b, .. } => Drilled::between(um(*a), um(*b), 0.0, true),
        s => panic!("{what}: {s:?}"),
    };
    let lines: Vec<Drilled> = guide.objects.iter().map(|o| line(&o.shape)).collect();
    let arms = holes
        .iter()
        .flat_map(|h| [(h.diameter, 0.0), (0.0, h.diameter)].map(|way| (h.at, way)));
    let want = arms.map(|(at, way)| Drilled {
        at,
        diameter: 0.0,
        way,
        plated: true,
    });
    same_holes(what, &lines, &want.collect::<Vec<_>>());
}

/// Positions of the test point report: all of them, with the diameter and the plating of those with a hole.
fn test_points(text: &str) -> Vec<(Um, Option<(f64, bool)>)> {
    let records = text
        .lines()
        .filter(|l| ["317", "327", "367"].contains(&l.get(..3).unwrap_or("")));
    records
        .map(|l| {
            let at = (l[42..49].parse().unwrap(), l[50..57].parse().unwrap());
            let hole = || (l[33..37].parse().unwrap(), &l[37..38] == "P");
            (at, (&l[32..33] == "D").then(hole))
        })
        .collect()
}

/// Designator → position, side and angle of a pick-and-place file: the plain one (columns X, Y) or the report of an
/// output job (Center-X(mm), Center-Y(mm) below a header).
fn placed(csv: &[u8]) -> BTreeMap<String, (Um, String, f64)> {
    let text = String::from_utf8(csv.to_vec()).unwrap().replace('"', "");
    let mut lines = text.lines().skip_while(|l| !l.starts_with("Designator,"));
    let names: Vec<&str> = lines.next().unwrap().split(',').collect();
    let column = |a: &str, b: &str| names.iter().position(|n| [a, b].contains(n)).unwrap();
    let (x, y) = (column("X", "Center-X(mm)"), column("Y", "Center-Y(mm)"));
    let (layer, turn) = (column("Layer", "Layer"), column("Rotation", "Rotation"));
    let rows = lines.map(|l| l.split(',').collect::<Vec<_>>());
    rows.map(|r| {
        let mm = |s: &str| s.trim_end_matches("mm").parse::<f64>().unwrap() * 1000.0;
        let side = r[layer].trim_end_matches("Layer").to_string();
        let part = ((mm(r[x]), mm(r[y])), side, r[turn].parse().unwrap());
        (r[0].to_string(), part)
    })
    .collect()
}

/// Everything inside one Gerber set: holes on lands, lands and mask openings, the drill drawings, the job file.
#[track_caller]
fn check_set(what: &str, set: &BTreeMap<String, Vec<u8>>, holes: &[Drilled], origin: Um) {
    same_holes(&format!("{what}: Excellon"), &excellon(set), holes);
    let sides = [("L1,Top", "Top"), ("L2,Bot", "Bot")];
    for (copper, side) in sides {
        let lands = flashes(&image(set, &format!("Copper,{copper}")));
        let mask = flashes(&image(set, &format!("Soldermask,{side}")));
        let paste = flashes(&image(set, &format!("Paste,{side}")));
        for h in holes {
            assert!(
                lands.iter().any(|l| near(*l, h.at)),
                "{what} {side}: {h:?} is on no land"
            );
        }
        // the paste is printed on the lands without a hole
        let mut bare = lands.clone();
        bare.retain(|l| !holes.iter().any(|h| near(*l, h.at)));
        assert!(bare.len() >= 2, "{what} {side}: the pads of a resistor");
        same_places(&format!("{what} {side}: paste"), &paste, &bare, (0.0, 0.0));
        for m in &mask {
            assert!(
                lands.iter().any(|l| near(*l, *m)),
                "{what} {side}: opening {m:?} is on no land"
            );
        }
        for l in &lands {
            assert!(
                mask.iter().any(|m| near(*l, *m)),
                "{what} {side}: land {l:?} is covered"
            );
        }
    }
    let mut outline = Vec::new();
    for o in &image(set, "Profile").objects {
        let GShape::Line { a, b, .. } = &o.shape else {
            panic!("{what}: {:?} in the outline", o.shape);
        };
        outline.extend([um(*a), um(*b)]);
    }
    let what_line = format!("{what}: outline");
    same_places(&what_line, &corners(&outline), &OUTLINE, origin);
    drawn(
        &format!("{what}: drill drawing"),
        &image(set, "Drawing"),
        holes,
    );
    guided(
        &format!("{what}: drill guide"),
        &image(set, "Drillmap"),
        holes,
    );
    let job: serde_json::Value = serde_json::from_slice(&set["fabrication.gbrjob"]).unwrap();
    let listed = job["FilesAttributes"].as_array().unwrap();
    for f in listed {
        let name = f["Path"].as_str().unwrap();
        assert!(set.contains_key(name), "{what}: the job file lists {name}");
    }
    let written = set
        .keys()
        .filter(|n| n.ends_with(".gbr") || n.ends_with(".drl"));
    assert_eq!(listed.len(), written.count(), "{what}");
}

/// Every placed part stands in the middle of its pads, on its side and at its angle (as [`furnish`] placed it).
#[track_caller]
fn check_parts(what: &str, csv: &[u8], origin: Um, pads: &BTreeMap<String, Vec<Um>>) {
    let parts = placed(csv);
    assert_eq!(
        parts.keys().collect::<Vec<_>>(),
        pads.keys().collect::<Vec<_>>(),
        "{what}"
    );
    let how = |name: &str| (parts[name].1.as_str(), parts[name].2);
    assert_eq!(
        [how("R1"), how("R2")],
        [("Top", 0.0), ("Bottom", 90.0)],
        "{what}"
    );
    for (name, (at, _, _)) in parts {
        let p = &pads[&name];
        let side = |f: &dyn Fn(&Um) -> f64| p.iter().map(f).fold(f64::MIN, f64::max);
        let middle = (
            (side(&|p| p.0) - side(&|p| -p.0)) / 2.0 - origin.0,
            (side(&|p| p.1) - side(&|p| -p.1)) / 2.0 - origin.1,
        );
        assert!(
            near(at, middle),
            "{what}: {name} at {at:?}, its pads around {middle:?}"
        );
    }
}

/// Added to the sample board: a copy of R1 on the bottom, turned; a plated and an unplated slot, one of them turned;
/// a mounting hole and a via off the grid. Every hole is 1.1 mm or more from the next.
fn furnish(b: &mut BoardBuilder) {
    let r1 = b
        .board()
        .components()
        .iter()
        .find(|c| c.designator == "R1")
        .unwrap()
        .clone();
    let parts = b.board().component_parts(r1.id);
    let copy = b.add_component_copy(&r1, &parts);
    // its reference point is beside its pads, as the first pin of a connector is
    let part = b.component_mut(copy).unwrap();
    part.designator = "R2".into();
    part.position = part.position + Point::mm(2.0, 1.0);
    b.translate(copy, Point::mm(10.0, 8.0));
    b.rotate_component(copy, r1.position + Point::mm(10.0, 8.0), 90.0);
    b.flip_component(copy, r1.position.x + mm(10.0));
    let slot = |width: f64, length: f64, plated| Hole {
        kind: HoleKind::Slot {
            length: mm(length),
            rotation: 0.0,
        },
        ..Hole::round(mm(width), plated)
    };
    let net = Some(b.net("GND"));
    for (at, land, hole, turn, net) in [
        ((12.0, 5.0), 2.6, slot(0.8, 1.7, true), 90.0, net),
        ((16.0, 5.0), 2.6, slot(0.8, 1.7, true), 30.0, net),
        ((36.0, 26.0), 1.2, slot(1.2, 3.0, false), 45.0, None),
        ((3.0, 3.0), 2.2, Hole::round(mm(2.2), false), 0.0, None),
    ] {
        let at = Point::mm(at.0, at.1);
        let pad = b.add_th_pad(None, "", at, PadShape::round(mm(land)), hole, net);
        b.pad_mut(pad).unwrap().rotation = turn;
    }
    b.add_via(Point::mm(33.1234, 11.8765), mm(0.6), mm(0.3), net);
}

/// The sample project with the [`furnish`]ed board; `own_origin`: its origin is at 9 / 8 mil.
fn project(tag: &str, own_origin: bool) -> (PathBuf, TracetiumApp) {
    let dir = std::env::temp_dir().join(format!("tr-mcp-agree-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    if own_origin {
        let file = dir.join(DOC);
        let mut bytes = std::fs::read(&file).unwrap();
        let (old, new) = (
            b"|ORIGINX=0mil|ORIGINY=0mil|",
            b"|ORIGINX=9mil|ORIGINY=8mil|",
        );
        let at = bytes.windows(old.len()).position(|w| w == old).unwrap();
        bytes[at..at + new.len()].copy_from_slice(new);
        std::fs::write(&file, bytes).unwrap();
    }
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let editor = app.project.as_mut().unwrap().board_editor(DOC).unwrap();
    editor.edit_with("Test", furnish);
    // the slots stand for ones that came with the file: the writer does not add a kind of pad the file has not
    // got, and the order package wants a board without unsaved changes
    editor.mark_saved();
    (dir, app)
}

#[test]
fn every_output_of_a_board_shows_the_same_holes_lands_and_parts() {
    for own_origin in [false, true] {
        let tag = if own_origin { "own" } else { "zero" };
        let (dir, mut app) = project(tag, own_origin);
        let out = dir.join("Project Outputs for Demo");
        let editor = app.project.as_mut().unwrap().board_editor(DOC).unwrap();
        let origin = um(editor.board.origin());
        assert_eq!(origin != (0.0, 0.0), own_origin);

        // menu
        use OutputKind as K;
        let kinds = [
            K::Gerber,
            K::PickPlace,
            K::Odb,
            K::Ipc2581,
            K::TestPoint,
            K::DrillDrawing,
        ];
        for kind in kinds {
            assert!(
                !app.generate_outputs_from_menu(DOC, kind).is_empty(),
                "{kind:?}: {:?}",
                app.messages
            );
        }
        let menu = files(&out.join("Gerber"));
        let holes = excellon(&menu);
        // the via and the pad of the sample board, and what `furnish` adds; a slot runs between its end centres
        let round = |x: f64, y: f64, d: f64, plated| Drilled::between((x, y), (x, y), d, plated);
        let slot = |x: f64, y: f64, d: f64, dx: f64, dy: f64, plated| {
            Drilled::between((x - dx, y - dy), (x + dx, y + dy), d, plated)
        };
        let (cos, sin) = (450.0 * 30f64.to_radians().cos(), 225.0);
        let diagonal = 900.0 * 45f64.to_radians().cos();
        let want = [
            round(25400.0, 15240.0, 304.8, true),
            round(7620.0, 22860.0, 1016.0, true),
            slot(12000.0, 5000.0, 800.0, 0.0, 450.0, true),
            slot(16000.0, 5000.0, 800.0, cos, sin, true),
            slot(36000.0, 26000.0, 1200.0, diagonal, diagonal, false),
            round(3000.0, 3000.0, 2200.0, false),
            round(33123.4, 11876.5, 300.0, true),
        ];
        // the menu's files count from the origin of the board; `back` = from there to the absolute origin
        let back = (-origin.0, -origin.1);
        check_set(&format!("{tag}, menu"), &menu, &from(&want, origin), origin);

        // the parts of the Gerber files, by the pad names in them
        let mut pads: BTreeMap<String, Vec<Um>> = BTreeMap::new();
        for i in images(&menu, "Copper,") {
            for o in &i.objects {
                if let (GShape::Flash { at, .. }, Some((part, _))) = (&o.shape, &o.pad) {
                    pads.entry(part.clone()).or_default().push(um(*at));
                }
            }
        }
        assert_eq!(pads.keys().collect::<Vec<_>>(), ["R1", "R2"]);
        let single = files(&out.join("Pick Place"));
        check_parts(
            &format!("{tag}, menu"),
            single.values().next().unwrap(),
            (0.0, 0.0),
            &pads,
        );

        // the documents of one file
        let xml = files(&out.join("IPC-2581"));
        let xml = String::from_utf8_lossy(xml.values().next().unwrap());
        let absolute = from(&holes, back);
        same_holes(&format!("{tag}: IPC-2581"), &ipc2581(&xml), &absolute);
        let job = files(&out.join("ODB"));
        let job = odb(job.values().next().unwrap());
        same_holes(&format!("{tag}: ODB++"), &odb_holes(&job), &holes);
        // copper, mask and paste in them are those of the Gerber files
        for (side, copper) in [("Top", "L1,Top"), ("Bottom", "L2,Bot")] {
            let end = &copper[3..];
            for (function, ipc_name, odb_name) in [
                (format!("Copper,{copper}"), "Layer", "layer"),
                (format!("Soldermask,{end}"), "Solder", "solder"),
                (format!("Paste,{end}"), "Paste", "paste"),
            ] {
                let gerber = flashes(&image(&menu, &function));
                let what = format!("{tag}: {side} {ipc_name}");
                let own = ipc2581_pads(&xml, &format!("{side} {ipc_name}"));
                same_places(&format!("{what} in IPC-2581"), &own, &gerber, back);
                let own = odb_pads(&job, &format!("{}_{odb_name}", side.to_lowercase()));
                same_places(&format!("{what} in ODB++"), &own, &gerber, (0.0, 0.0));
            }
        }
        let report = files(&out.join("Test Points"));
        let (_, report) = report.iter().find(|(n, _)| n.ends_with(".ipc")).unwrap();
        let points = test_points(&String::from_utf8_lossy(report));
        let drilled: Vec<_> = points
            .iter()
            .filter_map(|(at, d)| d.map(|d| (*at, d)))
            .collect();
        assert_eq!(drilled.len(), holes.len(), "{tag}: {drilled:?}");
        for h in &holes {
            let hit = |p: &&(Um, (f64, bool))| {
                let (at, (diameter, plated)) = **p;
                near(at, h.at) && (diameter - h.diameter).abs() <= NEAR && plated == h.plated
            };
            assert!(
                drilled.iter().any(|p| hit(&p)),
                "{tag}: no test point at {h:?}"
            );
        }
        let lands: Vec<Um> = images(&menu, "Copper,").iter().flat_map(flashes).collect();
        for (at, _) in &points {
            assert!(
                lands.iter().any(|l| near(*l, *at)),
                "{tag}: test point {at:?} on no land"
            );
        }
        let drawings = files(&out.join("Drill Drawing"));
        drawn(
            &format!("{tag}: Drill Drawing output"),
            &image(&drawings, "Drawing"),
            &holes,
        );
        guided(
            &format!("{tag}: Drill Guide output"),
            &image(&drawings, "Drillmap"),
            &holes,
        );

        // MCP writes the same files
        let mut server = Server::new();
        for (kind, folder) in [
            ("gerber", "Gerber"),
            ("pick_place", "Pick Place"),
            ("odb", "ODB"),
            ("ipc2581", "IPC-2581"),
            ("test_point", "Test Points"),
            ("drill_drawing", "Drill Drawing"),
        ] {
            let folder = out.join(folder);
            let before = files(&folder);
            std::fs::remove_dir_all(&folder).unwrap();
            let call = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                "params": {"name": "generate_outputs", "arguments": {"kind": kind}}});
            server.handle(&mut app, &call.to_string()).unwrap();
            assert!(
                files(&folder) == before,
                "{tag}: MCP {kind} differs from the menu"
            );
        }

        // the order package counts everything from the absolute origin
        app.open_order_pcb(DOC);
        app.order_pcb_wait();
        let window = app.order_pcb.as_ref().unwrap();
        let (package, _) = window
            .built
            .as_ref()
            .unwrap_or_else(|| panic!("{:?}", window.error));
        let of = |folder: &str| -> BTreeMap<String, Vec<u8>> {
            let own = package
                .files
                .iter()
                .filter_map(|f| Some((f.name.strip_prefix(folder)?, &f.bytes)));
            own.map(|(n, b)| (n.to_string(), b.clone())).collect()
        };
        check_set(
            &format!("{tag}, order package"),
            &of("gerber/"),
            &want,
            (0.0, 0.0),
        );
        check_parts(
            &format!("{tag}, order package"),
            &of("assembly/")["pick_place.csv"],
            back,
            &pads,
        );
        app.order_pcb = None;

        // the Gerber X2 output of an output job counts everything from the origin of the board
        let written = app.generate_outjob("Demo.OutJob");
        let copper = written
            .iter()
            .find(|f| f.to_string_lossy().ends_with("_Copper_Signal_Top.gbr"));
        let set = files(copper.expect("a Gerber X2 output").parent().unwrap());
        check_set(
            &format!("{tag}, output job"),
            &set,
            &from(&want, origin),
            origin,
        );
        same_holes(
            &format!("{tag}: drill files in Gerber format"),
            &gerber_drill(&set),
            &from(&want, origin),
        );
        let table = |f: &&PathBuf| {
            let bytes = std::fs::read(f).unwrap();
            String::from_utf8_lossy(&bytes).contains("\"Center-X(mm)\"")
        };
        let report = written.iter().find(table).expect("a Pick Place output");
        let report = std::fs::read(report).unwrap();
        check_parts(&format!("{tag}, output job"), &report, (0.0, 0.0), &pads);
        let _ = std::fs::remove_dir_all(dir);
    }
}
