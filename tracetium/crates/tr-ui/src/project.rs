//! Open project state: document list, loaded sheets, per-document views.

use tr_io_refeda::library_name::same_name;
use tr_model::sch::{DocKind, Project, SchKind, Sheet};
use tr_render::View;

/// A board document in memory.
pub struct LoadedBoard {
    /// The board with its undo history (`ed.board` = current model).
    pub ed: tr_edit::BoardEditor,
    pub scene: tr_render::board::BoardScene,
    /// `ed.revision` the scene was built from (rebuilt when the model changed).
    pub scene_rev: u64,
    pub stats: tr_io_refeda::pcbdoc::PcbReadStats,
    /// Pours edited since their last pour (Q-043 spec §4.2: Repour Modified) – session state, filled only while
    /// Tools › PCB Preferences › Repour Polygons After Modification is off; an undo does not take a pour out.
    pub modified_pours: std::collections::BTreeSet<tr_model::PolygonId>,
    /// The cutout regions as the cutout watch last saw them (Q-053: the pours around a changed cutout are poured
    /// again in the step that changed it – [`crate::pour_edit::watch_cutouts`]).
    pub cutout_watch: crate::pour_edit::CutoutWatch,
    /// The pours drawn ghosted now (Q-099: a handle of the pour is held, or the pour is being moved) – their copper
    /// is left out of `scene` and kept in `ghost_meshes`, drawn at 30 %.
    pub ghost: Vec<tr_model::PolygonId>,
    pub ghost_meshes: Vec<tr_render::board::LayerMesh>,
    /// The data at the pointer (Q-495).
    pub cursor_info: crate::cursor_info::CursorInfo,
    /// The track and via sizes chosen for Interactive Routing, kept while the board is open.
    pub route_sizes: crate::route::RouteSizes,
}

impl LoadedBoard {
    pub fn board(&self) -> &tr_model::Board {
        &self.ed.board
    }
    /// `scene` when it shows the board as it is, with every pour in it.
    pub fn whole_scene(&self) -> Option<&tr_render::board::BoardScene> {
        (self.scene_rev == self.ed.revision && self.ghost.is_empty()).then_some(&self.scene)
    }
    /// Rebuild the tessellated scene after a model change.
    pub fn refresh(&mut self) {
        if self.scene_rev != self.ed.revision {
            self.rebuild_scene();
        }
    }
    fn rebuild_scene(&mut self) {
        // pours the edit left alone keep their triangles: cutting a large one again takes seconds
        (self.scene, self.ghost_meshes) = tr_render::board::rebuild_scene(
            &self.ed.board,
            &self.ghost,
            &self.scene,
            &self.ghost_meshes,
        );
        self.scene_rev = self.ed.revision;
    }
    /// Say which pours are drawn ghosted from now on (an empty list = none); the scene follows at once.
    pub fn set_ghost(&mut self, ids: Vec<tr_model::PolygonId>) {
        if self.ghost != ids || self.scene_rev != self.ed.revision {
            self.ghost = ids;
            self.rebuild_scene();
        }
    }
}
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub struct OpenProject {
    pub file: PathBuf,
    pub dir: PathBuf,
    pub project: Project,
    /// D-080 (Q-163): the project file names a managed project of a Workspace (see [`crate::wslink`]).
    pub workspace_linked: bool,
    /// D-080: the warning before the first save of this session was shown (or answered by an MCP save).
    pub workspace_save_warned: bool,
    /// Q-236 (D-129): the schematic / PCB editor beta warning was emitted to Messages (or returned by an MCP tool) in
    /// this project session.
    pub editor_beta_warned: bool,
    /// Q-236 (D-129): the non-modal beta notice overlay strip on the schematic / PCB canvas was dismissed in this
    /// project session.
    pub editor_beta_banner_dismissed: bool,
    /// Q-353 (D3 b): the Description typed in Create Project – session only, never written (no `.PrjPcb` key for it
    /// is known, reviews/Q-353.keys.md).
    pub description: String,
    /// Loaded sheets (with their undo history) by document path (as written in the project); `Err` = load error text.
    pub sheets: HashMap<String, Result<tr_edit::SheetEditor, String>>,
    /// Sheets whose Messages line about objects shown as placeholders was already written (Q-227: once per sheet
    /// and project open, whoever loaded the sheet first).
    pub unsupported_said: std::collections::HashSet<String>,
    /// What the readers could not use of the libraries and sheet images (Q-250).
    pub reader_notes: crate::reader_notes::ReaderNotes,
    /// Selected top-level objects per sheet document.
    pub selection: HashMap<String, Vec<tr_model::sch::SchId>>,
    /// Loaded boards (model + tessellated scene + read statistics) by document path.
    pub boards: HashMap<String, Result<LoadedBoard, String>>,
    /// View per document (None until first shown → fit to sheet).
    pub views: HashMap<String, View>,
    /// Layer visibility / active layer per board document.
    pub layers: HashMap<String, LayerState>,
    /// Selected objects per board document (components, free primitives).
    pub board_selection: HashMap<String, Vec<tr_model::ObjectId>>,
    /// Selected dimensions per board document (UX baseline gap 8e): (dimension count when selected, indices into
    /// `Board::dimensions`). Dimensions have no object id; a changed count (delete / undo / add) drops the selection.
    pub board_dim_selection: HashMap<String, (usize, Vec<usize>)>,
    /// Loaded schematic libraries by document path (R5), selected component per library, name filter.
    pub libs: HashMap<String, Result<Vec<tr_io_refeda::schlib::LibComponent>, String>>,
    pub lib_pick: HashMap<String, usize>,
    pub lib_filter: HashMap<String, String>,
    /// Library tab: component waiting for the "Confirm Delete" click (R5).
    pub lib_delete_pending: HashMap<String, String>,
    /// Loaded footprint libraries (PcbLib / IntLib) by document path (R5 slice 2).
    pub fplibs: HashMap<String, Result<Vec<tr_io_refeda::pcblib::LibFootprint>, String>>,
    /// IntLib tabs showing the schematic symbols (true) instead of the footprints.
    pub intlib_symbols: HashMap<String, bool>,
    /// Loaded OutJobs by document path (R4; enabled flags editable in memory).
    pub outjobs: HashMap<String, Result<tr_io_refeda::outjob::OutJob, String>>,
    /// Board 3D view state per board document (layer bar 2D / 3D, View › 3D Layout Mode, keys 2 / 3).
    pub view3d: HashMap<String, crate::view3d::View3d>,
    /// What the current variant leaves out of the 3D views (Q-494).
    pub left_out: crate::variants::LeftOut,
    /// Documents from Add New to Project that were never saved (QUEUE Q-012): the blank file bytes, written at the
    /// first save (see [`crate::adddoc`]).
    pub new_docs: HashMap<String, Vec<u8>>,
    /// Last design rule check result per board document (Q-041 phase 5): Messages rows, violation markers,
    /// "Run again". Session state; Tools › Reset Error Markers forgets it.
    pub drc: HashMap<String, crate::drc_dialog::LastDrc>,
    /// Last DFM check result per board document (QUEUE Q-118): Messages rows and markers. Session state; Tools ›
    /// Reset DFM Markers forgets it.
    pub dfm: HashMap<String, crate::dfm::LastDfm>,
    /// Online design rule check per loaded board (Q-041 phase 7) – only while Tools › PCB Preferences › Online
    /// DRC is on. Session state.
    pub online: HashMap<String, crate::online_drc::OnlineBoard>,
    /// Online checks of large boards running on a worker thread (first check or rebuild, Q-074). Session state.
    pub online_jobs: HashMap<String, crate::online_drc::OnlineJob>,
    /// Boards with at least this many copper objects get their online first check and rebuilds on a worker
    /// thread ([`crate::online_drc::WORKER_OBJECTS`]; tests set 0 to take the worker path on small boards).
    pub online_worker_min: usize,
    /// Worker runs started so far (tests, status).
    pub online_jobs_started: u64,
    /// Connection lines and net highlight per board that was shown (Q-045). Session state.
    pub connections: HashMap<String, crate::connections::BoardConnections>,
    /// View › Connections command waiting for a click, and its name prompt.
    pub conn_ui: crate::connections::ConnUi,
    /// Set for a native KiCad project (Q-094): the sheet files with their lossless trees. See [`crate::kicad`].
    /// Masked / dimmed Find Similar Objects or Filter results per document (Q-097). Session state.
    pub result_filter: HashMap<String, crate::find_similar::ResultFilter>,
    pub kicad: Option<crate::kicad::KicadProject>,
    /// The view configuration's connection-line options every new layer state starts with (Q-123; the app's
    /// [`crate::TracetiumApp::conn_prefs`] when the project was opened, then every change in View Configuration).
    pub conn_defaults: crate::connections::ConnPrefs,
    /// How many times a sheet or a board was read into `sheets` / `boards`: a document read again starts at the edit
    /// revision it had before, so its revision alone does not tell the two apart (Q-233). Changed project options count
    /// too.
    pub loads: u64,
    /// The sheet ↔ board mapping made last (Q-233, [`crate::cross_map`]). Session state.
    pub cross: crate::cross_map::CrossCache,
    /// What Cross Select Mode has carried over ([`crate::cross_select`]). Session state.
    pub(crate) cross_seen: Option<crate::cross_select::Seen>,
    /// Boards read again after a save, for what the application itself keeps by id ([`crate::new_ids`]).
    pub(crate) moved_ids: Vec<(String, std::sync::Arc<crate::new_ids::NewIds>)>,
    /// The colours of nets set with View › Set Net Colors ([`crate::net_colours`]). Session state, never in a file.
    pub net_colours: crate::net_colours::NetColours,
    /// The net highlighted on the sheets ([`crate::net_highlight`]).
    pub net_highlight: crate::net_highlight::NetHighlight,
}

