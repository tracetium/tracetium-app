//! Q-301 step 3 (R14 phase 2): a footprint file of the other tool's library format (`.kicad_mod`) imported into a
//! footprint library (.PcbLib) of the open project. The file is read by `tr_io_kicad::libfile` (read-only, size
//! capped); the footprint is copied onto a fresh library board with only what the library writer holds – pads, lines /
//! arcs / rectangles on top copper, the top overlay and the two mechanical layers the IPC wizard uses (Mechanical 13 =
//! F.Fab, Mechanical 15 = F.CrtYd) – and written at once (temp file + read-back check + rename, as the wizard's Finish).
//! Everything else (back-side graphics, other layers, texts, filled polygons, 3D models, pads the writer cannot hold)
//! is named in `losses`, never dropped silently. Records a RefEDA opening is UNVERIFIED for (no oracle lane), as for the
//! wizard's new pads.
use crate::project::OpenProject;
use std::path::Path;
use tr_model::pcb::{Expansion, PadShape, PadStack};
use tr_model::units::mm;
use tr_model::{Layer, Point, Side};

/// What an import wrote.
#[derive(Debug, Clone, PartialEq)]
pub struct FootprintImport {
    /// The project document of the library written to.
    pub library: String,
    /// The new footprint's name in the library.
    pub name: String,
    pub pads: usize,
    /// Lines, arcs and rectangle fills written.
    pub lines: usize,
    /// What was read simplified or adapted (one sentence each).
    pub warnings: Vec<String>,
    /// What the library did not take (one sentence each).
    pub losses: Vec<String>,
    /// The line for Messages / the tool's answer.
    pub message: String,
}

/// Why nothing was imported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportError {
    /// The request cannot be done as asked (name taken, library modified in the window, not a project library …).
    Invalid(String),
    /// The file or the library could not be read or written.
    Failed(String),
}

impl std::fmt::Display for ImportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ImportError::Invalid(m) | ImportError::Failed(m) => f.write_str(m),
        }
    }
}

/// Layers the library footprint keeps graphics on (the IPC wizard's layers plus top copper).
fn kept_layer(l: Layer) -> bool {
    matches!(
        l,
        Layer::Copper(0)
            | Layer::Overlay(Side::Top)
            | Layer::Mechanical(13)
            | Layer::Mechanical(15)
    )
}

