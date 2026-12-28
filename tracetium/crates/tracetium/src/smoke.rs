//! `--smoke` mode: drives the REAL window like a user session and writes a JSON report – open every schematic / board
//! document of the project as a tab (one per frame), then pan + zoom 120 frames on the heaviest sheet and the heaviest
//! board and record the CPU time per frame (eframe `cpu_usage`: UI + tessellation + paint submission).

use tr_ui::{TracetiumApp, MENUS};

pub struct Smoke {
    pub out: std::path::PathBuf,
    pub frames: u32,
    pub first_frame_ms: Option<f64>,
    /// Documents still to open (one per frame).
    pub queue: Vec<String>,
    pub opened: Vec<String>,
    pub max_ui_ms: f64,
    pub open_error: Option<String>,
    bench_queue: Option<Vec<String>>,
    bench_doc: Option<String>,
    bench_left: u32,
    bench_ms: Vec<f64>,
    bench_results: Vec<String>,
    bench_done: bool,
    /// Paint statistics of each document's first drawn frame (before the benchmark moves the views).
    first_draw: std::collections::HashMap<String, tr_render::PaintStats>,
    /// `--smoke-edit` (synthetic sample only): move the first sheet symbol by 1000 mil the way a mouse drag does
    /// (one undo step), File › Save, re-read the file. Result JSON fragment.
    pub edit_requested: bool,
    edit_result: Option<String>,
}

impl Smoke {
    pub fn new(out: std::path::PathBuf) -> Smoke {
        Smoke {
            out,
            frames: 0,
            first_frame_ms: None,
            queue: Vec::new(),
            opened: Vec::new(),
            max_ui_ms: 0.0,
            open_error: None,
            bench_queue: None,
            bench_doc: None,
            bench_left: 0,
            bench_ms: Vec::new(),
            bench_results: Vec::new(),
            bench_done: false,
            first_draw: Default::default(),
            edit_requested: false,
            edit_result: None,
        }
    }

