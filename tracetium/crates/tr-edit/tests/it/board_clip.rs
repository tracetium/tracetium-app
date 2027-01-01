//! Board clipboard: copy / paste of free tracks, arcs, vias and pads – geometry, span and nets
//! (by name) kept, one undo step.
use tr_edit::{BoardEditor, PasteOptions};
use tr_model::{mil, mm, BoardBuilder, Layer, ObjectId, Point};

#[test]
fn copy_paste_free_primitives_keeps_geometry_span_and_nets_by_name() {
    let mut b = BoardBuilder::new(4, mm(1.6));
    let gnd = b.net("GND");
    let t = b.add_track(
        Layer::Copper(0),
        Point::new(0, 0),
        Point::new(mm(5.0), 0),
        mm(0.3),
        Some(gnd),
    );
    let a = b.add_arc(
        Layer::Copper(3),
        Point::new(mm(10.0), 0),
        mm(2.0),
        0.0,
        90.0,
        mm(0.2),
        None,
    );
    let v = b.add_via_span(Point::new(mm(20.0), 0), mm(0.6), mm(0.3), 1, 2, Some(gnd));
    let mut ed = BoardEditor::new(b.build());
    let ids: Vec<ObjectId> = vec![t.into(), a.into(), v.into()];
    let clip = ed.copy(&ids);
    assert_eq!(clip.len(), 3);
    assert_eq!(clip.anchor, Some(Point::new(0, 0)));
    let d0 = ed.undo_depth();
    // the offset is snapped onto the file's 1e-4 mil grid (1 mm is not a whole number of file units)
    let q = |v| tr_model::units::from_refeda(tr_model::units::to_refeda(v));
    let (ox, oy) = (q(mm(1.0)), q(mm(2.0)));
    assert_ne!(ox, mm(1.0));
    let off = Point::new(mm(1.0), mm(2.0));
    let new = ed.paste(&clip, off, "Paste");
    assert_eq!(new.len(), 3);
    assert_eq!(ed.undo_depth(), d0 + 1, "one undo step");
    let bd = &ed.board;
    let nt = bd.track(tr_model::TrackId(new[0].0)).unwrap();
    assert_eq!(
        (nt.start, nt.end),
        (Point::new(ox, oy), Point::new(mm(5.0) + ox, oy))
    );
    assert_eq!(
        (nt.layer, nt.width, nt.net),
        (Layer::Copper(0), mm(0.3), Some(gnd))
    );
    let na = bd.arcs().get(tr_model::ArcId(new[1].0)).unwrap();
    assert_eq!(
        (na.center, na.radius, na.start_angle, na.end_angle),
        (Point::new(mm(10.0) + ox, oy), mm(2.0), 0.0, 90.0)
    );
    assert_eq!(na.layer, Layer::Copper(3));
    let nv = bd.via(tr_model::ViaId(new[2].0)).unwrap();
    assert_eq!(
        (nv.position, nv.diameter, nv.hole, nv.from, nv.to, nv.net),
        (
            Point::new(mm(20.0) + ox, oy),
            mm(0.6),
            mm(0.3),
            1,
            2,
            Some(gnd)
        )
    );
    // undo removes all three
    ed.undo();
    assert_eq!(ed.board.tracks().len(), 1);
    // into another board without GND: no net
    let mut other = BoardEditor::new(BoardBuilder::new(4, mm(1.6)).build());
    let n2 = other.paste(&clip, Point::new(0, 0), "Paste");
    assert_eq!(n2.len(), 3);
    assert!(other.board.tracks().iter().all(|t| t.net.is_none()));
    assert!(other.board.vias().iter().all(|v| v.net.is_none()));
}

