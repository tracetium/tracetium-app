//! Add New on a KiCad project (QUEUE Q-354): a new board or child sheet is held in memory until its first File ›
//! Save writes it (never over an existing file); the refusals say why a kind cannot be added. Split out of
//! `kicad.rs` (code guideline G23).

use super::*;

impl OpenProject {
    /// Q-354 D0 / D3: why Add New of `kind` is not possible in this KiCad project (`None`: allowed). The project
    /// finds its board by its own name (`<name>.kicad_pcb`, at most one), its libraries in library tables.
    pub(crate) fn kicad_add_new_refusal(&self, kind: crate::adddoc::NewDocKind) -> Option<String> {
        use crate::adddoc::NewDocKind;
        let k = self.kicad.as_ref()?;
        if matches!(kind, NewDocKind::SchLib | NewDocKind::PcbLib) {
            return Some("KiCad libraries live in library tables – not changed here".to_string());
        }
        if k.alone {
            return Some(format!(
                "{} was opened without its .kicad_pro – open the project file to add documents",
                self.file_label()
            ));
        }
        if kind == NewDocKind::Schematic {
            return self.kicad_sheet_refusal();
        }
        let name = self.kicad_board_name();
        let listed = self
            .project
            .documents
            .iter()
            .any(|d| d.path.eq_ignore_ascii_case(&name));
        if listed || self.dir.join(&name).exists() {
            return Some(format!("This KiCad project already has its board {name}"));
        }
        self.kicad_board_version().err()
    }

    /// The one board file a KiCad project finds: `<project name>.kicad_pcb` beside the project file.
    pub(super) fn kicad_board_name(&self) -> String {
        format!("{}.kicad_pcb", self.project.name)
    }

    /// The format a new board of this project is written in: the release band of the root sheet (a 10.0 sheet
    /// gets the 10.0 board, a 7.0 – 9.0 sheet the 7.0 board, which those releases read). A 6.0 root is refused.
    pub(super) fn kicad_board_version(&self) -> Result<u32, String> {
        let root = self
            .kicad
            .as_ref()
            .and_then(|k| k.design.first())
            .and_then(|s| s.file.as_ref().ok());
        let Some(root) = root else {
            return Err(
                "the root sheet could not be read – a new board takes its file version from it"
                    .to_string(),
            );
        };
        let [v7, v10] = tr_io_kicad::blank::BOARD_VERSIONS;
        if root.version >= 20_260_101 {
            Ok(v10)
        } else if root.version >= tr_io_kicad::sch_write::INSTANCES_IN_SYMBOL {
            Ok(v7)
        } else {
            Err(format!(
                "the root sheet is a KiCad 6.0 file (format {}) – a new board needs a newer file version",
                root.version
            ))
        }
    }

    /// Add New › PCB on a KiCad project (Q-354 D3): the blank board `<name>.kicad_pcb` in memory (modified, not on
    /// disk) with the project file's rules, like a board read from disk; returns its document path.
    pub(crate) fn add_new_kicad_board(&mut self) -> Result<String, String> {
        if let Some(e) = self.kicad_add_new_refusal(crate::adddoc::NewDocKind::Pcb) {
            return Err(e);
        }
        let name = self.kicad_board_name();
        let text = tr_io_kicad::blank::board_text(self.kicad_board_version()?)
            .map_err(|e| format!("New PCB: {e}"))?;
        let mut file = tr_io_kicad::pcb_read::read_pcb_bytes(&name, text.into_bytes())
            .map_err(|e| format!("New PCB: {e}"))?;
        let rules = add_project_rules(&self.file, &mut file);
        apply_hidden_nets(&self.file, &mut file.board);
        let bytes = file.doc.write().into_bytes();
        let board = crate::project::LoadedBoard {
            scene: tr_render::board::build_scene(&file.board),
            ed: tr_edit::BoardEditor::new(file.board.clone()),
            scene_rev: 0,
            modified_pours: Default::default(),
            cutout_watch: Default::default(),
            ghost: Vec::new(),
            ghost_meshes: Vec::new(),
            cursor_info: Default::default(),
            route_sizes: Default::default(),
            stats: Default::default(),
        };
        let Some(k) = self.kicad.as_mut() else {
            return Err("New PCB: not a KiCad project".to_string());
        };
        if let Some(r) = rules {
            k.keep_rules(r);
        }
        k.boards.insert(name.clone(), file);
        self.boards.insert(name.clone(), Ok(board));
        self.loads += 1;
        self.project.documents.push(ProjectDoc {
            path: name.clone(),
            kind: DocKind::Pcb,
        });
        self.new_docs.insert(name.clone(), bytes);
        Ok(name)
    }

