//! Design › Copy Room Layout (QUEUE Q-510): the channels are paired by their links to the schematic, the copy is
//! turned and mirrored with the part that stays, the nets follow the pins, and the rule check finds nothing new.

use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use std::collections::BTreeSet;
use tr_model::{mil, Board, BoardBuilder, Component, Layer, ObjectId, Point, Side};
use tr_ui::copy_room::plan::{apply, channels, plan, Options, Plan, Status};
use tr_ui::palette::{PaletteCmd, PaletteItem};
use tr_ui::TracetiumApp;

const DOC: &str = "Channels.PcbDoc";

struct Dir(std::path::PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir(tag: &str) -> Dir {
    let id = std::thread::current().id();
    let name = format!("tr-ui-copy-room-{tag}-{}-{id:?}", std::process::id());
    let dir = std::env::temp_dir().join(name);
    std::fs::create_dir_all(&dir).unwrap();
    Dir(dir)
}

fn read(at: &std::path::Path) -> Board {
    let file = at.join("Channels").join(DOC);
    tr_io_refeda::pcbdoc::read_pcbdoc(&file).unwrap().0
}

fn sample(tag: &str) -> Board {
    let dir = dir(tag);
    tr_io_refeda::sample_channels::write_channels_project(&dir.0).unwrap();
    read(&dir.0)
}

fn part<'a>(b: &'a Board, name: &str) -> &'a Component {
    b.components()
        .iter()
        .find(|c| c.designator == name)
        .unwrap()
}

/// Channel `n` onto all others.
fn options(b: &Board, n: usize) -> Options {
    let all = channels(b);
    let source = &all[n - 1];
    let targets = all.iter().filter(|c| c.is_sibling(source));
    Options {
        source: source.path.clone(),
        targets: targets.map(|c| c.path.clone()).collect(),
        anchor: None,
        routing: true,
        texts: true,
        clear: true,
    }
}

fn copied(b: &Board, o: &Options) -> (Board, Plan) {
    let p = plan(b, o);
    let mut e = BoardBuilder::from_board(b.clone());
    apply(&mut e, &p);
    (e.build(), p)
}

fn on(b: &Board, net: &str) -> (usize, usize) {
    let named = |n: Option<tr_model::NetId>| b.net_name(n) == Some(net);
    let tracks = b.tracks().iter().filter(|t| named(t.net));
    let vias = b.vias().iter().filter(|v| named(v.net));
    (tracks.count(), vias.count())
}

/// Pads, tracks and vias of channel `ch` as seen from its first part: its place, its angle and its side taken away.
/// Shares no code with the copy.
fn layout(b: &Board, ch: u8) -> BTreeSet<String> {
    let first = part(b, &format!("R{ch}1"));
    let bottom = first.side == Side::Bottom;
    let angle = first.rotation.round() as i64;
    let seen = |p: Point| {
        let (x, y) = (
            (p.x - first.position.x) / 254,
            (p.y - first.position.y) / 254,
        );
        // a part on the bottom at 180 - t is the mirror image of one on the top at t
        let (x, y, turn) = if bottom {
            (-x, y, 180 - angle)
        } else {
            (x, y, angle)
        };
        let (x, y) = match turn.rem_euclid(360) {
            0 => (x, y),
            90 => (y, -x),
            180 => (-x, -y),
            270 => (-y, x),
            other => panic!("{other}"),
        };
        (
            (x as f64 / 10.0).round() as i64,
            (y as f64 / 10.0).round() as i64,
        )
    };
    let net = |n: Option<tr_model::NetId>| {
        let name = b.net_name(n).unwrap_or("-").to_string();
        name.replace(&ch.to_string(), "#")
    };
    let mine = |c: Option<tr_model::ComponentId>| {
        let c = c.and_then(|c| b.component(c))?;
        c.designator
            .strip_prefix(&format!("R{ch}"))
            .filter(|p| !p.is_empty())
            .map(str::to_string)
    };
    let mut out = BTreeSet::new();
    for p in b.pads().iter() {
        if let Some(c) = mine(p.component) {
            out.insert(format!(
                "pad {c}.{} {:?} {}",
                p.name,
                seen(p.position),
                net(p.net)
            ));
        }
    }
    for t in b.texts().iter() {
        if let Some(c) = mine(t.component) {
            out.insert(format!("text {c} {:?} {:?}", t.role, seen(t.position)));
        }
    }
    let own = |n: Option<tr_model::NetId>| b.net_name(n) == Some(&format!("MID{ch}"));
    for t in b.tracks().iter().filter(|t| own(t.net)) {
        let ends = BTreeSet::from([seen(t.start), seen(t.end)]);
        let side = if bottom { t.layer.flipped(2) } else { t.layer };
        out.insert(format!(
            "track {ends:?} {} {side:?} {}",
            t.width,
            net(t.net)
        ));
    }
    for v in b.vias().iter().filter(|v| own(v.net)) {
        out.insert(format!(
            "via {:?} {} {}",
            seen(v.position),
            v.diameter,
            net(v.net)
        ));
    }
    out
}