/// UX baseline gap 7b: a component is copied with everything it owns; a paste adds a copy with the next free
/// designator (the designator text follows it), every part moved by the offset, nets by name, one undo step; a paste
/// into a board without the net leaves the pad without a net.
#[test]
fn copy_paste_component_with_its_parts_and_next_free_designator() {
    use tr_model::{Side, TextRole};
    let mut b = BoardBuilder::new(2, mm(1.6));
    let gnd = b.net("GND");
    let c = b.add_component("R7", "0603", Point::new(mm(10.0), mm(10.0)), 0.0, Side::Top);
    let p = b.add_smd_pad(
        Some(c),
        "1",
        Point::new(mm(9.0), mm(10.0)),
        Layer::Copper(0),
        tr_model::PadShape::rect(mm(0.8), mm(0.9)),
        Some(gnd),
    );
    let t = b.add_text(
        Layer::Overlay(Side::Top),
        Point::new(mm(10.0), mm(11.0)),
        mm(1.0),
        "R7",
    );
    if let Some(x) = b.text_mut(t) {
        x.component = Some(c);
        x.role = TextRole::Designator;
    }
    b.add_component("R8", "0603", Point::new(mm(30.0), mm(10.0)), 0.0, Side::Top);
    let mut ed = BoardEditor::new(b.build());
    let clip = ed.copy(&[c.into()]);
    assert_eq!(clip.components.len(), 1);
    assert_eq!(clip.anchor, Some(Point::new(mm(10.0), mm(10.0))));
    let d0 = ed.undo_depth();
    let off = Point::new(mm(5.0), 0);
    let q = |v| tr_model::units::from_refeda(tr_model::units::to_refeda(v));
    let new = ed.paste(&clip, off, "Paste");
    assert_eq!(new.len(), 1);
    assert_eq!(ed.undo_depth(), d0 + 1, "one undo step");
    let nc = ed
        .board
        .component(tr_model::ComponentId(new[0].0))
        .unwrap()
        .clone();
    assert_eq!(nc.designator, "R9", "R8 is taken");
    assert_eq!(nc.position, Point::new(mm(10.0) + q(mm(5.0)), mm(10.0)));
    let parts = ed.board.component_parts(nc.id);
    assert_eq!(parts.pads.len(), 1);
    assert_eq!(
        parts.pads[0].position,
        Point::new(mm(9.0) + q(mm(5.0)), mm(10.0))
    );
    assert_eq!(parts.pads[0].net, Some(gnd), "net kept by name");
    assert_ne!(parts.pads[0].id, p);
    assert_eq!(parts.texts[0].text, "R9", "designator text follows");
    // a second paste: the next one again
    let n2 = ed.paste(&clip, Point::new(0, mm(5.0)), "Paste");
    let d2 = ed.board.component(tr_model::ComponentId(n2[0].0)).unwrap();
    assert_eq!(d2.designator, "R10");
    ed.undo();
    ed.undo();
    assert_eq!(ed.board.components().len(), 2, "undo removes the copies");
    // another board without GND: the pad has no net
    let mut b2 = BoardBuilder::new(2, mm(1.6));
    b2.net("VCC");
    let mut ed2 = BoardEditor::new(b2.build());
    let n3 = ed2.paste(&clip, Point::new(0, 0), "Paste");
    let c3 = ed2.board.component(tr_model::ComponentId(n3[0].0)).unwrap();
    assert_eq!(c3.designator, "R8", "the next after R7 on an empty board");
    assert_eq!(ed2.board.component_parts(c3.id).pads[0].net, None);
}

#[test]
fn next_free_designator_counts_up() {
    let taken: std::collections::HashSet<String> =
        ["R1", "R2", "J"].iter().map(|s| s.to_string()).collect();
    assert_eq!(tr_edit::next_free_designator("R1", &taken), "R3");
    assert_eq!(tr_edit::next_free_designator("J", &taken), "J1");
    assert_eq!(tr_edit::next_free_designator("U10", &taken), "U11");
}

