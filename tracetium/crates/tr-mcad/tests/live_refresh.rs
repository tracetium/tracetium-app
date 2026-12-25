//! Integration tests for `tr-mcad`.
//!
//! Covers:
//! 1. Single-board RefEDA (`Demo.PrjPcb` / `Demo.PcbDoc` + `SampleBody.PcbLib` with
//!    `sample_box.step`) and KiCad (`probe.kicad_pro` / `probe.kicad_pcb`) snapshots.
//! 2. Multi-board assembly snapshots (`Demo.PcbDoc` + `Violations.PcbDoc` / `probe.kicad_pcb`)
//!    with distinct 3D rigid `transform_4x4` matrices and `HarnessSegment3d`.
//! 3. `McadModelRef` size and content bound (no inline STEP text, B-rep entities, or meshes)
//!    plus on-demand STEP export to `--models-dir` via `export_models_dir`.
//! 4. KiCad external 3D model resolution (`${KIPRJMOD}/x.step` and custom env vars), watch-set
//!    inclusion, and visible placeholder (`unsupported: 3d-model <path>`) + `McadWarning`
//!    when a model is missing or unresolved.
//! 5. Content-addressed watcher: identical SHA-256 after touch / re-save / checkout returns
//!    `Ok(None)`.
//! 6. Partial-write retry success and 5 × 50 ms retry exhaustion (keeps last good
//!    snapshot + SHA-256, emits one `ParseRetryExhausted` warning, returns `Ok(None)`, and
//!    recovers on the next poll once the write completes).
//! 7. Structural diff (`McadDiff`) across board geometry, component moves, 3D model updates, and
//!    3D harness segments on save / `git pull`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use tr_io_refeda::sample::{write_sample_project, SAMPLE_MODEL_ID, SAMPLE_MODEL_STEP};
use tr_mcad::{
    export_models_dir, transform_from_3d, AssemblyBoardInput, BoardChangeKind, HarnessSegment3d,
    McadDiff, McadModelKind, McadWarningKind, PartChangeKind, ProjectSource, ProjectWatcher,
    WatcherConfig, DEFAULT_PLACEHOLDER_BBOX_MM, IDENTITY_4X4,
};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("tr_mcad_test_{}_{}_{}", tag, std::process::id(), n));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        TempDir(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn kicad_fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../tr-io-kicad/tests/fixtures/rules_probe2")
}

/// Build a KiCad project in `dir` from the existing `rules_probe2/probe.kicad_{pro,pcb}` fixture
/// and inject footprints with `(model ...)` lists (a list `pcb_write.rs` already knows).
fn write_kicad_probe_with_models(dir: &Path, models: &[(&str, &str, [f64; 2])]) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let src_dir = kicad_fixture_dir();
    let pro_bytes = std::fs::read(src_dir.join("probe.kicad_pro")).unwrap();
    let pro_path = dir.join("probe.kicad_pro");
    std::fs::write(&pro_path, pro_bytes).unwrap();

    let pcb_text = std::fs::read_to_string(src_dir.join("probe.kicad_pcb")).unwrap();
    let mut injected = String::new();
    for (refdes, model_path, pos) in models {
        injected.push_str(&format!(
            "  (footprint \"Package_TO_SOT_SMD:SOT-23\" (layer \"F.Cu\")\n    (at {} {} 0)\n    (fp_text reference \"{}\" (at 0 -1.5) (layer \"F.SilkS\"))\n    (fp_text value \"PART\" (at 0 1.5) (layer \"F.Fab\"))\n    (pad \"1\" smd rect (at -0.95 0) (size 0.6 0.7) (layers \"F.Cu\" \"F.Paste\" \"F.Mask\"))\n    (pad \"2\" smd rect (at 0.95 0) (size 0.6 0.7) (layers \"F.Cu\" \"F.Paste\" \"F.Mask\"))\n    (model \"{}\"\n      (offset (xyz 0 0 0))\n      (scale (xyz 1 1 1))\n      (rotate (xyz 0 0 0))\n    )\n  )\n",
            pos[0], pos[1], refdes, model_path
        ));
    }
    let close_idx = pcb_text.rfind(')').expect("closing paren of kicad_pcb");
    let full_pcb = format!(
        "{}{}{}",
        &pcb_text[..close_idx],
        injected,
        &pcb_text[close_idx..]
    );
    std::fs::write(dir.join("probe.kicad_pcb"), full_pcb).unwrap();
    pro_path
}