/// Board view layer state (RefEDA: layer tabs at the bottom, View Configuration panel, single-layer mode Shift+S).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LayerState {
    pub hidden: std::collections::BTreeSet<tr_model::Layer>,
    /// Active layer (the selected tab) – drawn on top.
    pub current: Option<tr_model::Layer>,
    /// Single-layer mode: only the active layer is drawn.
    pub single: bool,
    /// Layer set picked in the layer bar (None = the start view).
    pub set: Option<LayerSet>,
    /// View Configuration › All Connections in Single Layer Mode (Q-093): single-layer mode keeps every
    /// connection line instead of only those with an end on the active layer.
    pub all_connections_single: bool,
    /// View Configuration › Connection Lines system colour (RGB; None = the default) – the colour of nets that
    /// have no colour of their own.
    pub connection_color: Option<[u8; 3]>,
}

/// RefEDA's built-in layer sets (layer bar › layer-set picker, BRAND.md §5 "PCB layer-set picker").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerSet {
    All,
    Signal,
    Plane,
    NonSignal,
    Mechanical,
}

impl LayerSet {
    pub const ALL: [LayerSet; 5] = [
        LayerSet::All,
        LayerSet::Signal,
        LayerSet::Plane,
        LayerSet::NonSignal,
        LayerSet::Mechanical,
    ];
    pub fn name(self) -> &'static str {
        match self {
            LayerSet::All => "All Layers",
            LayerSet::Signal => "Signal Layers",
            LayerSet::Plane => "Plane Layers",
            LayerSet::NonSignal => "NonSignal Layers",
            LayerSet::Mechanical => "Mechanical Layers",
        }
    }
    /// Whether `l` belongs to the set (copper kinds from the stack-up; Multi-Layer goes with the copper sets).
    pub fn contains(self, l: tr_model::Layer, stack: &tr_model::Stackup) -> bool {
        use tr_model::Layer as L;
        let plane = |i: u8| stack.copper_kind(i) == Some(tr_model::CopperKind::Plane);
        match self {
            LayerSet::All => true,
            LayerSet::Signal => matches!(l, L::Copper(i) if !plane(i)) || l == L::MultiLayer,
            LayerSet::Plane => matches!(l, L::Copper(i) if plane(i)) || l == L::MultiLayer,
            LayerSet::NonSignal => !matches!(l, L::Copper(_) | L::Mechanical(_)),
            LayerSet::Mechanical => matches!(l, L::Mechanical(_)),
        }
    }
}

impl LayerState {
    /// Initial state: paste / mask / drill layers hidden (2D default), active = first copper layer.
    pub fn for_layers(present: &[tr_model::Layer]) -> LayerState {
        LayerState {
            hidden: present
                .iter()
                .copied()
                .filter(|l| !tr_render::board::visible_by_default(*l))
                .collect(),
            current: present.iter().copied().find(|l| l.is_copper()),
            single: false,
            set: None,
            all_connections_single: false,
            connection_color: None,
        }
    }

    /// The state with the view configuration's connection-line options (Q-123).
    pub fn with_conn(mut self, c: crate::connections::ConnPrefs) -> LayerState {
        self.set_conn(c);
        self
    }

    pub fn set_conn(&mut self, c: crate::connections::ConnPrefs) {
        self.all_connections_single = c.all_connections_single;
        self.connection_color = c.connection_color;
    }

    /// The connection-line options of this state.
    pub fn conn(&self) -> crate::connections::ConnPrefs {
        crate::connections::ConnPrefs {
            all_connections_single: self.all_connections_single,
            connection_color: self.connection_color,
        }
    }

    /// How the connection lines are drawn in this layer state (Q-093).
    pub fn line_look(&self) -> crate::connections::LineLook {
        let mut look = crate::connections::LineLook::default();
        if let Some([r, g, b]) = self.connection_color {
            look.system = egui::Color32::from_rgb(r, g, b);
        }
        if self.single && !self.all_connections_single {
            look.single_layer = Some(match self.current {
                Some(tr_model::Layer::Copper(i)) => Some(i),
                _ => None,
            });
        }
        look
    }

    /// Show exactly the present layers of `set`; the active layer moves to the first shown copper layer (else the
    /// first shown layer) when it is not in the set.
    pub fn apply_set(
        &mut self,
        set: LayerSet,
        present: &[tr_model::Layer],
        stack: &tr_model::Stackup,
    ) {
        self.hidden = present
            .iter()
            .copied()
            .filter(|l| !set.contains(*l, stack))
            .collect();
        self.set = Some(set);
        if self.current.is_none_or(|c| self.hidden.contains(&c)) {
            let shown: Vec<_> = present
                .iter()
                .copied()
                .filter(|l| !self.hidden.contains(l))
                .collect();
            self.current = shown
                .iter()
                .copied()
                .find(|l| l.is_copper())
                .or_else(|| shown.first().copied());
        }
    }
    pub fn is_visible(&self, l: tr_model::Layer) -> bool {
        if self.single {
            return Some(l) == self.current;
        }
        !self.hidden.contains(&l)
    }
    /// Next (`step` = 1) or previous (-1) visible layer tab becomes active (RefEDA: numpad + / -).
    pub fn cycle(&mut self, present: &[tr_model::Layer], step: i32) {
        let vis: Vec<_> = present
            .iter()
            .copied()
            .filter(|l| !self.hidden.contains(l))
            .collect();
        if vis.is_empty() {
            return;
        }
        let i = self
            .current
            .and_then(|c| vis.iter().position(|l| *l == c))
            .unwrap_or(0) as i32;
        let n = vis.len() as i32;
        self.current = Some(vis[((i + step).rem_euclid(n)) as usize]);
    }
}

impl OpenProject {
    pub fn open(file: &Path) -> Result<OpenProject, String> {
        // Q-207: a path relative to the working directory (`tracetium work/Demo.PrjPcb`, a relative path typed
        // into Open Project by Path…) is made absolute once, here: the project folder is the base of every
        // document, library and output path, and a relative base was joined twice (the library tables of a
        // native project) or read as lying inside any other folder (the MCP folder check). An absolute path
        // is taken exactly as given.
        let absolute;
        let file = if file.is_relative() {
            absolute = std::path::absolute(file).unwrap_or_else(|_| file.to_path_buf());
            absolute.as_path()
        } else {
            file
        };
        let (project, kicad) = if crate::kicad::is_kicad_file(file) {
            let (p, k) = crate::kicad::open(file)?;
            (p, Some(k))
        } else {
            let p = tr_io_refeda::project::read_prjpcb(file).map_err(|e| match e {
                tr_io_refeda::Error::Io(io) => crate::open_input::readable_io_error(&io, file),
                other => format!(
                    "{}: {}",
                    file.display(),
                    crate::open_input::strip_os_error(&other.to_string())
                ),
            })?;
            (p, None)
        };
        let workspace_linked = kicad.is_none() && crate::wslink::linked_file(file);
        Ok(OpenProject {
            file: file.to_path_buf(),
            dir: file.parent().map(Path::to_path_buf).unwrap_or_default(),
            project,
            workspace_linked,
            workspace_save_warned: false,
            editor_beta_warned: false,
            editor_beta_banner_dismissed: false,
            description: String::new(),
            sheets: HashMap::new(),
            unsupported_said: Default::default(),
            reader_notes: Default::default(),
            boards: HashMap::new(),
            views: HashMap::new(),
            layers: HashMap::new(),
            selection: HashMap::new(),
            board_selection: HashMap::new(),
            board_dim_selection: HashMap::new(),
            result_filter: HashMap::new(),
            libs: HashMap::new(),
            lib_pick: HashMap::new(),
            lib_delete_pending: HashMap::new(),
            lib_filter: HashMap::new(),
            fplibs: HashMap::new(),
            intlib_symbols: HashMap::new(),
            outjobs: HashMap::new(),
            view3d: HashMap::new(),
            left_out: Default::default(),
            new_docs: HashMap::new(),
            drc: HashMap::new(),
            dfm: HashMap::new(),
            online: HashMap::new(),
            online_jobs: HashMap::new(),
            online_worker_min: crate::online_drc::WORKER_OBJECTS,
            online_jobs_started: 0,
            connections: HashMap::new(),
            conn_ui: Default::default(),
            conn_defaults: Default::default(),
            loads: 0,
            moved_ids: Vec::new(),
            cross: Default::default(),
            cross_seen: None,
            net_colours: Default::default(),
            net_highlight: Default::default(),
            kicad,
        })
    }

    /// Resolve a document path (project-relative, backslashes) on disk.
    pub fn resolve(&self, doc: &str) -> PathBuf {
        // a document outside the project folder on another drive is kept with its absolute path (Add Existing)
        if Path::new(doc).is_absolute() {
            return PathBuf::from(doc);
        }
        let rel: PathBuf = doc.split(['\\', '/']).collect();
        self.dir.join(rel)
    }

    pub fn kind(&self, doc: &str) -> DocKind {
        if lib_component_key(doc).is_some() {
            return DocKind::Schematic;
        }
        if footprint_key(doc).is_some() {
            return DocKind::Pcb;
        }
        self.project
            .documents
            .iter()
            .find(|d| d.path == doc)
            .map(|d| d.kind)
            .unwrap_or(tr_io_refeda::project::kind_of(doc))
    }