    /// Before the frame's UI: open the next document or advance the benchmark.
    pub fn before(&mut self, app: &mut TracetiumApp, cpu_last_frame: Option<f32>) {
        if self.bench_done && self.edit_requested && self.edit_result.is_none() {
            let mut r = edit_step(app);
            // Project › Validate PCB Project (the menu calls the same function)
            app.validate();
            let line = app.messages.first().cloned().unwrap_or_default();
            r.insert_str(r.len() - 1, &format!(",\"validate\":{line:?}"));
            // R4: Design › Netlist For Project › Protel (the menu calls the same function)
            let nf = app.export_netlist();
            let nl_line = app.messages.first().cloned().unwrap_or_default();
            r.insert_str(
                r.len() - 1,
                &format!(
                    ",\"netlist\":{{\"ok\":{},\"line\":{nl_line:?}}}",
                    nf.is_some()
                ),
            );
            // R4: File › Smart PDF… (the menu calls the same function): every sheet + board pages, vector
            let sp = app.smart_pdf();
            let sp_line = app.messages.first().cloned().unwrap_or_default();
            let sp_pages = sp
                .as_ref()
                .and_then(|f| std::fs::read(f).ok())
                .map(|b| b.windows(12).filter(|w| w == b"/Type /Page ").count())
                .unwrap_or(0);
            r.insert_str(
                r.len() - 1,
                &format!(
                    ",\"smart_pdf\":{{\"ok\":{},\"pages\":{sp_pages},\"line\":{sp_line:?}}}",
                    sp.is_some()
                ),
            );
            // R5 slice 1: the project's schematic library opens (same loader as the library tab), symbol drawable
            let lib = app.project.as_mut().and_then(|p| {
                let d = p
                    .project
                    .documents
                    .iter()
                    .find(|d| d.path.to_ascii_lowercase().ends_with(".schlib"))
                    .map(|d| d.path.clone())?;
                let n = p.load_lib(&d).as_ref().ok()?.len();
                let pins = p.libs[&d].as_ref().ok()?.first().map(|c| {
                    tr_ui::project::lib_component_sheet(c)
                        .objects
                        .iter()
                        .filter(|o| o.kind == tr_model::sch::SchKind::Pin)
                        .count()
                })?;
                Some((n, pins))
            });
            let (ln, lp) = lib.unwrap_or((0, 0));
            // R5 slice 2: the project's footprint library opens (same loader as its tab)
            let fpl = app.project.as_mut().and_then(|p| {
                let d = p
                    .project
                    .documents
                    .iter()
                    .find(|d| d.path.to_ascii_lowercase().ends_with(".pcblib"))
                    .map(|d| d.path.clone())?;
                let l = p.load_fplib(&d).as_ref().ok()?;
                Some((
                    l.len(),
                    l.first().map(|f| f.board.pads().len()).unwrap_or(0),
                ))
            });
            let (fn_, fp) = fpl.unwrap_or((0, 0));
            r.insert_str(
                r.len() - 1,
                &format!(
                    ",\"library\":{{\"components\":{ln},\"pins\":{lp},\"footprints\":{fn_},\"footprint_pads\":{fp}}}"
                ),
            );
            // R4: OutJob › Generate Content (the button calls the same function) on the project's first OutJob
            let oj = app.project.as_ref().and_then(|p| {
                p.project
                    .documents
                    .iter()
                    .find(|d| d.kind == tr_model::sch::DocKind::OutJob)
                    .map(|d| d.path.clone())
            });
            if let Some(oj) = oj {
                let files = app.generate_outjob(&oj).len();
                let line = app.messages.first().cloned().unwrap_or_default();
                r.insert_str(
                    r.len() - 1,
                    &format!(",\"outjob\":{{\"files\":{files},\"line\":{line:?}}}"),
                );
            }
            // R2: X mirror of the first part (the key calls the same SheetEditor function), Save, re-read
            let mi = mirror_step(app);
            r.insert_str(r.len() - 1, &format!(",\"mirror\":{mi}"));
            // Tools › Design Rule Check on the first board (the menu calls the same function)
            let board = app.project.as_ref().and_then(|p| {
                p.project
                    .documents
                    .iter()
                    .find(|d| d.kind == tr_model::sch::DocKind::Pcb)
                    .map(|d| d.path.clone())
            });
            if let Some(bd) = board {
                app.design_rule_check(&bd);
                let line = app.messages.first().cloned().unwrap_or_default();
                r.insert_str(r.len() - 1, &format!(",\"drc\":{line:?}"));
                // R3: move the first component like a mouse drag (BoardEditor drag + File › Save → PcbDoc writer)
                let bm = board_move_step(app, &bd);
                r.insert_str(r.len() - 1, &format!(",\"board_move\":{bm}"));
                // R3: Interactive Routing core in the installed binary (tr-route walkaround from pad 1, commit as one
                // editor step, Save, re-read) – the UI path itself is covered by the kittest
                let rt = route_step(app, &bd);
                r.insert_str(r.len() - 1, &format!(",\"route\":{rt}"));
                // R3 writer v1: Place › Track / Via + Delete (same BoardEditor calls as the tools), Save, re-read
                let bp = board_place_step(app, &bd);
                r.insert_str(r.len() - 1, &format!(",\"board_place\":{bp}"));
                // R3 polygon pour: Tools › Polygon Pours › Repour All (the menu calls the same function), Save, re-read
                let rp = repour_step(app, &bd);
                r.insert_str(r.len() - 1, &format!(",\"repour\":{rp}"));
                // R5: library component edit (Edit Component opens the tab, pin drag, File › Save → SchLib writer)
                let le = lib_edit_step(app);
                r.insert_str(r.len() - 1, &format!(",\"lib_edit\":{le}"));
                // R5: SCH Library › Add, then Delete (Confirm Delete) – the buttons call these
                let la = lib_add_delete_step(app);
                r.insert_str(r.len() - 1, &format!(",\"lib_add_delete\":{la}"));
                // R5: PcbLib › Edit Footprint, pad moved like a drag, File › Save (PcbLib writer v0)
                let fe = footprint_edit_step(app);
                r.insert_str(r.len() - 1, &format!(",\"footprint_edit\":{fe}"));
                // R5: PCB Library › Add, then Delete (Confirm Delete)
                let fa = footprint_add_delete_step(app);
                r.insert_str(r.len() - 1, &format!(",\"footprint_add_delete\":{fa}"));
                // R3: Design › Layer Stack Manager… / Rules… (the menu items set these; the windows draw next frame)
                app.layer_stack = Some(bd.clone());
                app.open_rules_editor(&bd);
                let (ne, nr) = app
                    .project
                    .as_ref()
                    .and_then(|p| p.boards.get(&bd))
                    .and_then(|b| b.as_ref().ok())
                    .map(|b| (b.board().stackup().entries.len(), b.board().rules().len()))
                    .unwrap_or((0, 0));
                r.insert_str(
                    r.len() - 1,
                    &format!(",\"design\":{{\"stack_entries\":{ne},\"rules\":{nr}}}"),
                );
                // R4 slice 1: every output menu item (same function the menus call), files per kind
                let mut outs = Vec::new();
                for k in [
                    tr_ui::OutputKind::Gerber,
                    tr_ui::OutputKind::Odb,
                    tr_ui::OutputKind::Ipc2581,
                    tr_ui::OutputKind::PickPlace,
                    tr_ui::OutputKind::Bom,
                    tr_ui::OutputKind::TestPoint,
                    tr_ui::OutputKind::DrillDrawing,
                    tr_ui::OutputKind::DocPdf,
                    tr_ui::OutputKind::Dxf,
                    tr_ui::OutputKind::Step,
                ] {
                    let n = app.generate_outputs(&bd, k).len();
                    outs.push(format!("{:?}:{n}", k.label()));
                }
                r.insert_str(r.len() - 1, &format!(",\"outputs\":{{{}}}", outs.join(",")));
                // R4: Reports › Bill of Materials – All Variants (alternate parts get the variant's values)
                let files = app.bom_all_variants(&bd);
                let texts: Vec<String> = files
                    .iter()
                    .filter(|f| f.extension().is_some_and(|e| e == "csv"))
                    .map(|f| std::fs::read_to_string(f).unwrap_or_default())
                    .collect();
                let distinct = texts
                    .iter()
                    .collect::<std::collections::BTreeSet<_>>()
                    .len();
                r.insert_str(
                    r.len() - 1,
                    &format!(
                        ",\"bom_variants\":{{\"csv\":{},\"distinct\":{distinct}}}",
                        texts.len()
                    ),
                );
            }
            self.edit_result = Some(r);
            return;
        }
        if let Some(d) = self.queue.pop() {
            app.open_document(&d);
            self.opened.push(d);
            return;
        }
        if self.frames < 5 || self.bench_done {
            return;
        }
        if self.opened.is_empty() {
            self.bench_done = true;
            return;
        }
        if self.bench_queue.is_none() {
            let heaviest = |pcb: bool| {
                self.opened
                    .iter()
                    .filter(|d| d.to_ascii_lowercase().ends_with(".pcbdoc") == pcb)
                    .max_by_key(|d| {
                        app.last_paint
                            .get(*d)
                            .map(|p| p.objects + p.shapes)
                            .unwrap_or(0)
                    })
                    .cloned()
            };
            self.bench_queue = Some(
                [heaviest(false), heaviest(true)]
                    .into_iter()
                    .flatten()
                    .collect(),
            );
        }
        match self.bench_doc.clone() {
            None => match self.bench_queue.as_mut().and_then(|q| {
                if q.is_empty() {
                    None
                } else {
                    Some(q.remove(0))
                }
            }) {
                Some(d) => {
                    app.open_document(&d);
                    self.bench_doc = Some(d);
                    self.bench_left = 120;
                    self.bench_ms.clear();
                }
                None => self.bench_done = true,
            },
            Some(d) if self.bench_left > 0 => {
                if let Some(cpu) = cpu_last_frame {
                    if self.bench_left < 118 {
                        self.bench_ms.push(cpu as f64 * 1000.0);
                    }
                }
                let k = self.bench_left;
                if let Some(v) = app.project.as_mut().and_then(|p| p.views.get_mut(&d)) {
                    let c = v.screen.center();
                    v.zoom_at(
                        c,
                        if (k / 20).is_multiple_of(2) {
                            1.05
                        } else {
                            1.0 / 1.05
                        },
                    );
                    v.pan(egui::vec2(
                        if (k / 10).is_multiple_of(2) {
                            7.0
                        } else {
                            -7.0
                        },
                        3.0,
                    ));
                }
                self.bench_left -= 1;
            }
            Some(d) => {
                let mut b = self.bench_ms.clone();
                b.sort_by(|a, c| a.partial_cmp(c).unwrap());
                let pct = |q: f64| {
                    if b.is_empty() {
                        -1.0
                    } else {
                        b[((b.len() - 1) as f64 * q).round() as usize]
                    }
                };
                self.bench_results.push(format!(
                    "{{\"doc\":{:?},\"frames\":{},\"cpu_ms_p50\":{:.2},\"cpu_ms_p95\":{:.2},\"cpu_ms_max\":{:.2}}}",
                    d,
                    b.len(),
                    pct(0.5),
                    pct(0.95),
                    pct(1.0)
                ));
                self.bench_doc = None;
            }
        }
    }