#[test]
fn single_board_refeda_snapshot_and_bounded_model_refs() {
    let tmp = TempDir::new("refeda_single");
    let prj_path = write_sample_project(tmp.path()).unwrap();

    // Place a C0603M component (from SampleBody.PcbLib, which embeds sample_box.step),
    // an R0603B component (in-board extruded + cylinder bodies), and two library-fallback
    // components without in-board bodies (`R3_LIB_TOP` and bottom-side `R4_LIB_BOT` placed
    // from `R0603` of `Sample.PcbLib`, then upgrading `R0603` in `Sample.PcbLib` with an
    // extruded 3D body via `add_pcblib_footprint_with_bodies`, `tracetium#18-r1-3`) onto Demo.PcbDoc.
    let pcb_path = tmp.path().join("Demo.PcbDoc");
    let lib_fps = tr_io_refeda::pcblib::read_pcblib(&tmp.path().join("SampleBody.PcbLib")).unwrap();
    let c0603m = lib_fps.iter().find(|f| f.name == "C0603M").unwrap();
    let r0603b = lib_fps.iter().find(|f| f.name == "R0603B").unwrap();
    let sample_lib_path = tmp.path().join("Sample.PcbLib");
    let r0603_plain = tr_io_refeda::pcblib::read_pcblib(&sample_lib_path).unwrap();
    let r0603_bodyless = r0603_plain.iter().find(|f| f.name == "R0603").unwrap();

    let orig_bytes = std::fs::read(&pcb_path).unwrap();
    let (board, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&pcb_path).unwrap();
    let mut bb = tr_model::BoardBuilder::from_board(board);
    for (des, fp, x_mil, y_mil, rot_deg, bottom) in [
        ("C1", c0603m, 400.0, 500.0, 0.0, false),
        ("R2", r0603b, 700.0, 500.0, 0.0, false),
        ("R3_LIB_TOP", r0603_bodyless, 800.0, 500.0, 90.0, false),
        ("R4_LIB_BOT", r0603_bodyless, 900.0, 600.0, 90.0, true),
    ] {
        let lib_name = if fp.name == "R0603" {
            "Sample.PcbLib"
        } else {
            "SampleBody.PcbLib"
        };
        let mut pl = fp.placed(lib_name);
        pl.component.designator = des.to_string();
        pl.component.source = Some(tr_model::SourceLink {
            footprint_library: lib_name.to_string(),
            ..Default::default()
        });
        let cid = bb.add_component_copy(&pl.component, &pl.parts);
        if bottom {
            bb.flip_component(cid, 0);
        }
        if rot_deg != 0.0 {
            bb.rotate_component(cid, tr_model::Point::ORIGIN, rot_deg);
        }
        bb.translate(
            cid,
            tr_model::Point::new(tr_model::mil(x_mil), tr_model::mil(y_mil)),
        );
        bb.set_footprint_records(cid, pl.records);
    }
    let updated_board = bb.build();
    tr_io_refeda::pcbwrite::write_pcbdoc(&updated_board, &orig_bytes, &pcb_path).unwrap();

    // Upgrade `R0603` in `Sample.PcbLib` with an extruded 3D body so the bodyless board
    // components (`R1`, `R3_LIB_TOP`, `R4_LIB_BOT`) resolve their extruded body via the
    // `.PcbLib` library fallback path (`tracetium#18-r1-3`).
    let sample_lib_tpl = std::fs::read(&sample_lib_path).unwrap();
    tr_io_refeda::pcblib::remove_pcblib_footprint(&sample_lib_tpl, "R0603", &sample_lib_path)
        .unwrap();
    let sample_lib_empty = std::fs::read(&sample_lib_path).unwrap();
    tr_io_refeda::pcblib::add_pcblib_footprint_with_bodies(
        &sample_lib_empty,
        "R0603",
        "Resistor 0603",
        tr_model::mil(20.0),
        &r0603_bodyless.board,
        &[tr_io_refeda::pcblib::LibBody {
            rect: (
                tr_model::mil(-40.0),
                tr_model::mil(-20.0),
                tr_model::mil(40.0),
                tr_model::mil(20.0),
            ),
            standoff: 0,
            overall: tr_model::mil(18.0),
            colour: 0x202020,
            cylinder: false,
        }],
        &sample_lib_path,
    )
    .unwrap();

    let src = ProjectSource::open(&prj_path).unwrap();
    let (snap, watched, steps) = src.load_with_models().unwrap();

    assert_eq!(snap.boards.len(), 1);
    let b = &snap.boards[0];
    assert_eq!(b.board_id, "Demo");
    assert_eq!(b.transform_4x4, IDENTITY_4X4);
    assert!(b.board_spec.thickness_mm > 1.0);
    assert!(!b.board_spec.outline.segments.is_empty());
    assert!(
        !b.board_spec.holes.is_empty(),
        "through-hole pad + via drilled"
    );
    assert!(watched.contains(&prj_path));
    assert!(watched.contains(&pcb_path));

    let c1 = b
        .parts
        .iter()
        .find(|p| p.designator == "C1")
        .expect("C1 placed");
    assert_eq!(c1.models.len(), 1);
    let m = &c1.models[0];
    assert_eq!(m.model_id, SAMPLE_MODEL_ID);
    assert_eq!(m.kind, McadModelKind::EmbeddedStep);
    // sample_box.step is 1.6 x 0.8 x 0.45 mm (-0.8..0.8, -0.4..0.4, 0..0.45).
    assert!((m.bbox_mm[0] - (-0.8)).abs() < 1e-6 && (m.bbox_mm[3] - 0.8).abs() < 1e-6);
    assert!((m.bbox_mm[1] - (-0.4)).abs() < 1e-6 && (m.bbox_mm[4] - 0.4).abs() < 1e-6);
    assert!((m.bbox_mm[2] - 0.0).abs() < 1e-6 && (m.bbox_mm[5] - 0.45).abs() < 1e-6);

    let r2 = b
        .parts
        .iter()
        .find(|p| p.designator == "R2")
        .expect("R2 placed");
    assert!(
        r2.models
            .iter()
            .any(|m| m.kind == McadModelKind::ExtrudedBody),
        "R2 carries extruded 3D bodies"
    );

    // Library-fallback extruded bodies (`tracetium#18-r1-3`): R3_LIB_TOP and R4_LIB_BOT have no
    // in-board ComponentBody records and take their extruded body from Sample.PcbLib#R0603.
    // Their transform_4x4 must include the component translation (800, 500 mil = 20.32, 12.70 mm
    // and 900, 600 mil = 22.86, 15.24 mm) and bottom-side X mirror (`det(R_2x2) == -1`).
    let r3_top = b
        .parts
        .iter()
        .find(|p| p.designator == "R3_LIB_TOP")
        .expect("R3_LIB_TOP placed");
    assert_eq!(r3_top.models.len(), 1);
    for m in &r3_top.models {
        assert_eq!(m.kind, McadModelKind::ExtrudedBody);
        assert!(m.source_path.ends_with("Sample.PcbLib#R0603"));
        assert!((m.transform_4x4[0][3] - 20.32).abs() < 1e-4);
        assert!((m.transform_4x4[1][3] - 12.70).abs() < 1e-4);
        let det_2d = m.transform_4x4[0][0] * m.transform_4x4[1][1]
            - m.transform_4x4[0][1] * m.transform_4x4[1][0];
        assert!((det_2d - 1.0).abs() < 1e-6, "top-side rotation det +1");
    }

    let r4_bot = b
        .parts
        .iter()
        .find(|p| p.designator == "R4_LIB_BOT")
        .expect("R4_LIB_BOT placed");
    assert_eq!(r4_bot.side, tr_mcad::McadSide::Bottom);
    assert_eq!(r4_bot.models.len(), 1);
    for m in &r4_bot.models {
        assert_eq!(m.kind, McadModelKind::ExtrudedBody);
        assert!(m.source_path.ends_with("Sample.PcbLib#R0603"));
        assert!((m.transform_4x4[0][3] - 22.86).abs() < 1e-4);
        assert!((m.transform_4x4[1][3] - 15.24).abs() < 1e-4);
        let det_2d = m.transform_4x4[0][0] * m.transform_4x4[1][1]
            - m.transform_4x4[0][1] * m.transform_4x4[1][0];
        assert!(
            (det_2d - 1.0).abs() < 1e-6,
            "bottom-side library extruded body mirrors outline in X before extrusion so transform_4x4 stays rigid (det +1, tracetium#18-r2-2)"
        );
        // Bottom-side extruded body geometry sits below z = 0 (-hi..-lo).
        assert!(m.bbox_mm[5] <= 1e-6 && m.bbox_mm[2] < 0.0);
    }

    // Verify snapshot JSON never inlines STEP entities or meshes and is well under 256 KiB.
    let json = serde_json::to_string_pretty(&snap).unwrap();
    assert!(json.len() < 32 * 1024, "snapshot JSON size: {}", json.len());
    assert!(!json.contains("ISO-10303-21"));
    assert!(!json.contains("MANIFOLD_SOLID_BREP"));
    assert!(!json.contains("CARTESIAN_POINT"));

    // Verify on-demand STEP export writes valid STEP AP214 files to models_dir.
    let models_dir = tmp.path().join("exported_models");
    let exported = export_models_dir(&snap, &steps, &models_dir).unwrap().files;
    let board_step_path = exported.get("board:Demo").expect("board STEP exported");
    let board_step_text = std::fs::read_to_string(board_step_path).unwrap();
    assert!(board_step_text.starts_with("ISO-10303-21;"));
    assert!(board_step_text.contains("NEXT_ASSEMBLY_USAGE_OCCURRENCE"));
}

