//! Pad and via mask settings survive save → reopen, of a board and of a footprint library: solder-mask and paste
//! expansion from the rules, a manual value (positive, negative, zero), no opening (tented / paste off), and the
//! per-side tenting of a via with a manual mask. Every pad and via of the file gets one combination, the file is
//! written and read back, and every pad / via must come back with exactly the settings it was given.
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_io_refeda::pcblib::{read_pcblib_bytes, write_pcblib_footprint};
use tr_io_refeda::pcbwrite::write_pcbdoc;
use tr_model::units::mil;
use tr_model::{Board, BoardBuilder, Expansion};

fn pad_solder() -> [Expansion; 4] {
    [
        Expansion::FromRules,
        Expansion::Manual(mil(4.0)),
        Expansion::Manual(mil(-2.0)),
        Expansion::None,
    ]
}
fn pad_paste() -> [Expansion; 4] {
    [
        Expansion::Manual(mil(-3.0)),
        Expansion::None,
        Expansion::FromRules,
        Expansion::Manual(0),
    ]
}
/// Manual via masks with their tenting (top, bottom).
fn via_manual() -> [(Expansion, bool, bool); 4] {
    [
        (Expansion::Manual(mil(3.0)), true, false),
        (Expansion::Manual(mil(-1.0)), false, true),
        (Expansion::None, true, true),
        (Expansion::Manual(0), false, false),
    ]
}
/// Rounds: every pad sees every value once.
const ROUNDS: usize = 4;

fn tmp(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("tr_masks_rt_{}_{tag}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Give every pad and via of `b` a mask combination (shifted by `k` so that each pad sees every value over the
/// rounds); returns (pads, vias) changed.
fn set_masks(b: &mut BoardBuilder, k: usize) -> (usize, usize) {
    let pads: Vec<_> = b.board().pads().iter().map(|p| p.id).collect();
    for (i, id) in pads.iter().enumerate() {
        let p = b.pad_mut(*id).unwrap();
        p.solder_mask = pad_solder()[(i + k) % ROUNDS];
        p.paste_mask = pad_paste()[(i + k) % ROUNDS];
    }
    let vias: Vec<_> = b.board().vias().iter().map(|v| v.id).collect();
    for (i, id) in vias.iter().enumerate() {
        let (m, t, bo) = via_manual()[(i + k) % ROUNDS];
        let v = b.via_mut(*id).unwrap();
        v.solder_mask = m;
        (v.tented_top, v.tented_bottom) = (t, bo);
    }
    (pads.len(), vias.len())
}

/// Pads as (name, position, solder, paste) and vias as (position, solder, tented top, tented bottom), file order.
#[allow(clippy::type_complexity)]
fn masks(
    b: &Board,
) -> (
    Vec<(String, tr_model::Point, Expansion, Expansion)>,
    Vec<(tr_model::Point, Expansion, bool, bool)>,
) {
    (
        b.pads()
            .iter()
            .map(|p| (p.name.clone(), p.position, p.solder_mask, p.paste_mask))
            .collect(),
        b.vias()
            .iter()
            .map(|v| (v.position, v.solder_mask, v.tented_top, v.tented_bottom))
            .collect(),
    )
}

#[test]
fn pad_and_via_mask_settings_survive_board_save_and_reopen() {
    let dir = tmp("board");
    let f = dir.join("sample.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&f).unwrap();
    let bytes = std::fs::read(&f).unwrap();
    let (orig, _) = read_pcbdoc_bytes("t", &bytes).unwrap();
    for k in 0..ROUNDS {
        let mut b = BoardBuilder::from_board(orig.clone());
        let (np, nv) = set_masks(&mut b, k);
        assert!(np >= 4 && nv >= 1, "sample board: {np} pads, {nv} vias");
        let edited = b.build();
        let out = dir.join(format!("out{k}.PcbDoc"));
        write_pcbdoc(&edited, &bytes, &out).unwrap_or_else(|e| panic!("round {k}: save: {e}"));
        let (back, _) = read_pcbdoc_bytes("t", &std::fs::read(&out).unwrap()).unwrap();
        assert_eq!(masks(&back), masks(&edited), "round {k}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn pad_mask_settings_survive_library_save_and_reopen() {
    let dir = tmp("lib");
    let f = dir.join("Sample.PcbLib");
    tr_io_refeda::sample::write_sample_pcblib(&f).unwrap();
    let lib = std::fs::read(&f).unwrap();
    let fps = read_pcblib_bytes(&lib).unwrap();
    assert!(!fps.is_empty());
    for k in 0..ROUNDS {
        for fp in &fps {
            let mut b = BoardBuilder::from_board(fp.board.clone());
            let (np, _) = set_masks(&mut b, k);
            assert!(np >= 2, "{}: {np} pads", fp.name);
            let edited = b.build();
            let out = dir.join(format!("out{k}.PcbLib"));
            write_pcblib_footprint(&lib, fp, &edited, &out)
                .unwrap_or_else(|e| panic!("round {k} {}: save: {e}", fp.name));
            let back = read_pcblib_bytes(&std::fs::read(&out).unwrap()).unwrap();
            let got = back.iter().find(|x| x.name == fp.name).unwrap();
            assert_eq!(masks(&got.board), masks(&edited), "round {k} {}", fp.name);
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}
