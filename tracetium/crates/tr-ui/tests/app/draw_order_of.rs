//! QUEUE Q-097 (parity P-schematic-0210, P-env-0123, P-pcb-0757): Edit › Move › Bring To Front Of / Send To Back Of
//! with the overlap chooser (sheets: drawing order; boards: pour order of polygon pours), Find Similar Objects scopes
//! (Project Documents, All Components, Whole Library), Mask / Dim of the result (locked from selection, Shift+C and
//! right-click › Clear Filter), Create Expression into the Filter panel and its Apply Filter, Open Properties.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::sch::{SchId, SchKind};
use tr_model::units::{mil, Point};
use tr_ui::find_similar::{Filtering, Rule, Scope};
use tr_ui::{PickCmd, Tab, TracetiumApp};

const PCB: &str = "Demo.PcbDoc";
const SCH: &str = "Child.SchDoc";

fn harness_in(tag: &str, doc: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-q097-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(doc);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    (h, dir)
}

fn harness(tag: &str, doc: &str) -> Harness<'static, TracetiumApp> {
    harness_in(tag, doc).0
}

fn click(h: &mut Harness<'static, TracetiumApp>, pos: egui::Pos2) {
    h.hover_at(pos);
    h.run();
    h.run_steps(150);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
}

fn key(h: &mut Harness<'static, TracetiumApp>, k: egui::Key, m: egui::Modifiers) {
    h.event(egui::Event::Key {
        key: k,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: m,
    });
    h.run();
    h.event(egui::Event::Key {
        key: k,
        physical_key: None,
        pressed: false,
        repeat: false,
        modifiers: m,
    });
    h.run();
}

/// Screen position of world point (x, y) mil in `doc` with the CURRENT view (panels opening move the canvas).
fn at(h: &Harness<'static, TracetiumApp>, doc: &str, x: f64, y: f64) -> egui::Pos2 {
    let view = *h.state().project.as_ref().unwrap().views.get(doc).unwrap();
    view.to_screen(Point::new(mil(x), mil(y)))
}

fn at_pt(h: &Harness<'static, TracetiumApp>, doc: &str, q: Point) -> egui::Pos2 {
    let view = *h.state().project.as_ref().unwrap().views.get(doc).unwrap();
    view.to_screen(q)
}

fn menu_move(h: &mut Harness<'static, TracetiumApp>, item: &str) {
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label("Move ⏵").click();
    h.run();
    h.get_by_label(item).click();
    h.run();
}

/// Top-level live objects of the sheet as (kind, UniqueID).
fn tops(h: &Harness<'static, TracetiumApp>) -> Vec<(SchKind, String)> {
    let p = h.state().project.as_ref().unwrap();
    let ed = p.sheets[SCH].as_ref().unwrap();
    ed.sheet
        .objects
        .iter()
        .filter(|o| !o.deleted && o.owner.is_none() && o.id.0 != 0)
        .map(|o| (o.kind, o.props.get("UniqueID").unwrap_or("").to_string()))
        .collect()
}

/// A rectangle over the whole part R1 of Child.SchDoc, placed last (drawn on top).
fn cover_r1(h: &mut Harness<'static, TracetiumApp>) {
    let p = h.state_mut().project.as_mut().unwrap();
    let ed = p.editor(SCH).unwrap();
    let mut r = tr_model::sch::SchObject::new(SchId(0), SchKind::Rectangle);
    r.props.set("RECORD", "14");
    r.props.set("UniqueID", "COVERREC");
    r.location = Point::new(mil(2600.0), mil(2400.0));
    r.corner = Some(Point::new(mil(3400.0), mil(3600.0)));
    ed.add(r, "Place Rectangle");
    h.run();
}

fn pos_of(tops: &[(SchKind, String)], uid: &str) -> usize {
    tops.iter().position(|(_, u)| u == uid).unwrap()
}