#[test]
fn kicad_external_3d_model_watch_and_missing_placeholder() {
    let tmp = TempDir::new("kicad_models");
    let step_path = tmp.path().join("box.step");
    std::fs::write(&step_path, SAMPLE_MODEL_STEP).unwrap();

    let pro_path = write_kicad_probe_with_models(
        tmp.path(),
        &[
            ("U1", "${KIPRJMOD}/box.step", [108.0, 58.0]),
            ("U2", "${KIPRJMOD}/missing_part.step", [118.0, 58.0]),
            ("U3", "${UNSET_3D_DIR}/other.step", [122.0, 58.0]),
        ],
    );

    let src = ProjectSource::open(&pro_path).unwrap();
    let (snap, watched, _) = src.load_with_models().unwrap();
    assert_eq!(snap.boards.len(), 1);
    let b = &snap.boards[0];

    // Both existing and not-yet-existing `${KIPRJMOD}/*.step` paths join the watch set.
    assert!(watched.iter().any(|p| p.ends_with("box.step")));
    assert!(watched.iter().any(|p| p.ends_with("missing_part.step")));

    // U1 resolves to box.step with exact bbox and ExternalStep kind.
    let u1 = b.parts.iter().find(|p| p.designator == "U1").unwrap();
    assert_eq!(u1.models.len(), 1);
    assert_eq!(u1.models[0].kind, McadModelKind::ExternalStep);
    assert!((u1.models[0].bbox_mm[3] - 0.8).abs() < 1e-6);

    // U2 (missing file) and U3 (unset env var) emit visible placeholders + McadWarning.
    let u2 = b.parts.iter().find(|p| p.designator == "U2").unwrap();
    assert_eq!(
        u2.models[0].kind,
        McadModelKind::Placeholder {
            label: "unsupported: 3d-model ${KIPRJMOD}/missing_part.step".to_string()
        }
    );
    assert_eq!(u2.models[0].bbox_mm, DEFAULT_PLACEHOLDER_BBOX_MM);

    let u3 = b.parts.iter().find(|p| p.designator == "U3").unwrap();
    assert_eq!(
        u3.models[0].kind,
        McadModelKind::Placeholder {
            label: "unsupported: 3d-model ${UNSET_3D_DIR}/other.step".to_string()
        }
    );

    let missing_warnings: Vec<_> = b
        .warnings
        .iter()
        .filter(|w| w.kind == McadWarningKind::Missing3dModel)
        .collect();
    assert_eq!(missing_warnings.len(), 2);

    // Non-unit KiCad `(scale (xyz ...))` emits `Unsupported3dModelScale` instead of being
    // silently ignored (`tracetium#18-r1-4`).
    let pcb_path = tmp.path().join("probe.kicad_pcb");
    let scaled_pcb = std::fs::read_to_string(&pcb_path)
        .unwrap()
        .replace("(scale (xyz 1 1 1))", "(scale (xyz 2 1 1))");
    std::fs::write(&pcb_path, scaled_pcb).unwrap();
    let snap_scaled = src.load_snapshot().unwrap();
    assert!(
        snap_scaled.boards[0]
            .warnings
            .iter()
            .any(|w| w.kind == McadWarningKind::Unsupported3dModelScale
                && w.designator.as_deref() == Some("U1")),
        "non-unit KiCad model scale must emit Unsupported3dModelScale warning"
    );
}

#[test]
fn multi_board_assembly_combines_refeda_and_kicad_with_transforms_and_harness() {
    let tmp = TempDir::new("multi_board");
    let ref_dir = tmp.path().join("refeda");
    let prj_path = write_sample_project(&ref_dir).unwrap();
    let violations_pcb = ref_dir.join("Violations/Violations.PcbDoc");

    let kicad_dir = tmp.path().join("kicad");
    std::fs::write(
        std::fs::create_dir_all(&kicad_dir)
            .map(|_| kicad_dir.join("box.step"))
            .unwrap(),
        SAMPLE_MODEL_STEP,
    )
    .unwrap();
    let kicad_pro =
        write_kicad_probe_with_models(&kicad_dir, &[("J1", "${KIPRJMOD}/box.step", [110.0, 60.0])]);

    let tf_mb2 = transform_from_3d(
        &tr_3d::geom::Transform::translation(tr_3d::geom::v3(0.0, 0.0, 20.0))
            .then_after(&tr_3d::geom::Transform::rot_x(180.0)),
    );
    let tf_mb3 = transform_from_3d(&tr_3d::geom::Transform::translation(tr_3d::geom::v3(
        55.0, 10.0, 5.0,
    )));

    let harness = vec![HarnessSegment3d {
        segment_id: "seg_main_bundle".to_string(),
        from_connector: Some("MB1:J1".to_string()),
        to_connector: Some("MB3:J1".to_string()),
        diameter_mm: 3.2,
        centerline_mm: vec![[15.0, 15.0, 1.6], [35.0, 12.0, 10.0], [55.0, 10.0, 5.0]],
    }];

    let src = ProjectSource::multi_board(
        "TriBoardAssembly",
        vec![
            AssemblyBoardInput {
                board_id: "brd_mb1".to_string(),
                project_or_board_path: prj_path,
                transform_4x4: IDENTITY_4X4,
            },
            AssemblyBoardInput {
                board_id: "brd_mb2".to_string(),
                project_or_board_path: violations_pcb,
                transform_4x4: tf_mb2,
            },
            AssemblyBoardInput {
                board_id: "brd_mb3".to_string(),
                project_or_board_path: kicad_pro,
                transform_4x4: tf_mb3,
            },
        ],
        harness,
    )
    .unwrap();

    let snap = src.load_snapshot().unwrap();
    assert_eq!(snap.name, "TriBoardAssembly");
    assert_eq!(snap.boards.len(), 3);
    assert_eq!(snap.boards[0].board_id, "brd_mb1");
    assert_eq!(snap.boards[0].transform_4x4, IDENTITY_4X4);
    assert_eq!(snap.boards[1].board_id, "brd_mb2");
    assert_eq!(snap.boards[1].transform_4x4, tf_mb2);
    assert_eq!(snap.boards[2].board_id, "brd_mb3");
    assert_eq!(snap.boards[2].transform_4x4, tf_mb3);
    assert_eq!(snap.harness_3d.len(), 1);
    assert_eq!(snap.harness_3d[0].segment_id, "seg_main_bundle");

    // Change MB3's transform and harness centerline -> structural diff reports both.
    let mut snap2 = snap.clone();
    snap2.content_sha256 = "updated_sha".to_string();
    snap2.boards[2].transform_4x4[0][3] = 60.0;
    snap2.harness_3d[0].diameter_mm = 4.0;
    let diff = McadDiff::between(&snap, &snap2);
    assert!(!diff.is_empty());
    assert_eq!(diff.board_diffs.len(), 1);
    assert_eq!(diff.board_diffs[0].board_id, "brd_mb3");
    assert!(diff.board_diffs[0].transform_changed);
    assert!(diff.harness_changed);
    assert_eq!(diff.harness_updated, vec!["seg_main_bundle".to_string()]);
}

