//! QUEUE Q-055, Windows installed-app test 2026-11-12 (ui-script sheetfont, step "sheet text drawn in Arial
//! (installed) or Arimo (bundled)" reported the face as "arial"): an INSTALLED face is named in the font file's own
//! spelling, whatever spelling asked for it first. The painter requests a face under its lower-case cache key and
//! the binder resolves it with that key before anything else asks, so the name must not come from the request.
//! Own test binary: the installed-font index is built once per process from `TR_FONT_DIRS` (here the bundled
//! Croscore faces stand for installed fonts – no system font is needed).
use tr_render::sheet_fonts::{self, Source};

#[test]
fn an_installed_face_is_named_as_its_font_file_names_it_whoever_asks_first() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/fonts");
    std::env::set_var("TR_FONT_DIRS", dir);
    std::env::remove_var("TR_SHEET_FONTS");
    // the order of the app: the painter requests, the binder resolves with the cache key (lower case) …
    let ctx = egui::Context::default();
    sheet_fonts::request("Arimo", false);
    sheet_fonts::request("TINOS", true);
    for _ in 0..2 {
        let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
            sheet_fonts::install_pending(ui.ctx());
        });
        full.textures_delta.clear();
    }
    // … then the UI and the tests ask with the spelling of the font table
    for (asked, bold, family) in [
        ("Arimo", false, "Arimo"),
        ("arimo", false, "Arimo"),
        ("TINOS", true, "Tinos"),
        ("Tinos", true, "Tinos"),
        (" cousine ", false, "Cousine"),
    ] {
        let f = sheet_fonts::face(asked, bold);
        assert_eq!(f.source, Source::System, "{asked}: found in TR_FONT_DIRS");
        assert_eq!(f.family, family, "{asked}");
        assert_eq!(f.bold, bold);
    }
    assert_eq!(
        sheet_fonts::describe("arimo", false),
        "arimo → Arimo (installed)"
    );
    // bound under the one family of every spelling
    let bound = sheet_fonts::bound(&ctx);
    assert!(bound.contains(&sheet_fonts::family("ARIMO", false)));
    assert!(bound.contains(&sheet_fonts::family("tinos", true)));
}