#[test]
fn send_to_back_of_and_bring_to_front_of_with_the_overlap_chooser() {
    let mut h = harness("sheetof", SCH);
    let view = *h.state().project.as_ref().unwrap().views.get(SCH).unwrap();
    cover_r1(&mut h);
    let before = tops(&h);
    assert_eq!(before.last().unwrap().1, "COVERREC");
    let at = view.to_screen(Point::new(mil(2950.0), mil(3000.0)));
    // Edit › Move › Send To Back Of: the click hits the rectangle and the part – the chooser lists both
    menu_move(&mut h, "Send To Back Of");
    assert_eq!(
        h.state().pick_cmd,
        Some(PickCmd::SendToBackOf { first: None })
    );
    click(&mut h, at);
    let pc = h.state().pick_choice.clone().expect("chooser open");
    let rows: Vec<String> = pc.items.iter().map(|(_, t)| t.clone()).collect();
    assert_eq!(rows, ["Rectangle", "Component R1"], "topmost first");
    assert!(h.query_by_label("Choose an object").is_some());
    // Esc closes the chooser only – the command keeps waiting
    key(&mut h, egui::Key::Escape, egui::Modifiers::NONE);
    assert!(h.state().pick_choice.is_none());
    assert!(h.state().pick_cmd.is_some());
    click(&mut h, at);
    h.get_by_label("Rectangle").click();
    h.run();
    assert!(matches!(
        h.state().pick_cmd,
        Some(PickCmd::SendToBackOf { first: Some(_) })
    ));
    click(&mut h, at);
    h.get_by_label("Component R1").click();
    h.run();
    assert!(h.state().pick_cmd.is_none());
    let now = tops(&h);
    assert_eq!(now.len(), before.len(), "no object lost or added");
    let (r, c) = (pos_of(&now, "COVERREC"), pos_of(&now, "ABCDEFGH"));
    assert_eq!(
        r + 1,
        c,
        "the rectangle is drawn directly below the part: {now:?}"
    );
    {
        let p = h.state().project.as_ref().unwrap();
        let ed = p.sheets[SCH].as_ref().unwrap();
        assert_eq!(ed.undo_label(), Some("Send To Back Of"));
        let part = ed
            .sheet
            .objects
            .iter()
            .find(|o| !o.deleted && o.kind == SchKind::Component)
            .unwrap();
        assert_eq!(ed.sheet.children(part.id).count(), 6, "children follow");
    }
    // Bring To Front Of: the rectangle directly above the part again
    menu_move(&mut h, "Bring To Front Of");
    click(&mut h, at);
    // the part is on top now – the chooser lists it first
    let rows: Vec<String> = h
        .state()
        .pick_choice
        .as_ref()
        .unwrap()
        .items
        .iter()
        .map(|(_, t)| t.clone())
        .collect();
    assert_eq!(rows, ["Rectangle", "Component R1"], "{rows:?}");
    h.get_by_label("Rectangle").click();
    h.run();
    click(&mut h, at);
    h.get_by_label("Component R1").click();
    h.run();
    let now = tops(&h);
    let (r, c) = (pos_of(&now, "COVERREC"), pos_of(&now, "ABCDEFGH"));
    assert_eq!(
        c + 1,
        r,
        "the rectangle is drawn directly above the part: {now:?}"
    );
    // one undo step back to "directly below"
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .editor(SCH)
        .unwrap()
        .undo();
    h.run();
    let now = tops(&h);
    assert_eq!(pos_of(&now, "COVERREC") + 1, pos_of(&now, "ABCDEFGH"));
    // the same object twice is refused and the command keeps waiting for another object
    let msg = {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.editor(SCH).unwrap();
        let rect = ed
            .sheet
            .objects
            .iter()
            .rfind(|o| !o.deleted && o.kind == SchKind::Rectangle && o.owner.is_none())
            .unwrap()
            .id;
        tr_ui::sheet_draw_order_of(ed, rect, rect, true, &mut Vec::new())
    };
    assert!(msg.contains("click another object"), "{msg}");
}

