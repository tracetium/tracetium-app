//! Scripted edits for the black-box proof of the schematic writer:
//! `kicad_schedit <root.kicad_sch> <out dir> <mode>` copies the project folder to `<out dir>`, applies one kind of
//! edit to every sheet of the design through the model (as the editor does: ids kept, deleted objects flagged, new
//! objects appended), saves each sheet with the patch writer and prints one line of numbers. The command-line tool
//! of the other program then has to load the result and export the expected netlist / rule check.
//!
//! Modes: `none` (save without an edit: every file must come out byte for byte), `move` (every object the writer
//! knows moves one grid step right and up – electrically neutral), `fields` (the value of every symbol gets the
//! suffix `_E`), `refs` (the reference of every symbol gets the suffix `X`; a sheet used several times is edited once per
//! placement – shown, renamed, saved, read again), `addpin` (every sheet symbol gets one more pin `ESPIN<n>` on a
//! free place of its left side – no net changes: the child sheet has no label of that name),
//! `delete` (every no-connect goes), `add` (a new label `ESNEW<n>` and a junction on the first wire end, and a new
//! two-piece wire into free space from there), `turn` (every symbol, power symbol and label a quarter turn about
//! its own point – the editor's operation), `mirrorx` / `mirrory` (every symbol mirrored), `back` (turn, mirror,
//! mirror, turn: every symbol and pin is back where it was – the netlist of the original – while each field text
//! ends turned 180° about its anchor), `spin` / `flip` (the whole content of every flat
//! sheet a quarter turn / mirrored about one point – electrically neutral), `paste` (every symbol, power symbol,
//! global / hierarchical label and text of a sheet copied and pasted with the editor's own operations to the free space right of the drawing, the
//! copies' references get the suffix `P`: the same nets plus one unconnected component per copy),
//! `place` (Place › Part: every symbol a sheet embeds placed once more, fresh from `lib_symbols`, each alone right of
//! the drawing, lettered `<prefix>9nnn`), `placelib` (on the root sheet: up to 40 symbols of every symbol library of
//! the project's own library table, embedded on the way; a library the writer refuses by design is counted, not a
//! problem), `placefirst` (every placed symbol of every sheet removed from the file first, then as `place`: the
//! first symbols of a sheet, their sheet paths from the design). A sheet used several times keeps its new symbols
//! unlettered (`R?` in every placement).

use std::path::Path;
use tr_io_kicad::sch_place::{sheet_entries, template, Entry, Library, Placing};
use tr_io_kicad::sch_read::SheetFile;
use tr_io_kicad::sch_read::GRID;
use tr_io_kicad::sch_write::patch_with;
use tr_model::sch::{SchId, SchKind, SchObject, Sheet};
use tr_model::units::Point;

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("create out dir");
    for e in std::fs::read_dir(from).expect("read dir").flatten() {
        let p = e.path();
        let t = to.join(e.file_name());
        if p.is_dir() {
            copy_dir(&p, &t);
        } else {
            std::fs::copy(&p, &t).expect("copy");
        }
    }
}

fn shift(o: &mut SchObject, d: Point) {
    o.location = o.location + d;
    if let Some(c) = o.corner {
        o.corner = Some(c + d);
    }
    for p in &mut o.points {
        *p = *p + d;
    }
}

/// The object and everything it owns, by position.
/// Points where the pin ends of two or more different symbols meet.
fn pin_contacts(s: &Sheet) -> std::collections::BTreeSet<Point> {
    let mut owners: std::collections::BTreeMap<Point, std::collections::BTreeSet<SchId>> =
        std::collections::BTreeMap::new();
    for o in s.live().filter(|o| o.kind == SchKind::Pin) {
        if let Some(owner) = o.owner {
            owners.entry(o.pin_end()).or_default().insert(owner);
        }
    }
    owners
        .into_iter()
        .filter(|(_, v)| v.len() > 1)
        .map(|(p, _)| p)
        .collect()
}

fn family(s: &Sheet, top: SchId) -> Vec<usize> {
    let mut v = vec![top.0 as usize];
    let mut k = 0;
    while k < v.len() {
        let id = s.objects[v[k]].id;
        v.extend(
            s.objects
                .iter()
                .enumerate()
                .filter(|(_, o)| o.owner == Some(id))
                .map(|(i, _)| i),
        );
        k += 1;
    }
    v
}