    /// Load a schematic document if not loaded yet.
    pub fn load(&mut self, doc: &str) -> Result<&Sheet, String> {
        if !self.sheets.contains_key(doc) {
            self.loads += 1;
            if let Some((lib, name)) = lib_component_key(doc) {
                // a library component opened for editing (R5): its symbol as a sheet
                let r = match self.load_lib(lib) {
                    Ok(l) => l
                        .iter()
                        .find(|c| c.name == name)
                        .map(|c| tr_edit::SheetEditor::new(lib_component_sheet(c)))
                        .ok_or_else(|| format!("{lib}: no component {name}")),
                    Err(e) => Err(e.clone()),
                };
                self.sheets.insert(doc.to_string(), r);
                return match &self.sheets[doc] {
                    Ok(e) => Ok(&e.sheet),
                    Err(e) => Err(e.clone()),
                };
            }
            let path = self.resolve(doc);
            let r = match &self.kicad {
                Some(k) => k.sheet(doc).map(tr_edit::SheetEditor::new),
                None => tr_io_refeda::schdoc::read_schdoc_reported(&path)
                    .map(|(sheet, notes)| {
                        let part = crate::reader_notes::Part::Harness;
                        self.reader_notes.add(&path, part, notes);
                        tr_edit::SheetEditor::new(sheet)
                    })
                    .map_err(|e| format!("{}: {e}", path.display())),
            };
            self.sheets.insert(doc.to_string(), r);
        }
        match &self.sheets[doc] {
            Ok(e) => Ok(&e.sheet),
            Err(e) => Err(e.clone()),
        }
    }

    /// The editor of a loaded sheet.
    pub fn editor(&mut self, doc: &str) -> Option<&mut tr_edit::SheetEditor> {
        self.sheets.get_mut(doc).and_then(|r| r.as_mut().ok())
    }

    /// Unsaved changes in a document.
    pub fn is_dirty(&self, doc: &str) -> bool {
        self.new_docs.contains_key(doc)
            || matches!(self.sheets.get(doc), Some(Ok(e)) if e.is_dirty())
            || matches!(self.boards.get(doc), Some(Ok(b)) if b.ed.is_dirty())
    }

    /// File › Save has something to write for a document: its changes, or what every save repairs in a board file of an
    /// earlier version ([`tr_io_refeda::pcbdoc::PcbReadStats::repaired_by_save`]; the board is not modified by that).
    pub fn can_save(&self, doc: &str) -> bool {
        self.is_dirty(doc)
            || matches!(self.boards.get(doc), Some(Ok(b)) if b.stats.repaired_by_save)
    }

    /// The selected dimensions of a board document that are still valid (see [`Project::board_dim_selection`]).
    pub fn dim_selection(&self, doc: &str) -> Vec<usize> {
        let n = match self.boards.get(doc) {
            Some(Ok(lb)) => lb.ed.board.dimensions().len(),
            _ => return Vec::new(),
        };
        dims_valid(&self.board_dim_selection, doc, n)
    }

    /// The editor of a loaded board.
    pub fn board_editor(&mut self, doc: &str) -> Option<&mut tr_edit::BoardEditor> {
        self.boards
            .get_mut(doc)
            .and_then(|r| r.as_mut().ok())
            .map(|b| &mut b.ed)
    }

    /// File › Save for a board: the changed objects' records are patched in a copy of the file on disk (PcbDoc
    /// writer v1 – moves / rotations, added and deleted tracks / vias), replaced atomically. After a save with added
    /// or deleted records the board is re-read from the file (object ids follow the file order) and the undo
    /// history starts again – writer v1 limitation.
    pub fn save_board(&mut self, doc: &str) -> Result<String, String> {
        if self.is_kicad() && crate::kicad::kicad_ext(doc) == Some("kicad_pcb") {
            return self.save_kicad_board(doc);
        }
        if let Some(e) = self.kicad_refusal(Some(doc)) {
            return Err(e);
        }
        if let Some((lib, name)) = footprint_key(doc) {
            let (lib, name) = (lib.to_string(), name.to_string());
            return self.save_footprint(doc, &lib, &name);
        }
        let path = self.resolve(doc);
        let Some(Ok(lb)) = self.boards.get_mut(doc) else {
            return Err(format!("{doc} is not open as a board"));
        };
        let template = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let st = tr_io_refeda::pcbwrite::write_pcbdoc(
            &crate::polyops::file_form(&lb.ed.board)
                .map_err(|e| format!("Not saved – {e}"))?
                .unwrap_or_else(|| lb.ed.board.clone()),
            &template,
            &path,
        )
        .map_err(|e| format!("Not saved – {}: {e}", path.display()))?;
        if st.structural() {
            let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let (board, rs) =
                tr_io_refeda::pcbdoc::read_pcbdoc_bytes(lb.ed.board.name(), &bytes)
                    .map_err(|e| format!("re-read after save – {}: {e}", path.display()))?;
            let ids = crate::new_ids::read_again(lb, board);
            lb.stats = rs;
            self.follow_new_ids(doc, ids);
            return Ok(format!(
                "Saved {} ({} objects changed, {} added, {} deleted; undo history starts again after adding / deleting){}",
                path.display(),
                st.patched,
                st.added,
                st.deleted,
                st.notes_text()
            ));
        }
        lb.ed.mark_saved();
        lb.stats.repaired_by_save = false;
        Ok(format!(
            "Saved {} ({} objects changed){}",
            path.display(),
            st.patched,
            st.notes_text()
        ))
    }

    /// File › Save: write the sheet back to its file (other streams copied from the file on disk, untouched records
    /// byte for byte). The previous file content is replaced atomically (temp file + rename).
    pub fn save(&mut self, doc: &str) -> Result<String, String> {
        if self.is_kicad() && self.new_docs.contains_key(doc) {
            return self.save_new_kicad(doc);
        }
        if let Some(r) = self.save_new_kicad_children(doc) {
            return r;
        }
        if self.is_kicad() {
            match crate::kicad::kicad_ext(doc) {
                Some("kicad_sch") => return self.save_kicad_sheet(doc),
                Some("kicad_pcb") => return self.save_kicad_board(doc),
                _ => {}
            }
        }
        if let Some(e) = self.kicad_refusal(Some(doc)) {
            return Err(e);
        }
        if self.new_docs.contains_key(doc) {
            return self.save_new(doc);
        }
        if self.boards.contains_key(doc) {
            return self.save_board(doc);
        }
        if lib_component_key(doc).is_some() {
            return self.save_lib_component(doc);
        }
        let path = self.resolve(doc);
        let Some(Ok(ed)) = self.sheets.get_mut(doc) else {
            return Err(format!("{doc} is not open as a schematic"));
        };
        let template = std::fs::read(&path).ok();
        tr_io_refeda::schdoc::write_schdoc(&ed.sheet, template.as_deref(), &path)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        // what is on disk now is the reference for the next save: re-read the raw records. The file holds only the
        // live objects (deleted ones are tombstones in memory), so record k belongs to the k-th LIVE object (Q-375:
        // pairing with all objects shifted every raw record behind a deleted one onto its neighbour – the next save
        // lost, doubled and resurrected objects). A raw record is kept only when its OwnerIndex equals the object's
        // own owner index in memory: `write_file_header` writes raw bytes unchanged when that index needs no
        // renumbering, so a file index that differs (owners behind a deleted object) would come back wrong after an
        // undo of that delete – such objects are written from their properties instead.
        if let Ok(fresh) = tr_io_refeda::schdoc::read_schdoc(&path) {
            for (o, f) in ed
                .sheet
                .objects
                .iter_mut()
                .filter(|o| !o.deleted)
                .zip(fresh.objects)
            {
                o.raw = if f.owner == o.owner { f.raw } else { None };
            }
            ed.sheet.raw_header = fresh.raw_header;
        }
        ed.mark_saved();
        Ok(format!("Saved {}", path.display()))
    }

    /// Load a board document if not loaded yet.
    pub fn load_board(&mut self, doc: &str) -> &Result<LoadedBoard, String> {
        if !self.boards.contains_key(doc) {
            self.loads += 1;
            if let Some((lib, name)) = footprint_key(doc) {
                // a library footprint opened for editing (R5): its primitives as a board
                let r = match self.load_fplib(lib) {
                    Ok(l) => l
                        .iter()
                        .find(|f| f.name == name)
                        .map(|f| LoadedBoard {
                            scene: tr_render::board::build_scene(&f.board),
                            ed: tr_edit::BoardEditor::new(f.board.clone()),
                            scene_rev: 0,
                            modified_pours: Default::default(),
                            cutout_watch: Default::default(),
                            ghost: Vec::new(),
                            ghost_meshes: Vec::new(),
                            cursor_info: Default::default(),
                            route_sizes: Default::default(),
                            stats: Default::default(),
                        })
                        .ok_or_else(|| format!("{lib}: no footprint {name}")),
                    Err(e) => Err(e.clone()),
                };
                self.boards.insert(doc.to_string(), r);
                return &self.boards[doc];
            }
            let path = self.resolve(doc);
            if self.kicad_refusal(Some(doc)).is_some() {
                let r = crate::kicad::read_board(&path, doc).map(|mut file| {
                    let rules = crate::kicad::add_project_rules(&self.file, &mut file);
                    // Q-123: the nets whose connection lines the project's local settings hide
                    crate::kicad::apply_hidden_nets(&self.file, &mut file.board);
                    if let (Some(k), Some(r)) = (self.kicad.as_mut(), rules) {
                        k.keep_rules(r);
                    }
                    let scene = tr_render::board::build_scene(&file.board);
                    let ed = tr_edit::BoardEditor::new(file.board.clone());
                    // a stack-up that is not in the file, or not usable, is said in Messages with the board
                    let stats = tr_io_refeda::pcbdoc::PcbReadStats {
                        notes: file.stack_notes.clone(),
                        ..Default::default()
                    };
                    if let Some(k) = self.kicad.as_mut() {
                        k.boards.insert(doc.to_string(), file);
                    }
                    LoadedBoard {
                        ed,
                        scene,
                        scene_rev: 0,
                        stats,
                        modified_pours: Default::default(),
                        cutout_watch: Default::default(),
                        ghost: Vec::new(),
                        ghost_meshes: Vec::new(),
                        cursor_info: Default::default(),
                        route_sizes: Default::default(),
                    }
                });
                self.boards.insert(doc.to_string(), r);
                return &self.boards[doc];
            }
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let r = std::fs::read(&path)
                .map_err(Into::into)
                .and_then(|file| {
                    let (board, stats) = tr_io_refeda::pcbdoc::read_pcbdoc_bytes(&name, &file)?;
                    Ok((board, stats, tr_io_refeda::pcbwrite::removal_refusal(&file)))
                })
                .map(|(board, stats, pads_stay)| {
                    let scene = tr_render::board::build_scene(&board);
                    let mut ed = tr_edit::BoardEditor::new(board);
                    ed.pads_stay = pads_stay;
                    LoadedBoard {
                        ed,
                        scene,
                        scene_rev: 0,
                        modified_pours: Default::default(),
                        cutout_watch: Default::default(),
                        ghost: Vec::new(),
                        ghost_meshes: Vec::new(),
                        cursor_info: Default::default(),
                        route_sizes: Default::default(),
                        stats,
                    }
                })
                .map_err(|e: tr_io_refeda::Error| format!("{}: {e}", path.display()));
            self.boards.insert(doc.to_string(), r);
        }
        &self.boards[doc]
    }