fn violations(b: &Board) -> BTreeSet<String> {
    let (all, stop) = (
        tr_check::BatchOptions::default(),
        std::sync::atomic::AtomicBool::new(false),
    );
    let found = tr_check::run_batch(b, &all, &stop, &mut |_| ()).violations;
    let line = |v: &tr_check::Violation| {
        let name = |id: &ObjectId| {
            let c = b.component(tr_model::ComponentId(id.0));
            c.map(|c| c.designator.clone())
        };
        let names: Vec<_> = v.objects.iter().map(name).collect();
        format!("{} {names:?} {:?}", v.type_name(), v.at)
    };
    found.iter().map(line).collect()
}

#[test]
fn three_channels_look_the_same_also_where_the_target_is_turned() {
    let b = sample("three");
    let names: Vec<String> = channels(&b).into_iter().map(|c| c.name).collect();
    assert_eq!(names, ["CH1", "CH2", "CH3"]);
    let (after, p) = copied(&b, &options(&b, 1));
    assert_eq!(p.targets.len(), 2);
    let want = layout(&b, 1);
    assert_eq!(
        want.iter().filter(|l| l.starts_with("track")).count(),
        2,
        "{want:?}"
    );
    assert_eq!(layout(&after, 1), want);
    assert_eq!(layout(&after, 2), want);
    assert_eq!(layout(&after, 3), want);
    // the first part gives the place and the angle
    for name in ["R21", "R31"] {
        let (was, is) = (part(&b, name), part(&after, name));
        assert_eq!((was.position, was.rotation), (is.position, is.rotation));
    }
    assert_eq!(part(&after, "R32").rotation, 90.0);
    let before = violations(&b);
    let new: Vec<_> = violations(&after).difference(&before).cloned().collect();
    let new: Vec<_> = new.iter().filter(|v| !v.starts_with("Un-Routed")).collect();
    assert_eq!(new, Vec::<&String>::new());
    // a second run changes nothing
    let second = plan(&after, &options(&after, 1));
    let changes = second.targets.iter().map(|t| (t.added(), t.removed()));
    assert_eq!(changes.collect::<Vec<_>>(), [(0, 0); 2]);
    let (again, _) = copied(&after, &options(&after, 1));
    assert_eq!(again.tracks().len(), after.tracks().len());
    assert_eq!(again.vias().len(), after.vias().len());
    assert_eq!(layout(&again, 3), want);
}

#[test]
fn a_target_on_the_other_side_gets_the_mirror_image() {
    let mut e = BoardBuilder::from_board(sample("side"));
    let r31 = part(e.board(), "R31");
    let (id, x) = (r31.id, r31.position.x);
    e.flip_component(id, x);
    let b = e.build();
    let (after, _) = copied(&b, &options(&b, 1));
    assert_eq!(part(&after, "R33").side, Side::Bottom);
    assert_eq!(layout(&after, 3), layout(&b, 1));
}

#[test]
fn parts_are_paired_by_the_schematic_and_what_has_no_counterpart_is_listed() {
    let mut e = BoardBuilder::from_board(sample("pairs"));
    // the designators of channel 2 change places, the links do not
    let (r21, r22, r33) = ["R21", "R22", "R33"].map(|n| part(e.board(), n).id).into();
    e.component_mut(r21).unwrap().designator = "R22".into();
    e.component_mut(r22).unwrap().designator = "R21".into();
    e.component_mut(r33).unwrap().locked = true;
    let gone = part(e.board(), "R23").id;
    e.remove(gone);
    let b = e.build();
    let p = plan(&b, &options(&b, 1));
    let rows = |n: usize| {
        let rows = p.targets[n].rows.iter();
        rows.map(|r| (r.source.as_str(), r.target.as_str(), r.status))
            .collect::<Vec<_>>()
    };
    let two = p
        .targets
        .iter()
        .position(|t| t.rows.iter().any(|r| r.status == Status::Alone));
    let (two, three) = if two == Some(0) { (0, 1) } else { (1, 0) };
    assert_eq!(
        rows(two),
        [
            ("R11", "R22", Status::Anchor),
            ("R12", "R21", Status::Paired),
            ("R13", "", Status::Alone)
        ]
    );
    // the locked part is the one the others are arranged around
    assert_eq!(
        rows(three),
        [
            ("R11", "R31", Status::Paired),
            ("R12", "R32", Status::Paired),
            ("R13", "R33", Status::Anchor)
        ]
    );
    // another part is asked for: then the locked one stays as well, and is not in its place
    let mut o = options(&b, 1);
    o.anchor = channels(&b)[0].parts(&b).next().map(|(p, _)| p.clone());
    let (after, p) = copied(&b, &o);
    let locked = p
        .targets
        .iter()
        .map(|t| t.count(Status::Locked))
        .sum::<usize>();
    assert_eq!(locked, 1);
    assert_eq!(part(&after, "R33").position, part(&b, "R33").position);
}