fn edit(s: &mut Sheet, mode: &str, counter: &mut usize) {
    let movable = |k: SchKind| {
        matches!(
            k,
            SchKind::Wire
                | SchKind::Bus
                | SchKind::Junction
                | SchKind::NoErc
                | SchKind::BusEntry
                | SchKind::NetLabel
                | SchKind::Port
                | SchKind::PowerPort
                | SchKind::Label
                | SchKind::Component
                | SchKind::SheetSymbol
        )
    };
    match mode {
        "move" => {
            let d = Point::new(GRID, GRID);
            let tops: Vec<SchId> = s
                .objects
                .iter()
                .filter(|o| o.owner.is_none() && movable(o.kind))
                .map(|o| o.id)
                .collect();
            for t in tops {
                for i in family(s, t) {
                    shift(&mut s.objects[i], d);
                }
            }
        }
        // The whole sheet a quarter turn (`spin`) or mirrored (`flip`) about one grid point, with the editor's own
        // operations: every contact stays a contact, so the other program's netlist of the saved project must be
        // the netlist of the original. Sheets with sheet symbols or bus entries (which the editor does not turn)
        // are left as they are.
        "spin" | "flip" => {
            if s.live()
                .any(|o| matches!(o.kind, SchKind::SheetSymbol | SchKind::BusEntry))
            {
                return;
            }
            let Some(c) = s
                .of_kind(SchKind::Wire)
                .next()
                .and_then(|w| w.points.first().copied())
            else {
                return;
            };
            let tops: Vec<SchId> = s
                .objects
                .iter()
                .filter(|o| o.owner.is_none() && !o.deleted && movable(o.kind))
                .map(|o| o.id)
                .collect();
            for t in tops {
                for i in family(s, t) {
                    let o = &mut s.objects[i];
                    if mode == "spin" {
                        tr_edit::rotate_object_quarters(o, c, 1);
                    } else {
                        tr_edit::mirror_object(o, c, true);
                    }
                }
            }
            *counter += 1;
        }
        // the editor's own turn / mirror of every symbol, power symbol and label about its own point
        "turn" | "mirrorx" | "mirrory" | "back" => {
            let tops: Vec<SchId> = s
                .objects
                .iter()
                .filter(|o| {
                    o.owner.is_none()
                        && !o.deleted
                        && match o.kind {
                            SchKind::Component | SchKind::PowerPort => true,
                            SchKind::NetLabel | SchKind::Port | SchKind::Label => mode == "turn",
                            _ => false,
                        }
                })
                .map(|o| o.id)
                .collect();
            // Where something electrical lies before the edit. A turned symbol whose pin end would land on one of
            // these is left as it was: such a chance contact (a pin end on the middle of a foreign wire that also
            // carries a label there) is read by the other program in a way that depends on the order of the
            // file's lists (measured, 7.0.11) – it would test that, not the writer.
            let segments: Vec<(Point, Point)> = s
                .live()
                .filter(|o| matches!(o.kind, SchKind::Wire | SchKind::Bus))
                .flat_map(|o| {
                    o.points
                        .windows(2)
                        .map(|w| (w[0], w[1]))
                        .collect::<Vec<_>>()
                })
                .collect();
            let mut spots: Vec<Point> = s
                .live()
                .filter_map(|o| match o.kind {
                    SchKind::Pin => Some(o.pin_end()),
                    SchKind::NetLabel
                    | SchKind::Port
                    | SchKind::PowerPort
                    | SchKind::Junction
                    | SchKind::NoErc
                    | SchKind::BusEntry => Some(o.location),
                    _ => None,
                })
                .collect();
            spots.extend(s.live().filter_map(|o| match o.kind {
                SchKind::BusEntry => o.corner,
                _ => None,
            }));
            let touches = |spots: &[Point], p: Point| {
                spots.contains(&p)
                    || segments.iter().any(|(a, b)| {
                        (a.x == b.x && p.x == a.x && p.y >= a.y.min(b.y) && p.y <= a.y.max(b.y))
                            || (a.y == b.y
                                && p.y == a.y
                                && p.x >= a.x.min(b.x)
                                && p.x <= a.x.max(b.x))
                    })
            };
            let contacts_before = pin_contacts(s);
            for t in tops {
                let c = s.objects[t.0 as usize].location;
                let members = family(s, t);
                let before: Vec<SchObject> =
                    members.iter().map(|i| s.objects[*i].clone()).collect();
                for &i in &members {
                    let o = &mut s.objects[i];
                    match mode {
                        "turn" => tr_edit::rotate_object_quarters(o, c, 1),
                        "mirrorx" => tr_edit::mirror_object(o, c, true),
                        "mirrory" => tr_edit::mirror_object(o, c, false),
                        // turn, mirror, mirror, turn: the symbol, its pins and the anchors of its fields are
                        // where they were. A field's TEXT is not: the editor's mirror keeps a text's direction, so
                        // after the two turns it is turned 180° about its anchor and hangs to the other side (saved
                        // as the other `justify` word). Netlist as before; the drawing of the fields differs.
                        _ => {
                            tr_edit::rotate_object_quarters(o, c, 1);
                            tr_edit::mirror_object(o, c, true);
                            tr_edit::mirror_object(o, c, false);
                            tr_edit::rotate_object_quarters(o, c, 1);
                        }
                    }
                }
                // pin ends that moved onto something that was there
                let lands = members.iter().zip(&before).any(|(i, was)| {
                    let o = &s.objects[*i];
                    o.kind == SchKind::Pin
                        && o.pin_end() != was.pin_end()
                        && touches(&spots, o.pin_end())
                });
                if lands && mode != "back" {
                    for (i, was) in members.iter().zip(before) {
                        s.objects[*i] = was;
                    }
                    *counter += 1;
                } else {
                    // the pin ends where they are now: a symbol turned later must not land on them either (two
                    // turned symbols whose pin ends meet are the same chance contact as above)
                    spots.extend(
                        members
                            .iter()
                            .map(|i| &s.objects[*i])
                            .filter(|o| o.kind == SchKind::Pin)
                            .map(|o| o.pin_end()),
                    );
                }
            }
            let new_contacts = pin_contacts(s).difference(&contacts_before).count();
            if new_contacts > 0 && mode != "back" {
                eprintln!("new pin contacts after the edit: {new_contacts}");
            }
        }
        "addpin" => {
            let symbols: Vec<(SchId, tr_model::units::Coord)> = s
                .live()
                .filter(|o| o.kind == SchKind::SheetSymbol)
                .filter_map(|o| Some((o.id, o.location.y - o.corner?.y)))
                .collect();
            for (id, height) in symbols {
                // the first grid step down the left side that holds no pin and no end of anything else
                let top_left = s.objects[id.0 as usize].location;
                let free = (1..)
                    .map(|k| k * GRID)
                    .take_while(|d| *d < height)
                    .find(|d| {
                        let at = Point::new(top_left.x, top_left.y - d);
                        !s.live().any(|o| {
                            (o.kind == SchKind::SheetEntry
                                && o.owner == Some(id)
                                && o.style == 0
                                && o.radius == *d)
                                || o.location == at
                                || o.points.contains(&at)
                        })
                    });
                let Some(d) = free else { continue };
                *counter += 1;
                let mut o = SchObject::new(SchId(s.objects.len() as u32), SchKind::SheetEntry);
                o.owner = Some(id);
                o.style = 0;
                o.radius = d;
                o.text = format!("ESPIN{counter}");
                o.name = o.text.clone();
                o.props.set("KiCadShape", "passive".to_string());
                s.objects.push(o);
            }
        }
        "fields" | "refs" => {
            let want = if mode == "fields" {
                "Comment"
            } else {
                "Designator"
            };
            for o in s.objects.iter_mut().filter(|o| {
                matches!(o.kind, SchKind::Designator | SchKind::Parameter) && o.name == want
            }) {
                // power symbols and the like (#PWR01) keep their references
                if o.text.starts_with('#') {
                    continue;
                }
                o.text.push_str(if mode == "fields" { "_E" } else { "X" });
            }
        }
        "paste" => {
            let ids: Vec<SchId> = s
                .live()
                .filter(|o| {
                    o.owner.is_none()
                        && match o.kind {
                            SchKind::Component | SchKind::Label => true,
                            SchKind::PowerPort => matches!(
                                o.props.get("KiCadKind"),
                                Some("power_symbol" | "global_label")
                            ),
                            SchKind::Port => o.props.get("SinglePoint") == Some("T"),
                            _ => false,
                        }
                })
                .map(|o| o.id)
                .collect();
            if ids.is_empty() {
                return;
            }
            // right of everything the sheet holds
            let (mut lo, mut hi) = (i64::MAX, i64::MIN);
            for o in s.live().filter(|o| o.kind != SchKind::Sheet) {
                for q in std::iter::once(&o.location)
                    .chain(o.corner.iter())
                    .chain(o.points.iter())
                {
                    lo = lo.min(q.x);
                    hi = hi.max(q.x);
                }
            }
            let grid = GRID;
            let dx = ((hi - lo) / grid + 40) * grid;
            let mut ed = tr_edit::SheetEditor::new(s.clone());
            let clip = ed.copy(&ids);
            let tops = ed.paste(&clip, Point::new(dx, 0), "Paste");
            *s = ed.sheet.clone();
            for o in s.objects.iter_mut() {
                if o.kind == SchKind::Designator && o.owner.is_some_and(|w| tops.contains(&w)) {
                    o.text.push('P');
                    *counter += 1;
                }
            }
        }
        "delete" => {
            for o in s.objects.iter_mut().filter(|o| o.kind == SchKind::NoErc) {
                o.deleted = true;
            }
        }
        "add" => {
            let Some(at) = s
                .of_kind(SchKind::Wire)
                .next()
                .and_then(|w| w.points.first().copied())
            else {
                return;
            };
            *counter += 1;
            let mut push = |kind: SchKind, f: &dyn Fn(&mut SchObject)| {
                let id = SchId(s.objects.len() as u32);
                let mut o = SchObject::new(id, kind);
                f(&mut o);
                s.objects.push(o);
            };
            let name = format!("ESNEW{counter}");
            push(SchKind::NetLabel, &|o| {
                o.location = at;
                o.text = name.clone();
                o.name = name.clone();
            });
            push(SchKind::Junction, &|o| o.location = at);
        }
        _ => {}
    }
}

