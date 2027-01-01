//! Floating canvas overlays (tool bar, editor beta notice) never cover each other, stay inside their canvas and keep
//! their text inside their own box, at common window sizes and display scales. Regression for the beta notice running
//! under the tool bar ("…Back up original design" cut off by the bar, reported 2026-12-13): the earlier tests checked
//! each overlay alone (notice: no canvas shift, clicks pass through; bar: buttons work), never the two together.
use egui_kittest::Harness;
use tr_ui::overlay;
use tr_ui::TracetiumApp;

use crate::ui::synthetic_project;

/// Physical window sizes (common laptop / desktop screens) × display scale (Windows 100–200 %). A pair whose logical
/// size drops under [`MIN_LOGICAL`] is skipped: Windows does not offer that scale for that resolution.
const SIZES: [(f32, f32); 6] = [
    (1024.0, 768.0),
    (1280.0, 800.0),
    (1366.0, 768.0),
    (1920.0, 1080.0),
    (2560.0, 1440.0),
    (3840.0, 2160.0),
];
/// Smallest logical window checked (1920 × 1080 at 200 %).
const MIN_LOGICAL: (f32, f32) = (960.0, 540.0);
const SCALES: [f32; 4] = [1.0, 1.25, 1.5, 2.0];
/// Editors with both overlays: schematic, PCB, symbol editor, footprint editor.
const DOCS: [&str; 4] = [
    "Top.SchDoc",
    "Demo.PcbDoc",
    "Sample.SchLib|RES",
    "Sample.PcbLib|R0603",
];

#[test]
fn beta_notice_and_tool_bar_never_overlap_at_any_window_size_or_scale() {
    let prj = synthetic_project();
    let mut failures = Vec::new();
    for (pw, ph) in SIZES {
        for ppp in SCALES {
            if pw / ppp < MIN_LOGICAL.0 || ph / ppp < MIN_LOGICAL.1 {
                continue;
            }
            let mut app = TracetiumApp::new();
            app.open_project(&prj).unwrap();
            let mut h = Harness::builder()
                .with_size(egui::vec2(pw / ppp, ph / ppp))
                .with_pixels_per_point(ppp)
                .with_step_dt(0.005)
                .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
            for doc in DOCS {
                h.state_mut().open_document(doc);
                for _ in 0..3 {
                    h.run();
                }
                let all = overlay::last(&h.ctx);
                let here: Vec<_> = all.into_iter().filter(|o| o.doc == doc).collect();
                let names: Vec<_> = here.iter().map(|o| o.name).collect();
                let at = format!("{pw}×{ph} @ {}% {doc}", ppp * 100.0);
                if !(names.contains(&"tool bar") && names.contains(&"beta notice")) {
                    failures.push(format!(
                        "{at}: expected tool bar + beta notice, got {names:?}"
                    ));
                    continue;
                }
                for p in overlay::problems(&here, 0.5) {
                    failures.push(format!("{at}: {p}"));
                }
                // the notice stays in the tool bar's band, where scripted and test clicks never go (its Dismiss
                // button would take a canvas click below it)
                for o in here.iter().filter(|o| o.name == "beta notice") {
                    let band = o.canvas.top() + tr_ui::activebar::BAR_BAND;
                    if o.rect.bottom() > band + 0.5 {
                        failures.push(format!(
                            "{at}: beta notice {:?} below the bar band {band}",
                            o.rect
                        ));
                    }
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// QUEUE Q-310 step 3: windows so small that the notice has no room beside the tool bar – it goes below the bar, its
/// text wrapped beside `Dismiss`, still inside the canvas. (A canvas narrower than the bar itself is not looked at.)
#[test]
fn on_a_narrow_canvas_the_notice_wraps_below_the_tool_bar() {
    let prj = synthetic_project();
    for w in [700.0, 750.0] {
        let mut app = TracetiumApp::new();
        app.open_project(&prj).unwrap();
        let mut h = Harness::builder()
            .with_size(egui::vec2(w, 700.0))
            .with_step_dt(0.005)
            .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
        for doc in DOCS {
            h.state_mut().open_document(doc);
            for _ in 0..3 {
                h.run();
            }
            let mut here = overlay::last(&h.ctx);
            here.retain(|o| o.doc == doc);
            assert_eq!(overlay::problems(&here, 0.5), [""; 0], "{w} {doc}");
            let find = |name| here.iter().find(|o| o.name == name).unwrap().rect;
            let (bar, notice) = (find("tool bar"), find("beta notice"));
            // the shorter bars of the library editors leave room for the shortest text beside it at 750
            if w == 750.0 && doc.contains("Lib|") {
                assert!(notice.right() <= bar.left(), "{w} {doc}: {notice:?}");
                continue;
            }
            assert!(notice.top() >= bar.bottom(), "{w} {doc}");
            assert!(notice.height() > 50.0, "{w} {doc}: {notice:?}");
        }
    }
}