#[test]
fn watcher_identical_sha256_returns_none_and_detects_save_and_model_arrival() {
    let tmp = TempDir::new("watcher_live");
    let pro_path = write_kicad_probe_with_models(
        tmp.path(),
        &[("U1", "${KIPRJMOD}/late_box.step", [108.0, 58.0])],
    );
    let pcb_path = tmp.path().join("probe.kicad_pcb");
    let step_path = tmp.path().join("late_box.step");

    let cfg = WatcherConfig {
        poll_interval: Duration::from_millis(500),
        max_retries: 5,
        retry_delay: Duration::from_millis(5),
    };
    let mut watcher =
        ProjectWatcher::with_config(ProjectSource::open(&pro_path).unwrap(), cfg).unwrap();

    // 1. Poll without changes -> Ok(None).
    assert!(watcher.poll().unwrap().is_none());

    // 2. Re-save identical bytes (or git checkout) and invalidate stat gate -> SHA-256 unchanged -> Ok(None).
    let pcb_bytes = std::fs::read(&pcb_path).unwrap();
    std::fs::write(&pcb_path, &pcb_bytes).unwrap();
    watcher.invalidate_stat_gate();
    assert!(
        watcher.poll().unwrap().is_none(),
        "identical SHA-256 must return Ok(None)"
    );

    // 3. Create the previously missing external 3D model `late_box.step` -> watcher refreshes U1 from Placeholder to ExternalStep.
    std::fs::write(&step_path, SAMPLE_MODEL_STEP).unwrap();
    watcher.invalidate_stat_gate();
    let ev = watcher
        .poll()
        .unwrap()
        .expect("external 3D model creation triggers WatchEvent");
    assert_eq!(ev.diff.board_diffs.len(), 1);
    assert_eq!(
        ev.diff.board_diffs[0].part_changes,
        vec![tr_mcad::McadPartChange {
            designator: "U1".to_string(),
            kind: PartChangeKind::ModelChanged,
        }]
    );
    let u1 = ev.snapshot.boards[0]
        .parts
        .iter()
        .find(|p| p.designator == "U1")
        .unwrap();
    assert_eq!(u1.models[0].kind, McadModelKind::ExternalStep);

    // 4. Move U1 on save / git pull -> watcher reports MovedOrRotated.
    let moved_text = String::from_utf8(pcb_bytes)
        .unwrap()
        .replace("(at 108 58 0)", "(at 112 62 90)");
    std::fs::write(&pcb_path, moved_text).unwrap();
    watcher.invalidate_stat_gate();
    let ev2 = watcher
        .poll()
        .unwrap()
        .expect("component move triggers WatchEvent");
    assert_eq!(ev2.diff.board_diffs.len(), 1);
    assert_eq!(ev2.diff.board_diffs[0].kind, BoardChangeKind::Modified);
    assert_eq!(
        ev2.diff.board_diffs[0].part_changes[0].kind,
        PartChangeKind::MovedOrRotated
    );
}

