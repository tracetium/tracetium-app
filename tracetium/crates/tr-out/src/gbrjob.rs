//! Gerber job file (`.gbrjob`, JSON – Ucamco "Gerber Job Format" companion to the X2 spec).
//!
//! Lists every file of the fabrication set with the `FileFunction` / `FilePolarity` read back from that file's own
//! header (so the job can never disagree with the files) – or, for a file written without X2 attributes, those its
//! layer or drill span has – plus board size, layer count, thickness and the material
//! stack-up. Hand-written JSON (no dependency); numbers in mm, exact from integer nm.

use std::collections::HashMap;

use tr_model::layer::{known_df, known_dk};
use tr_model::{Board, DielectricKind, StackEntry};

use crate::fmt::push_mm;
use crate::geom::nm;
use crate::gerber::GerberOptions;
use crate::gerber_drill;
use crate::gerber_names::GerberNames;
use crate::image::{layer_file_attrs, OutLayer};
use crate::OutFile;

fn json_str(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn mm(v: i64) -> String {
    let mut b = Vec::new();
    push_mm(&mut b, v);
    String::from_utf8(b).unwrap()
}

/// `(FileFunction, FilePolarity)` from a Gerber (`%TF.…*%`) or Excellon (`; #@! TF.…`) header.
pub fn file_attributes(bytes: &[u8]) -> (Option<String>, Option<String>) {
    let head = &bytes[..bytes.len().min(4096)];
    let text = String::from_utf8_lossy(head);
    let mut ff = None;
    let mut pol = None;
    for l in text.lines() {
        let l = l.trim();
        let body = if let Some(r) = l.strip_prefix("%TF.") {
            r.trim_end_matches("*%")
        } else if let Some(r) = l.strip_prefix("; #@! TF.") {
            r
        } else {
            continue;
        };
        if let Some(v) = body.strip_prefix("FileFunction,") {
            ff = Some(v.to_string());
        } else if let Some(v) = body.strip_prefix("FilePolarity,") {
            pol = Some(v.to_string());
        }
    }
    (ff, pol)
}

/// Deterministic GUID-formatted id from the board name (FNV-1a 128 bit, version/variant bits set like a v4 UUID).
fn project_guid(name: &str) -> String {
    let mut h: u128 = 0x6c62272e07bb014262b821756295c58d;
    for b in name.bytes() {
        h ^= b as u128;
        h = h.wrapping_mul(0x0000000001000000000000000000013B);
    }
    h = (h & !(0xF << 76)) | (0x4 << 76);
    h = (h & !(0x3 << 62)) | (0x2 << 62);
    let s = format!("{h:032x}");
    format!(
        "{}-{}-{}-{}-{}",
        &s[0..8],
        &s[8..12],
        &s[12..16],
        &s[16..20],
        &s[20..32]
    )
}

/// `(FileFunction, FilePolarity)` of the fabrication files by name, for files that carry no attributes themselves.
fn attributes_by_name(
    board: &Board,
    files: &[OutFile],
    names: &GerberNames,
) -> HashMap<String, (String, &'static str)> {
    let mechanical = files.iter().filter_map(|f| {
        let n = names.mechanical_layer(&f.name)?;
        Some((OutLayer::Mechanical(n), f.name.clone()))
    });
    let polarity = |negative: bool| if negative { "Negative" } else { "Positive" };
    let mut m = HashMap::new();
    for (layer, name) in crate::gerber_layers_named(board, names)
        .into_iter()
        .chain(mechanical)
    {
        let (function, negative) = layer_file_attrs(board, layer);
        m.insert(name, (function, polarity(negative)));
    }
    let n = board.copper_count();
    for set in crate::excellon::drill_sets(board) {
        let gerber = gerber_drill::labelled_file_function(&set, n);
        m.insert(gerber_drill::file_name(set.span), (gerber, polarity(false)));
        let excellon = gerber_drill::file_function(set.span, n);
        m.insert(set.span.file_name(), (excellon, polarity(false)));
    }
    m
}

/// Build `<board>.gbrjob` for the given fabrication files (Gerber + drill; other files are ignored).
pub fn gerber_job(board: &Board, files: &[OutFile], opts: &GerberOptions) -> OutFile {
    let mut j = String::with_capacity(4096);
    j.push_str("{\n  \"Header\": {\n    \"GenerationSoftware\": {\n      \"Vendor\": \"Tracetium\",\n      \"Application\": \"tr-out\",\n      \"Version\": ");
    json_str(&mut j, &opts.software_version);
    j.push_str("\n    },\n    \"CreationDate\": ");
    json_str(
        &mut j,
        opts.creation_date
            .as_deref()
            .unwrap_or("1970-01-01T00:00:00Z"),
    );
    j.push_str("\n  },\n  \"GeneralSpecs\": {\n    \"ProjectId\": {\n      \"Name\": ");
    json_str(&mut j, board.name());
    j.push_str(",\n      \"GUID\": ");
    json_str(&mut j, &project_guid(board.name()));
    j.push_str(",\n      \"Revision\": ");
    json_str(&mut j, opts.project_id.as_deref().unwrap_or("1"));
    // Exact-ish extent of the validated profile (the profile layer's edge): the outline flattened at 0.1 µm when it
    // is kept with arcs, else the profile's vertices (a rebuilt profile has straight edges only).
    let prof = crate::regions::board_profile(board);
    let ext: Vec<(i64, i64)> = if prof.outer.iter().any(|v| v.arc.is_some()) {
        board
            .outline()
            .flatten(10)
            .into_iter()
            .map(|p| (nm(p.x), nm(p.y)))
            .collect()
    } else {
        prof.outer.iter().map(|v| (v.p.x, v.p.y)).collect()
    };
    let (mut x0, mut y0, mut x1, mut y1) = (i64::MAX, i64::MAX, i64::MIN, i64::MIN);
    for (x, y) in ext {
        x0 = x0.min(x);
        y0 = y0.min(y);
        x1 = x1.max(x);
        y1 = y1.max(y);
    }
    if x0 > x1 {
        (x0, y0, x1, y1) = (0, 0, 0, 0);
    }
    j.push_str(&format!(
        "\n    }},\n    \"Size\": {{\n      \"X\": {},\n      \"Y\": {}\n    }},\n    \"LayerNumber\": {},\n    \"BoardThickness\": {}\n  }},\n",
        mm(x1 - x0),
        mm(y1 - y0),
        board.copper_count(),
        mm(nm(board.stackup().board_thickness()))
    ));
    j.push_str("  \"FilesAttributes\": [");
    let mut first = true;
    let mut by_name = None;
    for f in files {
        if !opts.names.is_fabrication_file(board, &f.name) {
            continue;
        }
        let (ff, pol) = match file_attributes(&f.bytes) {
            (Some(ff), pol) => (ff, pol),
            (None, _) => {
                let by_name =
                    by_name.get_or_insert_with(|| attributes_by_name(board, files, &opts.names));
                let Some((ff, pol)) = by_name.get(&f.name) else {
                    continue;
                };
                (ff.clone(), Some(pol.to_string()))
            }
        };
        j.push_str(if first { "\n" } else { ",\n" });
        first = false;
        j.push_str("    {\n      \"Path\": ");
        json_str(&mut j, &f.name);
        j.push_str(",\n      \"FileFunction\": ");
        json_str(&mut j, &ff);
        j.push_str(",\n      \"FilePolarity\": ");
        json_str(&mut j, pol.as_deref().unwrap_or("Positive"));
        j.push_str("\n    }");
    }
    j.push_str("\n  ],\n  \"MaterialStackup\": [");
    let mut items: Vec<String> = Vec::new();
    let simple = |t: &str, name: &str| {
        let mut s = String::from("    {\n      \"Type\": ");
        json_str(&mut s, t);
        s.push_str(",\n      \"Name\": ");
        json_str(&mut s, name);
        s.push_str("\n    }");
        s
    };
    items.push(simple("Legend", "Top legend"));
    items.push(simple("SolderMask", "Top solder mask"));
    for e in &board.stackup().entries {
        let mut s = String::from("    {\n      \"Type\": ");
        match e {
            StackEntry::Copper {
                name, thickness, ..
            } => {
                json_str(&mut s, "Copper");
                s.push_str(&format!(
                    ",\n      \"Thickness\": {},\n      \"Name\": ",
                    mm(nm(*thickness))
                ));
                json_str(&mut s, name);
            }
            StackEntry::Dielectric {
                name,
                kind,
                thickness,
                dk,
                df,
                material,
            } => {
                let t = match kind {
                    DielectricKind::SolderMask => "SolderMask",
                    DielectricKind::Overlay => "Legend",
                    _ => "Dielectric",
                };
                json_str(&mut s, t);
                s.push_str(&format!(
                    ",\n      \"Thickness\": {},\n      \"Name\": ",
                    mm(nm(*thickness))
                ));
                json_str(&mut s, name);
                if t == "Dielectric" {
                    s.push_str(",\n      \"Material\": ");
                    json_str(&mut s, material);
                    // a value the board does not have is left out, not written as a number
                    if let Some(dk) = known_dk(*dk) {
                        s.push_str(&format!(",\n      \"DielectricConstant\": {dk}"));
                    }
                    if let Some(df) = known_df(*df) {
                        s.push_str(&format!(",\n      \"LossTangent\": {df}"));
                    }
                }
            }
        }
        s.push_str("\n    }");
        // Mask / legend entries already in the stack replace the generic outer ones.
        if s.contains("\"SolderMask\"") || s.contains("\"Legend\"") {
            continue;
        }
        items.push(s);
    }
    items.push(simple("SolderMask", "Bottom solder mask"));
    items.push(simple("Legend", "Bottom legend"));
    j.push('\n');
    j.push_str(&items.join(",\n"));
    j.push_str("\n  ]\n}\n");
    OutFile {
        name: "fabrication.gbrjob".into(),
        bytes: j.into_bytes(),
        skipped: Vec::new(),
    }
}

#[cfg(test)]
mod t {
    use super::*;

    #[test]
    fn attributes_from_headers() {
        let g = b"G04 x*\n%TF.FileFunction,Copper,L1,Top,Signal*%\n%TF.FilePolarity,Positive*%\n";
        assert_eq!(
            file_attributes(g),
            (Some("Copper,L1,Top,Signal".into()), Some("Positive".into()))
        );
        let d = b"M48\n; #@! TF.FileFunction,Plated,1,2,Blind\n; #@! TF.FilePolarity,Positive\n";
        assert_eq!(file_attributes(d).0.as_deref(), Some("Plated,1,2,Blind"));
    }

    #[test]
    fn guid_format_and_escaping() {
        let g = project_guid("board");
        assert_eq!(g.len(), 36);
        assert_eq!(&g[14..15], "4");
        assert_eq!(g, project_guid("board"));
        assert_ne!(g, project_guid("board2"));
        let mut s = String::new();
        json_str(&mut s, "a\"b\\c\n\u{1}");
        assert_eq!(s, "\"a\\\"b\\\\c\\n\\u0001\"");
    }
}