    /// After the frame's UI; returns true when the report is written (close the window).
    pub fn after(&mut self, app: &TracetiumApp, since_start_ms: f64, ui_ms: f64) -> bool {
        self.frames += 1;
        if self.frames > 1 {
            self.max_ui_ms = self.max_ui_ms.max(ui_ms);
        }
        if self.first_frame_ms.is_none() {
            self.first_frame_ms = Some(since_start_ms);
        }
        for d in &self.opened {
            if !self.first_draw.contains_key(d) {
                if let Some(st) = app.last_paint.get(d) {
                    self.first_draw.insert(d.clone(), *st);
                }
            }
        }
        if self.frames < 5
            || !self.queue.is_empty()
            || !self.bench_done
            || (self.edit_requested && self.edit_result.is_none())
        {
            return false;
        }
        let tabs: Vec<String> = app
            .open_tabs()
            .iter()
            .map(|t| format!("{:?}", t.title()))
            .collect();
        let menus: Vec<String> = MENUS.iter().map(|m| format!("{m:?}")).collect();
        let mut docs = Vec::new();
        let mut all_drawn = true;
        for d in &self.opened {
            let st = self.first_draw.get(d).copied().unwrap_or_default();
            let err = app.project.as_ref().and_then(|p| {
                p.sheets
                    .get(d)
                    .and_then(|r| r.as_ref().err())
                    .or_else(|| p.boards.get(d).and_then(|r| r.as_ref().err()))
                    .cloned()
            });
            let ok = err.is_none() && st.objects > 0;
            all_drawn &= ok;
            // board tabs: the layer tabs / View Configuration state the real window built (names of the layers shown)
            let layers = app.project.as_ref().and_then(|p| {
                let lb = p.boards.get(d)?.as_ref().ok()?;
                let ls = p.layers.get(d)?;
                let shown: Vec<String> = lb
                    .scene
                    .present_layers()
                    .into_iter()
                    .filter(|l| ls.is_visible(*l))
                    .map(|l| format!("{:?}", lb.board().stackup().layer_name(l)))
                    .collect();
                Some(format!(
                    ",\"layer_tabs\":[{}],\"active_layer\":{:?}",
                    shown.join(","),
                    ls.current
                        .map(|l| lb.board().stackup().layer_name(l))
                        .unwrap_or_default()
                ))
            });
            docs.push(format!(
                "{{\"doc\":{:?},\"ok\":{},\"objects\":{},\"shapes\":{},\"texts\":{}{}{}}}",
                d,
                ok,
                st.objects,
                st.shapes,
                st.texts,
                layers.unwrap_or_default(),
                err.map(|e| format!(",\"error\":{e:?}")).unwrap_or_default()
            ));
        }
        let edit_ok = !self.edit_requested
            || self
                .edit_result
                .as_deref()
                .is_some_and(|r| r.contains("\"ok\":true"));
        let ok = self.open_error.is_none() && all_drawn && edit_ok;
        let json = format!(
            "{{\"ok\":{ok},\"version\":{:?},\"first_frame_ms\":{:.1},\"max_ui_ms\":{:.1},\"frames\":{},\"menus\":[{}],\"panels\":[{}],\"os\":{:?},\"open_error\":{},\"bench\":[{}],\"edit\":{},\"sheets\":[{}]}}\n",
            tr_ui::VERSION,
            self.first_frame_ms.unwrap_or(-1.0),
            self.max_ui_ms,
            self.frames,
            menus.join(","),
            tabs.join(","),
            std::env::consts::OS,
            self.open_error.as_ref().map(|e| format!("{e:?}")).unwrap_or("null".into()),
            self.bench_results.join(","),
            self.edit_result.clone().unwrap_or("null".into()),
            docs.join(",")
        );
        let _ = std::fs::write(&self.out, json);
        true
    }
}