#[test]
fn a_net_the_pins_do_not_agree_on_is_not_copied() {
    let mut e = BoardBuilder::from_board(sample("nets"));
    let r22 = part(e.board(), "R22").id;
    let pad = e
        .board()
        .pads()
        .iter()
        .find(|p| p.component == Some(r22) && p.name == "1");
    let pad = pad.unwrap().id;
    let other = e.net("OTHER");
    e.pad_mut(pad).unwrap().net = Some(other);
    let b = e.build();
    let p = plan(&b, &options(&b, 1));
    let of = |n: &str| p.targets.iter().find(|t| t.name == n).unwrap();
    assert_eq!(
        (of("CH2").added(), of("CH2").no_net.clone()),
        (0, vec!["MID1".to_string()])
    );
    assert_eq!((of("CH3").added(), of("CH3").no_net.len()), (3, 0));
}

#[test]
fn channels_in_channels_are_told_apart() {
    let mut b = BoardBuilder::new(2, 0);
    for (i, link) in [
        "\\A\\S1\\P",
        "\\A\\S2\\P",
        "\\A\\Q",
        "\\B\\S1\\P",
        "\\B\\S2\\P",
        "\\B\\Q",
        "\\T",
    ]
    .into_iter()
    .enumerate()
    {
        let at = Point::mil(100.0 * i as f64, 0.0);
        let c = b.add_component(&format!("U{i}"), "X", at, 0.0, Side::Top);
        b.component_mut(c).unwrap().source = Some(tr_model::SourceLink {
            unique_id: link.into(),
            ..Default::default()
        });
    }
    let all = channels(b.board());
    let siblings = |path: &str| {
        let c = all.iter().find(|c| c.path.join("/") == path).unwrap();
        let of = all.iter().filter(|o| c.is_sibling(o));
        of.map(|c| c.path.join("/")).collect::<BTreeSet<_>>()
    };
    assert_eq!(siblings("A"), BTreeSet::from(["B".to_string()]));
    let inner = ["A/S2", "B/S1", "B/S2"].map(str::to_string);
    assert_eq!(siblings("A/S1"), BTreeSet::from(inner));
}

#[test]
fn locked_routing_is_copied_once() {
    let mut e = BoardBuilder::from_board(sample("locked"));
    let b = e.board();
    let mid = b.tracks().iter();
    let mid = mid.filter(|t| b.net_name(t.net) == Some("MID1"));
    let mid: Vec<_> = mid.map(|t| t.id).collect();
    for id in mid {
        e.track_mut(id).unwrap().flags.locked = true;
    }
    let b = e.build();
    let (once, _) = copied(&b, &options(&b, 1));
    let (twice, _) = copied(&once, &options(&once, 1));
    assert_eq!((on(&once, "MID2"), on(&twice, "MID2")), ((2, 1), (2, 1)));
}

/// A copy of R31 named `name` at `at`, linked to `link`, both pins on `net`.
fn more(e: &mut BoardBuilder, name: &str, at: Point, link: Option<&str>, net: &str) {
    let mut c = part(e.board(), "R31").clone();
    let mut parts = e.board().component_parts(c.id);
    let net = e.net(net);
    parts.pads.iter_mut().for_each(|p| p.net = Some(net));
    let from = c.position;
    c.designator = name.into();
    let id = e.add_component_copy(&c, &parts);
    e.component_mut(id).unwrap().source = link.map(|l| tr_model::SourceLink {
        unique_id: l.into(),
        ..Default::default()
    });
    e.translate(id, at - from);
}