#[test]
fn watcher_partial_write_retry_exhaustion_and_recovery() {
    let tmp = TempDir::new("watcher_retry");
    let step_path = tmp.path().join("box.step");
    std::fs::write(&step_path, SAMPLE_MODEL_STEP).unwrap();
    let pro_path =
        write_kicad_probe_with_models(tmp.path(), &[("U1", "${KIPRJMOD}/box.step", [108.0, 58.0])]);
    let pcb_path = tmp.path().join("probe.kicad_pcb");
    let good_pcb = std::fs::read_to_string(&pcb_path).unwrap();

    // Use 5 retries x 10 ms so the test runs fast while exercising all 5 retry iterations.
    let cfg = WatcherConfig {
        poll_interval: Duration::from_millis(500),
        max_retries: 5,
        retry_delay: Duration::from_millis(10),
    };
    let mut watcher =
        ProjectWatcher::with_config(ProjectSource::open(&pro_path).unwrap(), cfg).unwrap();
    let initial_sha = watcher.snapshot().content_sha256.clone();

    // Case A: All 5 retries fail on a truncated partial write (`tracetium#18-r1-1`).
    std::fs::write(
        &pcb_path,
        "(kicad_pcb (version 20221018) (footprint \"broken",
    )
    .unwrap();
    watcher.invalidate_stat_gate();
    let res = watcher.poll().unwrap();
    assert!(
        res.is_none(),
        "retry exhaustion must return Ok(None) and keep last good snapshot"
    );
    assert_eq!(watcher.snapshot().content_sha256, initial_sha);
    assert_eq!(watcher.warnings().len(), 1);
    assert_eq!(
        watcher.warnings()[0].kind,
        McadWarningKind::ParseRetryExhausted
    );
    assert_eq!(watcher.snapshot().warnings.len(), 1);

    // Polling a second time in the same broken state (`tracetium#18-r1-1`) must NOT push
    // another duplicate `ParseRetryExhausted` warning into `pending_warnings` or `last_good.warnings`.
    let res_repeat = watcher.poll().unwrap();
    assert!(res_repeat.is_none());
    assert_eq!(
        watcher.warnings().len(),
        1,
        "warn once per broken state (tracetium#18-r1-1)"
    );
    assert_eq!(
        watcher.snapshot().warnings.len(),
        1,
        "last_good.warnings must not grow across repeated broken polls (tracetium#18-r1-1)"
    );

    // Case B: If the broken file is restored to the exact last good bytes (`tracetium#18-r1-7`),
    // `poll()` returns `Ok(None)` and clears the stale `ParseRetryExhausted` warning from both
    // `watcher.warnings()` and `watcher.snapshot().warnings`.
    std::fs::write(&pcb_path, &good_pcb).unwrap();
    watcher.invalidate_stat_gate();
    assert!(watcher.poll().unwrap().is_none());
    assert!(
        watcher.warnings().is_empty(),
        "restoring last good content clears pending warnings (tracetium#18-r1-7)"
    );
    assert!(
        watcher.snapshot().warnings.is_empty(),
        "restoring last good content clears last_good.warnings (tracetium#18-r1-7)"
    );

    // Case C: Break again, then complete the write deterministically before polling (`tracetium#18-r1-6`),
    // verifying recovery and warning carry-over without flaky thread-timing races.
    std::fs::write(
        &pcb_path,
        "(kicad_pcb (version 20221018) (footprint \"broken_again",
    )
    .unwrap();
    watcher.invalidate_stat_gate();
    assert!(watcher.poll().unwrap().is_none());
    assert_eq!(watcher.warnings().len(), 1);

    let updated_pcb = good_pcb.replace("(at 108 58 0)", "(at 115 65 0)");
    std::fs::write(&pcb_path, updated_pcb).unwrap();
    watcher.invalidate_stat_gate();
    let ev = watcher
        .poll()
        .unwrap()
        .expect("poll succeeds once valid write lands");

    assert_ne!(ev.snapshot.content_sha256, initial_sha);
    assert_eq!(ev.diff.board_diffs.len(), 1);
    assert_eq!(
        ev.diff.board_diffs[0].part_changes[0].kind,
        PartChangeKind::MovedOrRotated
    );
    assert!(
        ev.snapshot
            .warnings
            .iter()
            .any(|w| w.kind == McadWarningKind::ParseRetryExhausted),
        "prior retry-exhaustion warning is carried into the recovered snapshot"
    );
    assert!(watcher.warnings().is_empty(), "pending warnings drained");

    // Case D (`tracetium#18-r1-2`): A concurrent save that lands while `load_with_states` is
    // parsing during `poll()` must NOT be lost (the post-parse verification detects the
    // mid-parse file change and retries immediately, returning the snapshot of the newer second save).
    let save1_pcb = good_pcb.replace("(at 108 58 0)", "(at 120 70 0)");
    let save2_pcb = good_pcb.replace("(at 108 58 0)", "(at 130 80 0)");
    let arm_hook = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let arm_hook_cl = arm_hook.clone();
    let pcb_path_hook = pcb_path.clone();
    let src_with_hook = ProjectSource::open(&pro_path)
        .unwrap()
        .with_post_parse_hook(move || {
            if arm_hook_cl.swap(false, Ordering::SeqCst) {
                std::fs::write(&pcb_path_hook, &save2_pcb).unwrap();
            }
        });
    let mut watcher_race = ProjectWatcher::with_config(src_with_hook, cfg).unwrap();
    // Write save1 and arm the hook so that while poll() parses save1, save2 overwrites the file on disk.
    std::fs::write(&pcb_path, &save1_pcb).unwrap();
    arm_hook.store(true, Ordering::SeqCst);
    watcher_race.invalidate_stat_gate();
    let ev_race = watcher_race
        .poll()
        .unwrap()
        .expect("poll catches mid-parse save and retries onto save2");
    let u1_after_race = ev_race.snapshot.boards[0]
        .parts
        .iter()
        .find(|p| p.designator == "U1")
        .unwrap();
    assert!(
        (u1_after_race.position_mm[0] - 130.0).abs() < 1e-4,
        "mid-parse concurrent save during poll() must be caught by verify_file_states and retried onto save2"
    );

    // Case E (`tracetium#18-r2-1`, `tracetium#18-r2-3`, `tracetium#18-r3-1`):
    // 1. A project whose `.PrjPcb` lists a missing `Missing.PcbLib` AND whose folder holds an
    //    unparseable sibling `Old.PcbLib` (`b"not a compound file"`) MUST still open cleanly
    //    with `McadWarning`s naming both libraries and keeping both in `watched_paths()`.
    // 2. When `Sample.PcbLib` becomes unreadable (e.g. replaced by a directory) or unparseable
    //    (`b"corrupt partial pcblib bytes"`), the board still refreshes with a warning naming
    //    `Sample.PcbLib`, `Sample.PcbLib` stays in `watched_paths()`, and `R1` (which resolves
    //    its body from `Sample.PcbLib`) receives the visible placeholder
    //    `unsupported: 3d-model Sample.PcbLib#R0603`.
    // 3. When `Missing.PcbLib`, `Old.PcbLib`, or `Sample.PcbLib` later becomes a valid `.PcbLib`
    //    on disk, `poll()` emits a `WatchEvent` (and `R1` transitions from `Placeholder` to
    //    `ExtrudedBody` with `PartChangeKind::ModelChanged`).
    let ref_dir = tmp.path().join("refeda_lib_watch");
    let ref_prj = write_sample_project(&ref_dir).unwrap();
    let missing_lib = ref_dir.join("Missing.PcbLib");
    let old_sibling_lib = ref_dir.join("Old.PcbLib");
    let prj_text = std::fs::read_to_string(&ref_prj).unwrap();
    let doc_n = prj_text.matches("[Document").count() + 1;
    std::fs::write(
        &ref_prj,
        format!("{prj_text}\r\n[Document{doc_n}]\r\nDocumentPath=Missing.PcbLib\r\n"),
    )
    .unwrap();
    std::fs::write(&old_sibling_lib, b"not a compound file").unwrap();

    let sample_lib = ref_dir.join("Sample.PcbLib");
    let sample_lib_good = std::fs::read(&sample_lib).unwrap();
    let r0603_plain = tr_io_refeda::pcblib::read_pcblib(&sample_lib).unwrap();
    let r0603_fp = r0603_plain.iter().find(|f| f.name == "R0603").unwrap();
    // Upgrade R0603 in Sample.PcbLib with an 18 mil extruded body so R1 on Demo.PcbDoc resolves it from the library.
    tr_io_refeda::pcblib::remove_pcblib_footprint(&sample_lib_good, "R0603", &sample_lib).unwrap();
    let sample_lib_empty = std::fs::read(&sample_lib).unwrap();
    tr_io_refeda::pcblib::add_pcblib_footprint_with_bodies(
        &sample_lib_empty,
        "R0603",
        "Resistor 0603",
        tr_model::mil(20.0),
        &r0603_fp.board,
        &[tr_io_refeda::pcblib::LibBody {
            rect: (
                tr_model::mil(-30.0),
                tr_model::mil(-15.0),
                tr_model::mil(30.0),
                tr_model::mil(15.0),
            ),
            standoff: 0,
            overall: tr_model::mil(18.0),
            colour: 0x202020,
            cylinder: false,
        }],
        &sample_lib,
    )
    .unwrap();
    let sample_lib_v1 = std::fs::read(&sample_lib).unwrap();

    let mut lib_watcher =
        ProjectWatcher::with_config(ProjectSource::open(&ref_prj).unwrap(), cfg).unwrap();
    assert!(lib_watcher.watched_paths().contains(&sample_lib));
    assert!(
        lib_watcher.watched_paths().contains(&missing_lib),
        "dangling listed Missing.PcbLib must be watched (tracetium#18-r3-1)"
    );
    assert!(
        lib_watcher.watched_paths().contains(&old_sibling_lib),
        "unparseable sibling Old.PcbLib must be watched (tracetium#18-r3-1)"
    );
    let snap0 = lib_watcher.snapshot();
    let b0 = &snap0.boards[0];
    assert!(
        snap0
            .warnings
            .iter()
            .any(|w| w.kind == McadWarningKind::Missing3dModel
                && w.board_id.is_none()
                && w.message.contains("Missing.PcbLib")),
        "missing listed .PcbLib emits snapshot-level warning naming Missing.PcbLib (tracetium#18-r3-1, tracetium#18-r4-2)"
    );
    assert!(
        snap0
            .warnings
            .iter()
            .any(|w| w.kind == McadWarningKind::Unsupported3dModelFormat
                && w.board_id.is_none()
                && w.message.contains("Old.PcbLib")),
        "unparseable sibling .PcbLib emits snapshot-level warning naming Old.PcbLib (tracetium#18-r3-1, tracetium#18-r4-2)"
    );
    assert!(
        !b0.warnings.iter().any(|w| {
            w.designator.is_none()
                && (w.message.contains("Missing.PcbLib") || w.message.contains("Old.PcbLib"))
        }),
        "library warnings must not be cloned onto board.warnings (tracetium#18-r4-2)"
    );
    let r1_initial = b0.parts.iter().find(|p| p.designator == "R1").unwrap();
    assert_eq!(r1_initial.models.len(), 1);
    assert_eq!(r1_initial.models[0].kind, McadModelKind::ExtrudedBody);

    // 1. Replace `Sample.PcbLib` with a directory (`tracetium#18-r2-1`, `tracetium#18-r3-1`):
    //    must stay watched, emit a snapshot warning naming `Sample.PcbLib`, and give `R1` the
    //    neutral placeholder (`Missing.PcbLib` is also listed in `.PrjPcb`).
    std::fs::remove_file(&sample_lib).unwrap();
    std::fs::create_dir(&sample_lib).unwrap();
    lib_watcher.invalidate_stat_gate();
    let ev_dir = lib_watcher
        .poll()
        .unwrap()
        .expect("unreadable .PcbLib refreshes board with warning + D-112 placeholder");
    assert!(
        lib_watcher.watched_paths().contains(&sample_lib),
        "unreadable .PcbLib must remain in the watch set (tracetium#18-r2-1)"
    );
    assert!(
        ev_dir
            .snapshot
            .warnings
            .iter()
            .any(|w| w.kind == McadWarningKind::Missing3dModel
                && w.board_id.is_none()
                && w.message.contains("Sample.PcbLib")),
        "unreadable Sample.PcbLib emits snapshot-level warning naming Sample.PcbLib"
    );
    assert!(
        !ev_dir.snapshot.boards[0]
            .warnings
            .iter()
            .any(|w| w.designator.is_none() && w.message.contains(".PcbLib")),
        "board.warnings must not duplicate library-level warnings"
    );
    let r1_dir = ev_dir.snapshot.boards[0]
        .parts
        .iter()
        .find(|p| p.designator == "R1")
        .unwrap();
    assert_eq!(
        r1_dir.models[0].kind,
        McadModelKind::Placeholder {
            label: "unsupported: 3d-model R0603 (library unavailable)".to_string()
        }
    );
    assert_eq!(r1_dir.models[0].source_path, "R0603");

    // 2. Replace with an unparseable `.PcbLib` (`tracetium#18-r2-3`, `tracetium#18-r3-1`):
    //    emits `Unsupported3dModelFormat` naming `Sample.PcbLib` at snapshot level and keeps `R1`
    //    on the neutral placeholder.
    std::fs::remove_dir(&sample_lib).unwrap();
    std::fs::write(&sample_lib, b"corrupt partial pcblib bytes").unwrap();
    lib_watcher.invalidate_stat_gate();
    let ev_corrupt = lib_watcher
        .poll()
        .unwrap()
        .expect("unparseable .PcbLib refreshes snapshot with warning + D-112 placeholder");
    assert!(
        ev_corrupt
            .snapshot
            .warnings
            .iter()
            .any(|w| w.kind == McadWarningKind::Unsupported3dModelFormat
                && w.board_id.is_none()
                && w.message.contains("Sample.PcbLib")),
        "unparseable Sample.PcbLib emits snapshot-level warning naming Sample.PcbLib"
    );
    assert!(
        !ev_corrupt.snapshot.boards[0]
            .warnings
            .iter()
            .any(|w| w.designator.is_none() && w.message.contains("Sample.PcbLib")),
        "unparseable Sample.PcbLib warning must not be duplicated onto board.warnings"
    );

    // 3. Make `Missing.PcbLib` and `Old.PcbLib` valid `.PcbLib` files on disk -> each triggers a `WatchEvent`
    //    and clears its library warning (`tracetium#18-r3-1`).
    std::fs::write(&missing_lib, &sample_lib_good).unwrap();
    lib_watcher.invalidate_stat_gate();
    let ev_missing_ok = lib_watcher
        .poll()
        .unwrap()
        .expect("Missing.PcbLib becoming valid triggers WatchEvent (tracetium#18-r3-1)");
    assert!(
        !ev_missing_ok
            .snapshot
            .warnings
            .iter()
            .any(|w| w.message.contains("Missing.PcbLib")),
        "Missing.PcbLib warning cleared from snapshot.warnings once valid file arrives"
    );
    assert!(
        !ev_missing_ok.snapshot.boards[0]
            .warnings
            .iter()
            .any(|w| w.message.contains("Missing.PcbLib")),
        "Missing.PcbLib warning cleared from board.warnings once valid file arrives"
    );

    std::fs::write(&old_sibling_lib, &sample_lib_good).unwrap();
    lib_watcher.invalidate_stat_gate();
    let ev_old_ok = lib_watcher
        .poll()
        .unwrap()
        .expect("Old.PcbLib becoming valid triggers WatchEvent (tracetium#18-r3-1)");
    assert!(
        !ev_old_ok
            .snapshot
            .warnings
            .iter()
            .any(|w| w.message.contains("Old.PcbLib")),
        "Old.PcbLib warning cleared from snapshot.warnings once valid file arrives"
    );
    assert!(
        !ev_old_ok.snapshot.boards[0]
            .warnings
            .iter()
            .any(|w| w.message.contains("Old.PcbLib")),
        "Old.PcbLib warning cleared from board.warnings once valid file arrives"
    );

    // 4. Write an updated valid `Sample.PcbLib` (36 mil overall height instead of 18 mil) -> watcher picks up the library save!
    tr_io_refeda::pcblib::add_pcblib_footprint_with_bodies(
        &sample_lib_empty,
        "R0603",
        "Resistor 0603 Tall",
        tr_model::mil(36.0),
        &r0603_fp.board,
        &[tr_io_refeda::pcblib::LibBody {
            rect: (
                tr_model::mil(-30.0),
                tr_model::mil(-15.0),
                tr_model::mil(30.0),
                tr_model::mil(15.0),
            ),
            standoff: 0,
            overall: tr_model::mil(36.0),
            colour: 0x202020,
            cylinder: false,
        }],
        &sample_lib,
    )
    .unwrap();
    assert_ne!(std::fs::read(&sample_lib).unwrap(), sample_lib_v1);
    lib_watcher.invalidate_stat_gate();
    let ev_lib = lib_watcher.poll().unwrap().expect(
        "valid .PcbLib save after unreadable/corrupt state triggers WatchEvent (tracetium#18-r2-1)",
    );
    assert_eq!(ev_lib.diff.board_diffs.len(), 1);
    assert!(
        ev_lib.diff.board_diffs[0]
            .part_changes
            .iter()
            .any(|c| c.designator == "R1" && c.kind == PartChangeKind::ModelChanged),
        "updated .PcbLib body reported as ModelChanged on R1"
    );
    let r1_recovered = ev_lib.snapshot.boards[0]
        .parts
        .iter()
        .find(|p| p.designator == "R1")
        .unwrap();
    assert_eq!(r1_recovered.models[0].kind, McadModelKind::ExtrudedBody);
}