/// The edit step of `--smoke-edit`: same editor calls as a mouse drag (drag_begin / drag_to / drag_end) and File › Save.
fn edit_step(app: &mut TracetiumApp) -> String {
    use tr_model::sch::SchKind;
    use tr_model::units::{mil, Point};
    let Some(p) = app.project.as_mut() else {
        return "{\"ok\":false,\"error\":\"no project\"}".into();
    };
    let docs: Vec<String> = p.sheets.keys().cloned().collect();
    for d in docs {
        let Some(ed) = p.editor(&d) else { continue };
        let Some(sym) = ed
            .sheet
            .objects
            .iter()
            .find(|o| o.kind == SchKind::SheetSymbol)
        else {
            continue;
        };
        let (id, before) = (sym.id, sym.location);
        ed.drag_begin(&[id], "Move");
        ed.drag_to(Point::new(mil(1000.0), 0));
        ed.drag_end();
        let undo = ed.undo_label().unwrap_or("").to_string();
        let saved = p.save(&d);
        let back = tr_io_refeda::schdoc::read_schdoc(&p.resolve(&d))
            .ok()
            .and_then(|s| s.get(id).map(|o| o.location));
        let ok =
            saved.is_ok() && back == Some(before + Point::new(mil(1000.0), 0)) && !p.is_dirty(&d);
        return format!(
            "{{\"ok\":{ok},\"doc\":{d:?},\"undo_label\":{undo:?},\"saved\":{},\"moved_mil\":{}}}",
            saved.is_ok(),
            back.map(|b| tr_model::units::to_mil(b.x - before.x))
                .unwrap_or(-1.0)
        );
    }
    "{\"ok\":false,\"error\":\"no sheet symbol\"}".into()
}