#[test]
fn board_bring_to_front_of_orders_two_overlapping_pours() {
    let mut h = harness("pourof", PCB);
    let view = *h.state().project.as_ref().unwrap().views.get(PCB).unwrap();
    // a second pour on the layer of GND_BOTTOM, inside it; added last = poured after it
    let (gnd, new) = {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.board_editor(PCB).unwrap();
        let g = ed.board.polygons().iter().next().unwrap().clone();
        let pts = [
            Point::new(mil(300.0), mil(300.0)),
            Point::new(mil(700.0), mil(300.0)),
            Point::new(mil(700.0), mil(700.0)),
            Point::new(mil(300.0), mil(700.0)),
        ];
        let id = ed.add_polygon(g.layer, &pts, None, "NEWPOUR", |_, _| None, "Place Polygon");
        (g.id, id)
    };
    h.run();
    let prio = |h: &Harness<'static, TracetiumApp>, id: tr_model::PolygonId| {
        let p = h.state().project.as_ref().unwrap();
        p.boards[PCB]
            .as_ref()
            .unwrap()
            .board()
            .polygon(id)
            .unwrap()
            .settings
            .priority
    };
    assert!(prio(&h, new) > prio(&h, gnd), "the new pour is poured last");
    let at = view.to_screen(Point::new(mil(500.0), mil(500.0)));
    menu_move(&mut h, "Bring To Front Of");
    click(&mut h, at);
    let pc = h
        .state()
        .pick_choice
        .clone()
        .expect("two pours under the click");
    assert_eq!(pc.items.len(), 2, "{:?}", pc.items);
    let label_new = {
        let p = h.state().project.as_ref().unwrap();
        tr_ui::board_obj_label(p.boards[PCB].as_ref().unwrap().board(), new.into())
    };
    assert!(label_new.starts_with("Polygon NEWPOUR"), "{label_new}");
    assert_eq!(pc.items[0].1, label_new, "smallest outline first");
    h.get_by_label(&label_new).click();
    h.run();
    click(&mut h, at);
    let label_gnd = h.state().pick_choice.as_ref().unwrap().items[1].1.clone();
    h.get_by_label(&label_gnd).click();
    h.run();
    assert!(h.state().pick_cmd.is_none());
    assert!(
        prio(&h, new) < prio(&h, gnd),
        "NEWPOUR is poured before GND_BOTTOM now"
    );
    {
        let p = h.state().project.as_ref().unwrap();
        let lb = p.boards[PCB].as_ref().unwrap();
        assert_eq!(lb.ed.undo_label(), Some("Bring To Front Of"));
    }
    // Send To Back (one click) puts NEWPOUR last again; a second time says it already is (the pour has Auto
    // Naming: the reorder renamed it after its net and layer)
    let label_new = {
        let p = h.state().project.as_ref().unwrap();
        tr_ui::board_obj_label(p.boards[PCB].as_ref().unwrap().board(), new.into())
    };
    menu_move(&mut h, "Send To Back");
    click(&mut h, at);
    h.get_by_label(&label_new).click();
    h.run();
    assert!(prio(&h, new) > prio(&h, gnd));
    menu_move(&mut h, "Send To Back");
    click(&mut h, at);
    h.get_by_label(&label_new).click();
    h.run();
    assert!(
        h.state()
            .messages
            .iter()
            .any(|m| m.contains("is already the last pour of its layer")),
        "{:?}",
        h.state().messages
    );
    // pours of different layers are refused by name
    let b = {
        let p = h.state().project.as_ref().unwrap();
        p.boards[PCB].as_ref().unwrap().board().clone()
    };
    assert!(tr_ui::pour_edit::reorder_relative(&b, new, new, true).is_err());
    let ok = tr_ui::pour_edit::reorder_relative(&b, new, gnd, false).unwrap();
    assert!(ok.is_empty(), "already directly after GND_BOTTOM");
}

fn wire_reference(h: &mut Harness<'static, TracetiumApp>) {
    let p = h.state().project.as_ref().unwrap();
    let ed = p.sheets[SCH].as_ref().unwrap();
    let wire = ed
        .sheet
        .objects
        .iter()
        .find(|o| !o.deleted && o.kind == SchKind::Wire)
        .unwrap()
        .id;
    let fs = tr_ui::sheet_find_similar(SCH, &ed.sheet, wire).unwrap();
    h.state_mut().find_similar = Some(fs);
    h.run();
}

fn wires_of(h: &mut Harness<'static, TracetiumApp>, doc: &str) -> Vec<SchId> {
    let p = h.state_mut().project.as_mut().unwrap();
    let _ = p.load(doc);
    let ed = p.sheets[doc].as_ref().unwrap();
    ed.sheet
        .objects
        .iter()
        .filter(|o| !o.deleted && o.owner.is_none() && o.kind == SchKind::Wire)
        .map(|o| o.id)
        .collect()
}