    /// Q-354 D2 a: why no sheet can be added (the project opened with its project file): no root sheet, a root
    /// that could not be read, or a 6.0 root (its annotation table is not written).
    pub(super) fn kicad_sheet_refusal(&self) -> Option<String> {
        let k = self.kicad.as_ref()?;
        let no_root = || {
            Some(format!(
                "this KiCad project has no root sheet {}.kicad_sch",
                self.project.name
            ))
        };
        if k.root.is_none() {
            return no_root();
        }
        match k.design.first().map(|s| &s.file) {
            None => no_root(),
            Some(Err(e)) => Some(format!("the root sheet could not be read – {e}")),
            Some(Ok(f)) if f.version < tr_io_kicad::sch_write::INSTANCES_IN_SYMBOL => Some(format!(
                "the root sheet is a KiCad 6.0 file (format {}) – adding a sheet needs a newer file version",
                f.version
            )),
            Some(Ok(_)) => None,
        }
    }

    /// Add New › Schematic on a KiCad project (Q-354 D2 b): a blank child sheet `Sheet<n>.kicad_sch` in memory and
    /// its sheet symbol on the root sheet as ONE edit there (one undo step); nothing is written before File › Save.
    pub(crate) fn add_new_kicad_sheet(&mut self) -> Result<String, String> {
        use tr_model::sch::{SchId, SchKind};
        if let Some(e) = self.kicad_add_new_refusal(crate::adddoc::NewDocKind::Schematic) {
            return Err(e);
        }
        let root_doc = self
            .kicad
            .as_ref()
            .and_then(|k| k.design.first())
            .map(|s| s.doc.clone())
            .ok_or("New Schematic: the project has no root sheet")?;
        self.load(&root_doc)
            .map_err(|e| format!("New Schematic: {e}"))?;
        let taken = |n: &str| {
            self.project
                .documents
                .iter()
                .any(|d| d.path.eq_ignore_ascii_case(n))
                || self.resolve(n).exists()
        };
        let name = (1..10_000)
            .map(|n| format!("Sheet{n}.kicad_sch"))
            .find(|n| !taken(n))
            .ok_or("New Schematic: no free sheet name")?;
        let stem = name.trim_end_matches(".kicad_sch").to_string();
        let k = self
            .kicad
            .as_ref()
            .ok_or("New Schematic: not a KiCad project")?;
        let root = k.design[0].file.as_ref().map_err(|e| e.clone())?;
        let version = root.version;
        let added = tr_io_kicad::blank::with_sheet_symbol(root, &self.project.name, &stem, &name)
            .map_err(|e| format!("New Schematic: {e}"))?;
        // the symbol and its two fields as the reader sees them in the root's text with the symbol added
        let seen = tr_io_kicad::sch_read::read_sch_bytes(&root_doc, added.text.into_bytes())
            .map_err(|e| format!("New Schematic: {e}"))?;
        let objs = &seen.sheet.objects;
        let top = objs
            .iter()
            .find(|o| {
                o.kind == SchKind::SheetSymbol
                    && o.props.get("UniqueID") == Some(added.uuid.as_str())
            })
            .ok_or("New Schematic: the new sheet symbol was not read back")?;
        let mut clip = vec![top.clone()];
        clip[0].owner = None;
        clip.extend(objs.iter().filter(|o| o.owner == Some(top.id)).map(|o| {
            let mut c = o.clone();
            c.owner = Some(SchId(0));
            c
        }));
        let text = tr_io_kicad::blank::sheet_text(&tr_io_kicad::sch_write::new_uuid(), version)
            .map_err(|e| format!("New Schematic: {e}"))?;
        let file = tr_io_kicad::sch_read::read_sch_bytes(&name, text.clone().into_bytes())
            .map_err(|e| format!("New Schematic: {e}"))?;
        let path = self.resolve(&name);
        let Some(Ok(ed)) = self.sheets.get_mut(&root_doc) else {
            return Err(format!(
                "New Schematic: {root_doc} is not open as a schematic"
            ));
        };
        ed.paste(
            &clip,
            tr_model::units::Point::default(),
            &format!("Add sheet {stem}"),
        );
        let child = tr_edit::SheetEditor::new(file.sheet.clone());
        let Some(k) = self.kicad.as_mut() else {
            return Err("New Schematic: not a KiCad project".to_string());
        };
        k.design.push(tr_io_kicad::project::DesignSheet {
            doc: name.clone(),
            path,
            file: Ok(file),
            chains: vec![format!("/{}", added.uuid)],
        });
        k.new_links
            .insert(name.clone(), (root_doc, added.uuid.clone()));
        k.placement_names.clear();
        self.sheets.insert(name.clone(), Ok(child));
        self.loads += 1;
        self.project.documents.push(ProjectDoc {
            path: name.clone(),
            kind: DocKind::Schematic,
        });
        self.new_docs.insert(name.clone(), text.into_bytes());
        Ok(name)
    }