/// R3 step of `--smoke-edit`: drag the first component 1 mm right (same BoardEditor calls as the mouse drag, delta on the
/// file grid), File › Save, re-read the file.
fn board_move_step(app: &mut TracetiumApp, doc: &str) -> String {
    use tr_model::units::{from_refeda, mm, to_refeda};
    let Some(p) = app.project.as_mut() else {
        return "{\"ok\":false}".into();
    };
    let _ = p.load_board(doc);
    let Some(ed) = p.board_editor(doc) else {
        return "{\"ok\":false,\"error\":\"board not loaded\"}".into();
    };
    let Some(c) = ed
        .board
        .components()
        .iter()
        .next()
        .map(|c| (c.id, c.position))
    else {
        return "{\"ok\":false,\"error\":\"no component\"}".into();
    };
    let d = tr_model::Point::new(from_refeda(to_refeda(mm(1.0))), 0);
    ed.drag_begin(&[c.0.into()], "Move");
    ed.drag_to(d);
    ed.drag_end();
    let undo = ed.undo_label().unwrap_or("").to_string();
    let saved = p.save(doc);
    let back = tr_io_refeda::pcbdoc::read_pcbdoc(&p.resolve(doc))
        .ok()
        .and_then(|(b, _)| b.component(c.0).map(|x| x.position));
    // Space: rotate 90° (same BoardEditor call as the key), save, re-read
    let rot_ok = p
        .board_editor(doc)
        .map(|ed| ed.rotate_by(&[c.0.into()], 90.0, "Rotate"))
        .unwrap_or(false);
    let saved2 = p.save(doc);
    let rot = tr_io_refeda::pcbdoc::read_pcbdoc(&p.resolve(doc))
        .ok()
        .and_then(|(b, _)| b.component(c.0).map(|x| x.rotation));
    let ok = saved.is_ok()
        && back == Some(c.1 + d)
        && rot_ok
        && saved2.is_ok()
        && rot == Some(90.0)
        && !p.is_dirty(doc);
    format!(
        "{{\"ok\":{ok},\"undo_label\":{undo:?},\"saved\":{:?},\"moved_mm\":{:.4},\"rotated_deg\":{}}}",
        saved.unwrap_or_else(|e| e),
        back.map(|b| tr_model::units::to_mm(b.x - c.1.x))
            .unwrap_or(-1.0),
        rot.unwrap_or(-1.0)
    )
}

/// R3 writer v1 step of `--smoke-edit`: a 2-segment track (net of the first pad that has one, from its centre) and a
/// via (the BoardEditor calls of Place › Track / Place › Via), the via deleted and the deletion undone, File › Save,
/// re-read: the file has 2 tracks and 1 via more.
fn board_place_step(app: &mut TracetiumApp, doc: &str) -> String {
    use tr_model::units::{from_refeda, mil, to_refeda};
    let Some(p) = app.project.as_mut() else {
        return "{\"ok\":false}".into();
    };
    let Some(ed) = p.board_editor(doc) else {
        return "{\"ok\":false,\"error\":\"board not loaded\"}".into();
    };
    let (nt, nv) = (ed.board.tracks().len(), ed.board.vias().len());
    let Some((at, net)) = ed
        .board
        .pads()
        .iter()
        .find(|p| p.net.is_some())
        .map(|p| (p.position, p.net))
    else {
        return "{\"ok\":false,\"error\":\"no pad with a net\"}".into();
    };
    let g = |v: i64| from_refeda(to_refeda(v));
    let k = tr_model::Point::new(at.x + g(mil(200.0)), at.y);
    let e = tr_model::Point::new(k.x + g(mil(100.0)), k.y + g(mil(100.0)));
    let w = ed
        .board
        .width_rule(net, tr_model::Layer::Copper(0))
        .preferred;
    let l = tr_model::Layer::Copper(0);
    let t = ed.add_tracks(&[(l, at, k, w, net), (l, k, e, w, net)], "Place Track");
    let (d, h) = ed.board.via_style(net);
    let v = ed.add_via(e, g(d.preferred), g(h.preferred), net, "Place Via");
    let deleted = ed.delete(&[v.into()], "Delete");
    let undone = ed.undo();
    let undo = ed.undo_label().unwrap_or("").to_string();
    let saved = p.save(doc);
    let back = tr_io_refeda::pcbdoc::read_pcbdoc(&p.resolve(doc)).ok();
    let (bt, bv) = back
        .as_ref()
        .map(|(b, _)| (b.tracks().len(), b.vias().len()))
        .unwrap_or((0, 0));
    let via_back = back
        .as_ref()
        .is_some_and(|(b, _)| b.vias().iter().any(|x| x.position == e && x.net == net));
    let ok = t.len() == 2
        && deleted == 1
        && undone
        && saved.is_ok()
        && bt == nt + 2
        && bv == nv + 1
        && via_back
        && !p.is_dirty(doc);
    format!(
        "{{\"ok\":{ok},\"undo_label\":{undo:?},\"saved\":{:?},\"tracks_added\":{},\"vias_added\":{}}}",
        saved.unwrap_or_else(|e| e),
        bt as i64 - nt as i64,
        bv as i64 - nv as i64
    )
}