    /// Project document whose file name matches `file_name` (case-insensitive) – sheet symbol targets.
    pub fn find_by_file_name(&self, file_name: &str) -> Option<String> {
        let want = file_name
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or(file_name)
            .to_ascii_lowercase();
        self.project
            .documents
            .iter()
            .find(|d| {
                d.path
                    .rsplit(['\\', '/'])
                    .next()
                    .unwrap_or(&d.path)
                    .to_ascii_lowercase()
                    == want
            })
            .map(|d| d.path.clone())
    }
}

impl OpenProject {
    /// Schematic hierarchy: (top-level sheets, children per sheet) from the sheet symbols (loads every sheet once).
    pub fn hierarchy(&mut self) -> (Vec<String>, HashMap<String, Vec<String>>) {
        let docs: Vec<String> = self
            .project
            .documents
            .iter()
            .filter(|d| d.kind == DocKind::Schematic)
            .map(|d| d.path.clone())
            .collect();
        let mut children: HashMap<String, Vec<String>> = HashMap::new();
        let mut referenced = std::collections::HashSet::new();
        for d in &docs {
            let targets: Vec<String> = match self.load(d) {
                Ok(sheet) => sheet
                    .of_kind(SchKind::SheetSymbol)
                    .filter_map(|sym| {
                        sheet
                            .children(sym.id)
                            .find(|o| o.kind == SchKind::SheetFileName)
                            .map(|f| f.text.clone())
                    })
                    .collect(),
                Err(_) => Vec::new(),
            };
            let mut kids = Vec::new();
            for t in targets {
                if let Some(c) = self.find_by_file_name(&t) {
                    if c != *d && !kids.contains(&c) {
                        referenced.insert(c.clone());
                        kids.push(c);
                    }
                }
            }
            children.insert(d.clone(), kids);
        }
        let top: Vec<String> = docs
            .iter()
            .filter(|d| !referenced.contains(*d))
            .cloned()
            .collect();
        (top, children)
    }
}

impl OpenProject {
    /// Load a schematic library document once (R5).
    pub fn load_lib(
        &mut self,
        doc: &str,
    ) -> &Result<Vec<tr_io_refeda::schlib::LibComponent>, String> {
        // a never-saved library (Q-354 D1 c) has no file yet; nothing is cached, so the first read after saving is fresh
        static NOT_SAVED: std::sync::LazyLock<
            Result<Vec<tr_io_refeda::schlib::LibComponent>, String>,
        > = std::sync::LazyLock::new(|| Err("not saved yet".to_string()));
        if self.is_new(doc) {
            return &NOT_SAVED;
        }
        if !self.libs.contains_key(doc) {
            let path = self.resolve(doc);
            let r = self
                .reader_notes
                .components(&path)
                .map_err(|e| format!("{}: {e}", path.display()));
            self.libs.insert(doc.to_string(), r);
        }
        &self.libs[doc]
    }
}

impl OpenProject {
    /// Load a footprint library document once (PcbLib, or the PcbLibs inside an IntLib) (R5 slice 2).
    pub fn load_fplib(
        &mut self,
        doc: &str,
    ) -> &Result<Vec<tr_io_refeda::pcblib::LibFootprint>, String> {
        static NOT_SAVED: std::sync::LazyLock<
            Result<Vec<tr_io_refeda::pcblib::LibFootprint>, String>,
        > = std::sync::LazyLock::new(|| Err("not saved yet".to_string()));
        if self.is_new(doc) {
            return &NOT_SAVED;
        }
        if !self.fplibs.contains_key(doc) {
            let path = self.resolve(doc);
            let r = self
                .reader_notes
                .footprints(&path)
                .map_err(|e| format!("{}: {e}", path.display()));
            self.fplibs.insert(doc.to_string(), r);
        }
        &self.fplibs[doc]
    }
}

/// The name of a new item of a library that holds `names`: `typed` when it is free, else `<stem><n>` with the first
/// free n.
fn new_item_name(typed: &str, stem: &str, names: &[String]) -> Result<String, String> {
    let taken = |n: &str| names.iter().any(|x| same_name(x, n));
    let typed = typed.trim();
    if typed.is_empty() {
        return (1..)
            .map(|n| format!("{stem}{n}"))
            .find(|n| !taken(n))
            .ok_or_else(|| "Not added – no free name".to_string());
    }
    if taken(typed) {
        return Err(format!("Not added – the library already has {typed}"));
    }
    Ok(typed.to_string())
}

impl OpenProject {
    /// SCH Library › Add (R5): a new component named `typed`, or `Component_<n>` (first free n) when nothing was typed,
    /// written into the library at once.
    pub fn add_lib_component(&mut self, doc: &str, typed: &str) -> Result<String, String> {
        let path = self.resolve(doc);
        let names: Vec<String> = match self.load_lib(doc) {
            Ok(l) => l.iter().map(|c| c.name.clone()).collect(),
            Err(e) => return Err(e.clone()),
        };
        let name = new_item_name(typed, "Component_", &names)?;
        let t = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        tr_io_refeda::schlib::add_schlib_component(&t, &name, &path)
            .map_err(|e| format!("Not added – {}: {e}", path.display()))?;
        self.libs.remove(doc);
        if let Ok(l) = self.load_lib(doc) {
            if let Some(i) = l.iter().position(|c| c.name == name) {
                self.lib_pick.insert(doc.to_string(), i);
            }
        }
        Ok(format!("Added {name} to {} (saved)", path.display()))
    }

    /// SCH Library › Delete (after Confirm Delete): the component is removed from the library file at once; an open
    /// tab of it is closed by the caller.
    pub fn remove_lib_component(&mut self, doc: &str, name: &str) -> Result<String, String> {
        let path = self.resolve(doc);
        let t = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        tr_io_refeda::schlib::remove_schlib_component(&t, name, &path)
            .map_err(|e| format!("Not deleted – {}: {e}", path.display()))?;
        self.libs.remove(doc);
        self.sheets.remove(&format!("{doc}|{name}"));
        self.lib_pick.insert(doc.to_string(), 0);
        Ok(format!("Deleted {name} from {} (saved)", path.display()))
    }
}

/// The side of the symbol body a pin of a [`SymbolSpec`] sits on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinSide {
    Left,
    Right,
    Top,
    Bottom,
}

impl PinSide {
    /// A side word of a spec: `left`, `right`, `top` or `bottom`, blanks around it and letter case ignored;
    /// None for any other text.
    pub fn parse(s: &str) -> Option<PinSide> {
        match s.trim().to_ascii_lowercase().as_str() {
            "left" => Some(PinSide::Left),
            "right" => Some(PinSide::Right),
            "top" => Some(PinSide::Top),
            "bottom" => Some(PinSide::Bottom),
            _ => None,
        }
    }
    /// The pin's orientation bits (`PinConglomerate` & 3): the electrical end points away from the body
    /// ([`tr_model::sch::SchObject::pin_end`] = location + length in this direction, y up).
    pub(crate) fn orientation(self) -> u8 {
        match self {
            PinSide::Right => 0,
            PinSide::Top => 1,
            PinSide::Left => 2,
            PinSide::Bottom => 3,
        }
    }
}

/// Pin type names → the pin's `Electrical` value ([`tr_model::sch::PinElectrical::from_code`]).
pub const PIN_TYPES: &[(&str, u8)] = &[
    ("input", 0),
    ("io", 1),
    ("bidirectional", 1),
    ("output", 2),
    ("open_collector", 3),
    ("passive", 4),
    ("hiz", 5),
    ("open_emitter", 6),
    ("power", 7),
];

/// The `Electrical` value of a pin type name (case and `-` / `_` / blanks aside), None for an unknown name.
pub fn pin_type(s: &str) -> Option<u8> {
    let k: String = s
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c == '-' || c == ' ' { '_' } else { c })
        .collect();
    PIN_TYPES.iter().find(|(n, _)| *n == k).map(|(_, v)| *v)
}

/// One pin of a new library part.
#[derive(Debug, Clone)]
pub struct SymbolPin {
    pub number: String,
    pub name: String,
    /// `Electrical` value ([`pin_type`]).
    pub electrical: u8,
    pub side: PinSide,
    /// Distance in mil from the body's top edge (left / right pins) or left edge (top / bottom pins), a multiple of
    /// 100; None = the next free 100-mil slot of its side.
    pub position: Option<i64>,
}