/// P-pcb-0514, KB-0078: Edit › Paste Special – Paste on current layer moves single-layer free copies
/// onto the current layer (off copper: no net; vias keep their span), Keep net name off pastes copper without nets,
/// Duplicate designator keeps the copied designator (and its designator text); one undo step each; the default
/// options equal the plain paste; `missing_nets` names the nets the target board lacks.
#[test]
fn paste_special_layer_nets_and_duplicate_designator() {
    use tr_edit::PasteOptions;
    use tr_model::{Side, TextRole};
    let mut b = BoardBuilder::new(2, mm(1.6));
    let gnd = b.net("GND");
    let t = b.add_track(
        Layer::Copper(0),
        Point::new(0, 0),
        Point::new(mm(5.0), 0),
        mm(0.3),
        Some(gnd),
    );
    let v = b.add_via_span(Point::new(mm(8.0), 0), mm(0.6), mm(0.3), 0, 1, Some(gnd));
    let c = b.add_component("R7", "0603", Point::new(mm(10.0), mm(10.0)), 0.0, Side::Top);
    b.add_smd_pad(
        Some(c),
        "1",
        Point::new(mm(9.0), mm(10.0)),
        Layer::Copper(0),
        tr_model::PadShape::rect(mm(0.8), mm(0.9)),
        Some(gnd),
    );
    let dt = b.add_text(
        Layer::Overlay(Side::Top),
        Point::new(mm(10.0), mm(11.0)),
        mm(1.0),
        "R7",
    );
    if let Some(x) = b.text_mut(dt) {
        x.component = Some(c);
        x.role = TextRole::Designator;
    }
    let mut ed = BoardEditor::new(b.build());
    let clip = ed.copy(&[t.into(), v.into(), c.into()]);
    assert!(clip.missing_nets(&ed.board).is_empty());
    let none = |_: &mut [(String, String)], _: Point| {};
    // the default options are the plain paste
    let d0 = ed.undo_depth();
    let (a, _) = ed.paste_special(
        &clip,
        Point::new(0, mm(5.0)),
        "Paste",
        PasteOptions::default(),
        none,
    );
    assert_eq!(ed.undo_depth(), d0 + 1);
    let nt = ed.board.track(tr_model::TrackId(a[0].0)).unwrap();
    assert_eq!((nt.layer, nt.net), (Layer::Copper(0), Some(gnd)));
    let nc = ed.board.component(tr_model::ComponentId(a[2].0)).unwrap();
    assert_eq!(nc.designator, "R8");
    ed.undo();
    // paste on current layer (bottom copper): the track moves there with its net, the via keeps its span
    let bottom = PasteOptions {
        current_layer: Some(Layer::Copper(1)),
        ..PasteOptions::default()
    };
    let (a, _) = ed.paste_special(&clip, Point::new(0, mm(5.0)), "Paste", bottom, none);
    let nt = ed.board.track(tr_model::TrackId(a[0].0)).unwrap();
    assert_eq!((nt.layer, nt.net), (Layer::Copper(1), Some(gnd)));
    let nv = ed.board.via(tr_model::ViaId(a[1].0)).unwrap();
    assert_eq!((nv.from, nv.to, nv.net), (0, 1, Some(gnd)));
    ed.undo();
    // onto the top overlay: the track leaves copper and has no net
    let silk = PasteOptions {
        current_layer: Some(Layer::Overlay(Side::Top)),
        ..PasteOptions::default()
    };
    let (a, _) = ed.paste_special(&clip, Point::new(0, mm(5.0)), "Paste", silk, none);
    let nt = ed.board.track(tr_model::TrackId(a[0].0)).unwrap();
    assert_eq!((nt.layer, nt.net), (Layer::Overlay(Side::Top), None));
    ed.undo();
    // Keep net name off: no copy has a net (component pads included)
    let nonet = PasteOptions {
        keep_nets: false,
        ..PasteOptions::default()
    };
    let (a, _) = ed.paste_special(&clip, Point::new(0, mm(5.0)), "Paste", nonet, none);
    assert_eq!(ed.board.track(tr_model::TrackId(a[0].0)).unwrap().net, None);
    assert_eq!(ed.board.via(tr_model::ViaId(a[1].0)).unwrap().net, None);
    let cid = tr_model::ComponentId(a[2].0);
    assert_eq!(ed.board.component_parts(cid).pads[0].net, None);
    ed.undo();
    // Duplicate designator: the copy is R7 again, its designator text too
    let dup = PasteOptions {
        duplicate_designator: true,
        ..PasteOptions::default()
    };
    let d1 = ed.undo_depth();
    let (a, _) = ed.paste_special(&clip, Point::new(0, mm(5.0)), "Paste", dup, none);
    assert_eq!(ed.undo_depth(), d1 + 1, "one undo step");
    let cid = tr_model::ComponentId(a[2].0);
    assert_eq!(ed.board.component(cid).unwrap().designator, "R7");
    assert_eq!(ed.board.component_parts(cid).texts[0].text, "R7");
    assert_eq!(
        ed.board
            .components()
            .iter()
            .filter(|c| c.designator == "R7")
            .count(),
        2
    );
    // a board without GND: the clipboard names it
    let other = BoardEditor::new(BoardBuilder::new(2, mm(1.6)).build());
    assert_eq!(clip.missing_nets(&other.board), vec!["GND".to_string()]);
}