/// R2 step of `--smoke-edit`: mirror the first component of any loaded sheet with X (SheetEditor::mirror – the key
/// handler's call), File › Save, re-read: IsMirrored set in the file.
fn mirror_step(app: &mut TracetiumApp) -> String {
    use tr_model::sch::SchKind;
    let Some(p) = app.project.as_mut() else {
        return "{\"ok\":false}".into();
    };
    let mut docs: Vec<String> = p
        .project
        .documents
        .iter()
        .filter(|d| d.kind == tr_model::sch::DocKind::Schematic)
        .map(|d| d.path.clone())
        .collect();
    docs.sort();
    for d in docs {
        let _ = p.load(&d);
        let Some(ed) = p.editor(&d) else { continue };
        let Some(c) = ed
            .sheet
            .of_kind(SchKind::Component)
            .next()
            .map(|c| (c.id, c.location, c.mirrored))
        else {
            continue;
        };
        ed.mirror(&[c.0], c.1, true, "Mirror X");
        let undo = ed.undo_label().unwrap_or("").to_string();
        let saved = p.save(&d);
        let back = tr_io_refeda::schdoc::read_schdoc(&p.resolve(&d))
            .ok()
            .and_then(|s| s.get(c.0).map(|o| o.mirrored));
        let ok = saved.is_ok() && back == Some(!c.2) && !p.is_dirty(&d);
        return format!("{{\"ok\":{ok},\"doc\":{d:?},\"undo_label\":{undo:?}}}");
    }
    "{\"ok\":false,\"error\":\"no component\"}".into()
}

/// R3 step of `--smoke-edit`: route from the first SMD pad with a net 3 mm right / 1 mm up with tr-route (walkaround,
/// rules of the board), apply as one BoardEditor step "Interactive Routing", File › Save, re-read.
fn route_step(app: &mut TracetiumApp, doc: &str) -> String {
    let Some(p) = app.project.as_mut() else {
        return "{\"ok\":false}".into();
    };
    let Some(ed) = p.board_editor(doc) else {
        return "{\"ok\":false}".into();
    };
    let Some((at, net)) = ed
        .board
        .pads()
        .iter()
        .find(|p| p.net.is_some() && p.is_smd())
        .map(|p| (p.position, p.net))
    else {
        return "{\"ok\":false,\"error\":\"no smd pad with a net\"}".into();
    };
    let nt = ed.board.tracks().len();
    let world = tr_route::model::import(&ed.board);
    let edit = {
        let rules = tr_route::model::BoardRules::with_overrides(&ed.board, &world);
        let s = tr_route::router::RouteSettings::from_rules(
            &ed.board,
            net,
            0,
            tr_route::router::RouteMode::Walkaround,
        );
        let hole = s.via_hole;
        let mut r = tr_route::router::Router::new(&world, &rules, s);
        if r.start(at, 0, tr_route::item::net_of(net)).is_err() {
            return "{\"ok\":false,\"error\":\"start blocked\"}".into();
        }
        let g = |v: i64| tr_model::units::from_refeda(tr_model::units::to_refeda(v));
        let _ = r.update(tr_model::Point::new(
            at.x + g(tr_model::mm(3.0)),
            at.y + g(tr_model::mm(1.0)),
        ));
        match r.commit() {
            Ok(tx) => {
                let mut e = tr_route::model::to_model_edit(&tx, &world, hole);
                tr_ui::snap_route_edit(&mut e);
                e
            }
            Err(_) => return "{\"ok\":false,\"error\":\"commit\"}".into(),
        }
    };
    let added = edit.added.len();
    ed.edit_with("Interactive Routing", |b| {
        tr_route::model::apply(&edit, b);
    });
    let saved = p.save(doc);
    let back = tr_io_refeda::pcbdoc::read_pcbdoc(&p.resolve(doc))
        .map(|(b, _)| b.tracks().len())
        .unwrap_or(0);
    let ok = added > 0 && saved.is_ok() && back >= nt + added.min(1);
    format!(
        "{{\"ok\":{ok},\"added\":{added},\"tracks_after\":{back},\"saved\":{:?}}}",
        saved.unwrap_or_else(|e| e)
    )
}