    /// Q-354 D2 d: saving a root sheet whose new child sheets are not on disk yet saves each child first (with the
    /// root), so the root on disk never points at a missing file. `None`: `doc` has no such child.
    pub(crate) fn save_new_kicad_children(&mut self, doc: &str) -> Option<Result<String, String>> {
        let mut kids: Vec<String> = self
            .kicad
            .as_ref()?
            .new_links
            .iter()
            .filter(|(_, (root, _))| root == doc)
            .map(|(c, _)| c.clone())
            .collect();
        if kids.is_empty() {
            return None;
        }
        kids.sort();
        let mut out = Vec::new();
        for c in kids {
            match self.save_new_kicad(&c) {
                Ok(m) => out.push(m),
                Err(e) => return Some(Err(e)),
            }
        }
        Some(Ok(out.join("; ")))
    }

    /// Q-354 D2 d / e: the live sheet symbol of a new child sheet on its root (none after an Undo / delete).
    pub(super) fn kicad_link_symbol(
        &self,
        child: &str,
    ) -> Option<(String, Vec<tr_model::sch::SchId>)> {
        let (root, uuid) = self.kicad.as_ref()?.new_links.get(child)?.clone();
        let ids = match self.sheets.get(&root) {
            Some(Ok(ed)) => ed
                .sheet
                .objects
                .iter()
                .filter(|o| {
                    !o.deleted
                        && o.kind == tr_model::sch::SchKind::SheetSymbol
                        && o.props.get("UniqueID") == Some(uuid.as_str())
                })
                .map(|o| o.id)
                .collect(),
            _ => Vec::new(),
        };
        Some((root, ids))
    }

    /// Don't Save of a new child sheet (Q-354 D2 e): its sheet symbol leaves the root as a NEW root edit (one undo
    /// step); every other root edit stays and the root stays modified.
    pub(crate) fn discard_new_kicad_sheet(&mut self, doc: &str) {
        let link = self.kicad_link_symbol(doc);
        if let Some(k) = self.kicad.as_mut() {
            k.design.retain(|s| s.doc != doc);
            k.new_links.remove(doc);
            k.placement_names.clear();
        }
        if let Some((root, ids)) = link {
            if let (false, Some(Ok(ed))) = (ids.is_empty(), self.sheets.get_mut(&root)) {
                ed.delete(&ids, &format!("Remove the sheet symbol of {doc}"));
            }
        }
    }

    /// First save of a new child sheet (Q-354 D2 d), all or nothing: the root must still hold its sheet symbol;
    /// neither file may be held by another program; the child file is created (never over one) and saved, then
    /// the root. Any error after the child file was created removes it again; the child stays not saved (with its
    /// edits) and the root stays modified in memory.
    pub(super) fn save_new_kicad_sheet(&mut self, child: &str) -> Result<String, String> {
        let Some((root, ids)) = self.kicad_link_symbol(child) else {
            return Err(format!("Not saved – {child}: {NOT_YET}"));
        };
        if ids.is_empty() {
            return Err(format!(
                "Not saved – the sheet symbol for {child} was removed from {root} – Undo it, or close {child} without saving"
            ));
        }
        let (cpath, rpath) = (self.resolve(child), self.resolve(&root));
        for (d, p) in [(child, &cpath), (root.as_str(), &rpath)] {
            if let Some(who) = held_elsewhere(p) {
                return Err(held_refusal(d, p, &who));
            }
        }
        let Some(bytes) = self.new_docs.get(child).cloned() else {
            return Err(format!("{child} is not a new document"));
        };
        crate::adddoc::create_new_file(&cpath, &bytes)?;
        self.new_docs.remove(child);
        let link = self.kicad.as_mut().and_then(|k| k.new_links.remove(child));
        let res = self
            .save_kicad_sheet(child)
            .map_err(|e| format!("{e} (step 1 of 2: the new sheet {child})"))
            .and_then(|a| {
                self.save_kicad_sheet(&root)
                    .map(|b| format!("{a}; {b}"))
                    .map_err(|e| format!("{e} (step 2 of 2: the root sheet {root})"))
            });
        match res {
            Ok(m) => Ok(format!("{m}; new sheet of {}", self.file_label())),
            Err(e) => {
                let _ = std::fs::remove_file(&cpath);
                // what the child holds now is what its first save writes (step 1 may have taken its edits in)
                let now = self
                    .kicad
                    .as_ref()
                    .and_then(|k| k.design.iter().find(|s| s.doc == child))
                    .and_then(|s| s.file.as_ref().ok())
                    .map(|f| f.doc.write().into_bytes())
                    .unwrap_or(bytes);
                self.new_docs.insert(child.to_string(), now);
                if let (Some(k), Some(l)) = (self.kicad.as_mut(), link) {
                    k.new_links.insert(child.to_string(), l);
                }
                Err(e)
            }
        }
    }