/// A new schematic library part (R14 `create_symbol`): one body rectangle, its pins, the designator prefix and the
/// footprint link.
#[derive(Debug, Clone, Default)]
pub struct SymbolSpec {
    pub name: String,
    /// Designator prefix (1–8 letters; a trailing `?` is accepted); empty = `U`.
    pub prefix: String,
    /// The part's Comment ([`tr_io_refeda::schlib::comment_object`]); empty = not set (stored as `*`).
    pub comment: String,
    /// The component description (`ComponentDescription`, header `CompDescr<n>`).
    pub description: String,
    pub pins: Vec<SymbolPin>,
    /// Footprint name; linked only when a footprint library of the project holds it.
    pub footprint: Option<String>,
}

/// Why [`OpenProject::create_lib_symbol`] wrote nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SymbolError {
    /// The spec or the chosen library cannot be used (the text says why).
    Invalid(String),
    /// The library lies outside the project folder – a part is written only inside it.
    OutsideProject(String),
    /// The library could not be read or written (self-check included).
    Failed(String),
}

/// What [`OpenProject::create_lib_symbol`] wrote.
#[derive(Debug, Clone)]
pub struct SymbolMade {
    /// The library document as the project lists it.
    pub library: String,
    /// The library file was created by this call (and added to the project).
    pub created: bool,
    pub part: String,
    pub designator: String,
    /// (number, name, electrical end) per pin, in the spec's order.
    pub pins: Vec<(String, String, tr_model::units::Point)>,
    /// The footprint linked (its name as the footprint library spells it).
    pub footprint: Option<String>,
    pub warnings: Vec<String>,
}

/// Pin length of a new library part, mil.
pub const SYMBOL_PIN_LENGTH_MIL: i64 = 300;

/// Body size (width, height) in mil and each pin's distance along its side: explicit positions as given, the
/// other pins in the next free 100-mil slot of their side; the body is at least 600 × 200 mil and 100 mil longer
/// than its last pin.
fn symbol_layout(pins: &[SymbolPin]) -> Result<(i64, i64, Vec<i64>), String> {
    let mut taken: HashMap<(u8, i64), &str> = HashMap::new();
    for p in pins {
        if let Some(v) = p.position {
            if v <= 0 || v % 100 != 0 || v > 20_000 {
                return Err(format!(
                    "pin {}: position {v} mil is not on the 100-mil grid between 100 and 20000",
                    p.number
                ));
            }
            if let Some(other) = taken.insert((p.side.orientation(), v), &p.number) {
                return Err(format!(
                    "pins {other} and {} both sit at {v} mil of the same side",
                    p.number
                ));
            }
        }
    }
    let mut offs = Vec::with_capacity(pins.len());
    for p in pins {
        let off = match p.position {
            Some(v) => v,
            None => {
                let v = (1..)
                    .map(|k| k * 100)
                    .find(|v| !taken.contains_key(&(p.side.orientation(), *v)))
                    .unwrap_or(100);
                taken.insert((p.side.orientation(), v), &p.number);
                v
            }
        };
        offs.push(off);
    }
    let longest = |sides: [PinSide; 2]| {
        pins.iter()
            .zip(&offs)
            .filter(|(p, _)| sides.contains(&p.side))
            .map(|(_, o)| *o)
            .max()
            .unwrap_or(0)
    };
    let w = (longest([PinSide::Top, PinSide::Bottom]) + 100).max(600);
    let h = (longest([PinSide::Left, PinSide::Right]) + 100).max(200);
    Ok((w, h, offs))
}

/// A value written into a text record: no `|` (the record separator) and no control characters.
pub(crate) fn plain_text(what: &str, v: &str) -> Result<(), SymbolError> {
    if v.chars().any(|c| c == '|' || c.is_control()) {
        return Err(SymbolError::Invalid(format!(
            "{what} {v:?} holds a '|' or a control character"
        )));
    }
    Ok(())
}

/// Records 44 / 45 of a footprint model appended to a new part's `objects` – the measured model form (sample.rs,
/// oracle-checked library): one PCB model of a footprint library; `model` = (library file name, footprint name, its
/// description).
pub(crate) fn push_model(
    objects: &mut Vec<tr_io_refeda::schlib::LibEdit>,
    (lib_file, fp, fp_descr): &(String, String, String),
) {
    let edit = |s: String| tr_io_refeda::schlib::LibEdit {
        props: tr_io_refeda::records::parse_props(s.as_bytes()),
        record: None,
        untouched: false,
    };
    let owner = objects.len();
    objects.push(edit("|RECORD=44".into()));
    let descr = if fp_descr.is_empty() || fp_descr.contains('|') {
        String::new()
    } else {
        format!("|Description={fp_descr}")
    };
    objects.push(edit(format!(
        "|RECORD=45|OwnerIndex={owner}{descr}|ModelName={fp}|ModelType=PCBLIB|DatafileCount=1|ModelDatafileEntity0={lib_file}|ModelDatafileKind0=PCBLib|IsCurrent=T"
    )));
}

impl OpenProject {
    /// R14 `create_symbol`: a new part (body rectangle, pins on the 100-mil grid with 300-mil length, designator
    /// `<prefix>?`, the footprint model when a project footprint library holds it) written at once into a schematic
    /// library of the project folder: `library` = a project SchLib (path or file name) or a new `.SchLib` path inside
    /// the project folder; None = the project's first SchLib, else a new `<project>.SchLib`. A new library file is
    /// created together with the part and added to the project file; an existing file that is not a project document
    /// is never overwritten or adopted. The comment is stored as typed.
    pub fn create_lib_symbol(
        &mut self,
        library: Option<&str>,
        spec: &SymbolSpec,
    ) -> Result<SymbolMade, SymbolError> {
        use tr_model::units::{mil, Point};
        use SymbolError::{Failed, Invalid};
        if self.is_kicad() {
            return Err(Invalid(
                "a new part is written into a .SchLib of a .PrjPcb project – the symbol libraries of a .kicad_pro \
                 project are not written yet"
                    .into(),
            ));
        }
        let name = spec.name.trim();
        if name.is_empty() || name.len() > 31 || name.contains(['/', '\\', ':', '!']) {
            return Err(Invalid(format!(
                "part name {name:?}: 1 to 31 characters without / \\ : !"
            )));
        }
        plain_text("part name", name)?;
        let descr = spec.description.trim();
        plain_text("description", descr)?;
        plain_text("comment", spec.comment.trim())?;
        let prefix = spec.prefix.trim().trim_end_matches('?');
        let prefix = if prefix.is_empty() { "U" } else { prefix };
        if prefix.len() > 8 || !prefix.chars().all(|c| c.is_ascii_alphabetic()) {
            return Err(Invalid(format!(
                "designator prefix {prefix:?}: 1 to 8 letters"
            )));
        }
        if spec.pins.is_empty() {
            return Err(Invalid("a part needs at least one pin".into()));
        }
        let mut numbers: Vec<String> = Vec::new();
        for p in &spec.pins {
            let n = p.number.trim();
            if n.is_empty() || n.len() > 255 || p.name.trim().len() > 255 {
                return Err(Invalid(format!(
                    "pin {n:?} {:?}: a number of 1 to 255 characters and a name of at most 255",
                    p.name.trim()
                )));
            }
            if n.chars().chain(p.name.chars()).any(char::is_control) {
                return Err(Invalid(format!("pin {n:?} holds a control character")));
            }
            if numbers.iter().any(|x| x.eq_ignore_ascii_case(n)) {
                return Err(Invalid(format!("pin number {n} is given twice")));
            }
            if p.electrical > 7 {
                return Err(Invalid(format!("pin {n}: unknown pin type")));
            }
            numbers.push(n.to_string());
        }
        let (w, h, offs) = symbol_layout(&spec.pins).map_err(Invalid)?;
        let (doc, path) = self.symbol_library(library)?;
        if let Some(d) = &doc {
            let names: Vec<String> = match self.load_lib(d) {
                Ok(l) => l.iter().map(|c| c.name.clone()).collect(),
                Err(e) => return Err(Failed(e.clone())),
            };
            if names.iter().any(|n| same_name(n, name)) {
                return Err(Invalid(format!("{d} already has a part {name}")));
            }
        }
        let mut warnings = Vec::new();
        let wanted = spec
            .footprint
            .as_deref()
            .map(str::trim)
            .filter(|f| !f.is_empty());
        let model = match wanted {
            Some(fp) => {
                let found = self.project_footprint(fp);
                if found.is_none() {
                    warnings.push(format!(
                        "no project footprint library holds {fp} – the part has no footprint model"
                    ));
                }
                found
            }
            None => None,
        };
        // objects: component, body, pins, designator, comment, implementation list + its model. The body comes BEFORE
        // the pins (Q-377): a sheet is painted in record order (tr_render::sheet::draw_order), so a solid body written
        // after the pins covered every pin name; most corpus library parts keep their body graphics before the pins.
        let text = |s: String| tr_io_refeda::records::parse_props(s.as_bytes());
        let edit = |props| tr_io_refeda::schlib::LibEdit {
            props,
            record: None,
            untouched: false,
        };
        let mut objects = vec![edit(text(
            "|RECORD=1|PartCount=2|DisplayModeCount=1|OwnerPartId=-1|CurrentPartId=1|LibraryPath=*|AreaColor=11599871|Color=128".into(),
        ))];
        let mut body = tr_io_refeda::schdoc::new::lib_rect(
            Point::mil(0.0, -(h as f64)),
            Point::mil(w as f64, 0.0),
        );
        tr_io_refeda::schdoc::sync_props(&mut body);
        objects.push(edit(body.props));
        let mut pins = Vec::new();
        for (p, off) in spec.pins.iter().zip(&offs) {
            let (x, y) = match p.side {
                PinSide::Left => (0, -off),
                PinSide::Right => (w, -off),
                PinSide::Top => (*off, 0),
                PinSide::Bottom => (*off, -h),
            };
            let mut o = tr_io_refeda::schdoc::new::pin(
                Point::mil(x as f64, y as f64),
                p.name.trim(),
                p.number.trim(),
                mil(SYMBOL_PIN_LENGTH_MIL as f64),
                p.side.orientation(),
            );
            tr_io_refeda::schdoc::sync_props(&mut o);
            o.props.set("Electrical", p.electrical.to_string());
            pins.push((
                p.number.trim().to_string(),
                p.name.trim().to_string(),
                o.pin_end(),
            ));
            objects.push(edit(o.props));
        }
        let designator = format!("{prefix}?");
        let top = if spec.pins.iter().any(|p| p.side == PinSide::Top) {
            SYMBOL_PIN_LENGTH_MIL + 100
        } else {
            100
        };
        objects.push(edit(text(format!(
            "|RECORD=34|OwnerPartId=-1|Location.X=0|Location.Y={}|Color=8388608|FontID=1|Text={designator}|Name=Designator",
            top / 10
        ))));
        objects.push(tr_io_refeda::schlib::comment_object(&spec.comment));
        let footprint = model.as_ref().map(|(_, n, _)| n.clone());
        if let Some(m) = &model {
            push_model(&mut objects, m);
        }
        let (library, created) = self.write_lib_part(doc, &path, name, descr, &objects)?;
        Ok(SymbolMade {
            library,
            created,
            part: name.to_string(),
            designator,
            pins,
            footprint,
            warnings,
        })
    }