#[test]
fn corrupt_sibling_pcblib_does_not_create_placeholder_for_unresolved_part() {
    let tmp = TempDir::new("corrupt_sibling_no_placeholder");
    let prj = write_sample_project(tmp.path()).unwrap();
    let sample_lib = tmp.path().join("Sample.PcbLib");
    let sample_bytes = std::fs::read(&sample_lib).unwrap();
    tr_io_refeda::pcblib::remove_pcblib_footprint(&sample_bytes, "R0603", &sample_lib).unwrap();
    std::fs::write(tmp.path().join("Old.PcbLib"), b"not a compound file").unwrap();

    let snap = ProjectSource::open(&prj).unwrap().load_snapshot().unwrap();
    assert_eq!(snap.boards.len(), 1);
    let b0 = &snap.boards[0];
    let r1 = b0.parts.iter().find(|p| p.designator == "R1").unwrap();
    assert!(
        r1.models.is_empty(),
        "unresolved R1 without explicit library must not receive a placeholder from corrupt sibling Old.PcbLib"
    );
    assert!(
        !b0.warnings
            .iter()
            .any(|w| w.designator.as_deref() == Some("R1") || w.message.contains("Old.PcbLib")),
        "board warnings must contain neither a per-part R1 warning nor the sibling library warning"
    );
    let old_lib_warnings: Vec<_> = snap
        .warnings
        .iter()
        .filter(|w| w.message.contains("Old.PcbLib"))
        .collect();
    assert_eq!(old_lib_warnings.len(), 1);
    assert_eq!(
        old_lib_warnings[0].kind,
        McadWarningKind::Unsupported3dModelFormat
    );
    assert_eq!(old_lib_warnings[0].board_id, None);
}

