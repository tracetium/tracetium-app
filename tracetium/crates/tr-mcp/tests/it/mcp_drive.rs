//! The application drawn frame by frame (egui_kittest) with the tool pump inside the frame, as `tracetium --mcp` runs
//! it: tool calls and the user's own input interleave on one model, the user's Ctrl+Z takes back the assistant's
//! step, a tool waits while the user holds a placement tool, the tools place the very objects a click places, and
//! the picture is cut from the canvas rectangle of the real layout.

use egui_kittest::Harness;
use serde_json::{json, Value};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use tr_mcp::pump::{Input, Pump};
use tr_model::sch::{SchKind, SchObject};
use tr_model::units::Point;
use tr_ui::{Tool, TracetiumApp};

#[derive(Clone, Default)]
struct Out(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Out {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Out {
    fn lines(&self) -> Vec<Value> {
        String::from_utf8(self.0.lock().unwrap().clone())
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }
}

/// The window: the application, the pump, and the frame the "graphics card" hands back when asked.
struct Win {
    app: TracetiumApp,
    pump: Pump,
    frame: Option<egui::ColorImage>,
    asked: u32,
}

struct Rig {
    h: Harness<'static, Win>,
    tx: Sender<Input>,
    out: Out,
    id: u64,
}

const TOP: &str = "Top.SchDoc";

fn rig(name: &str) -> Rig {
    let dir = std::env::temp_dir().join(format!("tr-mcp-drive-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let out = Out::default();
    let win = Win {
        app: TracetiumApp::new(),
        pump: Pump::new(rx, Box::new(out.clone())),
        frame: None,
        asked: 0,
    };
    let h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(
            |ui, w: &mut Win| {
                // what main.rs does through Pump::frame_in_ui, with the frame supplied by the test
                let shot = w.frame.take();
                w.pump
                    .frame_with(&mut w.app, shot.as_ref(), ui.ctx().pixels_per_point());
                if w.pump.take_screenshot_request() {
                    w.asked += 1;
                }
                let now = ui.input(|i| i.time);
                w.pump.show_status_line(&mut w.app, now);
                w.app.ui(ui);
            },
            win,
        );
    let mut r = Rig { h, tx, out, id: 0 };
    r.h.run();
    let p = r.ok("open_project", json!({"path": prj.display().to_string()}));
    assert_eq!(p["project"]["name"], "Demo");
    r
}

impl Rig {
    fn send(&mut self, name: &str, args: Value) -> u64 {
        self.id += 1;
        let line = json!({"jsonrpc": "2.0", "id": self.id, "method": "tools/call",
            "params": {"name": name, "arguments": args}});
        self.tx.send(Input::Line(format!("{line}\n"))).unwrap();
        self.id
    }
    /// A tool call answered within a few frames of the running window.
    fn call(&mut self, name: &str, args: Value) -> Value {
        let id = self.send(name, args);
        for _ in 0..20 {
            self.h.step();
            if let Some(v) = self.out.lines().into_iter().find(|v| v["id"] == id) {
                assert!(v.get("error").is_none(), "{name}: {v}");
                // Q-359: the last text block is the structured content as JSON
                let r = v["result"].clone();
                let last = r["content"].as_array().and_then(|c| c.last()).unwrap();
                let json: Value = serde_json::from_str(last["text"].as_str().unwrap()).unwrap();
                assert_eq!(json, r["structuredContent"], "{name}");
                return r;
            }
        }
        panic!("{name}: no answer within 20 frames");
    }
    fn ok(&mut self, name: &str, args: Value) -> Value {
        let r = self.call(name, args);
        assert_eq!(r["isError"], false, "{name}: {r}");
        r["structuredContent"].clone()
    }
    fn app(&self) -> &TracetiumApp {
        &self.h.state().app
    }
    fn count(&mut self, kind: &str) -> u64 {
        self.ok(
            "get_sheet",
            json!({"document": TOP, "kinds": [kind], "limit": 1}),
        )["total"]
            .as_u64()
            .unwrap()
    }
    fn view(&self) -> tr_render::View {
        self.app().project.as_ref().unwrap().views[TOP]
    }
    fn click(&mut self, pos: egui::Pos2) {
        self.h.hover_at(pos);
        self.h.run();
        self.h.run_steps(150);
        for pressed in [true, false] {
            self.h.event(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
        }
        self.h.run();
    }
    fn last_of(&self, kind: SchKind) -> SchObject {
        let p = self.app().project.as_ref().unwrap();
        let sheet = &p.sheets[TOP].as_ref().unwrap().sheet;
        sheet
            .of_kind(kind)
            .last()
            .expect("an object of the kind")
            .clone()
    }
}

fn pt(x: f64, y: f64) -> Value {
    json!({"x": x, "y": y})
}

/// The object without what differs between two placements of the same thing (id, unique id).
fn same(o: &SchObject) -> SchObject {
    let mut o = o.clone();
    o.id = tr_model::sch::SchId(0);
    o.props.remove("UniqueID");
    o
}

#[test]
fn the_assistant_and_the_user_work_on_one_window() {
    let mut r = rig("shared");
    let wires = r.count("Wire");
    // the assistant places a wire: the sheet's tab comes to the front and the wire is drawn
    let w = r.ok(
        "place_wire",
        json!({"document": TOP, "points": [pt(6000.0, 2000.0), pt(7000.0, 2000.0)]}),
    );
    assert_eq!(w["undo"], "Place Wire");
    r.h.run();
    assert_eq!(r.app().active_sheet.as_deref(), Some(TOP));
    assert!(r.app().last_paint.contains_key(TOP), "the sheet is painted");
    assert_eq!(r.count("Wire"), wires + 1);

    // the user presses Ctrl+Z in the window: the assistant's step is taken back like any other
    r.h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    r.h.run();
    assert_eq!(r.count("Wire"), wires);
    let st = r.ok("get_status", json!({}));
    let top = st["documents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["document"] == TOP)
        .unwrap()
        .clone();
    assert_eq!(top["next_redo"], "Place Wire");
    // and the assistant's redo brings it back
    assert_eq!(
        r.ok("redo", json!({"document": TOP}))["redone"],
        "Place Wire"
    );
    assert_eq!(r.count("Wire"), wires + 1);

    // the user picks Place › Net Label: tools that change documents wait, reading goes on
    r.h.state_mut().app.tool = Some(Tool::NetLabel);
    r.h.run();
    let busy = r.call(
        "place_wire",
        json!({"document": TOP, "points": [pt(100.0, 100.0), pt(200.0, 100.0)]}),
    );
    assert_eq!(busy["structuredContent"]["code"], "busy");
    assert!(busy["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("Net Label"));
    assert_eq!(r.count("Wire"), wires + 1);
    // the user's click places a label (the pointer path of the canvas handler) …
    let labels = r.count("NetLabel");
    let at = r.view().to_screen(Point::mil(6500.0, 3000.0));
    r.click(at);
    assert_eq!(r.count("NetLabel"), labels + 1);
    let by_click = r.last_of(SchKind::NetLabel);
    r.h.key_press(egui::Key::Escape);
    r.h.run();
    assert!(r.app().tool.is_none());
    // … and the tool places the very same object at the same place with the same name
    let (x, y) = (
        tr_model::units::to_mil(by_click.location.x),
        tr_model::units::to_mil(by_click.location.y),
    );
    let t = r.ok(
        "place_net_label",
        json!({"document": TOP, "at": pt(x, y), "name": by_click.text}),
    );
    assert_eq!(t["undo"], "Place Net Label");
    let by_tool = r.last_of(SchKind::NetLabel);
    assert_ne!(by_tool.id, by_click.id);
    assert_eq!(same(&by_tool), same(&by_click));

    // the same for a power port (the tool's defaults = the placement defaults of the window: VCC, Bar)
    r.h.state_mut().app.tool = Some(Tool::PowerPort(1));
    r.h.run();
    let at = r.view().to_screen(Point::mil(7000.0, 3500.0));
    r.click(at);
    let by_click = r.last_of(SchKind::PowerPort);
    r.h.key_press(egui::Key::Escape);
    r.h.run();
    let (x, y) = (
        tr_model::units::to_mil(by_click.location.x),
        tr_model::units::to_mil(by_click.location.y),
    );
    r.ok(
        "place_power_port",
        json!({"document": TOP, "at": pt(x, y), "name": by_click.text, "orientation": 90}),
    );
    let by_tool = r.last_of(SchKind::PowerPort);
    assert_ne!(by_tool.id, by_click.id);
    assert_eq!(same(&by_tool), same(&by_click));

    // every answer on the pipe is one JSON object per line, ids in request order
    let ids: Vec<u64> = r
        .out
        .lines()
        .iter()
        .map(|v| v["id"].as_u64().unwrap())
        .collect();
    assert_eq!(ids, (1..=r.id).collect::<Vec<_>>());
}

#[test]
fn the_user_sees_every_call_in_the_status_bar_and_what_select_points_at() {
    use egui_kittest::kittest::Queryable;
    let mut r = rig("statusline");
    assert!(
        r.h.query_by_label_contains("Assistant: open_project")
            .is_some(),
        "the status bar names the call that just ran"
    );
    let label = r.ok(
        "place_net_label",
        json!({"document": TOP, "at": pt(300.0, 300.0), "name": "SHOWN"}),
    );
    r.h.run();
    let before = r.view();
    let sel = r.ok("select", json!({"document": TOP, "ids": [label["id"]]}));
    assert_eq!(sel["selected"], json!([label["id"]]));
    r.h.run();
    assert!(r
        .h
        .query_by_label_contains("Assistant: select – Top.SchDoc: 1 object(s) selected")
        .is_some());
    // like a Messages jump: the object is selected in the window and the view zoomed onto it
    let p = r.app().project.as_ref().unwrap();
    assert_eq!(p.selection[TOP].len(), 1);
    assert_eq!(
        u64::from(p.selection[TOP][0].0),
        label["id"].as_u64().unwrap()
    );
    assert!(
        r.view().scale > before.scale,
        "the view zoomed in: {} → {}",
        before.scale,
        r.view().scale
    );
    // five seconds later the line is gone (0.005 s per frame)
    for _ in 0..1100 {
        r.h.step();
    }
    assert!(r.h.query_by_label_contains("Assistant:").is_none());
    assert_eq!(r.app().assistant_line, None);
}

#[test]
fn the_picture_is_the_canvas_of_the_real_layout() {
    let mut r = rig("picture");
    r.ok("open_document", json!({"document": TOP}));
    r.h.run();
    // ask for the region around the sheet's wire end at (5000, 4500) mil
    let id = r.send(
        "get_image",
        json!({"document": TOP, "width_px": 400, "region": {"x1": 4000, "y1": 4000, "x2": 6000, "y2": 5000}}),
    );
    for _ in 0..4 {
        r.h.step();
    }
    assert_eq!(
        r.h.state().asked,
        1,
        "the window is asked for one screenshot"
    );
    assert!(
        r.out.lines().iter().all(|v| v["id"] != id),
        "no answer before the frame"
    );
    // the frame: grey, with a magenta block of 9 x 9 px where the window draws the point (5000, 4500) mil
    let view = r.view();
    let ppp = r.h.ctx.pixels_per_point();
    let (w, h) = ((1280.0 * ppp) as usize, (800.0 * ppp) as usize);
    let mut frame = egui::ColorImage::filled([w, h], egui::Color32::from_rgb(40, 40, 40));
    let mark = view.to_screen(Point::mil(5000.0, 4500.0));
    let (mx, my) = ((mark.x * ppp) as usize, (mark.y * ppp) as usize);
    for y in my - 4..=my + 4 {
        for x in mx - 4..=mx + 4 {
            frame.pixels[y * w + x] = egui::Color32::from_rgb(255, 0, 255);
        }
    }
    r.h.state_mut().frame = Some(frame);
    r.h.step();
    let v = r
        .out
        .lines()
        .into_iter()
        .find(|v| v["id"] == id)
        .expect("answered with the frame");
    let res = &v["result"];
    assert_eq!(res["isError"], false, "{res}");
    let d = &res["structuredContent"];
    // the picture is exactly the canvas rectangle of the layout (never the whole window), scaled down to 400 px
    let canvas = view.screen;
    assert!(canvas.width() < 1280.0 && canvas.height() < 800.0);
    assert!(
        (canvas.width() * ppp).round() > 400.0,
        "the frame is cut, not drawn again"
    );
    let s = 400.0 / f64::from((canvas.width() * ppp).round());
    assert_eq!(d["width_px"], 400);
    let want_h = f64::from((canvas.height() * ppp).round()) * s;
    assert!(
        (d["height_px"].as_f64().unwrap() - want_h).abs() <= 1.0,
        "{d} vs {want_h}"
    );
    // the scale data lead from the sheet point to the marked pixel
    let png = {
        let b64 = res["content"][0]["data"].as_str().unwrap();
        assert!(b64.starts_with("iVBORw0KGgo"));
        b64.len()
    };
    assert!(png > 100);
    let k = d["px_per_unit"].as_f64().unwrap();
    let px = (5000.0 - d["shown"]["x1"].as_f64().unwrap()) * k;
    let py = d["height_px"].as_f64().unwrap() - (4500.0 - d["shown"]["y1"].as_f64().unwrap()) * k;
    let want_x = f64::from(mark.x - canvas.min.x) * f64::from(ppp) * s;
    let want_y = f64::from(mark.y - canvas.min.y) * f64::from(ppp) * s;
    assert!(
        (px - want_x).abs() <= 1.5 && (py - want_y).abs() <= 1.5,
        "({px}, {py}) vs ({want_x}, {want_y})"
    );
    // the region asked for is inside what is shown
    assert!(
        d["shown"]["x1"].as_f64().unwrap() <= 4000.0
            && d["shown"]["x2"].as_f64().unwrap() >= 6000.0
    );
    assert!(
        d["shown"]["y1"].as_f64().unwrap() <= 4000.0
            && d["shown"]["y2"].as_f64().unwrap() >= 5000.0
    );
}

/// Standard base64 with padding (the picture of a tool result).
fn unbase64(s: &str) -> Vec<u8> {
    let val = |c: u8| match c {
        b'A'..=b'Z' => u32::from(c - b'A'),
        b'a'..=b'z' => u32::from(c - b'a') + 26,
        b'0'..=b'9' => u32::from(c - b'0') + 52,
        b'+' => 62,
        b'/' => 63,
        _ => panic!("not base64: {c}"),
    };
    let mut out = Vec::new();
    for q in s.as_bytes().chunks(4) {
        let n = q.iter().take_while(|&&c| c != b'=').count();
        let v = q[..n]
            .iter()
            .enumerate()
            .fold(0u32, |a, (i, &c)| a | val(c) << (18 - 6 * i));
        out.extend_from_slice(&v.to_be_bytes()[1..n]);
    }
    out
}

/// Q-378: the owner asked for width_px 2000 of a whole A4 sheet and got 774 px (the window's canvas). A sheet the window
/// shows narrower than asked is drawn again off-screen: the PNG is exactly width_px wide, shows the same area as the
/// window and the sheet is drawn in it (the frame the host hands in is plain grey, so nothing comes from it).
#[test]
fn a_sheet_picture_wider_than_the_window_is_drawn_at_the_asked_width() {
    let mut r = rig("wide");
    r.ok("open_document", json!({"document": TOP}));
    r.h.run();
    let id = r.send("get_image", json!({"document": TOP, "width_px": 2000}));
    for _ in 0..4 {
        r.h.step();
    }
    let view = r.view();
    let ppp = r.h.ctx.pixels_per_point();
    assert!(
        (view.screen.width() * ppp).round() < 2000.0,
        "the window shows the canvas narrower than asked"
    );
    let (w, h) = ((1280.0 * ppp) as usize, (800.0 * ppp) as usize);
    let grey = egui::Color32::from_rgb(40, 40, 40);
    r.h.state_mut().frame = Some(egui::ColorImage::filled([w, h], grey));
    r.h.step();
    let v = r
        .out
        .lines()
        .into_iter()
        .find(|v| v["id"] == id)
        .expect("answered with the frame");
    let res = &v["result"];
    assert_eq!(res["isError"], false, "{res}");
    let d = &res["structuredContent"];
    assert_eq!(d["width_px"], 2000);
    let want_h = f64::from(view.screen.height()) * 2000.0 / f64::from(view.screen.width());
    assert!(
        (d["height_px"].as_f64().unwrap() - want_h).abs() <= 1.0,
        "{d}"
    );
    // the PNG itself has the asked size
    let png = unbase64(res["content"][0]["data"].as_str().unwrap());
    let img = image::load_from_memory_with_format(&png, image::ImageFormat::Png)
        .unwrap()
        .to_rgba8();
    assert_eq!(
        (u64::from(img.width()), u64::from(img.height())),
        (2000, d["height_px"].as_u64().unwrap())
    );
    // the same area as the window's view, at 2000 px
    let (a, b) = (
        view.to_world(view.screen.left_bottom()),
        view.to_world(view.screen.right_top()),
    );
    let mil = tr_model::units::to_mil;
    let x1 = d["shown"]["x1"].as_f64().unwrap();
    let x2 = d["shown"]["x2"].as_f64().unwrap();
    assert!(
        (x1 - mil(a.x)).abs() < 1.0 && (x2 - mil(b.x)).abs() < 1.0,
        "{d}"
    );
    assert!(
        (d["px_per_unit"].as_f64().unwrap() * (x2 - x1) - 2000.0).abs() < 1.0,
        "{d}"
    );
    // drawn, not the grey frame: the window's canvas colour and the sheet's paper and objects
    let mut colours = std::collections::HashSet::new();
    for p in img.pixels().step_by(97) {
        colours.insert(p.0);
    }
    assert!(
        colours.len() > 3,
        "the sheet is drawn: {} colours",
        colours.len()
    );
}

/// Q-363: the frame a picture is cut from has nothing floating over the canvas – no Active Bar, no beta notice, no
/// toast (the owner's picture of 2026-12-16 had all three); they are back as soon as the picture is answered.
#[test]
fn the_picture_frame_has_no_bar_notice_or_toast_over_the_canvas() {
    use egui_kittest::kittest::Queryable;
    let mut r = rig("clean");
    r.ok("open_document", json!({"document": TOP}));
    r.h.state_mut().app.toast = Some(tr_ui::toast::Toast::new(
        "DRC finished · 1 error",
        tr_ui::toast::ToastKind::Error,
    ));
    r.h.run();
    let bar = egui::LayerId::new(egui::Order::Foreground, egui::Id::new("tr_activebar"));
    let overlays = |r: &Rig| {
        (
            r.h.ctx.memory(|m| m.areas().visible_last_frame(&bar)),
            r.h.query_by_label("Dismiss").is_some(),
            r.h.query_by_label_contains("DRC finished").is_some(),
        )
    };
    assert_eq!(
        overlays(&r),
        (true, true, true),
        "bar, beta notice and toast are on the canvas before"
    );
    let id = r.send("get_image", json!({"document": TOP}));
    for _ in 0..4 {
        r.h.step();
    }
    assert_eq!(
        r.h.state().asked,
        1,
        "the window is asked for one screenshot"
    );
    assert!(r.app().capture_canvas);
    assert_eq!(
        overlays(&r),
        (false, false, false),
        "the frame of the screenshot shows only the canvas"
    );
    let ppp = r.h.ctx.pixels_per_point();
    let (w, h) = ((1280.0 * ppp) as usize, (800.0 * ppp) as usize);
    r.h.state_mut().frame = Some(egui::ColorImage::filled(
        [w, h],
        egui::Color32::from_rgb(40, 40, 40),
    ));
    r.h.step();
    let v = r
        .out
        .lines()
        .into_iter()
        .find(|v| v["id"] == id)
        .expect("answered with the frame");
    assert_eq!(v["result"]["isError"], false, "{v}");
    r.h.step();
    assert!(!r.app().capture_canvas);
    assert_eq!(
        overlays(&r),
        (true, true, true),
        "bar, notice and toast are back after the picture"
    );
}

/// Phase 7: `update_pcb` in the running window. The tool leaves no Engineering Change Order window behind, the board
/// comes to the front with the placed parts selected, the user's Ctrl+Z takes the whole transfer back; and while
/// the user has the window open himself, the tool waits for him.
#[test]
fn the_transfer_to_the_board_runs_in_the_window_and_waits_for_the_user_s_own_change_order() {
    use egui_kittest::kittest::Queryable;
    const CHILD: &str = "Child.SchDoc";
    const PCB: &str = "Demo.PcbDoc";
    let mut r = rig("eco");
    r.ok(
        "place_part",
        json!({"document": CHILD, "name": "RES", "at": pt(3000.0, 4000.0)}),
    );
    assert_eq!(r.ok("annotate", json!({"mode": "quiet"}))["changed"], 1);
    let comps = |r: &Rig| match r.app().project.as_ref().unwrap().boards.get(PCB) {
        Some(Ok(lb)) => lb.board().components().len(),
        _ => panic!("{PCB} is not loaded"),
    };
    let dry = r.ok("update_pcb", json!({"dry_run": true}));
    r.h.run();
    let n = comps(&r);
    assert!(dry["differences"].as_u64().unwrap() >= 1, "{dry}");
    assert!(
        r.h.query_by_label_contains("Engineering Change Order")
            .is_none(),
        "a dry run shows no window"
    );
    // the user opens the window himself: the tool does not act behind it
    assert!(r.h.state_mut().app.open_eco(PCB).is_some());
    r.h.run();
    assert!(r
        .h
        .query_by_label_contains("Engineering Change Order")
        .is_some());
    let busy = r.call("update_pcb", json!({}));
    assert_eq!(busy["isError"], true, "{busy}");
    assert_eq!(busy["structuredContent"]["code"], "busy");
    assert_eq!(comps(&r), n);
    // he closes it (Close button); now the tool runs
    r.h.get_by_label("Close").click();
    r.h.run();
    assert!(r.app().eco.is_none());
    let done = r.ok("update_pcb", json!({}));
    r.h.run();
    assert_eq!(done["undo"], "Update PCB Document");
    assert_eq!(done["placed"].as_array().unwrap().len(), 1);
    assert_eq!(comps(&r), n + 1);
    assert!(r
        .h
        .query_by_label_contains("Engineering Change Order")
        .is_none());
    assert!(r
        .h
        .query_by_label_contains("Assistant: update_pcb – Update PCB Document Demo.PcbDoc:")
        .is_some());
    assert_eq!(r.app().active_doc.as_deref(), Some(PCB));
    assert_eq!(
        r.app().project.as_ref().unwrap().board_selection[PCB].len(),
        1,
        "the placed part is the selection, as after the window's Execute"
    );
    // the user's own Ctrl+Z on the board takes the whole transfer back
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    r.h.run();
    assert_eq!(comps(&r), n);
}

/// Phase 21: the Properties form of a pour and `set_polygon_pour` are one implementation – the user's click on
/// Obey Rules in the running window and the tool call on a second application leave the same pour and the same
/// undo label.
#[test]
fn the_pour_form_s_obey_rules_click_and_the_tool_leave_the_same_pour() {
    use egui_kittest::kittest::Queryable;
    const PCB: &str = "Demo.PcbDoc";
    let place = json!({"document": PCB, "layer": "Top Layer", "net": "GND",
        "points": [pt(2.0, 2.0), pt(38.0, 2.0), pt(38.0, 28.0), pt(2.0, 28.0)]});
    let pour_of = |r: &Rig, id: u64| match r.app().project.as_ref().unwrap().boards.get(PCB) {
        Some(Ok(lb)) => (
            lb.board().polygon(tr_model::PolygonId(id)).unwrap().clone(),
            lb.ed.undo_label().map(str::to_string),
        ),
        _ => panic!("{PCB} is not loaded"),
    };
    // the window: the tool places and selects the pour, the user ticks the box in Properties
    let mut w = rig("pourform-window");
    let id = w.ok("place_polygon_pour", place.clone())["id"]
        .as_u64()
        .unwrap();
    let sel = w.ok("select", json!({"document": PCB, "ids": [id]}));
    assert_eq!(sel["selected"], json!([id]), "a pour is selected by its id");
    w.h.run();
    // the form is taller than the panel: bring the box into view first
    let find = |h: &Harness<'static, Win>| {
        h.query_all(egui_kittest::kittest::by().label("Obey Rules"))
            .next()
            .is_some()
    };
    assert!(find(&w.h), "Properties shows the form of the selected pour");
    w.h.get_by_label("Obey Rules").scroll_to_me();
    w.h.run();
    w.h.get_by_label("Obey Rules").click();
    w.h.run();
    w.h.run();
    let (clicked, label) = pour_of(&w, id);
    assert!(clicked.settings.neck_from_rule);
    assert_eq!(label.as_deref(), Some("Change Remove Necks"));
    // the tool on a second application
    let mut t = rig("pourform-tool");
    let id2 = t.ok("place_polygon_pour", place)["id"].as_u64().unwrap();
    let r = t.ok(
        "set_polygon_pour",
        json!({"document": PCB, "ids": [id2], "necks_obey_rules": true}),
    );
    assert_eq!(r["undo"], "Change Remove Necks");
    let (set, label2) = pour_of(&t, id2);
    assert_eq!(set.settings, clicked.settings);
    assert_eq!(set.fill, clicked.fill);
    assert_eq!(set.name, clicked.name);
    assert_eq!(label2, label);
    assert!(set.settings.min_neck > 0, "the rule's Min Width");
    // the user's Ctrl+Z takes the tool's step back
    t.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    t.h.run();
    assert!(!pour_of(&t, id2).0.settings.neck_from_rule);
}

/// Phase 22: `filter` in the running window – the user reads the call in the status bar, sees the masked result,
/// and ends it himself with Shift+C (Clear Filter).
#[test]
fn the_filter_tool_masks_in_the_window_and_the_user_clears_it() {
    use egui_kittest::kittest::Queryable;
    const PCB: &str = "Demo.PcbDoc";
    let mut r = rig("filter");
    let f = r.ok(
        "filter",
        json!({"document": PCB, "expression": "(ObjectKind = 'Pad') And (Net = 'GND')", "filtering": "mask"}),
    );
    r.h.run();
    let n = f["matched"].as_u64().unwrap();
    assert!(n >= 2, "{f}");
    assert!(r
        .h
        .query_by_label_contains(&format!(
            "Assistant: filter – {PCB}: Filter: {n} matching objects"
        ))
        .is_some());
    assert_eq!(r.app().active_doc.as_deref(), Some(PCB));
    let masked = |r: &Rig| {
        r.app()
            .project
            .as_ref()
            .unwrap()
            .result_filter
            .get(PCB)
            .map(|f| f.ids.len() as u64)
    };
    assert_eq!(masked(&r), Some(n));
    assert_eq!(
        r.app().project.as_ref().unwrap().board_selection[PCB].len() as u64,
        n
    );
    // the user's own Shift+C over the board
    let view = r.app().project.as_ref().unwrap().views[PCB];
    let mid = view.to_screen(tr_model::units::Point::new(
        tr_model::units::mm(20.0),
        tr_model::units::mm(15.0),
    ));
    r.h.hover_at(mid);
    r.h.run();
    r.h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::C);
    r.h.run();
    assert_eq!(masked(&r), None, "Clear Filter");
}

/// Phase 29: `measure_distance` in the running window – the measurement is drawn on the board as an overlay (the
/// result window does not open), the next one joins it, `clear` is Shift+C; hidden connection lines are counted
/// by the window's own state.
#[test]
fn a_measurement_is_drawn_in_the_window_until_it_is_cleared() {
    use egui_kittest::kittest::Queryable;
    const PCB: &str = "Demo.PcbDoc";
    let mut w = rig("measure");
    let r = w.ok(
        "measure_distance",
        json!({"document": PCB, "from": pt(6.4, 8.2), "to": pt(33.0, 8.2)}),
    );
    assert_eq!(r["drawn"], true, "{r}");
    assert_eq!(r["overlays"], 1);
    assert_eq!(r["distance"]["mm"], 26.6);
    w.h.run();
    let ctx = w.h.ctx.clone();
    let drawn = tr_ui::measure::overlays(&ctx, PCB);
    assert_eq!(drawn.len(), 1, "the canvas draws this list every frame");
    assert_eq!(drawn[0].lines()[0], "Distance = 26.6mm (1047.244mil)");
    // (the result window shows the measurement kept under this id – `measure::result_window`)
    assert!(
        ctx.memory(|m| m
            .data
            .get_temp::<tr_ui::measure::Measure>(egui::Id::new("measure_result")))
            .is_none(),
        "the result window of the user's own tool does not open for a tool call"
    );
    assert!(
        w.h.query_all(egui_kittest::kittest::by().label("Copy"))
            .next()
            .is_none(),
        "no result window with its Copy button"
    );
    let r = w.ok(
        "measure_distance",
        json!({"document": PCB, "from": pt(6.4, 6.6), "to": pt(9.4, 10.6)}),
    );
    assert_eq!(
        (r["overlays"].clone(), r["distance"]["mm"].clone()),
        (json!(2), json!(5.0))
    );
    // clear and measure in one call: the old overlays go, the new one is drawn
    let r = w.ok(
        "measure_distance",
        json!({"document": PCB, "clear": true, "from": pt(1.0, 1.0), "to": pt(1.0, 3.0)}),
    );
    assert_eq!(
        (r["cleared"].clone(), r["overlays"].clone()),
        (json!(2), json!(1))
    );
    let r = w.ok("measure_distance", json!({"document": PCB, "clear": true}));
    assert_eq!(
        (r["cleared"].clone(), r["overlays"].clone()),
        (json!(1), json!(0))
    );
    w.h.run();
    assert!(tr_ui::measure::overlays(&ctx, PCB).is_empty());
    // the board was never changed by any of it
    match w.app().project.as_ref().unwrap().boards.get(PCB) {
        Some(Ok(lb)) => assert!(lb.ed.undo_label().is_none()),
        _ => panic!("{PCB} is not loaded"),
    }

    // the window counts what the tool hides: its status bar and the tool read the same state
    let r = w.ok(
        "set_net",
        json!({"document": PCB, "net": "GND", "hide_connections": true}),
    );
    assert_eq!(
        (r["to_route"].clone(), r["hidden"].clone()),
        (json!(3), json!(1))
    );
    w.h.run();
    let bc = w.app().connections(PCB).expect("the board was shown");
    assert_eq!((bc.total(), bc.hidden_count()), (3, 1));
    assert_eq!(bc.visible_lines().count(), 2);
    // the user's Ctrl+Z takes the tool's step back
    w.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    w.h.run();
    let bc = w.app().connections(PCB).unwrap();
    assert_eq!((bc.total(), bc.hidden_count()), (3, 0));
}