    /// Write a new part (`objects`, component record first) into the schematic library `doc` (file `path`), or – `doc`
    /// None – into a new library file `path`, which is then added to the project (and removed again when the project
    /// file cannot list it). The library is read again and the new part selected in it. Returns (the library document,
    /// created by this call).
    pub(crate) fn write_lib_part(
        &mut self,
        doc: Option<String>,
        path: &Path,
        name: &str,
        descr: &str,
        objects: &[tr_io_refeda::schlib::LibEdit],
    ) -> Result<(String, bool), SymbolError> {
        use SymbolError::Failed;
        let template = doc.as_ref().map(|_| path);
        tr_io_refeda::schlib::add_schlib_component_with_objects(
            template, path, name, descr, objects,
        )
        .map_err(|e| Failed(format!("Not written – {}: {e}", path.display())))?;
        let (library, created) = match doc {
            Some(d) => (d, false),
            None => {
                // the library file is new (this request created it): it goes again when the project file
                // cannot list it, so an identical retry works once the project is writable
                let d = self.add_existing(path).map_err(|e| {
                    Failed(match std::fs::remove_file(path) {
                        Ok(()) => format!(
                            "Not written – the project file could not list {}: {e}",
                            path.display()
                        ),
                        Err(r) => format!(
                            "{} was written but not added to the project – {e}; removing it failed: {r}",
                            path.display()
                        ),
                    })
                })?;
                (d, true)
            }
        };
        self.libs.remove(&library);
        if let Ok(l) = self.load_lib(&library) {
            if let Some(i) = l.iter().position(|c| c.name.eq_ignore_ascii_case(name)) {
                self.lib_pick.insert(library.clone(), i);
            }
        }
        Ok((library, created))
    }

    /// The library a new part goes into: (the project document, its file), or (None, the new file to create).
    pub(crate) fn symbol_library(
        &self,
        library: Option<&str>,
    ) -> Result<(Option<String>, PathBuf), SymbolError> {
        use SymbolError::{Invalid, OutsideProject};
        let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        let inside = |p: &Path| {
            let root = canon(&self.dir);
            p.parent()
                .and_then(|d| std::fs::canonicalize(d).ok())
                .is_some_and(|d| d.starts_with(&root))
        };
        let is_schlib = |p: &str| p.to_ascii_lowercase().ends_with(".schlib");
        let given = library.map(str::trim).filter(|l| !l.is_empty());
        let Some(given) = given else {
            if let Some(d) = self.project.documents.iter().find(|d| is_schlib(&d.path)) {
                let path = self.resolve(&d.path);
                if !inside(&path) {
                    return Err(OutsideProject(format!(
                        "the project's schematic library {} lies outside the project folder – a part is written \
                         only inside it",
                        d.path
                    )));
                }
                return Ok((Some(d.path.clone()), path));
            }
            let path = self.dir.join(format!("{}.SchLib", self.project.name));
            if path.exists() {
                return Err(Invalid(format!(
                    "{} lies in the project folder but is not a project document – it is never overwritten",
                    path.display()
                )));
            }
            return Ok((None, path));
        };
        let norm = |s: &str| s.replace('/', "\\").to_ascii_lowercase();
        let doc = self
            .project
            .documents
            .iter()
            .find(|d| norm(&d.path) == norm(given))
            .map(|d| d.path.clone())
            .or_else(|| {
                (!given.contains(['/', '\\']))
                    .then(|| self.find_by_file_name(given))
                    .flatten()
            });
        let path = match &doc {
            Some(d) => self.resolve(d),
            None => {
                let g = Path::new(given);
                if g.is_absolute() {
                    g.to_path_buf()
                } else {
                    self.dir.join(given.split(['\\', '/']).collect::<PathBuf>())
                }
            }
        };
        // the same file named another way (an absolute path of a project document)
        let doc = doc.or_else(|| {
            let want = canon(&path);
            self.project
                .documents
                .iter()
                .find(|d| path.exists() && canon(&self.resolve(&d.path)) == want)
                .map(|d| d.path.clone())
        });
        let shown = doc.clone().unwrap_or_else(|| given.to_string());
        if !is_schlib(&path.to_string_lossy()) {
            return Err(Invalid(format!(
                "{shown} is not a schematic library – a part is written into a .SchLib (an .IntLib is not written)"
            )));
        }
        if !path.parent().is_some_and(Path::is_dir) {
            return Err(Invalid(format!(
                "the folder of {} does not exist",
                path.display()
            )));
        }
        if !inside(&path) {
            return Err(OutsideProject(format!(
                "{shown} lies outside the project folder {} – a part is written only inside it",
                self.dir.display()
            )));
        }
        if doc.is_none() && path.exists() {
            return Err(Invalid(format!(
                "{} exists but is not a project document – it is never overwritten (add it to the project first)",
                path.display()
            )));
        }
        Ok((doc, path))
    }

    /// The project footprint library (.PcbLib) holding footprint `name` (case aside): (its file name, the
    /// footprint's name as spelled there, its description).
    pub(crate) fn project_footprint(&mut self, name: &str) -> Option<(String, String, String)> {
        let docs: Vec<String> = self
            .project
            .documents
            .iter()
            .map(|d| d.path.clone())
            .filter(|d| d.to_ascii_lowercase().ends_with(".pcblib"))
            .collect();
        for d in docs {
            if let Ok(fps) = self.load_fplib(&d) {
                if let Some(f) = fps.iter().find(|f| f.name.eq_ignore_ascii_case(name)) {
                    let file = d.rsplit(['\\', '/']).next().unwrap_or(&d).to_string();
                    return Some((file, f.name.clone(), f.description.clone()));
                }
            }
        }
        None
    }
}

impl OpenProject {
    /// PCB Library › Add (R5): a new empty footprint named `typed`, or `PCBComponent_<n>` (the reference's default name
    /// pattern) when nothing was typed, written into the library at once.
    pub fn add_footprint(&mut self, doc: &str, typed: &str) -> Result<String, String> {
        let path = self.resolve(doc);
        let names: Vec<String> = match self.load_fplib(doc) {
            Ok(l) => l.iter().map(|f| f.name.clone()).collect(),
            Err(e) => return Err(e.clone()),
        };
        let name = new_item_name(typed, "PCBComponent_", &names)?;
        let t = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        tr_io_refeda::pcblib::add_pcblib_footprint(&t, &name, &path)
            .map_err(|e| format!("Not added – {}: {e}", path.display()))?;
        self.fplibs.remove(doc);
        if let Ok(l) = self.load_fplib(doc) {
            if let Some(i) = l.iter().position(|f| f.name == name) {
                self.lib_pick.insert(doc.to_string(), i);
            }
        }
        Ok(format!("Added {name} to {} (saved)", path.display()))
    }

    /// Tools › IPC Compliant Footprint Wizard… › Finish (R5): the generated footprint is added to the library file at
    /// once and selected in the library list.
    pub fn add_generated_footprint(
        &mut self,
        doc: &str,
        g: &tr_libgen::GenFootprint,
    ) -> Result<String, String> {
        let path = self.resolve(doc);
        let t = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        tr_libgen::add_to_library(g, &t, &path).map_err(|e| format!("Not added – {e}"))?;
        self.fplibs.remove(doc);
        if let Ok(l) = self.load_fplib(doc) {
            if let Some(i) = l.iter().position(|f| f.name == g.name) {
                self.lib_pick.insert(doc.to_string(), i);
            }
        }
        Ok(format!(
            "Added {} to {} (saved) – {} pads, {} 3D bodies, IPC-7351B",
            g.name,
            path.display(),
            g.pads.len(),
            g.bodies.len()
        ))
    }