/// R3 step of `--smoke-edit`: Tools › Polygon Pours › Repour All (TracetiumApp::repour_all – the menu item calls it),
/// File › Save (PcbDoc writer v2 replaces the fill records), re-read: the file holds the re-poured fill.
fn repour_step(app: &mut TracetiumApp, doc: &str) -> String {
    let fill_of = |b: &tr_model::Board| -> Vec<tr_model::Shape> {
        b.polygons()
            .iter()
            .flat_map(|p| p.fill.clone().unwrap_or_default())
            .collect()
    };
    let before = app
        .project
        .as_mut()
        .and_then(|p| p.board_editor(doc))
        .map(|ed| fill_of(&ed.board))
        .unwrap_or_default();
    app.repour_all(doc);
    let line = app.messages.first().cloned().unwrap_or_default();
    let Some(p) = app.project.as_mut() else {
        return "{\"ok\":false}".into();
    };
    let after = p
        .board_editor(doc)
        .map(|ed| fill_of(&ed.board))
        .unwrap_or_default();
    let saved = p.save(doc);
    let back = tr_io_refeda::pcbdoc::read_pcbdoc(&p.resolve(doc))
        .map(|(b, _)| fill_of(&b))
        .unwrap_or_default();
    let ok = !after.is_empty() && after != before && back == after && saved.is_ok();
    format!(
        "{{\"ok\":{ok},\"regions_before\":{},\"regions_after\":{},\"regions_in_file\":{},\"message\":{line:?},\"saved\":{:?}}}",
        before.len(),
        after.len(),
        back.len(),
        saved.unwrap_or_else(|e| e)
    )
}

/// R5 step of `--smoke-edit`: Sample.SchLib › Edit Component (the button opens this document key), drag pin A 200 mil
/// up like the mouse (drag_begin / drag_to / drag_end), File › Save (SchLib writer v0), re-read the library.
fn lib_edit_step(app: &mut TracetiumApp) -> String {
    use tr_model::sch::SchKind;
    use tr_model::units::{mil, Point};
    let key = "Sample.SchLib|RES";
    app.open_document(key);
    let Some(p) = app.project.as_mut() else {
        return "{\"ok\":false}".into();
    };
    let Some(ed) = p.editor(key) else {
        return "{\"ok\":false,\"error\":\"component tab not opened\"}".into();
    };
    let Some((id, before)) = ed
        .sheet
        .objects
        .iter()
        .find(|o| o.kind == SchKind::Pin && o.props.get("Name") == Some("A"))
        .map(|o| (o.id, o.location))
    else {
        return "{\"ok\":false,\"error\":\"no pin A\"}".into();
    };
    ed.drag_begin(&[id], "Move");
    ed.drag_to(Point::new(0, mil(200.0)));
    ed.drag_end();
    // Place › Pin (the tool's click adds this object)
    ed.add(
        tr_io_refeda::schdoc::new::pin(Point::new(0, mil(-300.0)), "3", "3", mil(300.0), 0),
        "Place Pin",
    );
    let saved = p.save(key);
    let lib = p.resolve("Sample.SchLib");
    let pins_in_file = tr_io_refeda::schlib::read_schlib(&lib)
        .ok()
        .and_then(|l| {
            l.first()
                .map(|c| c.objects.iter().filter(|o| o.kind == SchKind::Pin).count())
        })
        .unwrap_or(0);
    let back = tr_io_refeda::schlib::read_schlib(&lib).ok().and_then(|l| {
        l.first().and_then(|c| {
            c.objects
                .iter()
                .find(|o| o.kind == SchKind::Pin && o.props.get("Name") == Some("A"))
                .map(|o| o.location)
        })
    });
    let ok = saved.is_ok() && back == Some(before + Point::new(0, mil(200.0))) && pins_in_file == 3;
    format!(
        "{{\"ok\":{ok},\"pins_in_file\":{pins_in_file},\"moved_mil\":{},\"saved\":{:?}}}",
        back.map(|b| tr_model::units::to_mil(b.y - before.y))
            .unwrap_or(-1.0),
        saved.unwrap_or_else(|e| e)
    )
}