/// A pad turned by a multiple of 90° with a simple centred shape and a round centred (or no) hole is the same copper
/// unturned with its sizes swapped (90° / 270°) – the form the library writer holds. Other pads are left as they are.
fn unturn(p: &mut tr_model::Pad) {
    let r = p.rotation.rem_euclid(360.0);
    let quarter = (r / 90.0).round();
    if r == 0.0 || (r - quarter * 90.0).abs() > 1e-6 {
        return;
    }
    let swap = quarter as i64 % 2 == 1;
    let simple =
        |s: &PadShape| matches!(s, PadShape::Simple { offset, .. } if *offset == Point::ORIGIN);
    let shapes_ok = match &p.stack {
        PadStack::Smd { shape, .. } => simple(shape),
        PadStack::Through {
            top,
            mid,
            bottom,
            per_layer,
            ..
        } => simple(top) && simple(mid) && simple(bottom) && per_layer.is_empty(),
    };
    let hole_ok = p
        .hole
        .as_ref()
        .is_none_or(|h| h.kind == tr_model::pcb::HoleKind::Round && h.offset == Point::ORIGIN);
    if !shapes_ok || !hole_ok {
        return;
    }
    let turn = |s: &mut PadShape| {
        if let PadShape::Simple { size_x, size_y, .. } = s {
            if swap {
                std::mem::swap(size_x, size_y);
            }
        }
    };
    match &mut p.stack {
        PadStack::Smd { shape, .. } => turn(shape),
        PadStack::Through {
            top, mid, bottom, ..
        } => {
            turn(top);
            turn(mid);
            turn(bottom);
        }
    }
    p.rotation = 0.0;
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

impl OpenProject {
    /// MCP `import_library_items` / step 3 of Q-301: footprint file `path` → new footprint `name` (default: the file's
    /// footprint name) in the project footprint library `library` (a project document). Never overwrites: a name the
    /// library already has is refused. A footprint of that library modified in the window is refused ("save or close
    /// … first"); unmodified open footprints of it are read again after the write. Saved at once – no undo step.
    pub fn import_footprint(
        &mut self,
        path: &Path,
        library: &str,
        name: Option<&str>,
    ) -> Result<FootprintImport, ImportError> {
        let Some(doc) = self
            .project
            .documents
            .iter()
            .map(|d| d.path.clone())
            .find(|d| d.eq_ignore_ascii_case(library))
        else {
            return Err(ImportError::Invalid(format!(
                "{library} is not a document of the project"
            )));
        };
        if !doc.to_ascii_lowercase().ends_with(".pcblib") {
            return Err(ImportError::Invalid(format!(
                "{doc} is not a footprint library (.PcbLib) – footprints are imported only into one"
            )));
        }
        self.import_into(path, doc, None, name)
    }

    /// MCP `import_library_items` in a project without footprint library (Q-301 step 4, R14 §8.2 as Q-300): the
    /// footprint goes into a new library `file_name` (a plain `<name>.PcbLib` in the project folder), which is then
    /// joined to the project. The empty library is only a template in memory – the file is first written with the
    /// footprint in it. An existing file is never overwritten; if the project file cannot take the new document, the
    /// new library is removed again.
    pub fn import_footprint_new_library(
        &mut self,
        path: &Path,
        file_name: &str,
        name: Option<&str>,
    ) -> Result<FootprintImport, ImportError> {
        if self.is_kicad() {
            return Err(ImportError::Invalid("This project format has no PcbLib – add an existing one with Add Existing to Project (add_existing_document)".into()));
        }
        let file = file_name.trim();
        if file.is_empty()
            || file.contains(['/', '\\', ':'])
            || file.starts_with('.')
            || !file.to_ascii_lowercase().ends_with(".pcblib")
        {
            return Err(ImportError::Invalid(format!(
                "Library name {file_name:?}: a plain file name ending in .PcbLib, no folders"
            )));
        }
        let lib_path = self.dir.join(file);
        if std::fs::symlink_metadata(&lib_path).is_ok() {
            return Err(ImportError::Invalid(format!(
                "{} already exists – not overwritten",
                lib_path.display()
            )));
        }
        let template = tr_io_refeda::pcblib::empty_pcblib_bytes().map_err(|e| {
            ImportError::Failed(format!("Not created – {}: {e}", lib_path.display()))
        })?;
        let clean = |p: &Path| {
            let _ = std::fs::remove_file(p.with_extension("PcbLib.new.tmp"));
            let _ = std::fs::remove_file(p);
        };
        let mut r = match self.import_into(
            path,
            file.to_string(),
            Some((lib_path.clone(), template)),
            name,
        ) {
            Ok(r) => r,
            Err(e) => {
                if std::fs::symlink_metadata(&lib_path).is_ok() {
                    clean(&lib_path);
                }
                return Err(e);
            }
        };
        let doc = match self.add_existing(&lib_path) {
            Ok(d) => d,
            Err(e) => {
                clean(&lib_path);
                return Err(ImportError::Failed(format!(
                    "Not created – the project file did not take {file}: {e}"
                )));
            }
        };
        self.fplibs.remove(&doc);
        r.message = r
            .message
            .replacen(&format!(" into {file} "), &format!(" into {doc} "), 1);
        r.message
            .push_str(&format!(" – created {doc} and added it to the project"));
        r.library = doc;
        Ok(r)
    }

    /// The import itself: into the project library `doc`, or (`new` = its path and the empty template) into a library
    /// not yet on the disk.
    fn import_into(
        &mut self,
        path: &Path,
        doc: String,
        new: Option<(std::path::PathBuf, Vec<u8>)>,
        name: Option<&str>,
    ) -> Result<FootprintImport, ImportError> {
        let open_prefix = format!("{}|", doc.to_ascii_lowercase());
        let open: Vec<String> = if new.is_some() {
            Vec::new()
        } else {
            self.boards
                .keys()
                .filter(|k| k.to_ascii_lowercase().starts_with(&open_prefix))
                .cloned()
                .collect()
        };
        if let Some(d) = open.iter().find(|k| self.is_dirty(k)) {
            return Err(ImportError::Invalid(format!(
                "{d} is modified in the window – save or close {doc} first (the import writes the library file at once)"
            )));
        }
        let fp = tr_io_kicad::libfile::read_footprint_file(path)
            .map_err(|e| ImportError::Failed(format!("{}: {e}", path.display())))?;
        let name = name
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .unwrap_or(fp.name.trim())
            .to_string();
        if name.is_empty() || name.chars().count() > 31 || name.contains(['/', '\\', ':', '!']) {
            return Err(ImportError::Invalid(format!(
                "Footprint name {name:?}: 1–31 characters without / \\ : ! – give another name"
            )));
        }
        let taken = match &new {
            Some(_) => false,
            None => match self.load_fplib(&doc) {
                Ok(l) => l.iter().any(|f| f.name.eq_ignore_ascii_case(&name)),
                Err(e) => return Err(ImportError::Failed(e.clone())),
            },
        };
        if taken {
            return Err(ImportError::Invalid(format!(
                "{doc} already has a footprint {name} – nothing written (never overwritten; give another name)"
            )));
        }

        let src = &fp.board;
        let warnings = fp.warnings.clone();
        let mut losses: Vec<String> = Vec::new();
        let mut pads: Vec<tr_model::Pad> = Vec::new();
        let mut unturned = 0usize;
        for p in src.pads().iter() {
            let mut q = p.clone();
            let r = q.rotation;
            unturn(&mut q);
            if q.rotation != r {
                unturned += 1;
            }
            q.net = None;
            pads.push(q);
        }
        let mut warnings = warnings;
        if unturned > 0 {
            warnings.push(format!(
                "{} turned by a multiple of 90° written unturned with the sizes swapped (same copper)",
                plural(unturned, "pad", "pads")
            ));
        }
        // graphics outside the kept layers, by layer
        let stack = src.stackup();
        let mut off: std::collections::BTreeMap<String, usize> = Default::default();
        let mut count_off = |l: Layer| *off.entry(stack.layer_name(l)).or_default() += 1;
        for t in src.tracks().iter().filter(|t| !kept_layer(t.layer)) {
            count_off(t.layer);
        }
        for a in src.arcs().iter().filter(|a| !kept_layer(a.layer)) {
            count_off(a.layer);
        }
        for f in src.fills().iter().filter(|f| !kept_layer(f.layer)) {
            count_off(f.layer);
        }
        for (layer, n) in &off {
            losses.push(format!(
                "{} on {layer} not imported (the library footprint keeps top copper, top overlay, Mechanical 13 and 15)",
                plural(*n, "graphic", "graphics")
            ));
        }
        let regions = src.regions().iter().count();
        if regions > 0 {
            losses.push(format!(
                "{} not imported (the library record of a region is not measured yet)",
                plural(
                    regions,
                    "filled polygon / region",
                    "filled polygons / regions"
                )
            ));
        }
        let texts = src.texts().iter().count();
        if texts > 0 {
            losses.push(format!(
                "{} not imported (reference, value and user texts)",
                plural(texts, "text", "texts")
            ));
        }
        let bodies = src.bodies().iter().count();
        if bodies > 0 {
            losses.push(format!(
                "{} not imported",
                plural(bodies, "3D body", "3D bodies")
            ));
        }
        let vias = src.vias().iter().count();
        if vias > 0 {
            losses.push(format!("{} not imported", plural(vias, "via", "vias")));
        }

        let (lib_path, template) = match new {
            Some(t) => t,
            None => {
                let lib_path = self.resolve(&doc);
                let template = std::fs::read(&lib_path)
                    .map_err(|e| ImportError::Failed(format!("{}: {e}", lib_path.display())))?;
                (lib_path, template)
            }
        };
        let build = |pads: &[tr_model::Pad]| {
            let mut b = tr_model::BoardBuilder::new(2, mm(1.6));
            b.name(&name);
            for p in pads {
                b.add_pad_like(p, p.position, &p.name);
            }
            for t in src.tracks().iter().filter(|t| kept_layer(t.layer)) {
                b.add_track(t.layer, t.start, t.end, t.width, None);
            }
            for a in src.arcs().iter().filter(|a| kept_layer(a.layer)) {
                b.add_arc(
                    a.layer,
                    a.center,
                    a.radius,
                    a.start_angle,
                    a.end_angle,
                    a.width,
                    None,
                );
            }
            for f in src.fills().iter().filter(|f| kept_layer(f.layer)) {
                b.add_fill(f.layer, f.corner1, f.corner2, f.rotation, None);
            }
            b.build()
        };
        // a pad the writer cannot hold: first without its mask / paste override, then left out – each said
        let mut tries = 2 * pads.len() + 1;
        let board = loop {
            let board = build(&pads);
            match tr_io_refeda::pcblib::add_pcblib_footprint_from(
                &template,
                &name,
                &fp.description,
                0,
                &board,
                &lib_path,
            ) {
                Ok(()) => break board,
                Err(tr_io_refeda::Error::NotWritable(m)) if tries > 0 => {
                    tries -= 1;
                    let Some(i) = pads
                        .iter()
                        .position(|p| m.starts_with(&format!("pad {}: ", p.name)))
                    else {
                        return Err(ImportError::Failed(format!(
                            "Not imported – {}: {m}",
                            lib_path.display()
                        )));
                    };
                    let p = &mut pads[i];
                    if p.solder_mask != Expansion::FromRules
                        || p.paste_mask != Expansion::FromRules
                        || p.clearance.is_some()
                    {
                        p.solder_mask = Expansion::FromRules;
                        p.paste_mask = Expansion::FromRules;
                        p.clearance = None;
                        warnings.push(format!(
                            "pad {}: its own solder mask / paste / clearance values not kept – the design rules apply",
                            p.name
                        ));
                    } else {
                        losses.push(format!("{m} – pad not imported"));
                        pads.remove(i);
                    }
                }
                Err(e) => {
                    return Err(ImportError::Failed(format!(
                        "Not imported – {}: {e}",
                        lib_path.display()
                    )))
                }
            }
        };

        self.fplibs.remove(&doc);
        for k in open {
            self.boards.remove(&k);
        }
        if let Ok(l) = self.load_fplib(&doc) {
            if let Some(i) = l.iter().position(|f| f.name == name) {
                self.lib_pick.insert(doc.clone(), i);
            }
        }
        let n_pads = board.pads().iter().count();
        let n_lines = board.tracks().iter().count()
            + board.arcs().iter().count()
            + board.fills().iter().count();
        let file = path
            .file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut message = format!(
            "Imported {name} from {file} into {doc} – {}, {}; saved at once, undo does not take it back",
            plural(n_pads, "pad", "pads"),
            plural(n_lines, "line", "lines")
        );
        if !losses.is_empty() {
            message.push_str(&format!(
                " – {} (see losses)",
                plural(losses.len(), "kind not imported", "kinds not imported")
            ));
        }
        Ok(FootprintImport {
            library: doc,
            name,
            pads: n_pads,
            lines: n_lines,
            warnings,
            losses,
            message,
        })
    }
}