/// Place › Part for every entry of `entries` on the sheet `f` (starting from `s`): each new symbol alone, in a row
/// right of everything the sheet holds. Returns (placed, expected in the other program's netlist under a new
/// reference `<prefix>9nnn`, refused by design, problems).
fn place_all(
    f: &SheetFile,
    s: &mut Sheet,
    entries: &[Entry],
    info: &Placing,
    letter: bool,
    counter: &mut usize,
) -> (usize, usize, usize, usize) {
    let (mut placed, mut lettered, mut refused, mut problems) = (0, 0, 0, 0);
    let grid = GRID;
    let (mut hi, mut top) = (i64::MIN, i64::MIN);
    for o in s.live().filter(|o| o.kind != SchKind::Sheet) {
        for q in std::iter::once(&o.location)
            .chain(o.corner.iter())
            .chain(o.points.iter())
        {
            hi = hi.max(q.x);
            top = top.max(q.y);
        }
    }
    if hi == i64::MIN {
        (hi, top) = (100 * grid, 100 * grid);
    }
    let mut x = (hi / grid + 40) * grid;
    let mut ed = tr_edit::SheetEditor::new(s.clone());
    for e in entries {
        let t = match template(f, &e.lib_id, info) {
            Ok(t) => t,
            Err(why) => {
                if why.contains("older than 6.0") || why.contains("is newer than this schematic") {
                    refused += 1;
                } else {
                    problems += 1;
                    println!("PLACE {}: {why}", e.lib_id);
                }
                continue;
            }
        };
        let clip = t.clip();
        let (mut lo, mut hi) = (i64::MAX, i64::MIN);
        for o in &clip {
            for q in std::iter::once(&o.location)
                .chain(o.corner.iter())
                .chain(o.points.iter())
            {
                lo = lo.min(q.x);
                hi = hi.max(q.x);
            }
        }
        // room for the pins (a pin's point is its body end) and the next symbol clear of this one
        let margin = 12 * grid;
        let at = Point::new(
            ((x + (clip[0].location.x - lo) + margin) / grid) * grid,
            (top / grid) * grid,
        );
        x = ((x + (hi - lo) + 2 * margin) / grid + 8) * grid;
        let tops = ed.paste(&clip, at - clip[0].location, "Place Part");
        placed += 1;
        let top_id = tops[0];
        let c = ed.sheet.get(top_id).expect("placed").clone();
        if c.kind != SchKind::Component {
            continue;
        }
        *counter += 1;
        let on_board = c.props.get("KiCadOnBoard") != Some("no");
        let pos = ed
            .sheet
            .objects
            .iter()
            .position(|o| o.owner == Some(top_id) && o.kind == SchKind::Designator);
        if let (true, Some(pos)) = (letter, pos) {
            let d = &mut ed.sheet.objects[pos];
            let prefix = d.text.trim_end_matches('?').to_string();
            d.text = format!("{prefix}9{:03}", *counter);
            if on_board && !prefix.starts_with('#') {
                lettered += 1;
            }
        }
    }
    *s = ed.sheet.clone();
    (placed, lettered, refused, problems)
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() != 4 {
        eprintln!(
            "usage: kicad_schedit <root.kicad_sch> <out dir> <none|move|fields|refs|addpin|delete|add|paste|turn|mirrorx|mirrory|back|spin|flip|place|placelib|placefirst>"
        );
        std::process::exit(2);
    }
    let root = Path::new(&a[1]);
    let dir = root.parent().expect("folder");
    let out = Path::new(&a[2]);
    copy_dir(dir, out);
    let mut design = match tr_io_kicad::project::read_design(root) {
        Ok(d) => d,
        Err(e) => {
            println!("problems=1 read: {e}");
            std::process::exit(1);
        }
    };
    let (mut sheets, mut changed, mut added, mut deleted, mut lines, mut refused, mut same) =
        (0usize, 0usize, 0usize, 0usize, 0usize, 0usize, 0usize);
    let mut counter = 0usize;
    let mut problems = 0usize;
    // (sheet index, placement to show first): one pass per sheet; the mode `refs` edits a sheet that is placed
    // several times once per placement – show it, rename, save, read the saved text, show the next one – the way
    // a user annotates the placements one after the other
    let mut passes: Vec<(usize, Option<String>)> = Vec::new();
    for (i, ds) in design.iter().enumerate() {
        if a[3] == "refs" && ds.chains.len() > 1 {
            passes.extend(ds.chains.iter().map(|c| (i, Some(c.clone()))));
        } else {
            passes.push((i, None));
        }
    }
    let mut placements_edited = 0usize;
    // Place › Part modes: the project's name, its root uuid and the symbol libraries of its own library table
    let place_mode = matches!(a[3].as_str(), "place" | "placelib" | "placefirst");
    let project = root
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let root_uuid = tr_io_kicad::project::root_uuid(&design);
    let mut libraries: Vec<Library> = Vec::new();
    if a[3] == "placelib" {
        for row in tr_io_kicad::libtable::read_project_tables(dir).rows {
            let tr_io_kicad::libtable::Place::Path { path, exists: true } = &row.place else {
                continue;
            };
            if row.kind != tr_io_kicad::libtable::LibKind::Symbols
                || row.disabled
                || !path.is_file()
            {
                continue;
            }
            match std::fs::read(path)
                .map_err(|e| e.to_string())
                .and_then(|b| Library::read(&row.name, b))
            {
                Ok(l) => libraries.push(l),
                Err(e) => println!("library {} not read: {e}", row.name),
            }
        }
    }
    let (mut placed, mut lettered, mut by_design) = (0usize, 0usize, 0usize);
    for (index, chain) in passes {
        if let Some(chain) = &chain {
            if !tr_io_kicad::project::show_placement(&mut design, index, chain) {
                continue;
            }
            placements_edited += 1;
        }
        let ds = &design[index];
        let Ok(f) = &ds.file else { continue };
        if chain.is_none() || ds.chains.first() == chain.as_ref() {
            sheets += 1;
        }
        // `placefirst`: the sheet without its placed symbols is the file that is edited
        let emptied: Option<SheetFile> = (a[3] == "placefirst").then(|| {
            let mut doc = f.doc.clone();
            let src = doc.src().to_string();
            if let Some(items) = doc.root_mut().and_then(|r| r.items_mut()) {
                items.retain(|c| !c.is(&src, "symbol"));
            }
            tr_io_kicad::sch_read::read_sch_bytes(&ds.doc, doc.write().into_bytes())
                .expect("the emptied sheet reads")
        });
        let f = emptied.as_ref().unwrap_or(f);
        let mut s = f.sheet.clone();
        edit(&mut s, &a[3], &mut counter);
        let paths: Vec<String> = ds
            .chains
            .iter()
            .map(|c| format!("/{root_uuid}{c}"))
            .collect();
        let info = Placing {
            project: &project,
            paths: &paths,
            libraries: &libraries,
        };
        if place_mode {
            let entries: Vec<Entry> = match a[3].as_str() {
                "placelib" if index == 0 => libraries
                    .iter()
                    .flat_map(|l| l.entries().into_iter().take(40))
                    .collect(),
                "placelib" => Vec::new(),
                _ => sheet_entries(f),
            };
            let (p, l, r, bad) = place_all(
                f,
                &mut s,
                &entries,
                &info,
                ds.chains.len() <= 1,
                &mut counter,
            );
            placed += p;
            lettered += l;
            by_design += r;
            problems += bad;
        }
        let mut reread: Option<Vec<u8>> = None;
        match patch_with(f, &s, &info) {
            Ok(p) => {
                reread = chain.is_some().then(|| p.text.clone().into_bytes());
                changed += p.changed;
                added += p.added;
                deleted += p.deleted;
                let before = f.doc.write();
                if before == p.text {
                    same += 1;
                }
                // lines of the file that differ (by position; added / removed lines counted once each)
                let (x, y): (Vec<&str>, Vec<&str>) =
                    (before.lines().collect(), p.text.lines().collect());
                let mut set = std::collections::HashMap::<&str, i64>::new();
                for l in &x {
                    *set.entry(l).or_default() += 1;
                }
                for l in &y {
                    *set.entry(l).or_default() -= 1;
                }
                lines += set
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
                let rel = ds.path.strip_prefix(dir).unwrap_or(&ds.path);
                std::fs::write(out.join(rel), &p.text).expect("write");
            }
            Err(why) => {
                refused += 1;
                if matches!(
                    a[3].as_str(),
                    "none"
                        | "move"
                        | "turn"
                        | "mirrorx"
                        | "mirrory"
                        | "back"
                        | "spin"
                        | "flip"
                        | "place"
                        | "placelib"
                        | "placefirst"
                ) {
                    problems += 1;
                }
                println!("REFUSED {}: {}", ds.doc, why.join(" | "));
            }
        }
        if let Some(bytes) = reread {
            let doc = design[index].doc.clone();
            design[index].file =
                tr_io_kicad::sch_read::read_sch_bytes(&doc, bytes).map_err(|e| e.to_string());
        }
    }
    if placements_edited > 0 {
        println!("placements of repeated sheets edited one by one: {placements_edited}");
    }
    if a[3] == "addpin" {
        println!("sheet pins added: {counter}");
    }
    if a[3] == "paste" {
        println!("symbols pasted: {counter}");
    }
    if place_mode {
        println!("symbols placed: {placed} lettered={lettered} refused by design: {by_design}");
    }
    if matches!(a[3].as_str(), "turn" | "mirrorx" | "mirrory") {
        println!("left as they were (a pin end would land on something): {counter} symbols");
    }
    println!(
        "problems={problems} mode={} sheets={sheets} unchanged_files={same} lists_changed={changed} added={added} deleted={deleted} lines_changed={lines} sheets_refused={refused}",
        a[3]
    );
    std::process::exit(if problems == 0 { 0 } else { 1 });
}