/// P-pcb-0514, KB-0078: Paste Special › Keep net name creates the nets the target board lacks (plain
/// paste does not), Add to component class puts each pasted component into the user classes of its original
/// (created on a board without them, never the reference tool's own classes); undo takes nets and members back.
#[test]
fn paste_special_creates_nets_and_joins_component_classes() {
    use tr_edit::PasteOptions;
    use tr_model::Side;
    let mut b = BoardBuilder::new(2, mm(1.6));
    let gnd = b.net("GND");
    let t = b.add_track(
        Layer::Copper(0),
        Point::new(0, 0),
        Point::new(mm(5.0), 0),
        mm(0.3),
        Some(gnd),
    );
    let c = b.add_component("R7", "0603", Point::new(mm(10.0), mm(10.0)), 0.0, Side::Top);
    let sig = b.net("SIG");
    b.add_smd_pad(
        Some(c),
        "1",
        Point::new(mm(9.0), mm(10.0)),
        Layer::Copper(0),
        tr_model::PadShape::rect(mm(0.8), mm(0.9)),
        Some(sig),
    );
    b.add_component_class("All Components", vec![], true);
    b.add_component_class("Passives", vec!["R7".into()], false);
    b.add_component_class("Top Side Components", vec!["R7".into()], true);
    let ed = BoardEditor::new(b.build());
    let clip = ed.copy(&[t.into(), c.into()]);
    assert_eq!(clip.components[0].classes, vec!["Passives".to_string()]);
    let none = |_: &mut [(String, String)], _: Point| {};

    // plain paste into a board without the nets: no net, no new net
    let mut other = BoardEditor::new(BoardBuilder::new(2, mm(1.6)).build());
    let (a, _) = other.paste_special(
        &clip,
        Point::new(0, 0),
        "Paste",
        PasteOptions::default(),
        none,
    );
    assert_eq!(
        other.board.track(tr_model::TrackId(a[0].0)).unwrap().net,
        None
    );
    assert!(other.board.nets().is_empty());
    assert!(
        other.board.component_classes().is_empty(),
        "no class without the option"
    );
    other.undo();

    // Keep net name with creation + Add to component class
    let special = PasteOptions {
        create_nets: true,
        add_to_class: true,
        ..PasteOptions::default()
    };
    let d0 = other.undo_depth();
    let (a, _) = other.paste_special(&clip, Point::new(0, 0), "Paste", special, none);
    assert_eq!(other.undo_depth(), d0 + 1, "one undo step");
    let names: Vec<&str> = other.board.nets().iter().map(|n| n.name.as_str()).collect();
    assert_eq!(names, ["GND", "SIG"]);
    let nt = other.board.track(tr_model::TrackId(a[0].0)).unwrap();
    assert_eq!(other.board.net_name(nt.net), Some("GND"));
    let cid = tr_model::ComponentId(a[1].0);
    let pad = &other.board.component_parts(cid).pads[0];
    assert_eq!(other.board.net_name(pad.net), Some("SIG"));
    let des = other.board.component(cid).unwrap().designator.clone();
    assert_eq!(des, "R8");
    assert_eq!(
        other.board.component_classes(),
        &[tr_model::ComponentClass {
            name: "Passives".into(),
            members: vec!["R8".into()],
            auto: false
        }]
    );
    other.undo();
    assert!(other.board.nets().is_empty() && other.board.component_classes().is_empty());

    // on the source board: the copy joins Passives (not the reference tool's own classes)
    let mut ed = ed;
    let (a, _) = ed.paste_special(&clip, Point::new(0, mm(5.0)), "Paste", special, none);
    let des = ed
        .board
        .component(tr_model::ComponentId(a[1].0))
        .unwrap()
        .designator
        .clone();
    let cls: Vec<&str> = ed.board.component_classes_of(&des).collect();
    assert_eq!(cls, ["Passives"]);
    assert_eq!(
        ed.board.component_classes()[2].members,
        vec!["R7".to_string()]
    );
    assert_eq!(ed.board.nets().len(), 2, "existing nets are reused");
}