    /// A new footprint library `file_name` (a plain `<name>.PcbLib` in the project folder) holding `g`, joined to the
    /// project (Q-300, for a project without PcbLib). The empty library is only a template in memory: the file is first
    /// written with `g` in it, so no library without footprints reaches the disk. An existing file is never
    /// overwritten; if the project file cannot take the new document, the new library is removed again.
    /// Ok = (document path in the project, message).
    pub fn new_footprint_library(
        &mut self,
        file_name: &str,
        g: &tr_libgen::GenFootprint,
    ) -> Result<(String, String), String> {
        if self.is_kicad() {
            return Err("This project format has no PcbLib – add an existing one with Add Existing to Project (add_existing_document)".into());
        }
        let name = file_name.trim();
        if name.is_empty()
            || name.contains(['/', '\\', ':'])
            || name.starts_with('.')
            || !name.to_ascii_lowercase().ends_with(".pcblib")
        {
            return Err(format!(
                "Library name {file_name:?}: a plain file name ending in .PcbLib, no folders"
            ));
        }
        let path = self.dir.join(name);
        if std::fs::symlink_metadata(&path).is_ok() {
            return Err(format!(
                "{} already exists – not overwritten",
                path.display()
            ));
        }
        let template = tr_io_refeda::pcblib::empty_pcblib_bytes()
            .map_err(|e| format!("Not created – {}: {e}", path.display()))?;
        if let Err(e) = tr_libgen::add_to_library(g, &template, &path) {
            let _ = std::fs::remove_file(&path);
            return Err(format!("Not created – {}: {e}", path.display()));
        }
        let doc = match self.add_existing(&path) {
            Ok(d) => d,
            Err(e) => {
                let _ = std::fs::remove_file(&path);
                return Err(format!(
                    "Not created – the project file did not take {name}: {e}"
                ));
            }
        };
        Ok((
            doc.clone(),
            format!(
                "Created {doc} with {} – {} pads, {} 3D bodies, IPC-7351B; added to {}",
                g.name,
                g.pads.len(),
                g.bodies.len(),
                self.file.display()
            ),
        ))
    }

    /// IPC Compliant Footprint Wizard › Import CSV (R5): every row of a batch file in the reference wizard's format
    /// (tr_libgen::parse_batch_csv) is generated and added to the library, each written at once like Finish; rows that
    /// cannot be used, or whose name the library already has, are reported and skipped. Messages: one line per skipped
    /// row, then "Imported n of m footprints from <csv> into <lib> (saved)". Nothing usable → the error.
    pub fn import_wizard_batch(
        &mut self,
        doc: &str,
        csv: &std::path::Path,
    ) -> Result<Vec<String>, String> {
        let text = std::fs::read(csv)
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .map_err(|e| crate::open_input::readable_io_error(&e, csv))?;
        let rows =
            tr_libgen::parse_batch_csv(&text).map_err(|e| format!("{}: {e}", csv.display()))?;
        let path = self.resolve(doc);
        let mut out = Vec::new();
        let mut added = Vec::new();
        for r in &rows {
            let r = match r {
                Ok(r) => r,
                Err(e) => {
                    out.push(format!("Skipped {e}"));
                    continue;
                }
            };
            let g = tr_libgen::generate(
                &r.package,
                r.density,
                tr_libgen::Profile::RefEda,
                r.name.as_deref(),
            );
            if g.land.g <= 0.0 && g.pads.len() > 1 {
                out.push(format!(
                    "Skipped {}: pads would touch (G = {:.2} mm)",
                    g.name, g.land.g
                ));
                continue;
            }
            let t = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            match tr_libgen::add_to_library(&g, &t, &path) {
                Ok(()) => added.push(g.name),
                Err(e) => out.push(format!("Skipped {}: {e}", g.name)),
            }
        }
        if added.is_empty() {
            return Err(format!(
                "Nothing imported from {} – {}",
                csv.display(),
                out.first()
                    .cloned()
                    .unwrap_or_else(|| "no package rows".into())
            ));
        }
        self.fplibs.remove(doc);
        if let Ok(l) = self.load_fplib(doc) {
            if let Some(i) = l.iter().position(|f| Some(&f.name) == added.last()) {
                self.lib_pick.insert(doc.to_string(), i);
            }
        }
        out.push(format!(
            "Imported {} of {} footprints from {} into {} (saved)",
            added.len(),
            rows.len(),
            csv.display(),
            path.display()
        ));
        Ok(out)
    }

    /// PCB Library › Delete (after Confirm Delete): the footprint is removed from the library file at once.
    pub fn remove_footprint(&mut self, doc: &str, name: &str) -> Result<String, String> {
        let path = self.resolve(doc);
        let t = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        tr_io_refeda::pcblib::remove_pcblib_footprint(&t, name, &path)
            .map_err(|e| format!("Not deleted – {}: {e}", path.display()))?;
        self.fplibs.remove(doc);
        self.boards.remove(&format!("{doc}|{name}"));
        self.lib_pick.insert(doc.to_string(), 0);
        Ok(format!("Deleted {name} from {} (saved)", path.display()))
    }
}

/// `"<library>.PcbLib|<footprint>"` – the document key of a library footprint opened for editing (R5).
pub fn footprint_key(doc: &str) -> Option<(&str, &str)> {
    let (lib, name) = doc.split_once('|')?;
    lib.to_ascii_lowercase()
        .ends_with(".pcblib")
        .then_some((lib, name))
}

impl OpenProject {
    /// File › Save of a footprint tab (R5, PcbLib writer v0 – moved / rotated primitives): written into the library
    /// file, then the library and the tab are re-read (the undo history starts again).
    pub fn save_footprint(&mut self, doc: &str, lib: &str, name: &str) -> Result<String, String> {
        let path = self.resolve(lib);
        let fp = match self.load_fplib(lib) {
            Ok(l) => l
                .iter()
                .find(|f| f.name == name)
                .cloned()
                .ok_or_else(|| format!("{lib}: no footprint {name}"))?,
            Err(e) => return Err(e.clone()),
        };
        let Some(Ok(lb)) = self.boards.get(doc) else {
            return Err(format!("{doc} is not open"));
        };
        let edited = lb.ed.board.clone();
        let template = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        tr_io_refeda::pcblib::write_pcblib_footprint(&template, &fp, &edited, &path)
            .map_err(|e| format!("Not saved – {}: {e}", path.display()))?;
        self.fplibs.remove(lib);
        self.boards.remove(doc);
        let _ = self.load_board(doc);
        if let Some(sel) = self.board_selection.get_mut(doc) {
            sel.clear();
        }
        Ok(format!("Saved {name} in {}", path.display()))
    }
}

/// `"<library>|<component>"` – the document key of a library component opened for editing (R5).
pub fn lib_component_key(doc: &str) -> Option<(&str, &str)> {
    let (lib, name) = doc.split_once('|')?;
    lib.to_ascii_lowercase()
        .ends_with(".schlib")
        .then_some((lib, name))
}

impl OpenProject {
    /// File › Save of a library component tab (R5, SchLib writer v0): the component's records are written back into
    /// the library file (other components / streams byte for byte); then the library and the tab are re-read (the
    /// undo history starts again).
    pub fn save_lib_component(&mut self, doc: &str) -> Result<String, String> {
        let (lib, name) = lib_component_key(doc).ok_or("not a library component")?;
        let (lib, name) = (lib.to_string(), name.to_string());
        let path = self.resolve(&lib);
        let comp = match self.load_lib(&lib) {
            Ok(l) => l
                .iter()
                .find(|c| c.name == name)
                .cloned()
                .ok_or_else(|| format!("{lib}: no component {name}"))?,
            Err(e) => return Err(e.clone()),
        };
        let Some(Ok(ed)) = self.sheets.get(doc) else {
            return Err(format!("{doc} is not open"));
        };
        let n = comp.records.len();
        let edits: Vec<tr_io_refeda::schlib::LibEdit> = ed
            .sheet
            .objects
            .iter()
            .filter(|o| o.id.0 >= 1 && !o.deleted)
            .map(|o| {
                let untouched = o.raw.is_some();
                let mut o = o.clone();
                tr_io_refeda::schdoc::sync_props(&mut o);
                let k = o.id.0 as usize - 1;
                tr_io_refeda::schlib::LibEdit {
                    props: o.props,
                    record: (k < n).then_some(k),
                    untouched,
                }
            })
            .collect();
        let template = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        tr_io_refeda::schlib::write_schlib_component(&template, &comp, &edits, &path)
            .map_err(|e| format!("Not saved – {}: {e}", path.display()))?;
        self.libs.remove(&lib);
        let fresh = match self.load_lib(&lib) {
            Ok(l) => l.iter().find(|c| c.name == name).cloned(),
            Err(_) => None,
        };
        if let Some(c) = fresh {
            self.sheets.insert(
                doc.to_string(),
                Ok(tr_edit::SheetEditor::new(lib_component_sheet(&c))),
            );
            if let Some(sel) = self.selection.get_mut(doc) {
                sel.clear();
            }
        }
        Ok(format!("Saved {name} in {}", path.display()))
    }
}

/// A library component as a drawable sheet (record 0 = sheet header placeholder, the component at 1, its objects
/// after it with owners shifted) – so the schematic painter draws library symbols too (R5).
pub fn lib_component_sheet(c: &tr_io_refeda::schlib::LibComponent) -> Sheet {
    use tr_model::sch::{SchId, SchObject};
    let mut objects = vec![SchObject::new(SchId(0), SchKind::Sheet)];
    for (k, o) in c.objects.iter().enumerate() {
        let mut n = o.clone();
        n.id = SchId(k as u32 + 1);
        n.owner = o.owner.map(|w| SchId(w.0 + 1));
        // the library record (an edit clears it – the SchLib writer copies untouched records byte for byte)
        n.raw = c.records.get(k).cloned();
        objects.push(n);
    }
    Sheet {
        file_name: format!("{}.SchLib", c.name),
        width: 0,
        height: 0,
        fonts: Vec::new(),
        snap_grid: tr_model::units::mil(100.0),
        visible_grid: tr_model::units::mil(100.0),
        area_color: 0,
        border: false,
        objects,
        header: Default::default(),
        raw_header: None,
        additional: Vec::new(),
    }
}