    /// First save of a document Add New made in a KiCad project (Q-354 D2 c, D3): never through Save As (the
    /// project fixes the name). The blank file is created (never over an existing one), then the document is saved
    /// into it by the KiCad saver; any error removes the created file and the document stays not saved.
    pub(crate) fn save_new_kicad(&mut self, doc: &str) -> Result<String, String> {
        if kicad_ext(doc) == Some("kicad_sch") {
            return self.save_new_kicad_sheet(doc);
        }
        if kicad_ext(doc) != Some("kicad_pcb") {
            return Err(format!("Not saved – {doc}: {NOT_YET}"));
        }
        let path = self.resolve(doc);
        if let Some(who) = held_elsewhere(&path) {
            return Err(held_refusal(doc, &path, &who));
        }
        let Some(bytes) = self.new_docs.get(doc).cloned() else {
            return Err(format!("{doc} is not a new document"));
        };
        crate::adddoc::create_new_file(&path, &bytes)?;
        self.new_docs.remove(doc);
        match self.save_kicad_board(doc) {
            Ok(m) => Ok(format!("{m}; new board of {}", self.file_label())),
            Err(e) => {
                let _ = std::fs::remove_file(&path);
                self.new_docs.insert(doc.to_string(), bytes);
                Err(e)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::*;
    use super::*;

    /// Q-354 D3: a KiCad project without its board gets `<name>.kicad_pcb` by Add New › PCB – in memory until File ›
    /// Save, which writes it without asking for a name; a held name writes nothing, Don't Save leaves no trace.
    #[test]
    fn add_new_board_to_a_kicad_project_without_one() {
        use crate::adddoc::NewDocKind;
        let d = project("addpcb", false);
        std::fs::remove_file(d.join("demo.kicad_pcb")).unwrap();
        let mut p = OpenProject::open(&d.join("demo.kicad_pro")).unwrap();
        assert_eq!(p.add_new_refusal(NewDocKind::Pcb), None);
        assert_eq!(p.add_new_refusal(NewDocKind::Schematic), None);
        let before = snapshot(&d);
        let doc = p.add_new(NewDocKind::Pcb).unwrap();
        assert_eq!(doc, "demo.kicad_pcb");
        assert!(p.is_new(&doc) && p.load_board(&doc).is_ok());
        assert!(
            snapshot(&d) == before,
            "nothing is written before the first save"
        );
        let e = p.add_new_refusal(NewDocKind::Pcb).unwrap();
        assert!(e.contains("already has its board demo.kicad_pcb"), "{e}");
        // Don't Save: the board leaves the project and can be added again
        assert!(p.discard_new(&doc));
        assert!(p.kicad.as_ref().unwrap().boards.is_empty());
        assert_eq!(p.project.documents.len(), 2);
        let doc = p.add_new(NewDocKind::Pcb).unwrap();
        // the other program holds the name: refused, nothing on disk, still not saved
        let lock = d.join("~demo.kicad_pcb.lck");
        std::fs::write(&lock, r#"{"hostname":"otherpc","username":"alice"}"#).unwrap();
        let e = p.save(&doc).unwrap_err();
        assert!(e.contains("otherpc"), "{e}");
        assert!(!d.join(&doc).exists() && p.is_new(&doc));
        std::fs::remove_file(&lock).unwrap();
        let line = p.save(&doc).unwrap();
        assert!(line.contains("new board of demo.kicad_pro"), "{line}");
        assert!(!p.is_new(&doc) && !p.is_dirty(&doc));
        let text = std::fs::read_to_string(d.join(&doc)).unwrap();
        assert!(
            text.contains("(version 20221018)"),
            "the 7.0 board of a 7.0 root"
        );
        // reopened, the project lists and reads its board
        let mut q = OpenProject::open(&d.join("demo.kicad_pro")).unwrap();
        assert!(q.project.documents.iter().any(|x| x.path == doc));
        assert!(q.load_board(&doc).is_ok());
        // a second Add New is refused now that the file is there
        assert!(q.add_new(NewDocKind::Pcb).is_err());
    }

    /// Q-354 D3 gates: a sheet opened without its project file, and a 6.0 root sheet, get no new board.
    #[test]
    fn add_new_board_refusals() {
        use crate::adddoc::NewDocKind;
        let d = project("addpcbno", false);
        std::fs::remove_file(d.join("demo.kicad_pcb")).unwrap();
        let mut p = OpenProject::open(&d.join("demo.kicad_pro")).unwrap();
        p.kicad.as_mut().unwrap().design[0]
            .file
            .as_mut()
            .unwrap()
            .version = 20_211_123;
        let e = p.add_new(NewDocKind::Pcb).unwrap_err();
        assert!(e.contains("KiCad 6.0 file"), "{e}");
        std::fs::remove_file(d.join("demo.kicad_pro")).unwrap();
        let p = OpenProject::open(&d.join("demo.kicad_sch")).unwrap();
        let e = p.add_new_refusal(NewDocKind::Pcb).unwrap();
        assert!(e.contains("opened without its .kicad_pro"), "{e}");
        assert!(snapshot(&d).iter().all(|(f, _)| !f.ends_with(".kicad_pcb")));
    }

    /// The live sheet symbols of `root` whose Sheetfile field names `file`.
    pub(super) fn symbols_for(p: &mut OpenProject, root: &str, file: &str) -> usize {
        use tr_model::sch::SchKind;
        let ed = p.editor(root).unwrap();
        let objs = &ed.sheet.objects;
        objs.iter()
            .filter(|o| o.kind == SchKind::SheetSymbol && !o.deleted)
            .filter(|o| {
                objs.iter().any(|c| {
                    c.owner == Some(o.id) && c.kind == SchKind::SheetFileName && c.text == file
                })
            })
            .count()
    }

    /// Q-354 D2: Add New › Schematic puts a blank child sheet and its sheet symbol on the root (one undo step) in
    /// memory; File › Save of the child writes both files without a name window; reopened, the project lists it.
    #[test]
    fn add_new_sheet_saved_with_its_root_and_reopened() {
        use crate::adddoc::NewDocKind;
        for crlf in [false, true] {
            let d = project(&format!("addsch{crlf}"), crlf);
            let mut p = OpenProject::open(&d.join("demo.kicad_pro")).unwrap();
            let before = snapshot(&d);
            let doc = p.add_new(NewDocKind::Schematic).unwrap();
            assert_eq!(doc, "Sheet1.kicad_sch");
            assert!(p.is_new(&doc) && p.is_dirty("demo.kicad_sch"));
            assert_eq!(symbols_for(&mut p, "demo.kicad_sch", &doc), 1);
            assert_eq!(
                p.editor("demo.kicad_sch").unwrap().undo_label(),
                Some("Add sheet Sheet1")
            );
            assert!(snapshot(&d) == before, "nothing on disk before the save");
            assert!(p.load(&doc).is_ok());
            let line = p.save(&doc).unwrap();
            assert!(line.contains("new sheet of demo.kicad_pro"), "{line}");
            assert!(!p.is_new(&doc) && !p.is_dirty(&doc) && !p.is_dirty("demo.kicad_sch"));
            let root = std::fs::read_to_string(d.join("demo.kicad_sch")).unwrap();
            assert!(
                root.contains("Sheet1.kicad_sch"),
                "the root names the child"
            );
            assert_eq!(root.contains("\r\n"), crlf, "line ends kept");
            assert!(d.join(&doc).is_file());
            let q = OpenProject::open(&d.join("demo.kicad_pro")).unwrap();
            assert!(q.project.documents.iter().any(|x| x.path == doc));
            let k = q.kicad.as_ref().unwrap();
            let ds = k.design.iter().find(|s| s.doc == doc).unwrap();
            assert!(ds.file.is_ok() && ds.chains.len() == 1, "{:?}", ds.chains);
            // a second sheet gets the next free name
            let mut q = q;
            assert_eq!(
                q.add_new(NewDocKind::Schematic).unwrap(),
                "Sheet2.kicad_sch"
            );
        }
    }

    /// Q-354 D2 d: saving the root saves its new child first; a held root writes nothing; an undone sheet symbol
    /// refuses the child's save with the way out.
    #[test]
    fn add_new_sheet_root_save_lock_and_undo() {
        use crate::adddoc::NewDocKind;
        let d = project("addschroot", false);
        let mut p = OpenProject::open(&d.join("demo.kicad_pro")).unwrap();
        let doc = p.add_new(NewDocKind::Schematic).unwrap();
        // the other program holds the root: nothing new on disk, still not saved
        let lock = d.join("~demo.kicad_sch.lck");
        std::fs::write(&lock, r#"{"hostname":"otherpc","username":"alice"}"#).unwrap();
        let before = snapshot(&d);
        let e = p.save(&doc).unwrap_err();
        assert!(e.contains("otherpc"), "{e}");
        let e = p.save("demo.kicad_sch").unwrap_err();
        assert!(e.contains("otherpc"), "{e}");
        assert!(snapshot(&d) == before && p.is_new(&doc));
        std::fs::remove_file(&lock).unwrap();
        // Undo of the insert on the root: the child stays, its save is refused
        assert!(p.editor("demo.kicad_sch").unwrap().undo());
        let e = p.save(&doc).unwrap_err();
        assert!(
            e.contains("was removed from demo.kicad_sch – Undo it, or close Sheet1.kicad_sch without saving"),
            "{e}"
        );
        assert!(!d.join(&doc).exists());
        assert!(p.editor("demo.kicad_sch").unwrap().redo());
        // File › Save of the root saves the child first
        let line = p.save("demo.kicad_sch").unwrap();
        assert!(line.contains("new sheet of"), "{line}");
        assert!(d.join(&doc).is_file() && !p.is_new(&doc));
        assert!(std::fs::read_to_string(d.join("demo.kicad_sch"))
            .unwrap()
            .contains("Sheet1.kicad_sch"));
    }

    /// Q-354 D2 e: Don't Save of a new child removes its sheet symbol as a new root edit; another new sheet's
    /// symbol (another root edit) stays and the root stays modified.
    #[test]
    fn add_new_sheet_dont_save() {
        use crate::adddoc::NewDocKind;
        let d = project("addschno", false);
        let before = snapshot(&d);
        let mut p = OpenProject::open(&d.join("demo.kicad_pro")).unwrap();
        let one = p.add_new(NewDocKind::Schematic).unwrap();
        let two = p.add_new(NewDocKind::Schematic).unwrap();
        assert_eq!(two, "Sheet2.kicad_sch");
        assert!(p.discard_new(&two));
        assert_eq!(symbols_for(&mut p, "demo.kicad_sch", &two), 0);
        assert_eq!(symbols_for(&mut p, "demo.kicad_sch", &one), 1);
        assert!(p.is_dirty("demo.kicad_sch"));
        let k = p.kicad.as_ref().unwrap();
        assert!(!k.design.iter().any(|s| s.doc == two) && !k.new_links.contains_key(&two));
        assert!(!p.project.documents.iter().any(|x| x.path == two));
        assert!(snapshot(&d) == before);
    }

    /// Q-354 D2 a: no sheet for a sheet opened without its project file, a project without its root sheet, a 6.0
    /// root.
    #[test]
    fn add_new_sheet_refusals() {
        use crate::adddoc::NewDocKind;
        let d = project("addschrefuse", false);
        let mut p = OpenProject::open(&d.join("demo.kicad_pro")).unwrap();
        p.kicad.as_mut().unwrap().design[0]
            .file
            .as_mut()
            .unwrap()
            .version = 20_211_123;
        let e = p.add_new(NewDocKind::Schematic).unwrap_err();
        assert!(e.contains("KiCad 6.0 file"), "{e}");
        let p = OpenProject::open(&d.join("demo.kicad_sch")).unwrap();
        let e = p.add_new_refusal(NewDocKind::Schematic).unwrap();
        assert!(e.contains("opened without its .kicad_pro"), "{e}");
        std::fs::remove_file(d.join("demo.kicad_sch")).unwrap();
        let p = OpenProject::open(&d.join("demo.kicad_pro")).unwrap();
        let e = p.add_new_refusal(NewDocKind::Schematic).unwrap();
        assert_eq!(e, "this KiCad project has no root sheet demo.kicad_sch");
    }
}