/// Review PR 189 r1-2: a pad whose solder mask follows a one-sided tenting rule, copied and pasted on its own side or
/// taken to the other (L while it floats), takes what the rule gives its new place – the saved file reads back the
/// same instead of the writer refusing it (None vs FromRules) or the closed mask becoming the pad's own setting.
#[test]
fn a_pasted_pad_whose_mask_follows_the_rule_takes_the_rule_of_its_new_side() {
    use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
    use tr_io_refeda::pcbwrite::write_pcbdoc;
    use tr_model::{Expansion, PadId, PadStack};
    let dir = std::env::temp_dir().join(format!("tr_edit_paste_tent_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("t.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&f).unwrap();
    let read = |bytes: &[u8]| read_pcbdoc_bytes("t", bytes).unwrap().0;
    let save = |b: &tr_model::Board, over: &[u8]| -> Vec<u8> {
        std::fs::write(&f, over).unwrap();
        write_pcbdoc(b, over, &f).unwrap();
        std::fs::read(&f).unwrap()
    };
    let sample = std::fs::read(&f).unwrap();
    for (top, bottom) in [(true, false), (false, true)] {
        let mut b = BoardBuilder::from_board(read(&sample));
        let raw = format!(
            "RULEKIND=SolderMaskExpansion|NETSCOPE=AnyNet|LAYERKIND=SameLayer|SCOPE1EXPRESSION=All|\
            SCOPE2EXPRESSION=All|NAME=Tent|ENABLED=TRUE|PRIORITY=0|EXPANSION=4mil|\
            USESEPARATEEXPANSIONS=TRUE|EXPANSIONBOTTOM=4mil|ISTENTINGTOP={}|ISTENTINGBOTTOM={}",
            if top { "TRUE" } else { "FALSE" },
            if bottom { "TRUE" } else { "FALSE" }
        );
        let kv = raw.split('|').filter_map(|kv| kv.split_once('='));
        b.add_rule_record(Some(13), kv.map(|(k, v)| (k.into(), v.into())).collect());
        b.refresh_rule_tenting();
        let file = save(&b.build(), &sample);
        let board = read(&file);
        let pad = board
            .pads()
            .iter()
            .find(|p| p.component.is_none() && matches!(p.stack, PadStack::Smd { .. }))
            .unwrap()
            .clone();
        assert_eq!(board.rule_tented_pads().contains(&pad.id), top);
        let mut ed = BoardEditor::new(board.clone());
        let clip = ed.copy(&[pad.id.into()]);
        assert_eq!(
            clip.pads[0].0.solder_mask,
            Expansion::FromRules,
            "top {top}"
        );
        for (k, flip) in [false, true].into_iter().enumerate() {
            let mut c = clip.clone();
            if flip {
                if let PadStack::Smd { layer, .. } = &mut c.pads[0].0.stack {
                    *layer = Layer::Copper(board.copper_count() - 1);
                }
            }
            let new = ed.paste(&c, Point::new(mm(2.0) * (k as i64 + 1), mm(2.0)), "Paste");
            let id = PadId(new[0].0);
            let tented = if flip { bottom } else { top };
            let p = ed.board.pad(id).unwrap();
            let want = if tented {
                Expansion::None
            } else {
                Expansion::FromRules
            };
            assert_eq!(p.solder_mask, want, "top {top} flip {flip}");
            assert_eq!(ed.board.rule_tented_pads().contains(&id), tented);
        }
        // the reader numbers the objects anew: pads compared by place
        let back = read(&save(&ed.board, &file));
        let masks = |b: &tr_model::Board| -> Vec<String> {
            let mut v: Vec<String> = b
                .pads()
                .iter()
                .map(|p| {
                    let t = b.rule_tented_pads().contains(&p.id);
                    format!("{:?} {:?} {:?} {t}", p.position, p.stack, p.solder_mask)
                })
                .collect();
            v.sort();
            v
        };
        assert_eq!(masks(&back), masks(&ed.board), "top {top}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Copy and paste of a keep-out track, arc, fill and region on a copper layer made plain copper of the copies.
#[test]
fn a_pasted_keepout_is_a_keepout_with_the_same_restrictions() {
    let top = Layer::Copper(0);
    let p = |x: f64, y: f64| Point::mil(x, y);
    let mut b = BoardBuilder::new(2, mil(62.0));
    let track = b.add_track(top, p(0.0, 0.0), p(100.0, 0.0), mil(10.0), None);
    let arc = b.add_arc(top, p(300.0, 0.0), mil(50.0), 0.0, 90.0, mil(10.0), None);
    let fill = b.add_fill(top, p(400.0, 0.0), p(500.0, 100.0), 0.0, None);
    let ring = tr_model::Contour::rect(tr_model::Rect::new(p(600.0, 0.0), p(700.0, 100.0)));
    let shape = tr_model::Shape::new(ring);
    let region = b.add_region(top, shape, tr_model::RegionKind::Copper, None);
    let plain = b.add_track(top, p(0.0, 50.0), p(100.0, 50.0), mil(10.0), None);
    let mut flags = tr_model::PrimFlags {
        keepout: true,
        ..Default::default()
    };
    flags.set_keepout_restrictions(5);
    b.track_mut(track).unwrap().flags = flags;
    b.arc_mut(arc).unwrap().flags = flags;
    b.fill_mut(fill).unwrap().flags = flags;
    b.region_mut(region).unwrap().flags = flags;
    let mut e = BoardEditor::new(b.build());
    let ids: Vec<ObjectId> = vec![
        track.into(),
        arc.into(),
        fill.into(),
        region.into(),
        plain.into(),
    ];
    let clip = e.copy(&ids);
    // (keep-out, restrictions) of the last track but one (the keep-out's copy), arc, fill, region; the plain track
    let last = |b: &tr_model::Board| {
        let of = |f: &tr_model::PrimFlags| (f.keepout, f.keepout_restrictions());
        let n = b.tracks().len();
        let tracks: Vec<_> = b
            .tracks()
            .iter()
            .skip(n - 2)
            .map(|t| of(&t.flags))
            .collect();
        [
            tracks[0],
            of(&b.arcs().iter().last().unwrap().flags),
            of(&b.fills().iter().last().unwrap().flags),
            of(&b.regions().iter().last().unwrap().flags),
            tracks[1],
        ]
    };
    let kept = [(true, 5), (true, 5), (true, 5), (true, 5), (false, 31)];
    e.paste(&clip, p(0.0, 500.0), "Paste");
    assert_eq!((e.board.tracks().len(), last(&e.board)), (4, kept));
    for (layer, want) in [
        (Layer::Copper(1), kept),
        (Layer::KeepOut, kept),
        (Layer::Mechanical(1), [(false, 31); 5]),
    ] {
        let opts = PasteOptions {
            current_layer: Some(layer),
            ..Default::default()
        };
        e.paste_special(&clip, p(0.0, 500.0), "Paste", opts, |_, _| {});
        assert_eq!(last(&e.board), want, "{layer:?}");
    }
}