#[test]
fn bare_pcbdoc_with_corrupt_sibling_emits_snapshot_warning_only() {
    let tmp = TempDir::new("bare_pcbdoc_corrupt_sibling");
    let _prj = write_sample_project(tmp.path()).unwrap();
    let sample_lib = tmp.path().join("Sample.PcbLib");
    let sample_bytes = std::fs::read(&sample_lib).unwrap();
    tr_io_refeda::pcblib::remove_pcblib_footprint(&sample_bytes, "R0603", &sample_lib).unwrap();
    std::fs::write(tmp.path().join("Junk.PcbLib"), b"not a compound file").unwrap();

    let snap = ProjectSource::open(tmp.path().join("Demo.PcbDoc"))
        .unwrap()
        .load_snapshot()
        .unwrap();
    assert_eq!(snap.boards.len(), 1);
    let b0 = &snap.boards[0];
    let r1 = b0.parts.iter().find(|p| p.designator == "R1").unwrap();
    assert!(
        r1.models.is_empty(),
        "bare .PcbDoc has only sibling libraries and must not attribute unresolved parts to Junk.PcbLib"
    );
    assert!(!b0
        .warnings
        .iter()
        .any(|w| w.designator.as_deref() == Some("R1") || w.message.contains("Junk.PcbLib")));
    let junk_warnings: Vec<_> = snap
        .warnings
        .iter()
        .filter(|w| w.message.contains("Junk.PcbLib"))
        .collect();
    assert_eq!(junk_warnings.len(), 1);
    assert_eq!(
        junk_warnings[0].kind,
        McadWarningKind::Unsupported3dModelFormat
    );
    assert_eq!(junk_warnings[0].board_id, None);
}

#[test]
fn two_board_project_emits_single_library_warning() {
    let tmp = TempDir::new("two_board_single_lib_warning");
    let prj = write_sample_project(tmp.path()).unwrap();
    std::fs::copy(
        tmp.path().join("Demo.PcbDoc"),
        tmp.path().join("Demo2.PcbDoc"),
    )
    .unwrap();
    let prj_text = std::fs::read_to_string(&prj).unwrap();
    let doc_n = prj_text.matches("[Document").count() + 1;
    std::fs::write(
        &prj,
        format!("{prj_text}\r\n[Document{doc_n}]\r\nDocumentPath=Demo2.PcbDoc\r\n"),
    )
    .unwrap();
    std::fs::write(tmp.path().join("Junk.PcbLib"), b"not a compound file").unwrap();

    let snap = ProjectSource::open(&prj).unwrap().load_snapshot().unwrap();
    assert_eq!(snap.boards.len(), 2);
    let snap_junk: Vec<_> = snap
        .warnings
        .iter()
        .filter(|w| w.message.contains("Junk.PcbLib"))
        .collect();
    assert_eq!(
        snap_junk.len(),
        1,
        "2-board project must emit exactly one snapshot-level warning for Junk.PcbLib"
    );
    assert_eq!(snap_junk[0].board_id, None);
    for b in &snap.boards {
        assert!(
            !b.warnings
                .iter()
                .any(|w| w.designator.is_none() && w.message.contains("Junk.PcbLib")),
            "board {} must not receive a cloned Junk.PcbLib warning",
            b.board_id
        );
    }
}

/// Two boards name different part bodies alike: each keeps its own, in the model files and in the board files.
#[test]
fn boards_of_an_assembly_do_not_share_bodies_of_one_name() {
    use tr_io_refeda::pcblib;
    let tmp = TempDir::new("two_bodies");
    let mut boards = Vec::new();
    for (name, half) in [("one", 40.0), ("two", 200.0), ("three", 40.0)] {
        let dir = tmp.path().join(name);
        let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
        let lib = dir.join("Sample.PcbLib");
        let parts = pcblib::read_pcblib(&lib).unwrap();
        let part = parts.iter().find(|f| f.name == "R0603").unwrap();
        pcblib::remove_pcblib_footprint(&std::fs::read(&lib).unwrap(), "R0603", &lib).unwrap();
        let mil = tr_model::mil;
        let body = pcblib::LibBody {
            rect: (mil(-half), mil(-20.0), mil(half), mil(20.0)),
            standoff: 0,
            overall: mil(18.0),
            colour: 0x202020,
            cylinder: false,
        };
        pcblib::add_pcblib_footprint_with_bodies(
            &std::fs::read(&lib).unwrap(),
            "R0603",
            "x",
            mil(20.0),
            &part.board,
            &[body],
            &lib,
        )
        .unwrap();
        boards.push(AssemblyBoardInput {
            board_id: name.into(),
            project_or_board_path: prj,
            transform_4x4: IDENTITY_4X4,
        });
    }
    let src = ProjectSource::multi_board("Set", boards, Vec::new()).unwrap();
    let (snap, _, steps) = src.load_with_models().unwrap();
    let files = export_models_dir(&snap, &steps, &tmp.path().join("m"))
        .unwrap()
        .files;
    let mut ids = Vec::new();
    for b in &snap.boards {
        let r1 = b.parts.iter().find(|p| p.designator == "R1").unwrap();
        let m = &r1.models[0];
        let read = |id: &str| {
            let text = std::fs::read_to_string(&files[id]).unwrap();
            tr_3d::p21::parse(&text).unwrap()
        };
        let file = tr_mcad::snapshot::step_file_bbox_mm(&read(&m.model_id)).unwrap();
        assert_eq!(file, m.bbox_mm, "{}", b.board_id);
        // the corners of the body are in the board file: 5.08 mm only where the wide one is
        let text = read(&format!("board:{}", b.board_id)).to_step();
        let wide = text.contains("(5.08,");
        assert_eq!(wide, b.board_id == "two", "{}", b.board_id);
        ids.push(m.model_id.clone());
    }
    assert_ne!(ids[0], ids[1]);
    assert_eq!(ids[0], ids[2]);
}

