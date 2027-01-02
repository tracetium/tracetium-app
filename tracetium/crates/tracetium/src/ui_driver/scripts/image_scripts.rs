//! The ui-script of Place › Image… (QUEUE Q-504).
use super::*;
use std::path::Path;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    match name {
        "placeimage" => Some(place_image(arg)),
        _ => None,
    }
}

/// A BMP picture of 60 × 40 pixels: a frame, a dot in it (24 bits per pixel, rows from the bottom up).
fn picture() -> Vec<u8> {
    let (w, h) = (60_u32, 40_u32);
    let size = w * h * 3;
    let mut out = b"BM".to_vec();
    for v in [
        54 + size,
        0,
        54,
        40,
        w,
        h,
        1 | 24 << 16,
        0,
        size,
        0,
        0,
        0,
        0,
    ] {
        out.extend(v.to_le_bytes());
    }
    for y in 0..h {
        for x in 0..w {
            let edge = x.min(w - 1 - x).min(y).min(h - 1 - y);
            let dot = (10..20).contains(&x) && (10..20).contains(&y);
            out.extend(
                [if (2..6).contains(&edge) || dot {
                    0
                } else {
                    255
                }; 3],
            );
        }
    }
    out
}

/// Place › Image… on Demo.PcbDoc: a file that is not there, then the picture; two regions with one hole; the overlay,
/// the copper warning, Bottom Overlay with Mirror; a click places them, Undo / Redo as one step, saved.
fn place_image(arg: &str) -> Vec<(String, Step)> {
    let k = |what: &str, s: Step| (c(what), s);
    let pcb = c("Demo.PcbDoc");
    let file = Path::new(arg).with_file_name("logo.bmp");
    // the picture is part of the script: it lies beside the sample project the script opens
    if Path::new(arg).is_file() {
        if let Err(e) = std::fs::write(&file, picture()) {
            eprintln!("ui-script placeimage: {}: {e}", file.display());
        }
    }
    let file = file.to_string_lossy().into_owned();
    let edit = |item: &str| {
        [
            k("Edit", Step::Click(c("Edit"))),
            k(&format!("Edit › {item}"), Step::ClickContains(c(item))),
            k("settle", Step::Frames(3)),
        ]
    };
    let mut v = vec![
        k("File", Step::Click(c("File"))),
        k(
            "Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        k("path field", Step::ClickTextInput),
        k("type the path", Step::Type(arg.to_string())),
        k("Open", Step::Click(c("Open"))),
        k("project is open", Step::WaitLabel(c("Demo.PrjPcb"), 1)),
        k("window 1600 × 1000", Step::SetWindowSize(1600.0, 1000.0)),
        k(
            "double-click Demo.PcbDoc",
            Step::DoubleClick(pcb.clone(), false),
        ),
        k("Demo.PcbDoc tab open", Step::WaitTab(pcb.clone())),
        k("settle (board fitted)", Step::Frames(10)),
        k("Place", Step::Click(c("Place"))),
        k("Place › Image…", Step::Click(c("Image…"))),
        k(
            "nothing to place yet",
            Step::WaitEnabled(c("Place on Board"), false),
        ),
        k("Picture field", Step::ClickTextInput),
        k(
            "type a file that is not there",
            Step::Type(format!("{file}.png")),
        ),
        k("Open", Step::Click(c("Open"))),
        k("the reason is shown", Step::WaitPrefix(c("logo.bmp.png: "))),
        k("Picture field", Step::ClickTextInput),
        k(
            "select the text",
            Step::Key(egui::Key::A, egui::Modifiers::COMMAND),
        ),
        k("type the picture's path", Step::Type(file)),
        k("Open", Step::Click(c("Open"))),
        k(
            "the preview counts",
            Step::WaitPrefix(c("2 regions, 1 hole, ")),
        ),
    ];
    // an accessible click leaves the list open, so the second choice needs no other opening; the first widget named
    // Top Overlay / Top Layer is the layer tab under the board
    v.extend([
        k("Layer list", Step::ClickNth(c("Top Overlay"), 1)),
        k("settle (list open)", Step::Frames(5)),
        k("Layer › Top Layer", Step::ClickNth(c("Top Layer"), 1)),
        k(
            "copper: the warning",
            Step::WaitContains(c("conductive object without a net")),
        ),
        k(
            "Layer › Bottom Overlay",
            Step::ClickNth(c("Bottom Overlay"), 1),
        ),
        k("settle", Step::Frames(5)),
        k("Place on Board", Step::Click(c("Place on Board"))),
        k(
            "the tool waits for a click",
            Step::WaitTool(c("BoardImage")),
        ),
        k(
            "click the middle of the picture",
            Step::ClickWorld(pcb.clone(), 1000.0, 700.0),
        ),
        k("settle", Step::Frames(5)),
        k(
            "Messages names what was placed",
            Step::WaitPrefix(c("Place Image: 2 regions on Bottom Overlay")),
        ),
    ]);
    v.extend(edit("Undo Place Image"));
    v.extend(edit("Redo Place Image"));
    v.extend([
        k("File", Step::Click(c("File"))),
        k("Save", Step::Click(c("Save  Ctrl+S"))),
        k("saved", Step::Frames(10)),
    ]);
    v
}