#[test]
fn routing_that_other_parts_need_stays() {
    let mut e = BoardBuilder::from_board(sample("others"));
    let top = Layer::Copper(0);
    // R33 still stands far away, between it and the others a finished circuit that is no channel
    let r33 = part(e.board(), "R33");
    let (id, at) = (r33.id, r33.position);
    e.translate(id, Point::mil(1300.0, 1900.0) - at);
    more(&mut e, "X1", Point::mil(1200.0, 1500.0), None, "GND");
    let pad = |e: &BoardBuilder, c: &str, n: &str| {
        let id = part(e.board(), c).id;
        let mut pads = e.board().pads().iter();
        let pad = pads.find(|p| p.component == Some(id) && p.name == n);
        pad.unwrap().position
    };
    let gnd = e.net("GND");
    let (x1, r33) = (pad(&e, "X1", "1"), pad(&e, "R33", "1"));
    let via = Point::mil(1250.0, 1600.0);
    e.add_track(top, x1, via, mil(10.0), Some(gnd));
    e.add_via(via, mil(24.0), mil(12.0), Some(gnd));
    // this one hangs on R33 alone, the next one joins it with X1
    e.add_track(top, r33, r33 + Point::mil(0.0, 80.0), mil(10.0), Some(gnd));
    let r32 = pad(&e, "R32", "2");
    e.add_track(top, r32, pad(&e, "X1", "2"), mil(10.0), Some(gnd));
    // parts of channel 3 that channel 1 does not have, with a net of their own
    for (name, x) in [("R35", 300.0), ("R36", 500.0)] {
        let link = format!("\\SHEETCH3\\{name}");
        more(&mut e, name, Point::mil(x, 500.0), Some(&link), "ONLY3");
    }
    let only = e.net("ONLY3");
    let ends = (pad(&e, "R35", "1"), pad(&e, "R36", "1"));
    e.add_track(top, ends.0, ends.1, mil(10.0), Some(only));
    let b = e.build();
    let (after, _) = copied(&b, &options(&b, 1));
    assert_eq!(on(&after, "ONLY3"), (1, 0));
    let (was, is) = (on(&b, "GND"), on(&after, "GND"));
    assert_eq!(is, (was.0 - 1, was.1));
    let starts = |b: &Board| b.tracks().iter().any(|t| t.start == r33);
    assert_eq!((starts(&b), starts(&after)), (true, false));
    assert!(layout(&b, 1).is_subset(&layout(&after, 3)));
}

#[test]
fn a_target_at_any_angle_is_saved() {
    for (angle, flip) in [(45.0, false), (37.5, false), (200.3, true)] {
        let dir = dir(&format!("angle-{angle}"));
        tr_io_refeda::sample_channels::write_channels_project(&dir.0).unwrap();
        let file = dir.0.join("Channels").join(DOC);
        let mut e = BoardBuilder::from_board(read(&dir.0));
        let r31 = part(e.board(), "R31");
        let (id, at) = (r31.id, r31.position);
        if flip {
            e.flip_component(id, at.x);
        }
        e.rotate_component(id, at, angle);
        tr_io_refeda::pcbwrite::snap_component_to_file_grid(&mut e, id);
        let b = e.build();
        // as the window asks for it: the texts stay with their component
        let o = Options {
            texts: false,
            ..options(&b, 1)
        };
        let (after, _) = copied(&b, &o);
        let template = std::fs::read(&file).unwrap();
        tr_io_refeda::pcbwrite::write_pcbdoc(&after, &template, &file).unwrap();
        let back = read(&dir.0);
        assert_eq!(on(&back, "MID3"), (2, 1));
        // the writer turns a text once, by the whole turn: the last digit of an angle can differ
        let even = |b: &Board| {
            let mut e = BoardBuilder::from_board(b.clone());
            for t in b.texts().iter() {
                e.text_mut(t.id).unwrap().rotation = (t.rotation * 1e9).round() / 1e9;
            }
            e.build()
        };
        let differs =
            tr_io_refeda::pcbwrite::board_difference_by_value(&even(&back), &even(&after));
        assert_eq!(differs, None, "{angle}");
    }
}

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, Dir) {
    let dir = dir(tag);
    let prj = tr_io_refeda::sample_channels::write_channels_project(&dir.0).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    (h, dir)
}

