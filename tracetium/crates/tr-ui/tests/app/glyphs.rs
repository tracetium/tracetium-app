//! Every character the program writes has a glyph: a text with one that no font of the window holds shows an empty box
//! in its place (the sort mark ▲ of the Polygon Pour Manager did).
use std::path::{Path, PathBuf};

/// Characters that stand in the code but are never written into a window: (file, character).
const NOT_SHOWN: &[(&str, char)] = &[
    // a control character that is refused in a name
    ("classes.rs", '\u{8e}'),
    // a quote mark PowerShell knows, looked for in a path
    ("mcp_guide.rs", '\u{201b}'),
];

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let path = e.unwrap().path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// The characters outside ASCII of a line of code, those written as `\u{…}` included; comments are left out.
fn characters(line: &str) -> Vec<char> {
    let line = line.trim_start();
    if line.starts_with("//") {
        return Vec::new();
    }
    let code = line.split(" //").next().unwrap_or_default();
    let escaped = code.split("\\u{").skip(1).filter_map(|rest| {
        let hex = rest.split('}').next()?;
        char::from_u32(u32::from_str_radix(hex, 16).ok()?)
    });
    code.chars()
        .chain(escaped)
        .filter(|c| !c.is_ascii())
        .collect()
}

#[test]
fn every_character_of_the_program_has_a_glyph_in_the_window_fonts() {
    let ctx = egui::Context::default();
    tr_ui::theme::install(&ctx);
    // the fonts are there from the first pass on
    let mut out = ctx.run_ui(egui::RawInput::default(), |_| {});
    out.textures_delta.clear();
    // a character of no font is drawn as the box a private one gets. `Fonts::has_glyph` is of no use here: it also says
    // no for every character of the font that holds the box
    let picture = |family: &egui::FontFamily, c: char| {
        let font = egui::FontId::new(12.0, family.clone());
        let color = egui::Color32::WHITE;
        let galley = ctx.fonts_mut(|f| f.layout_no_wrap(c.to_string(), font, color));
        galley.rows[0].glyphs[0].uv_rect
    };
    let families = [
        egui::FontFamily::Proportional,
        tr_ui::theme::semibold(),
        egui::FontFamily::Monospace,
    ];
    let has = |c: char| {
        let same = |f: &egui::FontFamily| picture(f, c) == picture(f, '\u{e0ff}');
        !families.iter().any(same)
    };
    assert!(
        has('⏶') && has('🔒') && !has('▲'),
        "the check tells them apart"
    );

    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files = Vec::new();
    for c in std::fs::read_dir(crates).unwrap() {
        let src = c.unwrap().path().join("src");
        if src.is_dir() {
            sources(&src, &mut files);
        }
    }
    assert!(files.len() > 100, "{} files", files.len());
    let mut missing = Vec::new();
    for path in files {
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        let text = std::fs::read_to_string(&path).unwrap();
        let text = text.replace("\r\n", "\n");
        // the unit tests at the end of a file write nothing into a window
        let code = text.split("#[cfg(test)]\nmod").next().unwrap_or_default();
        for (i, line) in code.lines().enumerate() {
            for c in characters(line) {
                let known = c == char::REPLACEMENT_CHARACTER || NOT_SHOWN.contains(&(&name, c));
                if !known && !has(c) {
                    missing.push(format!("{}:{}: {c:?}", path.display(), i + 1));
                }
            }
        }
    }
    assert!(missing.is_empty(), "no glyph:\n{}", missing.join("\n"));
}