#[test]
fn find_similar_project_documents_mask_shift_c_expression_and_filter_panel() {
    let mut h = harness("fsproj", SCH);
    wire_reference(&mut h);
    // the window shows the Scope choice and the sheet options
    assert!(h.query_by_label("Mask Matching").is_some());
    assert!(h.query_by_label("Create Expression").is_some());
    assert!(h.query_by_label("Open Properties").is_some());
    let child = wires_of(&mut h, SCH);
    let top = wires_of(&mut h, "Top.SchDoc");
    assert!(!child.is_empty() && !top.is_empty());
    {
        let fs = h.state_mut().find_similar.as_mut().unwrap();
        fs.scope = Scope::ProjectDocuments;
        fs.filtering = Filtering::Mask;
        fs.create_expression = true;
        fs.open_properties = true;
    }
    h.get_by_label("Apply").click();
    h.run();
    let n = child.len() + top.len();
    let fs = h.state().find_similar.clone().unwrap();
    assert_eq!(fs.last, Some(n));
    assert_eq!(fs.last_docs, 2);
    assert!(h
        .query_by_label(&format!("{n} matching objects in 2 documents"))
        .is_some());
    {
        let p = h.state().project.as_ref().unwrap();
        let mut a = p.selection[SCH].clone();
        a.sort();
        assert_eq!(a, child);
        let mut b = p.selection["Top.SchDoc"].clone();
        b.sort();
        assert_eq!(b, top, "the other project sheet got its own selection");
        assert_eq!(p.result_filter[SCH].mode, Filtering::Mask);
        assert!(p.result_filter.contains_key("Top.SchDoc"));
    }
    // Create Expression: the Filter panel is open with the rules as an expression
    assert_eq!(h.state().filter_panel.expr, "(ObjectKind = 'Wire')");
    assert!(h.state().open_tabs().contains(&Tab::Filter));
    assert!(h.query_by_label("Apply Filter").is_some());
    h.get_by_label("Cancel").click();
    h.run();
    // masked: a click on the part (not a wire) selects nothing
    let part = at(&h, SCH, 2950.0, 3000.0);
    click(&mut h, part);
    assert!(
        h.state().project.as_ref().unwrap().selection[SCH].is_empty(),
        "the part is locked while masked"
    );
    // Shift+C ends it: the same click selects the part
    h.hover_at(part);
    h.run();
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::C);
    h.run();
    assert!(!h
        .state()
        .project
        .as_ref()
        .unwrap()
        .result_filter
        .contains_key(SCH));
    click(&mut h, part);
    assert_eq!(
        h.state().project.as_ref().unwrap().selection[SCH].len(),
        1,
        "selectable again"
    );
    // Filter panel › Apply Filter with an edited expression: everything but wires, masked
    h.state_mut().filter_panel.expr =
        "Not (ObjectKind = 'Wire') And (ObjectKind Like 'Comp*')".into();
    h.run();
    h.get_by_label("Apply Filter").click();
    h.run();
    assert_eq!(h.state().filter_panel.last, Some(1), "the one part");
    assert!(h
        .state()
        .project
        .as_ref()
        .unwrap()
        .result_filter
        .contains_key(SCH));
    // a broken expression says why and changes nothing
    h.state_mut().filter_panel.expr = "(Net = 'x'".into();
    h.run();
    h.get_by_label("Apply Filter").click();
    h.run();
    assert!(h.state().filter_panel.error.is_some());
    // right-click › Clear Filter (the context menu entry)
    let wpos = at(&h, SCH, 2950.0, 3000.0);
    h.hover_at(wpos);
    h.run();
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: wpos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
    h.get_by_label("Clear Filter  Shift+C").click();
    h.run();
    assert!(!h
        .state()
        .project
        .as_ref()
        .unwrap()
        .result_filter
        .contains_key(SCH));
}