#[test]
fn the_window_lists_the_parts_and_one_undo_takes_the_copy_back() {
    let (mut h, dir) = harness("window");
    let board = |h: &mut Harness<'static, TracetiumApp>| {
        let p = h.state_mut().project.as_mut().unwrap();
        p.board_editor(DOC).unwrap().board.clone()
    };
    let before = board(&mut h);
    h.get_by_label("Design").click();
    h.run();
    h.get_by_label("Copy Room Layout…").click();
    h.run();
    assert_eq!(h.query_all_by_label("2 parts arranged").count(), 2);
    assert_eq!(h.query_all_by_label("Tracks and vias: 3 copied").count(), 2);
    // a text that is moved on its own cannot be saved
    let texts = h.get_by_label("Places of designators and comments");
    assert!(texts.accesskit_node().is_disabled());
    assert_eq!(
        board(&mut h).tracks(),
        before.tracks(),
        "nothing changes yet"
    );
    h.get_by_label("Copy to 2 Channels").click();
    h.run();
    let after = board(&mut h);
    assert_eq!(layout(&after, 3), layout(&before, 1));
    // the pour under the channels is not poured again, only marked
    let p = h.state_mut().project.as_mut().unwrap();
    let lb = p.boards[DOC].as_ref().unwrap();
    assert_eq!(lb.modified_pours.len(), 1);
    assert_eq!(after.polygons(), before.polygons());
    let ed = p.board_editor(DOC).unwrap();
    assert_eq!((ed.undo_depth(), ed.undo()), (1, true));
    assert_eq!(ed.board.components(), before.components());
    assert_eq!(ed.board.tracks(), before.tracks());
    assert_eq!(ed.board.texts(), before.texts());
    assert!(ed.redo());
    p.save_board(DOC).unwrap();
    let back = read(&dir.0);
    for ch in 1..=3 {
        assert_eq!(layout(&back, ch), layout(&before, 1), "channel {ch}");
    }
}

#[test]
fn the_window_fits_with_many_channels() {
    let (mut h, _dir) = harness("many");
    let p = h.state_mut().project.as_mut().unwrap();
    p.board_editor(DOC).unwrap().edit_with("Parts", |e| {
        for ch in 0..60 {
            let at = Point::mil(100.0, 20.0 * f64::from(ch));
            let c = e.add_component(&format!("U{ch}"), "X", at, 0.0, Side::Top);
            e.component_mut(c).unwrap().source = Some(tr_model::SourceLink {
                unique_id: format!("\\S{ch}\\PART"),
                ..Default::default()
            });
        }
    });
    let u0 = part(&p.board_editor(DOC).unwrap().board, "U0").id;
    p.board_selection.insert(DOC.into(), vec![u0.into()]);
    h.run();
    h.get_by_label("Design").click();
    h.run();
    h.get_by_label("Copy Room Layout…").click();
    h.run();
    h.get_by_label("Copy to 59 Channels");
    let bottom = h.get_by_label("Close").rect().bottom();
    assert!(bottom < 800.0, "{bottom}");
}

#[test]
fn a_board_without_channels_says_so() {
    let dir = dir("none");
    let prj = tr_io_refeda::sample::write_sample_project(&dir.0).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Demo.PcbDoc");
    let ctx = egui::Context::default();
    let mut h = Harness::builder().build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let app = h.state_mut();
    app.run_palette(&ctx, PaletteItem::Command(PaletteCmd::CopyRoomLayout));
    let said = app.messages.last().unwrap();
    assert!(said.contains("no two channels"), "{said}");
    assert!(app.copy_room.is_none());
}

#[test]
fn a_room_names_its_channel_and_bounds_its_tracks() {
    let mut e = BoardBuilder::from_board(sample("room"));
    let mut record: Vec<(String, String)> = vec![
        ("RULEKIND".into(), "RoomDefinition".into()),
        ("NAME".into(), "Left".into()),
        ("SCOPE1EXPRESSION".into(), "InComponentClass('CH1')".into()),
    ];
    for (i, (x, y)) in [(300, 800), (700, 800), (700, 1100), (300, 1100)]
        .into_iter()
        .enumerate()
    {
        record.push((format!("VX{i}"), format!("{x}mil")));
        record.push((format!("VY{i}"), format!("{y}mil")));
    }
    e.add_rule_record(None, record);
    let gnd = e.net("GND");
    let top = Layer::Copper(0);
    // of a net many parts share, only what lies in the room is copied
    e.add_track(
        top,
        Point::mil(540.0, 900.0),
        Point::mil(600.0, 900.0),
        mil(10.0),
        Some(gnd),
    );
    e.add_track(
        top,
        Point::mil(600.0, 900.0),
        Point::mil(720.0, 900.0),
        mil(10.0),
        Some(gnd),
    );
    let b = e.build();
    let all = channels(&b);
    let names: BTreeSet<&str> = all.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, BTreeSet::from(["CH2", "CH3", "Left"]));
    let left = 1 + all.iter().position(|c| c.name == "Left").unwrap();
    let p = plan(&b, &options(&b, left));
    let added: Vec<usize> = p.targets.iter().map(|t| t.added()).collect();
    assert_eq!(added, [4, 4]);
}