impl OpenProject {
    /// The project's variants (`[ProjectVariantN]` of the PrjPcb, read from the file on disk) (R4).
    /// Project parameters (`[ParameterN]` Name / Value) – special strings of board texts in outputs.
    pub fn parameters(&self) -> Vec<(String, String)> {
        let t = std::fs::read(&self.file).unwrap_or_default();
        tr_io_refeda::project::parse_parameters(&String::from_utf8_lossy(&t))
    }

    pub fn variants(&self) -> Vec<tr_io_refeda::project::ProjectVariant> {
        let t = std::fs::read(&self.file).unwrap_or_default();
        tr_io_refeda::project::parse_variants(&tr_io_refeda::project::project_text(t))
    }

    /// Tester issue #3: the names object mentions in text frames show (`@{"Id":"…\\<UniqueID>","ObjectType":n}`) –
    /// a wire's net name from the compiled project, a component's designator. Loads every schematic of the project.
    pub fn mention_names(&mut self) -> HashMap<String, String> {
        let docs: Vec<String> = self
            .project
            .documents
            .iter()
            .filter(|d| d.kind == DocKind::Schematic)
            .map(|d| d.path.clone())
            .collect();
        for d in &docs {
            let _ = self.load(d);
        }
        let opts = self.conn_options();
        let loaded: Vec<(&str, &Sheet)> = docs
            .iter()
            .filter_map(|d| match self.sheets.get(d) {
                Some(Ok(e)) => Some((d.as_str(), &e.sheet)),
                _ => None,
            })
            .collect();
        let ins: Vec<tr_conn::SheetIn> = loaded
            .iter()
            .map(|(d, s)| tr_conn::SheetIn { doc: d, sheet: s })
            .collect();
        let mut m: HashMap<String, String> = HashMap::new();
        if !ins.is_empty() {
            m.extend(tr_conn::compile(&ins, &opts).wire_nets);
        }
        for (_, s) in &loaded {
            for c in s.of_kind(tr_model::sch::SchKind::Component) {
                let Some(u) = c.props.get("UniqueID").filter(|u| !u.is_empty()) else {
                    continue;
                };
                if let Some(des) = s
                    .children(c.id)
                    .find(|o| o.kind == tr_model::sch::SchKind::Designator)
                {
                    m.entry(u.to_string()).or_insert_with(|| des.text.clone());
                }
            }
        }
        m
    }

    /// The compiled netlist of the project's schematics as they are in the editor (unsaved edits included) – the
    /// same `tr_conn::compile` with the project's options that Project › Validate runs. Second value: load errors.
    /// Entry point for readers outside the UI (the MCP tool `list_nets`).
    pub fn compiled_netlist(&mut self) -> (tr_conn::Netlist, Vec<String>) {
        self.compiled_with(Default::default())
    }

    /// The board-level designators of the project's annotation file (Q-104), by uid path; empty without one.
    pub(crate) fn board_designators(&self) -> std::collections::BTreeMap<String, String> {
        std::fs::read(crate::syncopts::annotation_file_of(&self.file))
            .map(|b| tr_conn::parse_board_designators(&String::from_utf8_lossy(&b)))
            .unwrap_or_default()
    }

    /// [`OpenProject::compiled_netlist`] with the designators the board has (the ones Update PCB gives it).
    pub(crate) fn compiled_as_on_board(&mut self) -> (tr_conn::Netlist, Vec<String>) {
        let names = self.board_designators();
        self.compiled_with(names)
    }

    fn compiled_with(
        &mut self,
        board_designators: std::collections::BTreeMap<String, String>,
    ) -> (tr_conn::Netlist, Vec<String>) {
        let docs: Vec<String> = self
            .project
            .documents
            .iter()
            .filter(|d| d.kind == DocKind::Schematic)
            .map(|d| d.path.clone())
            .collect();
        let mut errs = Vec::new();
        for d in &docs {
            if let Err(e) = self.load(d) {
                errs.push(e);
            }
        }
        let mut opts = tr_conn::Options::from_prjpcb(&String::from_utf8_lossy(
            &std::fs::read(&self.file).unwrap_or_default(),
        ));
        opts.board_designators = board_designators;
        let ins: Vec<tr_conn::SheetIn> = docs
            .iter()
            .filter_map(|d| match self.sheets.get(d) {
                Some(Ok(e)) => Some(tr_conn::SheetIn {
                    doc: d.as_str(),
                    sheet: &e.sheet,
                }),
                _ => None,
            })
            .collect();
        (tr_conn::compile(&ins, &opts), errs)
    }

    /// The compiled schematic parts of the project (R4 BOM source, like RefEDA's BOM from the compiled project):
    /// every schematic is loaded (editor state incl. unsaved edits), compiled by tr-conn (channel designators) and its
    /// parts listed with component type and parameters. Second value: load errors (one line each).
    pub fn compiled_parts(&mut self) -> (Vec<tr_conn::protel::SchPart>, Vec<String>) {
        let docs: Vec<String> = self
            .project
            .documents
            .iter()
            .filter(|d| d.kind == DocKind::Schematic)
            .map(|d| d.path.clone())
            .collect();
        let mut errs = Vec::new();
        for d in &docs {
            if let Err(e) = self.load(d) {
                errs.push(e);
            }
        }
        let opts = self.conn_options();
        let loaded: Vec<(&str, &Sheet)> = docs
            .iter()
            .filter_map(|d| match self.sheets.get(d) {
                Some(Ok(e)) => Some((d.as_str(), &e.sheet)),
                _ => None,
            })
            .collect();
        let ins: Vec<tr_conn::SheetIn> = loaded
            .iter()
            .map(|(d, s)| tr_conn::SheetIn { doc: d, sheet: s })
            .collect();
        if ins.is_empty() {
            return (Vec::new(), errs);
        }
        let nl = tr_conn::compile(&ins, &opts);
        let mut parts = tr_conn::protel::parts(&ins, &nl);
        // the parts are found by their sheet designators, the board and the variants name them as the board does
        let mut on_board = nl.clone();
        tr_conn::apply_board_designators(&mut on_board, &self.board_designators());
        let renamed: HashMap<&str, &str> = (nl.components.iter().zip(&on_board.components))
            .map(|(sheet, board)| (sheet.designator.as_str(), board.designator.as_str()))
            .collect();
        for p in &mut parts {
            if let Some(name) = renamed.get(p.designator.as_str()) {
                p.designator = name.to_string();
            }
        }
        (parts, errs)
    }
}

/// The board for the bill of materials (R4): RefEDA builds its BOM from the COMPILED SCHEMATIC, so parts that exist
/// only in the schematic (no footprint placed on the board – e.g. a module mounted later) are listed too. Returns a copy
/// of `board` with every compiled part whose designator is not on the board added as a pad-less component (its
/// footprint, comment, component type and parameters from the schematic), or `None` when nothing is missing.
pub fn bom_board(
    board: &tr_model::Board,
    parts: &[tr_conn::protel::SchPart],
) -> Option<tr_model::Board> {
    let missing: Vec<&tr_conn::protel::SchPart> = parts
        .iter()
        .filter(|p| board.component_by_designator(&p.designator).is_none())
        .collect();
    if missing.is_empty() {
        return None;
    }
    let mut b = tr_model::BoardBuilder::from_board(board.clone());
    for p in missing {
        let id = b.add_component(
            &p.designator,
            &p.footprint,
            tr_model::Point::ORIGIN,
            0.0,
            tr_model::Side::Top,
        );
        if let Some(c) = b.component_mut(id) {
            c.comment = p.comment.clone();
            c.kind = p.kind;
            c.parameters = p.parameters.clone();
        }
    }
    Some(b.build())
}

/// Git revision (full commit hash) of the repository a project file lives in, read from `.git` directly
/// (HEAD → loose ref or packed-refs; a `.git` file pointing to a worktree gitdir is followed). `None` when the
/// project is not in a git repository – the reference tool's P&P header then says "Not in VersionControl".
pub fn vcs_revision(file: &std::path::Path) -> Option<String> {
    let mut dir = file.parent()?.to_path_buf();
    loop {
        let g = dir.join(".git");
        let gitdir = if g.is_dir() {
            Some(g)
        } else if g.is_file() {
            std::fs::read_to_string(&g)
                .ok()
                .and_then(|t| t.trim().strip_prefix("gitdir:").map(|p| dir.join(p.trim())))
        } else {
            None
        };
        if let Some(gd) = gitdir {
            let head = std::fs::read_to_string(gd.join("HEAD")).ok()?;
            let head = head.trim();
            let Some(r) = head.strip_prefix("ref:") else {
                return Some(head.to_string());
            };
            let r = r.trim();
            if let Ok(t) = std::fs::read_to_string(gd.join(r)) {
                return Some(t.trim().to_string());
            }
            // worktree: refs live in the common dir
            let common = std::fs::read_to_string(gd.join("commondir"))
                .ok()
                .map(|c| gd.join(c.trim()))
                .unwrap_or_else(|| gd.clone());
            if let Ok(t) = std::fs::read_to_string(common.join(r)) {
                return Some(t.trim().to_string());
            }
            let packed = std::fs::read_to_string(common.join("packed-refs")).ok()?;
            return packed
                .lines()
                .find(|l| l.ends_with(r) && l.len() > 41)
                .map(|l| l[..40].to_string());
        }
        if !dir.pop() {
            return None;
        }
    }
}

/// The dimension selection of `doc` when it was made with `n` dimensions on the board (else empty).
pub fn dims_valid(m: &HashMap<String, (usize, Vec<usize>)>, doc: &str, n: usize) -> Vec<usize> {
    match m.get(doc) {
        Some((k, v)) if *k == n => v.iter().copied().filter(|i| *i < n).collect(),
        _ => Vec::new(),
    }
}