/// R5 step of `--smoke-edit`: SCH Library › Add (Component_1 written into Sample.SchLib), then Delete + Confirm Delete.
fn lib_add_delete_step(app: &mut TracetiumApp) -> String {
    let Some(p) = app.project.as_mut() else {
        return "{\"ok\":false}".into();
    };
    let count = |p: &tr_ui::project::OpenProject| {
        tr_io_refeda::schlib::read_schlib(&p.resolve("Sample.SchLib"))
            .map(|l| l.len())
            .unwrap_or(0)
    };
    let n0 = count(p);
    let added = p.add_lib_component("Sample.SchLib", "");
    let n1 = count(p);
    let removed = p.remove_lib_component("Sample.SchLib", "Component_1");
    let n2 = count(p);
    let ok = added.is_ok() && removed.is_ok() && n1 == n0 + 1 && n2 == n0;
    format!("{{\"ok\":{ok},\"components\":[{n0},{n1},{n2}]}}")
}

/// R5 step of `--smoke-edit`: Sample.PcbLib › Edit Footprint (the button opens this key), the pad at +30 mil moved 1 mm
/// right (BoardEditor drag calls), File › Save, re-read the PcbLib.
fn footprint_edit_step(app: &mut TracetiumApp) -> String {
    let key = "Sample.PcbLib|R0603";
    app.open_document(key);
    let Some(p) = app.project.as_mut() else {
        return "{\"ok\":false}".into();
    };
    let d = tr_model::units::from_refeda(tr_model::units::to_refeda(tr_model::units::mm(1.0)));
    let Some(ed) = p.board_editor(key) else {
        return "{\"ok\":false,\"error\":\"footprint tab not opened\"}".into();
    };
    let Some(pad) = ed
        .board
        .pads()
        .iter()
        .max_by_key(|p| p.position.x)
        .map(|p| (p.id, p.position.x))
    else {
        return "{\"ok\":false,\"error\":\"no pad\"}".into();
    };
    ed.drag_begin(&[pad.0.into()], "Move");
    ed.drag_to(tr_model::Point::new(d, 0));
    ed.drag_end();
    // Place › Pad (the tool's click: a copy of the newest pad, designator 3)
    if let Some(t) = ed
        .board
        .pads()
        .iter()
        .max_by_key(|q| tr_model::ObjectId::from(q.id).0)
        .cloned()
    {
        ed.edit_with("Place Pad", |b| {
            // on the file grid like the editor's cursor snap
            let y =
                tr_model::units::from_refeda(tr_model::units::to_refeda(tr_model::units::mm(0.5)));
            b.add_pad_like(&t, tr_model::Point::new(0, y), "3");
        });
    }
    // Properties › Designator of the moved pad (the panel's edit)
    ed.edit_with("Change Pad Designator", |b| {
        if let Some(q) = b.pad_mut(pad.0) {
            q.name = "A1".into();
        }
    });
    let saved = p.save(key);
    let renamed = tr_io_refeda::pcblib::read_pcblib(&p.resolve("Sample.PcbLib"))
        .ok()
        .is_some_and(|l| {
            l.first()
                .is_some_and(|f| f.board.pads().iter().any(|q| q.name == "A1"))
        });
    let pads_in_file = tr_io_refeda::pcblib::read_pcblib(&p.resolve("Sample.PcbLib"))
        .ok()
        .and_then(|l| l.first().map(|f| f.board.pads().len()))
        .unwrap_or(0);
    let back = tr_io_refeda::pcblib::read_pcblib(&p.resolve("Sample.PcbLib"))
        .ok()
        .and_then(|l| {
            l.first()
                .and_then(|f| f.board.pads().iter().map(|q| q.position.x).max())
        });
    let ok = saved.is_ok() && back == Some(pad.1 + d) && pads_in_file == 3 && renamed;
    format!(
        "{{\"ok\":{ok},\"renamed\":{renamed},\"pads_in_file\":{pads_in_file},\"moved_mm\":{},\"saved\":{:?}}}",
        back.map(|b| tr_model::units::to_mm(b - pad.1))
            .unwrap_or(-1.0),
        saved.unwrap_or_else(|e| e)
    )
}

/// R5 step of `--smoke-edit`: PCB Library › Add (PCBComponent_1 written into Sample.PcbLib), then Delete.
fn footprint_add_delete_step(app: &mut TracetiumApp) -> String {
    let Some(p) = app.project.as_mut() else {
        return "{\"ok\":false}".into();
    };
    let count = |p: &tr_ui::project::OpenProject| {
        tr_io_refeda::pcblib::read_pcblib(&p.resolve("Sample.PcbLib"))
            .map(|l| l.len())
            .unwrap_or(0)
    };
    let n0 = count(p);
    let added = p.add_footprint("Sample.PcbLib", "");
    let n1 = count(p);
    let removed = p.remove_footprint("Sample.PcbLib", "PCBComponent_1");
    let n2 = count(p);
    let ok = added.is_ok() && removed.is_ok() && n1 == n0 + 1 && n2 == n0;
    format!("{{\"ok\":{ok},\"footprints\":[{n0},{n1},{n2}]}}")
}
