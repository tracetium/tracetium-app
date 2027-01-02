//! QUEUE Q-250: a damaged library or sheet image opens with what is sound, and Messages says once what could not be
//! read; a sound project says nothing.

use egui_kittest::Harness;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use tr_ui::TracetiumApp;

/// Change the stream `name` of the compound file `path`.
fn damage(path: &Path, name: &str, change: impl FnOnce(&mut Vec<u8>)) {
    let mut c =
        cfb::CompoundFile::open(std::io::Cursor::new(std::fs::read(path).unwrap())).unwrap();
    let mut data = Vec::new();
    c.open_stream(name).unwrap().read_to_end(&mut data).unwrap();
    change(&mut data);
    c.create_stream(name).unwrap().write_all(&data).unwrap();
    c.flush().unwrap();
    std::fs::write(path, c.into_inner().into_inner()).unwrap();
}

/// The list of the library names REX, which is not in it.
fn wrong_list(data: &mut [u8]) {
    let at = data.windows(11).position(|w| w == b"LibRef0=RES").unwrap();
    data[at + 10] = b'X';
}

fn project(name: &str) -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("tr-damaged-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    (dir, prj)
}

fn harness(prj: &Path) -> Harness<'static, TracetiumApp> {
    let mut app = TracetiumApp::new();
    app.open_project(prj).unwrap();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn said(h: &Harness<'static, TracetiumApp>) -> Vec<String> {
    let all = h.state().messages.iter();
    all.filter(|m| m.contains("damaged, not everything"))
        .cloned()
        .collect()
}

const HEAD: &str = "damaged, not everything could be read –";

#[test]
fn damaged_libraries_and_sheet_images_are_named_once() {
    let (dir, prj) = project("named");
    damage(&dir.join("Sample.SchLib"), "/FileHeader", |d| wrong_list(d));
    // the inner length of the footprint's name
    damage(&dir.join("Sample.PcbLib"), "/R0603/Data", |d| d[4] = 4);
    damage(&dir.join("Top.SchDoc"), "/Storage", |d| {
        d.truncate(d.len() - 20)
    });
    let mut h = harness(&prj);
    for doc in [
        "Top.SchDoc",
        "Sample.SchLib",
        "Sample.PcbLib",
        "Sample.SchLib",
    ] {
        h.state_mut().open_document(doc);
        h.run();
        h.run();
    }
    let lines = said(&h);
    assert_eq!(lines.len(), 3, "{lines:?}");
    for want in [
        "[Warning] Top.SchDoc: ".to_string() + HEAD,
        format!("[Warning] Sample.SchLib: {HEAD} REX: in the library's list, but the file has no such component"),
        format!("[Warning] Sample.PcbLib: {HEAD} /R0603: the length of the name in its data is wrong"),
    ] {
        assert!(lines.iter().any(|l| l.starts_with(&want)), "{want}: {lines:?}");
    }
    // what is sound is there
    let p = h.state_mut().project.as_mut().unwrap();
    assert_eq!(p.load_lib("Sample.SchLib").as_ref().unwrap().len(), 1);
    assert_eq!(p.load_fplib("Sample.PcbLib").as_ref().unwrap().len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn place_part_names_a_damaged_library_and_a_sound_project_says_nothing() {
    let (dir, prj) = project("sound");
    let mut h = harness(&prj);
    for doc in [
        "Top.SchDoc",
        "Sample.SchLib",
        "Sample.PcbLib",
        "Sample.IntLib",
    ] {
        h.state_mut().open_document(doc);
        h.run();
        h.run();
    }
    assert!(said(&h).is_empty(), "{:?}", said(&h));
    let lib = dir.join("Sample.SchLib");
    damage(&lib, "/FileHeader", |d| wrong_list(d));
    h.state_mut().library_path = lib.to_string_lossy().to_string();
    for _ in 0..2 {
        h.state_mut().load_library();
        assert_eq!(h.state().library.len(), 1);
    }
    let lines = said(&h);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].starts_with(&format!("[Warning] Sample.SchLib: {HEAD} REX: ")));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A track on an inner signal layer or an internal plane is sound: a footprint has no such layer, which is said
/// without calling the file damaged. A layer number that no file uses is damage.
#[test]
fn a_track_on_an_inner_layer_is_not_called_damage() {
    for (layer, damaged) in [
        (2u8, false),
        (31, false),
        (39, false),
        (54, false),
        (200, true),
    ] {
        let (dir, prj) = project(&format!("layer-{layer}"));
        damage(&dir.join("Sample.PcbLib"), "/R0603/Data", |d| {
            // the only track: kind 4, its length, its layer
            let at = d
                .windows(6)
                .position(|w| w[0] == 4 && w[2..5] == [0; 3] && w[5] == 33);
            d[at.unwrap() + 5] = layer;
        });
        let mut h = harness(&prj);
        h.state_mut().open_document("Sample.PcbLib");
        h.run();
        h.run();
        let all = h.state().messages.iter();
        let lines: Vec<&String> = all.filter(|m| m.contains("Sample.PcbLib: ")).collect();
        assert_eq!(lines.len(), 1, "{layer}: {lines:?}");
        if damaged {
            let want =
                format!("[Warning] Sample.PcbLib: {HEAD} /R0603: track type 4 on layer id 200");
            assert!(lines[0].starts_with(&want), "{lines:?}");
        } else {
            let want = "[Warning] Sample.PcbLib: not everything is shown – /R0603: 1 record(s) on inner copper \
                        layers not shown (kept when the library is saved)";
            assert_eq!(lines[0], want);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// A rule length that cannot be used reads as 0: Messages names the rule once, a sound board has no such line.
#[test]
fn an_unusable_rule_length_of_a_board_is_named_once() {
    let lines = |prj: &Path| {
        let mut h = harness(prj);
        for doc in ["Demo.PcbDoc", "Top.SchDoc", "Demo.PcbDoc"] {
            h.state_mut().open_document(doc);
            h.run();
        }
        let all = h.state().messages.iter();
        all.filter(|m| m.contains("not a usable"))
            .cloned()
            .collect::<Vec<_>>()
    };
    let (dir, prj) = project("rule-length");
    assert_eq!(lines(&prj), [""; 0]);
    damage(&dir.join("Demo.PcbDoc"), "/Rules6/Data", |d| {
        let at = d.windows(9).position(|w| w == b"MINLIMIT=").unwrap();
        d[at + 9] = b'x';
    });
    let said = lines(&prj);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(
        said[0].starts_with("[Warning] Demo.PcbDoc: rule ")
            && said[0].contains(": not a usable length, read as 0: MINLIMIT \"x"),
        "{said:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