/// A board that is no board document, or cannot be read, does not take the others with it.
#[test]
fn an_unreadable_board_leaves_the_others() {
    use tr_mcad::snapshot::McadWarningKind::UnreadableBoard;
    use tr_model::{assembly::Assembly, our_id::OsIds};
    let tmp = TempDir::new("unreadable");
    let prj = write_sample_project(tmp.path()).unwrap();
    let mut asm = Assembly::new("Set", &mut OsIds).unwrap();
    for board in ["Demo.PcbDoc", "Notes.txt", "Set.TrMbd"] {
        asm.add_board(&mut OsIds, "Demo.PrjPcb", board).unwrap();
    }
    let file = tmp.path().join("Set.TrMbd");
    std::fs::write(&file, asm.to_text().unwrap()).unwrap();
    let left_out = |path: &Path| {
        assert!(ProjectSource::open(path).unwrap().load_snapshot().is_err());
        let s = ProjectSource::open(path).unwrap();
        let s = s.skipping_unreadable_boards().load_snapshot().unwrap();
        assert_eq!(s.boards.len(), 1);
        let w = s.warnings.iter().filter(|w| w.kind == UnreadableBoard);
        w.map(|w| {
            w.path
                .clone()
                .unwrap()
                .rsplit('/')
                .next()
                .unwrap()
                .to_string()
        })
        .collect::<Vec<_>>()
    };
    assert_eq!(left_out(&file), ["Notes.txt", "Set.TrMbd"]);

    // a project with two boards
    std::fs::write(tmp.path().join("Bad.PcbDoc"), "no board").unwrap();
    let text = std::fs::read_to_string(&prj).unwrap();
    let n = text.matches("[Document").count() + 1;
    let text = format!("{text}\r\n[Document{n}]\r\nDocumentPath=Bad.PcbDoc\r\n");
    std::fs::write(&prj, text).unwrap();
    assert_eq!(left_out(&prj), ["Bad.PcbDoc"]);

    // nothing left: the reason, not an empty snapshot
    std::fs::write(tmp.path().join("Demo.PcbDoc"), "no board").unwrap();
    let s = ProjectSource::open(&prj).unwrap();
    assert!(s.skipping_unreadable_boards().load_snapshot().is_err());
}

/// What may not be read is not opened, and the answer does not tell whether it is there.
#[test]
fn a_file_outside_is_not_opened() {
    use tr_mcad::source::McadError;
    let (tmp, away) = (TempDir::new("gate"), TempDir::new("gate_away"));
    write_kicad_probe_with_models(tmp.path(), &[("U1", "unused.step", [0.0, 0.0])]);
    let step = away.path().join("away.step");
    std::fs::write(&step, tr_3d::synth::box_part(4.0, 2.0, 3.0).to_step()).unwrap();
    let away_name = step.to_string_lossy().replace('\\', "/");
    let kicad = write_kicad_probe_with_models(tmp.path(), &[("U1", &away_name, [0.0, 0.0])]);
    let inside = |root: &Path, p: &Path| {
        let real = p.parent().and_then(|d| d.canonicalize().ok());
        real.is_some_and(|d| d.starts_with(root))
    };
    let root = tmp.path().canonicalize().unwrap();
    let gated = |p: &Path| {
        let root = root.clone();
        let s = ProjectSource::open(p).unwrap().skipping_unreadable_boards();
        s.reading_only(move |p| inside(&root, p)).load_with_models()
    };
    let (s, _, steps) = ProjectSource::open(&kicad)
        .unwrap()
        .load_with_models()
        .unwrap();
    assert_eq!(steps.len(), 1, "{:?}", s.boards[0].warnings);
    let (s, watched, steps) = gated(&kicad).unwrap();
    assert!(steps.is_empty());
    assert!(!watched.contains(&step), "{watched:?}");
    let said = &s.boards[0].warnings;
    assert!(
        said.iter().any(|w| w.message.contains("not opened")),
        "{said:?}"
    );

    // a library and a board that a project names
    write_sample_project(away.path()).unwrap();
    let away_name = away.path().file_name().unwrap().to_string_lossy();
    let doc = |file: &str| format!("../../{away_name}/{file}");
    let sub = tmp.path().join("p");
    let prj = write_sample_project(&sub).unwrap();
    let text = std::fs::read_to_string(&prj).unwrap();
    let n = text.matches("[Document").count() + 1;
    let with = |d: &str| {
        let t = format!("{text}\r\n[Document{n}]\r\nDocumentPath={d}\r\n");
        std::fs::write(&prj, t).unwrap();
    };
    with(&doc("Sample.PcbLib"));
    let (s, watched, _) = gated(&prj).unwrap();
    assert!(s.warnings.iter().any(|w| w.message.contains("not opened")));
    assert!(watched.iter().all(|p| inside(&root, p)), "{watched:?}");
    // there or not: the answer is the same
    for file in ["Demo.PcbDoc", "Gone.PcbDoc"] {
        with(&doc(file));
        let e = gated(&prj).unwrap_err();
        assert!(matches!(e, McadError::NotAllowed(_)), "{e}");
    }
}

/// A board outside the project folder is listed with its full path.
#[test]
fn a_board_listed_with_its_full_path_is_read() {
    let (tmp, away) = (TempDir::new("full"), TempDir::new("full_away"));
    let prj = write_sample_project(tmp.path()).unwrap();
    let board = away.path().join("Demo.PcbDoc");
    std::fs::rename(tmp.path().join("Demo.PcbDoc"), &board).unwrap();
    let doc = board.to_string_lossy().into_owned();
    let text = std::fs::read_to_string(&prj).unwrap();
    let listed = text.replace("DocumentPath=Demo.PcbDoc", &format!("DocumentPath={doc}"));
    assert_ne!(text, listed);
    std::fs::write(&prj, listed).unwrap();
    let s = ProjectSource::open(&prj).unwrap().load_snapshot().unwrap();
    assert_eq!(s.boards.len(), 1);
}