#[test]
fn board_mask_locks_and_dim_keeps_editable() {
    let mut h = harness("fsdim", PCB);
    // a free track is the reference; the parts do not match
    let track: tr_model::ObjectId = {
        let p = h.state().project.as_ref().unwrap();
        let b = p.boards[PCB].as_ref().unwrap().board();
        b.tracks()
            .iter()
            .find(|t| t.component.is_none())
            .unwrap()
            .id
            .into()
    };
    let fs = {
        let p = h.state().project.as_ref().unwrap();
        tr_ui::board_find_similar(PCB, p.boards[PCB].as_ref().unwrap().board(), track).unwrap()
    };
    h.state_mut().find_similar = Some(fs);
    h.run();
    assert!(h.query_by_label("Filtering").is_some());
    assert!(
        h.query_by_label("Mask Matching").is_none(),
        "boards: the Filtering choice"
    );
    let comp = {
        let p = h.state().project.as_ref().unwrap();
        let b = p.boards[PCB].as_ref().unwrap().board();
        b.components().iter().next().unwrap().id
    };
    // a point of the part's box where a plain click takes the part itself (no track, pad or text there)
    let comp_at = {
        let p = h.state().project.as_ref().unwrap();
        let b = p.boards[PCB].as_ref().unwrap().board();
        let r = tr_render::board_pick::component_box(b, comp);
        let tol = mil(10.0);
        let mut found = None;
        'scan: for i in 1..10 {
            for j in 1..10 {
                let q = tr_model::Point::new(
                    r.min.x + r.width() * i / 10,
                    r.min.y + r.height() * j / 10,
                );
                if tr_render::board_pick::pick_board(b, q, tol, &|_| true) == Some(comp.into()) {
                    found = Some(q);
                    break 'scan;
                }
            }
        }
        found.expect("a point that picks the part")
    };
    // without a filter a click there selects an object that is not a free track
    let fs_keep = h.state().find_similar.clone();
    h.state_mut().find_similar = None;
    h.run();
    let q = at_pt(&h, PCB, comp_at);
    click(&mut h, q);
    let plain = h.state().project.as_ref().unwrap().board_selection[PCB].clone();
    assert_eq!(plain, vec![comp.into()]);
    let other = plain[0];
    h.state_mut().find_similar = fs_keep;
    h.run();
    // Mask: that object cannot be selected
    // (Zoom Matching off: the view stays where the clicks are aimed)
    h.state_mut().find_similar.as_mut().unwrap().zoom = false;
    h.state_mut().find_similar.as_mut().unwrap().filtering = Filtering::Mask;
    h.get_by_label("OK").click();
    h.run();
    assert_eq!(
        h.state().project.as_ref().unwrap().result_filter[PCB].mode,
        Filtering::Mask
    );
    let q = at_pt(&h, PCB, comp_at);
    click(&mut h, q);
    let sel = h.state().project.as_ref().unwrap().board_selection[PCB].clone();
    assert!(!sel.contains(&other), "masked object locked: {sel:?}");
    assert!(!sel.contains(&comp.into()), "masked part locked: {sel:?}");
    // the masked scene holds only the matched copper
    {
        let p = h.state().project.as_ref().unwrap();
        let b = p.boards[PCB].as_ref().unwrap().board();
        let rf = &p.result_filter[PCB];
        let sc = tr_render::board::build_id_scene(b, &rf.ids);
        let all = tr_render::board::build_scene(b);
        assert!(sc.primitives > 0 && sc.primitives < all.primitives);
    }
    // Dim: the part stays editable
    let fs = {
        let p = h.state().project.as_ref().unwrap();
        tr_ui::board_find_similar(PCB, p.boards[PCB].as_ref().unwrap().board(), track).unwrap()
    };
    h.state_mut().find_similar = Some(fs);
    h.state_mut().find_similar.as_mut().unwrap().zoom = false;
    h.state_mut().find_similar.as_mut().unwrap().filtering = Filtering::Dim;
    h.run();
    h.get_by_label("OK").click();
    h.run();
    assert_eq!(
        h.state().project.as_ref().unwrap().result_filter[PCB].mode,
        Filtering::Dim
    );
    let q = at_pt(&h, PCB, comp_at);
    click(&mut h, q);
    let sel = h.state().project.as_ref().unwrap().board_selection[PCB].clone();
    let ids = h.state().project.as_ref().unwrap().result_filter[PCB]
        .ids
        .clone();
    assert_eq!(sel.len(), 1, "dimmed object selectable");
    assert!(
        !ids.contains(&sel[0].0),
        "an unmatched (dimmed) object: {sel:?}"
    );
    // Normal clears the filter of the document
    let fs = {
        let p = h.state().project.as_ref().unwrap();
        tr_ui::board_find_similar(PCB, p.boards[PCB].as_ref().unwrap().board(), track).unwrap()
    };
    h.state_mut().find_similar = Some(fs);
    h.run();
    h.get_by_label("OK").click();
    h.run();
    assert!(!h
        .state()
        .project
        .as_ref()
        .unwrap()
        .result_filter
        .contains_key(PCB));
    let _ = Rule::Any;
}

#[test]
fn library_scopes_all_components_and_whole_library() {
    let (mut h, dir) = harness_in("fslib", SCH);
    // a second symbol and a second (empty) footprint in the sample libraries
    let sl = dir.join("Sample.SchLib");
    let bytes = std::fs::read(&sl).unwrap();
    tr_io_refeda::schlib::add_schlib_component(&bytes, "RES2", &sl).unwrap();
    let pl = dir.join("Sample.PcbLib");
    let bytes = std::fs::read(&pl).unwrap();
    tr_io_refeda::pcblib::add_pcblib_footprint(&bytes, "EMPTY1", &pl).unwrap();
    // a pin of the RES symbol is the reference
    let sym = "Sample.SchLib|RES";
    h.state_mut().open_document(sym);
    h.run();
    let fs = {
        let p = h.state().project.as_ref().unwrap();
        let ed = p.sheets[sym].as_ref().unwrap();
        let pin = ed
            .sheet
            .objects
            .iter()
            .find(|o| !o.deleted && o.kind == SchKind::Pin)
            .unwrap()
            .id;
        tr_ui::sheet_find_similar(sym, &ed.sheet, pin).unwrap()
    };
    assert_eq!(fs.flavor, tr_ui::find_similar::DocFlavor::LibSymbol);
    let pins = {
        let p = h.state().project.as_ref().unwrap();
        let ed = p.sheets[sym].as_ref().unwrap();
        tr_ui::find_similar::sheet_candidates(&ed.sheet, &h.state().sel_filter, false)
            .into_iter()
            .filter(|id| ed.sheet.get(*id).is_some_and(|o| o.kind == SchKind::Pin))
            .count()
    };
    h.state_mut().find_similar = Some(fs);
    h.run();
    assert!(h.query_by_label("Scope").is_some());
    h.state_mut().find_similar.as_mut().unwrap().scope = Scope::Library;
    let docs = {
        let fs = h.state().find_similar.clone().unwrap();
        h.state_mut().find_similar_docs(&fs)
    };
    assert_eq!(docs, ["Sample.SchLib|RES", "Sample.SchLib|RES2"]);
    let n = h.state_mut().find_similar_apply();
    assert_eq!(n, pins);
    assert_eq!(h.state().find_similar.as_ref().unwrap().last_docs, 1);
    h.state_mut().find_similar = None;
    // a pad of the R0603 footprint, Whole Library
    let fp = "Sample.PcbLib|R0603";
    h.state_mut().open_document(fp);
    h.run();
    let fs = {
        let p = h.state().project.as_ref().unwrap();
        let b = p.boards[fp].as_ref().unwrap().board();
        let pad = b.pads().iter().next().unwrap().id;
        tr_ui::board_find_similar(fp, b, pad.into()).unwrap()
    };
    assert_eq!(fs.flavor, tr_ui::find_similar::DocFlavor::LibFootprint);
    h.state_mut().find_similar = Some(fs);
    h.run();
    h.get_by_label("Whole Library").click();
    h.run();
    assert_eq!(
        h.state().find_similar.as_ref().unwrap().scope,
        Scope::Library
    );
    let docs = {
        let fs = h.state().find_similar.clone().unwrap();
        h.state_mut().find_similar_docs(&fs)
    };
    assert_eq!(docs, ["Sample.PcbLib|R0603", "Sample.PcbLib|EMPTY1"]);
    let n = h.state_mut().find_similar_apply();
    assert_eq!(n, 2, "the two pads of R0603, none in EMPTY1");
}
