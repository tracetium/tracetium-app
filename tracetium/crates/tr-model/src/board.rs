//! The board document: read-only query API ([`Board`]) and the construction / edit entry ([`BoardBuilder`]).

use crate::ids::*;
use crate::layer::{Layer, LayerSet, Side, Stackup};
use crate::pcb::*;
use crate::rules::{
    resolve, resolve_scopes, Known, NetScope, ObjCtx, PlaneConnection, Range3, Rule, RuleKind,
    Scope,
};
use crate::shape::{Contour, Shape};
use crate::store::Store;
use crate::units::{mil, Angle, Coord, Point, Rect};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

/// The reference tool's own classes that have every component / every differential pair of the board.
const ALL_COMPONENTS: &str = "All Components";
const ALL_DIFF_PAIRS: &str = "All Differential Pairs";

/// Object name → the classes it is in, in class order. A class is its name, whether it has every object, its members.
fn class_map<'a>(
    all: impl Iterator<Item = &'a str>,
    classes: impl Iterator<Item = (&'a str, bool, &'a Vec<String>)>,
) -> HashMap<&'a str, Vec<&'a str>> {
    let mut map: HashMap<&str, Vec<&str>> = all.map(|n| (n, Vec::new())).collect();
    for (class, every, members) in classes {
        if every {
            map.values_mut().for_each(|v| v.push(class));
            continue;
        }
        for m in members {
            match map.get_mut(m.as_str()) {
                Some(v) if v.last() != Some(&class) => v.push(class),
                _ => {}
            }
        }
    }
    map
}

/// Values used when no rule matches (RefEDA's out-of-the-box defaults).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Defaults {
    pub clearance: Coord,
    pub width: Range3,
    pub via_diameter: Coord,
    pub via_hole: Coord,
}

impl Default for Defaults {
    fn default() -> Self {
        Defaults {
            clearance: mil(10.0),
            width: Range3::fixed(mil(10.0)),
            via_diameter: mil(50.0),
            via_hole: mil(28.0),
        }
    }
}

/// Kind of any object (for `ObjectId` lookups and generic code).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ObjKind {
    Net,
    NetClass,
    DiffPair,
    Component,
    Pad,
    Track,
    Arc,
    Via,
    Fill,
    Region,
    Polygon,
    Text,
    Keepout,
    Rule,
    Cutout,
    /// since 0.3.0
    Body,
    /// since 0.7.0 (LGEO request 15, announced): the board outline – journaled as
    /// `Change::Modified(Board::OUTLINE_ID, ObjKind::Outline)` by `BoardBuilder::outline` / `outline_rect`. The id
    /// [`Board::OUTLINE_ID`] (0) is never handed out by the allocator and is not in `kind_of`.
    Outline,
}

/// Borrowed reference to a copper-carrying primitive.
#[derive(Debug, Clone, Copy)]
pub enum CopperRef<'a> {
    Track(&'a Track),
    Arc(&'a Arc),
    Via(&'a Via),
    Pad(&'a Pad),
    Fill(&'a Fill),
    Region(&'a Region),
    Polygon(&'a Polygon),
}

impl CopperRef<'_> {
    pub fn net(&self) -> Option<NetId> {
        match self {
            CopperRef::Track(x) => x.net,
            CopperRef::Arc(x) => x.net,
            CopperRef::Via(x) => x.net,
            CopperRef::Pad(x) => x.net,
            CopperRef::Fill(x) => x.net,
            CopperRef::Region(x) => x.net,
            CopperRef::Polygon(x) => x.net,
        }
    }
    pub fn id(&self) -> ObjectId {
        match self {
            CopperRef::Track(x) => x.id.into(),
            CopperRef::Arc(x) => x.id.into(),
            CopperRef::Via(x) => x.id.into(),
            CopperRef::Pad(x) => x.id.into(),
            CopperRef::Fill(x) => x.id.into(),
            CopperRef::Region(x) => x.id.into(),
            CopperRef::Polygon(x) => x.id.into(),
        }
    }
    pub fn bbox(&self) -> Rect {
        match self {
            CopperRef::Track(x) => x.bbox(),
            CopperRef::Arc(x) => x.bbox(),
            CopperRef::Via(x) => x.bbox(),
            CopperRef::Pad(x) => x.bbox(),
            CopperRef::Fill(x) => x.contour().bbox(),
            CopperRef::Region(x) => x.shape.bbox(),
            CopperRef::Polygon(x) => x.outline.bbox(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Board {
    pub(crate) name: String,
    pub(crate) ids: IdAllocator,
    pub(crate) stackup: Stackup,
    pub(crate) shape: BoardShape,
    /// User origin (RefEDA "relative origin"); coordinates stay absolute.
    pub(crate) origin: Point,
    pub(crate) defaults: Defaults,
    pub(crate) kinds: BTreeMap<u64, ObjKind>,
    pub(crate) nets: Store<Net>,
    pub(crate) classes: Store<NetClass>,
    pub(crate) diff_pairs: Store<DiffPair>,
    pub(crate) components: Store<Component>,
    pub(crate) pads: Store<Pad>,
    pub(crate) tracks: Store<Track>,
    pub(crate) arcs: Store<Arc>,
    pub(crate) vias: Store<Via>,
    pub(crate) fills: Store<Fill>,
    pub(crate) regions: Store<Region>,
    pub(crate) polygons: Store<Polygon>,
    pub(crate) texts: Store<Text>,
    pub(crate) keepouts: Store<Keepout>,
    pub(crate) rules: Store<Rule>,
    #[serde(default)]
    pub(crate) bodies: Store<ComponentBody>,
    #[serde(default)]
    pub(crate) models: Vec<EmbeddedModel>,
    /// Drill symbols of the Drill Drawing layer (RefEDA DrillManager; since 0.14.0).
    #[serde(default)]
    pub(crate) drill_symbols: DrillSymbols,
    /// Dimension objects with the graphics RefEDA generates for them (read-only, not edited / written back).
    #[serde(default)]
    pub(crate) dimensions: Vec<Dimension>,
    /// File records of dimensions added in the editor (board Place › Dimension › Linear – UX baseline gap 8): (index into
    /// `dimensions`, RefEDA `Dimensions6` key / value pairs in file order). Dimensions read from a file have no entry –
    /// the writer keeps their records as they are and appends these.
    #[serde(default)]
    pub(crate) dimension_records: Vec<(usize, Vec<(String, String)>)>,
    /// `Dimensions6` record index of each dimension read from a file (parallel to `dimensions`; `None` for a
    /// dimension added in the editor – UX baseline gap 8e). The PcbDoc writer drops the records of deleted file
    /// dimensions by it. Missing entries (old JSON) count as `None`.
    #[serde(default)]
    pub(crate) dimension_sources: Vec<Option<u32>>,
    /// Routing-layer keys of rule records (`TOP LAYER_V5`, `MID LAYER 3_V5` …) → copper index of this board's
    /// stack, set by the file reader from the file's own layer ids (since 0.23.0). A RoutingLayers rule is read
    /// through it; empty = unknown (such a rule then reads as "all layers").
    #[serde(default)]
    pub(crate) rule_layer_keys: Vec<(String, u8)>,
    /// Design Rule Checker options (which rule types the online / batch check look at, report options) – the
    /// file's record, see [`crate::DrcOptions`] (since 0.24.0).
    #[serde(default)]
    pub(crate) drc_options: crate::DrcOptions,
    /// Dimensions read from a file whose references name objects (`REFERENCEnOBJECTSTRING` Pad / Track …): their
    /// graphics depend on those objects, so they are not moved on their own (parallel to `dimensions`, missing = false).
    #[serde(default)]
    pub(crate) dimension_assoc: Vec<bool>,
    /// `Dimensions6` key / value pairs (file order) of each dimension read from a file (parallel to `dimensions`;
    /// `None` / missing for editor dimensions and old JSON). Copy / paste of a file dimension clones this record
    /// with shifted coordinates (UX baseline gap 8e slice 3).
    #[serde(default)]
    pub(crate) dimension_file_records: Vec<Option<Vec<(String, String)>>>,
    /// RefEDA SmartUnions (grouping / parametric objects) as read; members carry `union_index` (since 0.18.0).
    #[serde(default)]
    pub(crate) smart_unions: Vec<SmartUnion>,
    /// Pads whose solder-mask opening follows the rules and is closed (`Expansion::None`) because the
    /// SolderMaskExpansion rule that applies to them tents them (since 0.25.0). The pad itself cannot tell this from
    /// a pad without an opening of its own – [`BoardBuilder::refresh_rule_tenting`] needs it to give the opening
    /// back when the rules change.
    #[serde(default)]
    pub(crate) rule_tented_pads: std::collections::BTreeSet<PadId>,
    /// Component classes in file order (since 0.26.0; see [`ComponentClass`]).
    #[serde(default)]
    pub(crate) component_classes: Vec<ComponentClass>,
    /// Differential pair classes in file order (QUEUE Q-054; see [`DiffPairClass`]).
    #[serde(default)]
    pub(crate) diff_pair_classes: Vec<DiffPairClass>,
    /// Polygon classes in file order (QUEUE Q-101; `Classes6` KIND=7, the reference's own "All Polygons" included).
    #[serde(default)]
    pub(crate) polygon_classes: Vec<crate::DiffPairClass>,
    /// Snap grids (index 0 = the Global Board Snap Grid; empty = a board without grid records, see
    /// [`Board::grids`]) – since 0.27.0.
    #[serde(default)]
    pub(crate) grids: Vec<crate::grid::BoardGrid>,
    /// Snap guides (Guide Manager, Place › Work Guides – QUEUE Q-075) – since 0.31.0.
    #[serde(default)]
    pub(crate) guides: Vec<crate::grid::SnapGuide>,
    /// File records of the library footprint of components placed from a library in the editor (since 0.30.0,
    /// QUEUE Q-044) – see [`FootprintRecords`]. Session data: not serialised, not part of board equality.
    #[serde(skip)]
    pub(crate) footprint_records: FootprintRecordStore,
}

/// A library footprint as its file stores it, kept with a component that was placed from the library in the
/// editor so that a file writer can store the component with the footprint's own records (QUEUE Q-044). The model
/// does not look into `data`; `format` names what it is (`"refeda-pcbdoc"`: the footprint's primitives regrouped as
/// an in-memory PcbDoc, everything free, footprint origin = board origin – what `tr_io_refeda::pcblib` reads).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FootprintRecords {
    pub library: String,
    pub name: String,
    pub format: String,
    pub data: Vec<u8>,
}

/// [`FootprintRecords`] per component. Compares equal to any other store: the records are how a component came to
/// the board, not what the board is.
#[derive(Debug, Clone, Default)]
pub struct FootprintRecordStore(pub(crate) BTreeMap<ComponentId, std::sync::Arc<FootprintRecords>>);

impl PartialEq for FootprintRecordStore {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// One RefEDA SmartUnion record (`SmartUnions/Data`). Type 9 = parametric rectangle ("Rectangles"): RefEDA REBUILDS its
/// member tracks / arcs from `X1 / Y1 / X2 / Y2`, `LINEWIDTH`, `CORNERMODE`, `CHAMFERFILLETSIZE` on load (RefEDA oracle
/// R20261106T2009_RT1c) – a member edited without its union is discarded. See tr-io-refeda `docs/smartunion.md`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SmartUnion {
    /// `UNIONINDEX` – the value member records carry.
    pub index: u32,
    /// `UNIONTYPE`.
    pub kind: u32,
    /// Name from `UnionNames` (empty when absent).
    pub name: String,
    /// Every `KEY=VALUE` pair of the record in file order (keys may repeat, e.g. `X1` / `Y1`).
    pub params: Vec<(String, String)>,
}

impl SmartUnion {
    /// Type 9: parametric rectangle.
    pub const RECTANGLE: u32 = 9;
    /// First value of `key`.
    pub fn param(&self, key: &str) -> Option<&str> {
        self.params
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
}

/// Everything a component owns (UX baseline gap 7b – component copy / paste): its pads, tracks, arcs, fills, regions,
/// texts (designator / comment / other) and 3D bodies in board order, each with its own ID and `component` set.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ComponentParts {
    pub pads: Vec<Pad>,
    pub tracks: Vec<Track>,
    pub arcs: Vec<Arc>,
    pub fills: Vec<Fill>,
    pub regions: Vec<Region>,
    pub texts: Vec<Text>,
    pub bodies: Vec<ComponentBody>,
    /// Vias of the footprint (QUEUE Q-096 phase 5).
    pub vias: Vec<Via>,
    /// Number of copper layers of the stack the via spans (`Via::from` / `to`) are counted in; 0 = the stack of
    /// the board the parts are given to. A library footprint is described on the library's own stack:
    /// [`BoardBuilder::add_component_copy`] refits its vias to the board's ([`Via::refit`]).
    pub copper: u8,
}

impl ComponentParts {
    /// Number of primitives (all kinds).
    pub fn len(&self) -> usize {
        self.pads.len()
            + self.tracks.len()
            + self.arcs.len()
            + self.fills.len()
            + self.regions.len()
            + self.texts.len()
            + self.bodies.len()
            + self.vias.len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// One line RefEDA generates for a dimension object (extension line, dimension line piece, arrow stroke).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DimLine {
    pub start: Point,
    pub end: Point,
    pub width: Coord,
}

/// A dimension object (RefEDA `Dimensions6`) and the lines RefEDA draws for it. The member lines are NOT primitives
/// of the board (no `Tracks6` records): RefEDA rebuilds them from the dimension parameters, so they live here and
/// never reach the track store / writer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Dimension {
    pub layer: Layer,
    /// RefEDA `DIMENSIONKIND` (1 = linear).
    pub kind: u8,
    pub lines: Vec<DimLine>,
    /// The value text RefEDA generates (prefix + measured value + suffix) with its placement; `None` when the
    /// reader did not generate one. Old JSON loads as `None`.
    #[serde(default)]
    pub text: Option<DimText>,
}

/// The text RefEDA generates for a dimension object (read-only, like the lines).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DimText {
    /// The displayed string, e.g. `53.00mm` (decimal point `.`).
    pub text: String,
    /// The text location (RefEDA `XLocation` / `YLocation` of the text: the anchor every board text uses).
    pub position: Point,
    pub height: Coord,
    /// Stroke width (stroke font; RefEDA `TEXTLINEWIDTH`).
    pub stroke_width: Coord,
    /// Degrees, counter-clockwise.
    pub rotation: Angle,
    pub font: Font,
}

/// The drill symbol a hole tool gets on the Drill Drawing layer (RefEDA `DrillManager` record `HOLEMARK`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DrillMark {
    /// Hole size (diameter, slot width).
    pub size: Coord,
    /// Slot length (0 = round hole).
    pub length: Coord,
    pub plated: bool,
    /// Symbol number: `mark % 8` = base symbol, `mark / 8` = number of inner copies.
    pub mark: u32,
}

/// Drill symbol settings of a board: symbol half size (RefEDA `DRILLSYMBOLSIZE`, 0 = not set) and one mark per tool.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DrillSymbols {
    pub size: Coord,
    pub marks: Vec<DrillMark>,
}

impl Board {
    /// Marker id of the board outline in the edit journal (since 0.7.0; never allocated – ids start at 1).
    pub const OUTLINE_ID: ObjectId = ObjectId(0);
}

impl Board {
    pub fn builder(copper_layers: u8, thickness: Coord) -> BoardBuilder {
        BoardBuilder::new(copper_layers, thickness)
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    /// The board's name (= its file name, e.g. `Demo.PcbDoc`); File › Save As renames it (Q-362).
    pub fn set_name(&mut self, n: impl Into<String>) {
        self.name = n.into();
    }
    pub fn stackup(&self) -> &Stackup {
        &self.stackup
    }
    pub fn copper_count(&self) -> u8 {
        self.stackup.copper_count()
    }
    pub fn shape(&self) -> &BoardShape {
        &self.shape
    }
    pub fn outline(&self) -> &Contour {
        &self.shape.outline
    }
    /// Every board cut-out, whichever home it has: the contours kept with the board shape ([`BoardShape::cutouts`]
    /// – what a KiCad board brings) and the outer rings of the regions of kind Board Cutout (what a RefEDA board
    /// brings and what Design › Board Shape › Define Board Cutout makes; any layer – a board cut-out goes through
    /// the whole board). The id is the cut-out's own or the region's. Pours, planes, the board-edge check and the
    /// canvas read the cut-outs through this, so both homes behave alike (QUEUE Q-053).
    pub fn board_cutouts(&self) -> impl Iterator<Item = (ObjectId, &Contour)> + '_ {
        self.shape
            .cutouts
            .iter()
            .map(|(id, c)| (ObjectId(id.0), c))
            .chain(
                self.regions
                    .iter()
                    .filter(|r| r.kind == RegionKind::BoardCutout)
                    .map(|r| (ObjectId(r.id.0), &r.shape.outer)),
            )
    }
    pub fn origin(&self) -> Point {
        self.origin
    }
    /// Snap grids as stored (index 0 = global). Empty when the file had no grid records.
    pub fn grids(&self) -> &[crate::grid::BoardGrid] {
        &self.grids
    }
    /// The grids with a default global grid when the board has none: metric 0.1 mm (the owner's convention: boards
    /// default to mm; the editor's fixed grid before Q-071). Corpus boards store their own (5 mil on all of them).
    pub fn grids_or_default(&self) -> Vec<crate::grid::BoardGrid> {
        if self.grids.is_empty() {
            vec![crate::grid::BoardGrid::default_global()]
        } else {
            self.grids.clone()
        }
    }
    /// The grid that applies at `p` (see [`crate::grid::grid_index_at`]).
    pub fn grid_at(&self, p: Point, component_action: bool) -> crate::grid::BoardGrid {
        let g = self.grids_or_default();
        let i = crate::grid::grid_index_at(&g, p, component_action).unwrap_or(0);
        g[i].clone()
    }
    /// `p` snapped to the grid that applies there, then onto the file resolution (1e-4 mil) so a stored coordinate
    /// is exact.
    pub fn snap(&self, p: Point, component_action: bool) -> Point {
        crate::grid::snap_point(&self.grids, p, component_action)
    }
    /// Snap guides as stored.
    pub fn guides(&self) -> &[crate::grid::SnapGuide] {
        &self.guides
    }
    /// [`Board::snap`] and then onto an enabled guide within `range` (see [`crate::grid::snap_point_guided`]).
    pub fn snap_guided(&self, p: Point, component_action: bool, range: Coord) -> Point {
        crate::grid::snap_point_guided(&self.grids, &self.guides, p, component_action, range)
    }
    /// Drill symbol settings (Drill Drawing layer).
    pub fn drill_symbols(&self) -> &DrillSymbols {
        &self.drill_symbols
    }
    /// Dimension objects with their generated lines.
    pub fn dimensions(&self) -> &[Dimension] {
        &self.dimensions
    }
    /// File record of the dimension at `index` when it was added in the editor (see [`Board::dimensions`]).
    pub fn dimension_record(&self, index: usize) -> Option<&[(String, String)]> {
        self.dimension_records
            .iter()
            .find(|(i, _)| *i == index)
            .map(|(_, r)| r.as_slice())
    }
    /// `Dimensions6` record index of the dimension at `index` when it was read from a file (see
    /// [`BoardBuilder::push_dimension_from_file`]); `None` for a dimension added in the editor.
    pub fn dimension_source(&self, index: usize) -> Option<u32> {
        self.dimension_sources.get(index).copied().flatten()
    }
    /// The dimension at `index` references objects (pads / tracks) – an associative dimension read from a file.
    pub fn dimension_is_associative(&self, index: usize) -> bool {
        self.dimension_assoc.get(index).copied().unwrap_or(false)
    }
    /// The `Dimensions6` record (key / value pairs in file order) of the dimension at `index` when it was read from a
    /// file and the reader kept it (see [`BoardBuilder::set_dimension_file_record`]).
    pub fn dimension_file_record(&self, index: usize) -> Option<&[(String, String)]> {
        self.dimension_file_records
            .get(index)
            .and_then(|r| r.as_deref())
    }
    /// RefEDA SmartUnions read from the file (empty for native boards).
    pub fn smart_unions(&self) -> &[SmartUnion] {
        &self.smart_unions
    }
    /// Pads tented by the SolderMaskExpansion rule that applies to them (see [`BoardBuilder::refresh_rule_tenting`]).
    pub fn rule_tented_pads(&self) -> &std::collections::BTreeSet<PadId> {
        &self.rule_tented_pads
    }
    /// Whether the SolderMaskExpansion rule that applies to `pad` tents it: a through-hole pad when both sides are
    /// tented, a surface pad when its own side is (the reference's behaviour for a pad whose mask follows the rules).
    pub fn pad_tented_by_rule(&self, pad: &Pad) -> bool {
        let t = |side: Side| self.pad_mask_rule_on(pad, side).and_then(|r| r.tenting);
        let (top, bottom) = (
            t(Side::Top).is_some_and(|x| x.0),
            t(Side::Bottom).is_some_and(|x| x.1),
        );
        match &pad.stack {
            PadStack::Through { .. } => top && bottom,
            PadStack::Smd { layer, .. } => {
                let last = self.copper_count().saturating_sub(1);
                if *layer == Layer::Copper(last) && last > 0 {
                    bottom
                } else {
                    top
                }
            }
        }
    }
    pub fn defaults(&self) -> &Defaults {
        &self.defaults
    }
    /// The next ID the board would allocate (IDs below it were used at some point).
    pub fn next_id(&self) -> u64 {
        self.ids.peek()
    }
    pub fn kind_of(&self, id: impl Into<ObjectId>) -> Option<ObjKind> {
        self.kinds.get(&id.into().0).copied()
    }
    /// The primitives owned by component `c` in board order (see [`ComponentParts`]).
    /// The library records of a component placed from a library in the editor (see [`FootprintRecords`]); `None`
    /// for a component read from a file.
    pub fn footprint_records(&self, c: ComponentId) -> Option<&std::sync::Arc<FootprintRecords>> {
        self.footprint_records.0.get(&c)
    }
    pub fn component_parts(&self, c: ComponentId) -> ComponentParts {
        macro_rules! own {
            ($s:ident) => {
                self.$s
                    .iter()
                    .filter(|o| o.component == Some(c))
                    .cloned()
                    .collect()
            };
        }
        ComponentParts {
            pads: own!(pads),
            tracks: own!(tracks),
            arcs: own!(arcs),
            fills: own!(fills),
            regions: own!(regions),
            texts: own!(texts),
            bodies: own!(bodies),
            vias: own!(vias),
            copper: self.copper_count(),
        }
    }

    pub fn nets(&self) -> &Store<Net> {
        &self.nets
    }
    pub fn net(&self, id: NetId) -> Option<&Net> {
        self.nets.get(id)
    }
    pub fn net_by_name(&self, name: &str) -> Option<&Net> {
        self.nets.iter().find(|n| n.name == name)
    }
    pub fn net_name(&self, id: Option<NetId>) -> Option<&str> {
        id.and_then(|i| self.net(i)).map(|n| n.name.as_str())
    }
    pub fn net_classes(&self) -> &Store<NetClass> {
        &self.classes
    }
    pub fn classes_of(&self, net: NetId) -> impl Iterator<Item = &NetClass> {
        self.classes.iter().filter(move |c| c.nets.contains(&net))
    }
    pub fn diff_pairs(&self) -> &Store<DiffPair> {
        &self.diff_pairs
    }
    pub fn diff_pair_of(&self, net: NetId) -> Option<&DiffPair> {
        self.diff_pairs
            .iter()
            .find(|d| d.positive == net || d.negative == net)
    }
    pub fn components(&self) -> &Store<Component> {
        &self.components
    }
    pub fn component(&self, id: ComponentId) -> Option<&Component> {
        self.components.get(id)
    }
    pub fn component_by_designator(&self, d: &str) -> Option<&Component> {
        self.components.iter().find(|c| c.designator == d)
    }
    pub fn pads(&self) -> &Store<Pad> {
        &self.pads
    }
    pub fn pad(&self, id: PadId) -> Option<&Pad> {
        self.pads.get(id)
    }
    pub fn pads_of(&self, c: ComponentId) -> impl Iterator<Item = &Pad> {
        self.pads.iter().filter(move |p| p.component == Some(c))
    }
    pub fn tracks(&self) -> &Store<Track> {
        &self.tracks
    }
    pub fn track(&self, id: TrackId) -> Option<&Track> {
        self.tracks.get(id)
    }
    pub fn arcs(&self) -> &Store<Arc> {
        &self.arcs
    }
    pub fn arc(&self, id: ArcId) -> Option<&Arc> {
        self.arcs.get(id)
    }
    pub fn vias(&self) -> &Store<Via> {
        &self.vias
    }
    pub fn via(&self, id: ViaId) -> Option<&Via> {
        self.vias.get(id)
    }
    pub fn fills(&self) -> &Store<Fill> {
        &self.fills
    }
    pub fn regions(&self) -> &Store<Region> {
        &self.regions
    }
    pub fn polygons(&self) -> &Store<Polygon> {
        &self.polygons
    }
    pub fn polygon(&self, id: PolygonId) -> Option<&Polygon> {
        self.polygons.get(id)
    }
    /// The first free name of the polygon naming scheme `<net>_L<nn>_P<nnn>` (net "NONET" without a net, copper
    /// layer number counted from the top = L01, other layers L00) – the name of a new or pasted auto-named pour.
    pub fn free_polygon_name(&self, layer: Layer, net: Option<NetId>) -> String {
        let n = net
            .and_then(|n| self.net(n))
            .map_or("NONET".to_string(), |n| n.name.clone())
            .replace('|', "_");
        let l = match layer {
            Layer::Copper(i) => i as usize + 1,
            _ => 0,
        };
        (0..)
            .map(|k| format!("{n}_L{l:02}_P{k:03}"))
            .find(|name| !self.polygons.iter().any(|p| &p.name == name))
            .expect("free name")
    }
    pub fn texts(&self) -> &Store<Text> {
        &self.texts
    }
    pub fn keepouts(&self) -> &Store<Keepout> {
        &self.keepouts
    }
    /// Component 3D bodies (since 0.3.0).
    pub fn bodies(&self) -> &Store<ComponentBody> {
        &self.bodies
    }
    pub fn bodies_of(&self, c: ComponentId) -> impl Iterator<Item = &ComponentBody> {
        self.bodies.iter().filter(move |b| b.component == Some(c))
    }
    /// Models embedded in the board file (since 0.3.0).
    pub fn embedded_models(&self) -> &[EmbeddedModel] {
        &self.models
    }
    pub fn embedded_model(&self, id: &str) -> Option<&EmbeddedModel> {
        self.models.iter().find(|m| m.id == id)
    }
    pub fn rules(&self) -> &Store<Rule> {
        &self.rules
    }

    /// Routing-layer record keys → copper index (since 0.23.0; see [`BoardBuilder::set_rule_layer_keys`]).
    pub fn rule_layer_keys(&self) -> &[(String, u8)] {
        &self.rule_layer_keys
    }

    /// Design Rule Checker options (since 0.24.0; see [`BoardBuilder::set_drc_options`]).
    pub fn drc_options(&self) -> &crate::DrcOptions {
        &self.drc_options
    }

    /// Component classes in file order, the reference tool's own ones included (since 0.26.0).
    pub fn component_classes(&self) -> &[ComponentClass] {
        &self.component_classes
    }

    /// Differential pair classes in file order, the reference tool's own one included (QUEUE Q-054).
    pub fn diff_pair_classes(&self) -> &[DiffPairClass] {
        &self.diff_pair_classes
    }

    /// Polygon classes in file order, the reference tool's own one ("All Polygons", `auto`) included (QUEUE Q-101).
    /// Members are pour names (the record's `M0`, `M1` … – UNVERIFIED: the corpus has no user polygon class).
    pub fn polygon_classes(&self) -> &[crate::DiffPairClass] {
        &self.polygon_classes
    }

    /// Names of the user component classes (not `auto`) that list `designator` as a member (since 0.26.0).
    pub fn component_classes_of<'a>(
        &'a self,
        designator: &'a str,
    ) -> impl Iterator<Item = &'a str> + 'a {
        self.component_classes
            .iter()
            .filter(move |c| !c.auto && c.members.iter().any(|m| m == designator))
            .map(|c| c.name.as_str())
    }

    /// Names of every component class `designator` is in, the reference tool's own ones included: "All Components" has
    /// every component, the others the members the file lists.
    pub fn component_class_names(&self, designator: &str) -> Vec<&str> {
        let own = |c: &ComponentClass| c.auto && c.name == ALL_COMPONENTS;
        self.component_classes
            .iter()
            .filter(|c| own(c) || c.members.iter().any(|m| m == designator))
            .map(|c| c.name.as_str())
            .collect()
    }

    /// Names of every differential pair class the pair `name` is in ("All Differential Pairs" has every pair).
    pub fn diff_pair_class_names(&self, name: &str) -> Vec<&str> {
        let own = |c: &DiffPairClass| c.auto && c.name == ALL_DIFF_PAIRS;
        self.diff_pair_classes
            .iter()
            .filter(|c| own(c) || c.members.iter().any(|m| m == name))
            .map(|c| c.name.as_str())
            .collect()
    }

    /// [`Board::component_class_names`] of every component at once, by designator.
    pub fn component_class_map(&self) -> HashMap<&str, Vec<&str>> {
        let all = self.components.iter().map(|c| c.designator.as_str());
        let of = |c: &'_ ComponentClass| c.auto && c.name == ALL_COMPONENTS;
        let list = self
            .component_classes
            .iter()
            .map(|c| (c.name.as_str(), of(c), &c.members));
        class_map(all, list)
    }

    /// [`Board::diff_pair_class_names`] of every pair at once, by name.
    pub fn diff_pair_class_map(&self) -> HashMap<&str, Vec<&str>> {
        let all = self.diff_pairs.iter().map(|d| d.name.as_str());
        let of = |c: &'_ DiffPairClass| c.auto && c.name == ALL_DIFF_PAIRS;
        let list = self
            .diff_pair_classes
            .iter()
            .map(|c| (c.name.as_str(), of(c), &c.members));
        class_map(all, list)
    }

    /// The reference tool's own classes the file has without members: who is in them is not known.
    pub fn unlisted_class_names(&self) -> Vec<&str> {
        let comps = self
            .component_classes
            .iter()
            .filter(|c| c.auto && c.members.is_empty() && c.name != ALL_COMPONENTS);
        let pairs = self
            .diff_pair_classes
            .iter()
            .filter(|c| c.auto && c.members.is_empty() && c.name != ALL_DIFF_PAIRS);
        comps
            .map(|c| c.name.as_str())
            .chain(pairs.map(|c| c.name.as_str()))
            .collect()
    }

    /// The rules of one type in priority order (1 = highest first; ties by id), extra view rules left out
    /// (since 0.23.0) – what the rules editor lists under a type.
    pub fn rules_of_type(&self, ty: &crate::rule_types::RuleType) -> Vec<&Rule> {
        let mut v: Vec<&Rule> = self
            .rules
            .iter()
            .filter(|r| !r.is_derived() && &r.rule_type() == ty)
            .collect();
        v.sort_by_key(|r| (r.priority, r.id));
        v
    }

    /// Kind-aware rule lookup (since 0.8.1, LGEO request 20): the first enabled rule of the wanted kind (by priority)
    /// whose scopes match `a` (and `b` for pair rules, either order), each object given with its kind (`"Polygon"`,
    /// `"Pad"`, `"Via"` …; `None` = unknown). `rules::resolve_kind` over this board's rules; rules whose scope still
    /// cannot be evaluated are skipped.
    pub fn rule_for_kind<F>(
        &self,
        kind_ok: F,
        a: (&ObjCtx, Option<&str>),
        b: Option<(&ObjCtx, Option<&str>)>,
    ) -> Option<&Rule>
    where
        F: Fn(&RuleKind) -> bool,
    {
        resolve_scopes(self.rules.iter(), kind_ok, a, b, |s, (o, kind)| {
            self.scope_holds(s, o, kind)
        })
        .0
    }

    /// Does `scope` select the object? Like [`crate::rules::scope_matches_kind`], with what the board knows on top of
    /// the context: its own layer names, the number of copper layers and the footprint of the component. Without them
    /// a query such as `IsTrack And OnLayer('Bottom Layer')` is not evaluated and its rule is passed over.
    pub fn scope_holds(&self, scope: &Scope, o: &ObjCtx, kind: Option<&str>) -> Option<bool> {
        let asks = |word: &str| match scope {
            Scope::Query(q) => q.to_ascii_lowercase().contains(word),
            Scope::DiffPairClass(_) => word == "class",
            _ => false,
        };
        if !matches!(scope, Scope::Query(_) | Scope::DiffPairClass(_)) {
            return crate::rules::scope_matches_known(scope, o, kind, &Known::default());
        }
        let layer_name = o.layer.map(|l| self.stackup.layer_name(l));
        let mut named = self
            .components
            .iter()
            .filter(|c| Some(c.designator.as_str()) == o.component);
        // components that share a designator but not the footprint: which one is meant is not known
        let footprint = named
            .next()
            .map(|c| c.footprint.as_str())
            .filter(|f| named.all(|c| c.footprint == *f));
        let names = if asks("existsonlayer") {
            self.copper_names()
        } else {
            Vec::new()
        };
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let (component_classes, diff_pair_classes, unlisted) = if asks("class") {
            (
                o.component.map(|d| self.component_class_names(d)),
                o.diff_pair.map(|d| self.diff_pair_class_names(d)),
                self.unlisted_class_names(),
            )
        } else {
            Default::default()
        };
        let known = Known {
            copper_count: Some(self.copper_count()),
            layer_name: layer_name.as_deref(),
            footprint,
            all_layers: self.vias_span_all().then_some(&names[..]),
            component_classes: Some(component_classes.as_deref().unwrap_or_default()),
            diff_pair_classes: Some(diff_pair_classes.as_deref().unwrap_or_default()),
            unlisted_classes: &unlisted,
        };
        crate::rules::scope_matches_known(scope, o, kind, &known)
    }

    /// Names of the copper layers from top to bottom.
    pub fn copper_names(&self) -> Vec<String> {
        (0..self.copper_count())
            .map(|l| self.stackup.layer_name(Layer::Copper(l)))
            .collect()
    }

    /// No blind or buried vias: every via is on every copper layer.
    pub fn vias_span_all(&self) -> bool {
        let last = self.copper_count().saturating_sub(1);
        self.vias
            .iter()
            .all(|v| v.from.min(v.to) == 0 && v.from.max(v.to) >= last)
    }

    /// All copper primitives present on copper layer `index` (vias spanning it, pads with copper there, everything
    /// else whose layer is `Copper(index)`). Polygons are listed by outline; their fill is in `Polygon::fill`.
    pub fn copper_on(&self, index: u8) -> Vec<CopperRef<'_>> {
        let l = Layer::Copper(index);
        let n = self.copper_count();
        let mut v: Vec<CopperRef> = Vec::new();
        v.extend(
            self.tracks
                .iter()
                .filter(|t| t.layer == l && !t.flags.keepout)
                .map(CopperRef::Track),
        );
        v.extend(
            self.arcs
                .iter()
                .filter(|t| t.layer == l && !t.flags.keepout)
                .map(CopperRef::Arc),
        );
        v.extend(
            self.vias
                .iter()
                .filter(|t| t.spans(index))
                .map(CopperRef::Via),
        );
        v.extend(
            self.pads
                .iter()
                .filter(|p| p.shape_on(index, n).is_some())
                .map(CopperRef::Pad),
        );
        v.extend(
            self.fills
                .iter()
                .filter(|t| t.layer == l && !t.flags.keepout)
                .map(CopperRef::Fill),
        );
        v.extend(
            self.regions
                .iter()
                .filter(|t| t.layer == l && t.kind == RegionKind::Copper && !t.flags.keepout)
                .map(CopperRef::Region),
        );
        v.extend(
            self.polygons
                .iter()
                .filter(|t| t.layer == l)
                .map(CopperRef::Polygon),
        );
        v
    }

    /// Everything that carries `net` on any layer.
    pub fn copper_of_net(&self, net: NetId) -> Vec<CopperRef<'_>> {
        let mut v: Vec<CopperRef> = Vec::new();
        v.extend(
            self.tracks
                .iter()
                .filter(|t| t.net == Some(net))
                .map(CopperRef::Track),
        );
        v.extend(
            self.arcs
                .iter()
                .filter(|t| t.net == Some(net))
                .map(CopperRef::Arc),
        );
        v.extend(
            self.vias
                .iter()
                .filter(|t| t.net == Some(net))
                .map(CopperRef::Via),
        );
        v.extend(
            self.pads
                .iter()
                .filter(|t| t.net == Some(net))
                .map(CopperRef::Pad),
        );
        v.extend(
            self.fills
                .iter()
                .filter(|t| t.net == Some(net))
                .map(CopperRef::Fill),
        );
        v.extend(
            self.regions
                .iter()
                .filter(|t| t.net == Some(net))
                .map(CopperRef::Region),
        );
        v.extend(
            self.polygons
                .iter()
                .filter(|t| t.net == Some(net))
                .map(CopperRef::Polygon),
        );
        v
    }

    /// Bounding box of the outline, or of all copper if the outline is empty.
    pub fn bbox(&self) -> Rect {
        if !self.shape.outline.is_empty() {
            return self.shape.outline.bbox();
        }
        let mut r = Rect::EMPTY;
        for i in 0..self.copper_count() {
            for c in self.copper_on(i) {
                r = r.union(c.bbox());
            }
        }
        r
    }

    fn ctx_names(&self, net: Option<NetId>) -> (Option<&str>, Vec<&str>, Option<&str>) {
        let name = self.net_name(net);
        let classes: Vec<&str> = net
            .map(|n| self.classes_of(n).map(|c| c.name.as_str()).collect())
            .unwrap_or_default();
        let dp = net
            .and_then(|n| self.diff_pair_of(n))
            .map(|d| d.name.as_str());
        (name, classes, dp)
    }

    /// Copper clearance between two nets on a layer from the rules (first matching by priority; rules with raw
    /// queries are skipped), else `defaults.clearance`.
    pub fn clearance(&self, a: Option<NetId>, b: Option<NetId>, layer: Layer) -> Coord {
        let (an, ac, ad) = self.ctx_names(a);
        let (bn, bc, bd) = self.ctx_names(b);
        let ca = ObjCtx {
            net: an,
            classes: &ac,
            layer: Some(layer),
            component: None,
            diff_pair: ad,
        };
        let cb = ObjCtx {
            net: bn,
            classes: &bc,
            layer: Some(layer),
            component: None,
            diff_pair: bd,
        };
        match self.rule_for_kind(
            |k| matches!(k, RuleKind::Clearance { .. }),
            (&ca, None),
            Some((&cb, None)),
        ) {
            Some(Rule {
                kind: RuleKind::Clearance { gap },
                ..
            }) => *gap,
            _ => self.defaults.clearance,
        }
    }

    /// Track width range for a net on a layer.
    pub fn width_rule(&self, net: Option<NetId>, layer: Layer) -> Range3 {
        let (n, c, d) = self.ctx_names(net);
        let o = ObjCtx {
            net: n,
            classes: &c,
            layer: Some(layer),
            component: None,
            diff_pair: d,
        };
        match self.rule_for_kind(|k| matches!(k, RuleKind::Width { .. }), (&o, None), None) {
            Some(Rule {
                kind: RuleKind::Width { width },
                ..
            }) => *width,
            _ => self.defaults.width,
        }
    }

    /// Via style (diameter, hole) preferred values for a net.
    pub fn via_style(&self, net: Option<NetId>) -> (Range3, Range3) {
        let (n, c, d) = self.ctx_names(net);
        let o = ObjCtx {
            net: n,
            classes: &c,
            layer: None,
            component: None,
            diff_pair: d,
        };
        match self.rule_for_kind(|k| matches!(k, RuleKind::ViaStyle { .. }), (&o, None), None) {
            Some(Rule {
                kind: RuleKind::ViaStyle { diameter, hole },
                ..
            }) => (*diameter, *hole),
            _ => (
                Range3::fixed(self.defaults.via_diameter),
                Range3::fixed(self.defaults.via_hole),
            ),
        }
    }

    /// Fill / region by ID (since 0.4.0).
    pub fn fill(&self, id: FillId) -> Option<&Fill> {
        self.fills.get(id)
    }
    pub fn region(&self, id: RegionId) -> Option<&Region> {
        self.regions.get(id)
    }

    /// Clearance between two objects on a layer (since 0.4.0): the first enabled clearance rule (by priority) whose
    /// scopes match the pair, queries evaluated with the objects' kind and component (`IsPad`, `InComponent(…)` …),
    /// raised to a pad's own clearance override; rules whose query cannot be evaluated are skipped, and so are the
    /// rules for objects of the same net (`NetScope::SameNet`) when the nets differ.
    /// Since 0.6.0 = `clearance_for(&ObjDesc::of(self, a), &ObjDesc::of(self, b), layer)`.
    pub fn clearance_between(&self, a: ObjectId, b: ObjectId, layer: Layer) -> Coord {
        self.clearance_for(&ObjDesc::of(self, a), &ObjDesc::of(self, b), layer)
    }

    /// Clearance between two object DESCRIPTIONS on a layer (since 0.6.0, LRT request 15) – for copper that has no
    /// id yet (a track being routed, a shoved segment before commit). Same resolver as [`Board::clearance_between`]:
    /// first enabled clearance rule by priority whose scopes match the pair (kind / component queries evaluated),
    /// rules that cannot be evaluated skipped, result raised to either side's `clearance_override`.
    pub fn clearance_for(&self, a: &ObjDesc, b: &ObjDesc, layer: Layer) -> Coord {
        let comp = |c: Option<ComponentId>| {
            c.and_then(|c| self.component(c))
                .map(|c| c.designator.as_str())
        };
        let (an, ac, ad) = self.ctx_names(a.net);
        let (bn, bc, bd) = self.ctx_names(b.net);
        let ca = ObjCtx {
            net: an,
            classes: &ac,
            layer: Some(layer),
            component: comp(a.component),
            diff_pair: ad,
        };
        let cb = ObjCtx {
            net: bn,
            classes: &bc,
            layer: Some(layer),
            component: comp(b.component),
            diff_pair: bd,
        };
        let (ka, kb) = (a.query_kind(), b.query_kind());
        let same_net = a.net.is_some() && a.net == b.net;
        let mut rules: Vec<&Rule> = self
            .rules
            .iter()
            .filter(|r| r.enabled && matches!(r.kind, RuleKind::Clearance { .. }))
            .filter(|r| same_net || r.net_scope != NetScope::SameNet)
            .collect();
        rules.sort_by_key(|r| (r.priority, r.id));
        let m = |s: &Scope, c: &ObjCtx, k: &str| self.scope_holds(s, c, Some(k));
        let mut gap = self.defaults.clearance;
        for r in rules {
            let ab = m(&r.scope1, &ca, ka)
                .zip(m(&r.scope2, &cb, kb))
                .map(|(x, y)| x && y);
            let ba = m(&r.scope1, &cb, kb)
                .zip(m(&r.scope2, &ca, ka))
                .map(|(x, y)| x && y);
            let hit = match (ab, ba) {
                (Some(true), _) | (_, Some(true)) => true,
                (Some(false), Some(false)) => false,
                _ => continue, // not evaluable – skipped like the resolver does
            };
            if hit {
                if let RuleKind::Clearance { gap: g } = r.kind {
                    gap = g;
                }
                break;
            }
        }
        gap.max(a.clearance_override.unwrap_or(0))
            .max(b.clearance_override.unwrap_or(0))
    }

    /// Solder-mask opening growth for a pad (since 0.4.0): `Manual(v)` → v, `None` → `None` (tented), `FromRules` →
    /// the first matching `SolderMaskExpansion` rule, else 4 mil (RefEDA default).
    pub fn mask_expansion(&self, pad: &Pad) -> Option<Coord> {
        self.expansion(pad, pad.solder_mask, true)
    }
    /// Paste opening growth for an SMD pad (since 0.4.0), default 0.
    pub fn paste_expansion(&self, pad: &Pad) -> Option<Coord> {
        self.expansion(pad, pad.paste_mask, false)
    }
    fn expansion(&self, pad: &Pad, e: Expansion, mask: bool) -> Option<Coord> {
        match e {
            Expansion::Manual(v) => return Some(v),
            Expansion::None => return None,
            Expansion::FromRules => {}
        }
        let (n, c, d) = self.ctx_names(pad.net);
        let comp = pad
            .component
            .and_then(|c| self.component(c))
            .map(|c| c.designator.as_str());
        let o = ObjCtx {
            net: n,
            classes: &c,
            layer: None,
            component: comp,
            diff_pair: d,
        };
        let r = resolve(
            self.rules.iter(),
            |k| {
                if mask {
                    matches!(k, RuleKind::SolderMaskExpansion { .. })
                } else {
                    matches!(k, RuleKind::PasteMaskExpansion { .. })
                }
            },
            &o,
            None,
        )
        .0;
        Some(match r.map(|r| &r.kind) {
            Some(RuleKind::SolderMaskExpansion { expansion })
            | Some(RuleKind::PasteMaskExpansion { expansion }) => *expansion,
            _ if mask => crate::units::mil(4.0),
            _ => 0,
        })
    }

    /// Solder-mask opening growth of a pad on one side (since 0.6.0, LOUT request 19): like
    /// [`Board::mask_expansion`], but rules scoped to a layer (`OnLayer(..)`, `Scope::Layer`) are evaluated with that
    /// side – a rule matches when its layer is the side's solder-mask layer OR the side's outer copper layer (the
    /// reference tool accepts both spellings; which one its own rules use is UNVERIFIED). The caller decides whether
    /// the pad has an opening on that side at all (an SMD pad on top has none on the bottom).
    pub fn mask_expansion_on(&self, pad: &Pad, side: Side) -> Option<Coord> {
        let comp = pad
            .component
            .and_then(|c| self.component(c))
            .map(|c| c.designator.as_str());
        self.side_expansion(pad.solder_mask, pad.net, comp, side, true)
    }
    /// Paste opening growth of a pad on one side (since 0.6.0), see [`Board::mask_expansion_on`]; layer scopes are
    /// evaluated with the side's paste layer or outer copper layer. Default 0.
    pub fn paste_expansion_on(&self, pad: &Pad, side: Side) -> Option<Coord> {
        let comp = pad
            .component
            .and_then(|c| self.component(c))
            .map(|c| c.designator.as_str());
        self.side_expansion(pad.paste_mask, pad.net, comp, side, false)
    }
    /// Solder-mask opening growth of a via on one side (since 0.6.0, LOUT request 19): `None` when the via is tented
    /// on that side (`tented_top` / `tented_bottom`) or its expansion is `Expansion::None`; `Manual(v)` → v; else the
    /// first matching `SolderMaskExpansion` rule evaluated as for pads (kind `Via` for `IsVia` queries), else 4 mil.
    pub fn via_mask_expansion_on(&self, via: &Via, side: Side) -> Option<Coord> {
        let tented = match side {
            Side::Top => via.tented_top,
            Side::Bottom => via.tented_bottom,
        };
        if tented {
            return None;
        }
        self.side_expansion_kind(via.solder_mask, via.net, None, side, true, "Via")
    }
    fn side_expansion(
        &self,
        e: Expansion,
        net: Option<NetId>,
        comp: Option<&str>,
        side: Side,
        mask: bool,
    ) -> Option<Coord> {
        self.side_expansion_kind(e, net, comp, side, mask, "Pad")
    }
    fn side_expansion_kind(
        &self,
        e: Expansion,
        net: Option<NetId>,
        comp: Option<&str>,
        side: Side,
        mask: bool,
        kind: &str,
    ) -> Option<Coord> {
        match e {
            Expansion::Manual(v) => return Some(v),
            Expansion::None => return None,
            Expansion::FromRules => {}
        }
        match self
            .side_rule_kind(net, comp, side, mask, kind)
            .map(|r| &r.kind)
        {
            Some(RuleKind::SolderMaskExpansion { expansion })
            | Some(RuleKind::PasteMaskExpansion { expansion }) => Some(*expansion),
            _ => Some(if mask { crate::units::mil(4.0) } else { 0 }),
        }
    }

    /// The `SolderMaskExpansion` rule that applies to a via on one side (R20261104T2109): the first enabled rule by
    /// priority whose first scope matches the via (kind `Via` for `IsVia` queries) on that side's solder-mask or outer
    /// copper layer – the same choice [`Board::via_mask_expansion_on`] makes for a via whose expansion is
    /// `FromRules`. Readers use it to take the rule's tenting (RefEDA: via tenting comes from this rule, R20261104T2109).
    pub fn via_mask_rule_on(&self, via: &Via, side: Side) -> Option<&Rule> {
        self.side_rule_kind(via.net, None, side, true, "Via")
    }

    /// Tenting (top, bottom) a via gets from the SolderMaskExpansion rule that applies to it on each side
    /// ([`Rule::tenting`]; no matching rule or no tenting value = not tented) – what RefEDA does for a via whose mask
    /// follows the rules (since 0.18.0).
    pub fn via_tenting_by_rule(&self, via: &Via) -> (bool, bool) {
        let t = |side: Side| self.via_mask_rule_on(via, side).and_then(|r| r.tenting);
        (
            t(Side::Top).is_some_and(|x| x.0),
            t(Side::Bottom).is_some_and(|x| x.1),
        )
    }

    /// The SolderMaskExpansion rule that applies to a pad on one side (R20261104T2308: its ISTENTINGTOP /
    /// ISTENTINGBOTTOM tents a "from rule" pad), chosen like [`Board::mask_expansion_on`].
    pub fn pad_mask_rule_on(&self, pad: &Pad, side: Side) -> Option<&Rule> {
        let comp = pad
            .component
            .and_then(|c| self.component(c))
            .map(|c| c.designator.as_str());
        self.side_rule_kind(pad.net, comp, side, true, "Pad")
    }

    fn side_rule_kind(
        &self,
        net: Option<NetId>,
        comp: Option<&str>,
        side: Side,
        mask: bool,
        kind: &str,
    ) -> Option<&Rule> {
        let (n, c, d) = self.ctx_names(net);
        let outer = match side {
            Side::Top => Layer::Copper(0),
            Side::Bottom => Layer::Copper(self.copper_count().saturating_sub(1)),
        };
        let own = if mask {
            Layer::SolderMask(side)
        } else {
            Layer::Paste(side)
        };
        let ctx = |l: Layer| ObjCtx {
            net: n,
            classes: &c,
            layer: Some(l),
            component: comp,
            diff_pair: d,
        };
        let (c1, c2) = (ctx(own), ctx(outer));
        let mut rules: Vec<&Rule> = self
            .rules
            .iter()
            .filter(|r| {
                r.enabled
                    && if mask {
                        matches!(r.kind, RuleKind::SolderMaskExpansion { .. })
                    } else {
                        matches!(r.kind, RuleKind::PasteMaskExpansion { .. })
                    }
            })
            .collect();
        rules.sort_by_key(|r| (r.priority, r.id));
        rules.into_iter().find(|r| {
            let m1 = crate::rules::scope_matches_kind(&r.scope1, &c1, Some(kind));
            let m2 = crate::rules::scope_matches_kind(&r.scope1, &c2, Some(kind));
            m1 == Some(true) || m2 == Some(true)
        })
    }

    /// Plane connection of a pad (since 0.5.0, LOUT request 16b/d): the highest-priority `PlaneConnectFull` rule
    /// (else `PlaneConnect`) matching the pad's net / classes / component. `Pad::connect` is a POUR override only –
    /// planes always follow the rules. Default when no rule matches: relief 10 mil spokes, 4 entries, 10 mil gap,
    /// 20 mil expansion (RefEDA's default rule).
    pub fn plane_connection_pad(&self, pad: &Pad) -> PlaneConnection {
        let comp = pad
            .component
            .and_then(|c| self.component(c))
            .map(|c| c.designator.as_str());
        self.plane_connection(pad.net, comp, false)
    }
    /// Plane connection of a via (since 0.5.0) – like [`Board::plane_connection_pad`], the rule's via settings.
    pub fn plane_connection_via(&self, via: &Via) -> PlaneConnection {
        self.plane_connection(via.net, None, true)
    }
    fn plane_connection(
        &self,
        net: Option<NetId>,
        comp: Option<&str>,
        via: bool,
    ) -> PlaneConnection {
        let (n, c, d) = self.ctx_names(net);
        let o = ObjCtx {
            net: n,
            classes: &c,
            layer: None,
            component: comp,
            diff_pair: d,
        };
        let full = resolve(
            self.rules.iter(),
            |k| matches!(k, RuleKind::PlaneConnectFull { .. }),
            &o,
            None,
        )
        .0;
        if let Some(RuleKind::PlaneConnectFull {
            pad,
            via: v,
            pad_expansion,
            via_expansion,
            relief_angle,
        }) = full.map(|r| &r.kind)
        {
            return PlaneConnection {
                style: if via { *v } else { *pad },
                expansion: if via { *via_expansion } else { *pad_expansion },
                relief_angle: *relief_angle,
            };
        }
        let simple = resolve(
            self.rules.iter(),
            |k| matches!(k, RuleKind::PlaneConnect { .. }),
            &o,
            None,
        )
        .0;
        let style = match simple.map(|r| &r.kind) {
            Some(RuleKind::PlaneConnect { style }) => *style,
            _ => ConnectStyle::Relief {
                conductor_width: crate::units::mil(10.0),
                entries: 4,
                air_gap: crate::units::mil(10.0),
            },
        };
        PlaneConnection {
            style,
            expansion: crate::units::mil(20.0),
            relief_angle: None,
        }
    }

    /// Length limits of a net (since 0.4.0).
    pub fn length_rule(&self, net: NetId) -> Option<(Coord, Coord)> {
        let (n, c, d) = self.ctx_names(Some(net));
        let o = ObjCtx {
            net: n,
            classes: &c,
            layer: None,
            component: None,
            diff_pair: d,
        };
        match resolve(
            self.rules.iter(),
            |k| matches!(k, RuleKind::Length { .. }),
            &o,
            None,
        )
        .0
        {
            Some(Rule {
                kind: RuleKind::Length { min, max },
                ..
            }) => Some((*min, *max)),
            _ => None,
        }
    }

    /// Diff-pair rule for a pair (by name).
    pub fn diff_pair_rule(&self, pair: &DiffPair) -> Option<&Rule> {
        let o = ObjCtx {
            net: None,
            classes: &[],
            layer: None,
            component: None,
            diff_pair: Some(&pair.name),
        };
        resolve(
            self.rules.iter(),
            |k| matches!(k, RuleKind::DiffPair { .. }),
            &o,
            None,
        )
        .0
    }
}

/// Builds and edits a [`Board`]. All `add_*` methods return the new object's ID. Readers (tr-io-*), tests and the
/// edit layer (tr-edit) use this; `Board` itself is read-only.
/// One entry of the edit journal ([`BoardBuilder::take_changes`]) – since 0.3.0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Change {
    Added(ObjectId, ObjKind),
    /// A mutable accessor (`*_mut`) handed out the object – it may have changed.
    Modified(ObjectId, ObjKind),
    Removed(ObjectId, ObjKind),
}

#[derive(Debug, Clone)]
pub struct BoardBuilder {
    b: Board,
    journal: Vec<Change>,
}

macro_rules! mut_access {
    ($($fn:ident, $store:ident, $id:ty, $t:ty);* $(;)?) => {$(
        pub fn $fn(&mut self, id: $id) -> Option<&mut $t> {
            let o: ObjectId = id.into();
            if let Some(k) = self.b.kinds.get(&o.0) { self.journal.push(Change::Modified(o, *k)); }
            self.b.$store.get_mut(id)
        }
    )*};
}

impl BoardBuilder {
    pub fn new(copper_layers: u8, thickness: Coord) -> BoardBuilder {
        BoardBuilder {
            b: Board {
                name: String::new(),
                ids: IdAllocator::default(),
                stackup: Stackup::simple(copper_layers, thickness),
                shape: BoardShape::default(),
                origin: Point::ORIGIN,
                defaults: Defaults::default(),
                kinds: BTreeMap::new(),
                nets: Store::default(),
                classes: Store::default(),
                diff_pairs: Store::default(),
                components: Store::default(),
                pads: Store::default(),
                tracks: Store::default(),
                arcs: Store::default(),
                vias: Store::default(),
                fills: Store::default(),
                regions: Store::default(),
                polygons: Store::default(),
                texts: Store::default(),
                keepouts: Store::default(),
                rules: Store::default(),
                bodies: Store::default(),
                models: Vec::new(),
                drill_symbols: DrillSymbols::default(),
                dimensions: Vec::new(),
                dimension_records: Vec::new(),
                dimension_sources: Vec::new(),
                rule_layer_keys: Vec::new(),
                drc_options: Default::default(),
                dimension_assoc: Vec::new(),
                dimension_file_records: Vec::new(),
                smart_unions: Vec::new(),
                rule_tented_pads: Default::default(),
                component_classes: Vec::new(),
                diff_pair_classes: Vec::new(),
                polygon_classes: Vec::new(),
                grids: Vec::new(),
                guides: Vec::new(),
                footprint_records: Default::default(),
            },
            journal: Vec::new(),
        }
    }
    /// Continue editing an existing board (IDs keep counting from where it stopped).
    pub fn from_board(b: Board) -> BoardBuilder {
        BoardBuilder {
            b,
            journal: Vec::new(),
        }
    }
    /// Drain the edit journal: every object added, handed out mutably or removed since the last call, in order
    /// (index / pour / router caches update from it instead of rescanning the board).
    pub fn take_changes(&mut self) -> Vec<Change> {
        std::mem::take(&mut self.journal)
    }
    pub fn build(self) -> Board {
        self.b
    }
    pub fn board(&self) -> &Board {
        &self.b
    }
    fn alloc(&mut self, k: ObjKind) -> u64 {
        let id = self.b.ids.alloc();
        self.b.kinds.insert(id, k);
        self.journal.push(Change::Added(ObjectId(id), k));
        id
    }

    pub fn name(&mut self, n: impl Into<String>) -> &mut Self {
        self.b.name = n.into();
        self
    }
    pub fn stackup(&mut self, s: Stackup) -> &mut Self {
        self.b.stackup = s;
        self
    }
    pub fn defaults(&mut self, d: Defaults) -> &mut Self {
        self.b.defaults = d;
        self
    }
    pub fn origin(&mut self, p: Point) -> &mut Self {
        self.b.origin = p;
        self
    }
    /// Replace the snap grids (reader; Grid Manager, G menu). Not an object – no journal entry.
    pub fn set_grids(&mut self, g: Vec<crate::grid::BoardGrid>) -> &mut Self {
        self.b.grids = g;
        self
    }
    /// Replace the snap guides (reader; Guide Manager, Place › Work Guides). Not an object – no journal entry.
    pub fn set_guides(&mut self, g: Vec<crate::grid::SnapGuide>) -> &mut Self {
        self.b.guides = g;
        self
    }
    /// Set the drill symbol settings (Drill Drawing layer).
    pub fn drill_symbols(&mut self, d: DrillSymbols) -> &mut Self {
        self.b.drill_symbols = d;
        self
    }
    /// Replace the SmartUnion list (reader / writer).
    pub fn set_smart_unions(&mut self, u: Vec<SmartUnion>) -> &mut Self {
        self.b.smart_unions = u;
        self
    }
    /// Replace the rules by the rules of `other` (same ids, records and extra view rules; since 0.25.0). For code
    /// that rebuilds the expected state of an edited board – no journal entries.
    pub fn copy_rules_from(&mut self, other: &Board) -> &mut Self {
        self.b.rules = other.rules.clone();
        self.b.rule_layer_keys = other.rule_layer_keys.clone();
        self
    }
    /// Note that pad `id` has no solder-mask opening BECAUSE the rule that applies to it tents it (readers call it
    /// when they close the opening of a "from rule" pad; since 0.25.0).
    pub fn mark_rule_tented_pad(&mut self, id: PadId) -> &mut Self {
        self.b.rule_tented_pads.insert(id);
        self
    }
    /// Re-derive what primitives take from the SolderMaskExpansion rules after the rules changed (since 0.25.0):
    /// the tenting of every via whose mask follows the rules ([`Board::via_tenting_by_rule`]) and the opening of
    /// every pad whose mask follows the rules ([`Board::pad_tented_by_rule`]: tented = no opening, else the rule's
    /// opening again). The file readers bake both into the primitives when a board is read, so an edit of the mask
    /// rules (value of the tenting keys, scope, priority, enabled, a new or removed rule) must be followed by this
    /// call – a saved file re-reads exactly as the board then is. Returns how many primitives changed.
    pub fn refresh_rule_tenting(&mut self) -> usize {
        let mut changed = 0;
        let vias: Vec<(ViaId, (bool, bool))> = self
            .b
            .vias
            .iter()
            .filter(|v| v.solder_mask == Expansion::FromRules)
            .map(|v| (v.id, self.b.via_tenting_by_rule(v)))
            .filter(|(id, t)| {
                self.b
                    .via(*id)
                    .is_some_and(|v| (v.tented_top, v.tented_bottom) != *t)
            })
            .collect();
        for (id, (top, bottom)) in vias {
            if let Some(v) = self.via_mut(id) {
                v.tented_top = top;
                v.tented_bottom = bottom;
                changed += 1;
            }
        }
        let pads: Vec<(PadId, bool)> = self
            .b
            .pads
            .iter()
            .filter(|p| {
                p.solder_mask == Expansion::FromRules || self.b.rule_tented_pads.contains(&p.id)
            })
            .map(|p| (p.id, self.b.pad_tented_by_rule(p)))
            .collect();
        for (id, tented) in pads {
            let was = self.b.rule_tented_pads.contains(&id);
            if tented == was {
                continue;
            }
            if let Some(p) = self.pad_mut(id) {
                p.solder_mask = if tented {
                    Expansion::None
                } else {
                    Expansion::FromRules
                };
                changed += 1;
            }
            if tented {
                self.b.rule_tented_pads.insert(id);
            } else {
                self.b.rule_tented_pads.remove(&id);
            }
        }
        changed
    }
    /// Add a dimension object (read-only graphics).
    pub fn push_dimension(&mut self, d: Dimension) -> &mut Self {
        self.b.dimensions.push(d);
        self
    }
    /// Add a dimension read from a file with its `Dimensions6` record index (the writer drops that record when the
    /// dimension is deleted – UX baseline gap 8e).
    /// `associative`: its references name objects (see [`Board::dimension_is_associative`]).
    pub fn push_dimension_from_file(
        &mut self,
        d: Dimension,
        record: u32,
        associative: bool,
    ) -> &mut Self {
        let i = self.b.dimensions.len();
        self.b.dimensions.push(d);
        self.b.dimension_sources.resize(i, None);
        self.b.dimension_sources.push(Some(record));
        self.b.dimension_assoc.resize(i, false);
        self.b.dimension_assoc.push(associative);
        self
    }
    /// Keep the file record of the dimension at `index` (reader; copy / paste clones it – UX baseline gap 8e slice 3).
    pub fn set_dimension_file_record(
        &mut self,
        index: usize,
        record: Vec<(String, String)>,
    ) -> &mut Self {
        if index < self.b.dimensions.len() {
            if self.b.dimension_file_records.len() <= index {
                self.b.dimension_file_records.resize(index + 1, None);
            }
            self.b.dimension_file_records[index] = Some(record);
        }
        self
    }
    /// Move the dimension at `index` by `d` (its generated lines and value text; the PcbDoc writer shifts the file
    /// record's coordinates by the same amount – UX baseline gap 8e). False when there is no such dimension.
    pub fn translate_dimension(&mut self, index: usize, d: Point) -> bool {
        let Some(dm) = self.b.dimensions.get_mut(index) else {
            return false;
        };
        let sh = |p: Point| Point::new(p.x + d.x, p.y + d.y);
        for l in dm.lines.iter_mut() {
            l.start = sh(l.start);
            l.end = sh(l.end);
        }
        if let Some(t) = dm.text.as_mut() {
            t.position = sh(t.position);
        }
        true
    }
    /// Replace the dimension at `index` by `d` with the `Dimensions6` record it was generated from (Properties edit of
    /// a dimension – QUEUE Q-024): a dimension added in the editor gets `record` as its editor record, one read from a
    /// file keeps its record index and gets `record` as its file record (the PcbDoc writer writes an edited file
    /// record in place of the old one). False when there is no such dimension.
    pub fn replace_dimension(
        &mut self,
        index: usize,
        d: Dimension,
        record: Vec<(String, String)>,
    ) -> bool {
        let Some(slot) = self.b.dimensions.get_mut(index) else {
            return false;
        };
        *slot = d;
        if let Some(e) = self
            .b
            .dimension_records
            .iter_mut()
            .find(|(i, _)| *i == index)
        {
            e.1 = record;
        } else {
            self.set_dimension_file_record(index, record);
        }
        true
    }
    /// Mark the dimension at `index` associative (its references follow pads / tracks) or not (QUEUE Q-113: a reference
    /// handle dropped on / off an object, the "keep" answer of the delete prompt).
    pub fn set_dimension_associative(&mut self, index: usize, associative: bool) {
        if index >= self.b.dimensions.len() {
            return;
        }
        if self.b.dimension_assoc.len() <= index {
            self.b.dimension_assoc.resize(index + 1, false);
        }
        self.b.dimension_assoc[index] = associative;
    }
    /// Remove the dimension at `index` (with its source index and editor record; later indices shift down by one).
    pub fn remove_dimension(&mut self, index: usize) -> Option<Dimension> {
        if index >= self.b.dimensions.len() {
            return None;
        }
        let d = self.b.dimensions.remove(index);
        if index < self.b.dimension_sources.len() {
            self.b.dimension_sources.remove(index);
        }
        if index < self.b.dimension_assoc.len() {
            self.b.dimension_assoc.remove(index);
        }
        if index < self.b.dimension_file_records.len() {
            self.b.dimension_file_records.remove(index);
        }
        self.b.dimension_records.retain(|(i, _)| *i != index);
        for (i, _) in self.b.dimension_records.iter_mut() {
            if *i > index {
                *i -= 1;
            }
        }
        Some(d)
    }
    /// Add a dimension placed in the editor together with its file record (key / value pairs the PcbDoc writer
    /// appends); returns its index in [`Board::dimensions`].
    pub fn add_dimension(&mut self, d: Dimension, record: Vec<(String, String)>) -> usize {
        let i = self.b.dimensions.len();
        self.b.dimensions.push(d);
        self.b.dimension_records.push((i, record));
        i
    }
    pub fn outline(&mut self, c: Contour) -> &mut Self {
        self.b.shape.outline = c;
        // since 0.7.0 (LGEO 15): outline edits are journaled under the fixed marker id
        self.journal
            .push(Change::Modified(Board::OUTLINE_ID, ObjKind::Outline));
        self
    }
    pub fn outline_rect(&mut self, r: Rect) -> &mut Self {
        self.outline(Contour::rect(r))
    }
    pub fn add_cutout(&mut self, c: Contour) -> CutoutId {
        let id = CutoutId(self.alloc(ObjKind::Cutout));
        self.b.shape.cutouts.push((id, c));
        id
    }

    /// Net by name; returns the existing ID if the name is already known.
    /// Edit a net in place (since 0.7.0, LGEO request 16), journaled as `Modified(net, Net)`; renaming to a name
    /// that another net already has is the caller's responsibility (names are not deduplicated here).
    pub fn net_mut(&mut self, id: NetId) -> Option<&mut Net> {
        let n = self.b.nets.get_mut(id)?;
        self.journal.push(Change::Modified(id.into(), ObjKind::Net));
        Some(n)
    }
    pub fn net(&mut self, name: &str) -> NetId {
        if let Some(n) = self.b.net_by_name(name) {
            return n.id;
        }
        let id = NetId(self.alloc(ObjKind::Net));
        self.b.nets.insert(Net {
            id,
            name: name.into(),
            color: None,
            hide_connections: false,
            keep_loops: false,
        });
        id
    }
    pub fn add_net_class(&mut self, name: &str, nets: Vec<NetId>) -> NetClassId {
        let id = NetClassId(self.alloc(ObjKind::NetClass));
        self.b.classes.insert(NetClass {
            id,
            name: name.into(),
            nets,
        });
        id
    }
    pub fn add_diff_pair(&mut self, name: &str, positive: NetId, negative: NetId) -> DiffPairId {
        let id = DiffPairId(self.alloc(ObjKind::DiffPair));
        self.b.diff_pairs.insert(DiffPair {
            id,
            name: name.into(),
            positive,
            negative,
        });
        id
    }
    pub fn add_component(
        &mut self,
        designator: &str,
        footprint: &str,
        position: Point,
        rotation: Angle,
        side: Side,
    ) -> ComponentId {
        let id = ComponentId(self.alloc(ObjKind::Component));
        self.b.components.insert(Component {
            id,
            designator: designator.into(),
            footprint: footprint.into(),
            library: String::new(),
            comment: String::new(),
            position,
            rotation,
            side,
            locked: false,
            height: 0,
            parameters: BTreeMap::new(),
            kind: ComponentKind::Standard,
            user_parameters: None,
            source: None,
        });
        id
    }
    /// A copy of `like` (shape, stack, hole, net, masks, rotation – no component) at `position` with designator `name`
    /// (since 0.8.0+, additive: the footprint editor's Place › Pad).
    pub fn add_pad_like(&mut self, like: &Pad, position: Point, name: &str) -> PadId {
        let id = PadId(self.alloc(ObjKind::Pad));
        let mut p = like.clone();
        p.id = id;
        p.component = None;
        p.position = position;
        p.name = name.into();
        self.b.pads.insert(p);
        id
    }
    /// SMD pad on one copper layer.
    pub fn add_smd_pad(
        &mut self,
        component: Option<ComponentId>,
        name: &str,
        position: Point,
        layer: Layer,
        shape: PadShape,
        net: Option<NetId>,
    ) -> PadId {
        let id = PadId(self.alloc(ObjKind::Pad));
        self.b.pads.insert(Pad {
            id,
            component,
            name: name.into(),
            net,
            position,
            rotation: 0.0,
            stack: PadStack::Smd { layer, shape },
            hole: None,
            solder_mask: Expansion::FromRules,
            paste_mask: Expansion::FromRules,
            clearance: None,
            connect: None,
            flags: PrimFlags::default(),
        });
        id
    }
    /// Through-hole pad with the same shape on all layers.
    pub fn add_th_pad(
        &mut self,
        component: Option<ComponentId>,
        name: &str,
        position: Point,
        shape: PadShape,
        hole: Hole,
        net: Option<NetId>,
    ) -> PadId {
        let id = PadId(self.alloc(ObjKind::Pad));
        self.b.pads.insert(Pad {
            id,
            component,
            name: name.into(),
            net,
            position,
            rotation: 0.0,
            stack: PadStack::Through {
                top: shape.clone(),
                mid: shape.clone(),
                bottom: shape,
                per_layer: BTreeMap::new(),
                remove_unused_inner: false,
            },
            hole: Some(hole),
            solder_mask: Expansion::FromRules,
            paste_mask: Expansion::None,
            clearance: None,
            connect: None,
            flags: PrimFlags::default(),
        });
        id
    }
    /// Replace tracks in one go (router commit, since 0.4.0): removes `remove`, adds `(layer, start, end, width, net)`
    /// for each new segment; the edit journal records both, so one tr-edit transaction can wrap it.
    pub fn replace_tracks(
        &mut self,
        remove: &[TrackId],
        add: &[(Layer, Point, Point, Coord, Option<NetId>)],
    ) -> Vec<TrackId> {
        for t in remove {
            self.remove(*t);
        }
        add.iter()
            .map(|(l, a, b, w, n)| self.add_track(*l, *a, *b, *w, *n))
            .collect()
    }

    pub fn add_track(
        &mut self,
        layer: Layer,
        start: Point,
        end: Point,
        width: Coord,
        net: Option<NetId>,
    ) -> TrackId {
        let id = TrackId(self.alloc(ObjKind::Track));
        self.b.tracks.insert(Track {
            id,
            layer,
            start,
            end,
            width,
            net,
            component: None,
            flags: PrimFlags::default(),
            union_index: 0,
            pour: None,
        });
        id
    }
    #[allow(clippy::too_many_arguments)]
    pub fn add_arc(
        &mut self,
        layer: Layer,
        center: Point,
        radius: Coord,
        start_angle: Angle,
        end_angle: Angle,
        width: Coord,
        net: Option<NetId>,
    ) -> ArcId {
        let id = ArcId(self.alloc(ObjKind::Arc));
        self.b.arcs.insert(Arc {
            id,
            layer,
            center,
            radius,
            start_angle,
            end_angle,
            width,
            net,
            component: None,
            flags: PrimFlags::default(),
            union_index: 0,
        });
        id
    }
    /// Through via (all copper layers).
    pub fn add_via(
        &mut self,
        position: Point,
        diameter: Coord,
        hole: Coord,
        net: Option<NetId>,
    ) -> ViaId {
        let n = self.b.copper_count().max(1);
        self.add_via_span(position, diameter, hole, 0, n - 1, net)
    }
    /// Blind / buried via spanning copper `from..=to`.
    pub fn add_via_span(
        &mut self,
        position: Point,
        diameter: Coord,
        hole: Coord,
        from: u8,
        to: u8,
        net: Option<NetId>,
    ) -> ViaId {
        let id = ViaId(self.alloc(ObjKind::Via));
        self.b.vias.insert(Via {
            id,
            position,
            diameter,
            hole,
            from,
            to,
            per_layer: BTreeMap::new(),
            net,
            solder_mask: Expansion::FromRules,
            tented_top: false,
            tented_bottom: false,
            flags: PrimFlags::default(),
            component: None,
        });
        // a new via follows the board's SolderMaskExpansion rule tenting (RefEDA; since 0.17.0)
        let t = self.b.vias.get(id).map(|v| self.b.via_tenting_by_rule(v));
        if let (Some((top, bottom)), Some(v)) = (t, self.b.vias.get_mut(id)) {
            v.tented_top = top;
            v.tented_bottom = bottom;
        }
        id
    }
    pub fn add_fill(
        &mut self,
        layer: Layer,
        corner1: Point,
        corner2: Point,
        rotation: Angle,
        net: Option<NetId>,
    ) -> FillId {
        let id = FillId(self.alloc(ObjKind::Fill));
        self.b.fills.insert(Fill {
            id,
            layer,
            corner1,
            corner2,
            rotation,
            net,
            component: None,
            flags: PrimFlags::default(),
        });
        id
    }
    pub fn add_region(
        &mut self,
        layer: Layer,
        shape: Shape,
        kind: RegionKind,
        net: Option<NetId>,
    ) -> RegionId {
        let id = RegionId(self.alloc(ObjKind::Region));
        self.b.regions.insert(Region {
            id,
            layer,
            shape,
            kind,
            net,
            component: None,
            flags: PrimFlags::default(),
            pad: None,
            cavity_height: 0,
        });
        id
    }
    pub fn add_polygon(
        &mut self,
        name: &str,
        layer: Layer,
        outline: Contour,
        net: Option<NetId>,
        settings: PourSettings,
    ) -> PolygonId {
        let id = PolygonId(self.alloc(ObjKind::Polygon));
        self.b.polygons.insert(Polygon {
            id,
            name: name.into(),
            layer,
            outline,
            net,
            settings,
            fill: None,
            flags: PrimFlags::default(),
            shelved: false,
            auto_name: false,
            ignore_violations: false,
        });
        id
    }
    pub fn add_text(&mut self, layer: Layer, position: Point, height: Coord, text: &str) -> TextId {
        let id = TextId(self.alloc(ObjKind::Text));
        self.b.texts.insert(Text {
            id,
            layer,
            position,
            height,
            stroke_width: height / 10,
            rotation: 0.0,
            mirrored: false,
            text: text.into(),
            font: Font::Stroke,
            component: None,
            role: TextRole::Free,
            flags: PrimFlags::default(),
            hidden: false,
            barcode: None,
            inverted: None,
        });
        id
    }
    pub fn add_keepout(
        &mut self,
        layers: LayerSet,
        geom: KeepoutGeom,
        restrict: KeepoutRestrict,
    ) -> KeepoutId {
        let id = KeepoutId(self.alloc(ObjKind::Keepout));
        self.b.keepouts.insert(Keepout {
            id,
            layers,
            geom,
            restrict,
            component: None,
        });
        id
    }
    pub fn add_rule(
        &mut self,
        name: &str,
        priority: u32,
        scope1: Scope,
        scope2: Scope,
        kind: RuleKind,
    ) -> RuleId {
        let id = RuleId(self.alloc(ObjKind::Rule));
        self.b.rules.insert(Rule {
            id,
            name: name.into(),
            enabled: true,
            priority,
            scope1,
            scope2,
            kind,
            comment: String::new(),
            tenting: None,
            unique_id: String::new(),
            net_scope: Default::default(),
            raw: Vec::new(),
            ordinal: None,
            derived_from: None,
        });
        id
    }

    /// Table of routing-layer record keys → copper index (see [`Board::rule_layer_keys`]; since 0.23.0).
    pub fn set_rule_layer_keys(&mut self, keys: Vec<(String, u8)>) -> &mut Self {
        self.b.rule_layer_keys = keys;
        self
    }

    /// Append a component class as read from a file (since 0.26.0). Not an object: no journal entry.
    pub fn add_component_class(
        &mut self,
        name: &str,
        members: Vec<String>,
        auto: bool,
    ) -> &mut Self {
        self.b.component_classes.push(ComponentClass {
            name: name.into(),
            members,
            auto,
        });
        self
    }

    /// Make `designator` a member of the user component class `name` (since 0.26.0): the class is created when the
    /// board has none of that name; a member already listed is not repeated. Returns false (nothing changed) when
    /// the name is empty, belongs to a class the reference tool maintains itself (`auto`) or the member is there.
    pub fn add_to_component_class(&mut self, name: &str, designator: &str) -> bool {
        if name.is_empty() || designator.is_empty() {
            return false;
        }
        match self.b.component_classes.iter_mut().find(|c| c.name == name) {
            Some(c) if c.auto || c.members.iter().any(|m| m == designator) => false,
            Some(c) => {
                c.members.push(designator.into());
                true
            }
            None => {
                self.b.component_classes.push(ComponentClass {
                    name: name.into(),
                    members: vec![designator.into()],
                    auto: false,
                });
                true
            }
        }
    }

    /// Take `designator` out of the user component class `name` (QUEUE Q-054). False: no such class, a class the
    /// reference tool keeps itself, or not a member.
    pub fn remove_from_component_class(&mut self, name: &str, designator: &str) -> bool {
        match self.b.component_classes.iter_mut().find(|c| c.name == name) {
            Some(c) if !c.auto && c.members.iter().any(|m| m == designator) => {
                c.members.retain(|m| m != designator);
                true
            }
            _ => false,
        }
    }

    /// Add an empty user component class (QUEUE Q-054). False: the name is empty or taken.
    pub fn add_empty_component_class(&mut self, name: &str) -> bool {
        if name.is_empty() || self.b.component_classes.iter().any(|c| c.name == name) {
            return false;
        }
        self.b.component_classes.push(ComponentClass {
            name: name.into(),
            members: Vec::new(),
            auto: false,
        });
        true
    }

    /// Rename a member of every component class (a component got another designator – QUEUE Q-054).
    pub fn rename_component_class_member(&mut self, from: &str, to: &str) {
        if from == to || from.is_empty() {
            return;
        }
        for c in self.b.component_classes.iter_mut() {
            for m in c.members.iter_mut().filter(|m| *m == from) {
                *m = to.into();
            }
        }
    }

    /// Append a differential pair class as read from a file (QUEUE Q-054). Not an object: no journal entry.
    pub fn add_diff_pair_class(
        &mut self,
        name: &str,
        members: Vec<String>,
        auto: bool,
    ) -> &mut Self {
        self.b.diff_pair_classes.push(DiffPairClass {
            name: name.into(),
            members,
            auto,
        });
        self
    }

    /// Append a polygon class as read from a file (QUEUE Q-101). Not an object: no journal entry.
    pub fn add_polygon_class(&mut self, name: &str, members: Vec<String>, auto: bool) -> &mut Self {
        self.b.polygon_classes.push(crate::DiffPairClass {
            name: name.into(),
            members,
            auto,
        });
        self
    }

    /// Polygon Pour Manager › New Polygon Class (QUEUE Q-101): a new user polygon class `name` listing the pours
    /// `members` (by name). False: the name is empty or taken (any class kind of that name is not checked – the
    /// reference keeps class names per kind).
    pub fn new_polygon_class(&mut self, name: &str, members: Vec<String>) -> bool {
        if name.trim().is_empty() || self.b.polygon_classes.iter().any(|c| c.name == name) {
            return false;
        }
        self.b.polygon_classes.push(crate::DiffPairClass {
            name: name.into(),
            members,
            auto: false,
        });
        true
    }

    /// Make pair `pair` (by name) a member of the user differential pair class `name`; the class is created when
    /// the board has none of that name (`pair` empty: only that). False: nothing changed.
    pub fn add_to_diff_pair_class(&mut self, name: &str, pair: &str) -> bool {
        if name.is_empty() {
            return false;
        }
        match self.b.diff_pair_classes.iter_mut().find(|c| c.name == name) {
            Some(c) if c.auto || pair.is_empty() || c.members.iter().any(|m| m == pair) => false,
            Some(c) => {
                c.members.push(pair.into());
                true
            }
            None => {
                self.b.diff_pair_classes.push(DiffPairClass {
                    name: name.into(),
                    members: if pair.is_empty() {
                        Vec::new()
                    } else {
                        vec![pair.into()]
                    },
                    auto: false,
                });
                true
            }
        }
    }

    /// Take pair `pair` out of the user differential pair class `name`. False: nothing changed.
    pub fn remove_from_diff_pair_class(&mut self, name: &str, pair: &str) -> bool {
        match self.b.diff_pair_classes.iter_mut().find(|c| c.name == name) {
            Some(c) if !c.auto && c.members.iter().any(|m| m == pair) => {
                c.members.retain(|m| m != pair);
                true
            }
            _ => false,
        }
    }

    /// Replace the Design Rule Checker options (since 0.24.0). Not an object: no journal entry – the options change
    /// what a check looks at, never the geometry or the rules the caches are built from.
    pub fn set_drc_options(&mut self, options: crate::DrcOptions) -> &mut Self {
        self.b.drc_options = options;
        self
    }

    /// Insert the typed view of a record as rule `id` (+ its extra view rules) – shared by add / set.
    fn put_rule_record(&mut self, id: RuleId, ordinal: Option<u16>, raw: Vec<(String, String)>) {
        let v = crate::rule_record::view(&raw, &self.b.stackup, &self.b.rule_layer_keys);
        let extras = v.extras;
        let base = Rule {
            id,
            name: v.name,
            enabled: v.enabled,
            priority: v.priority,
            scope1: v.scope1,
            scope2: v.scope2,
            kind: v.kind,
            comment: v.comment,
            tenting: v.tenting,
            unique_id: v.unique_id,
            net_scope: v.net_scope,
            raw,
            ordinal,
            derived_from: None,
        };
        for k in extras {
            let xid = RuleId(self.alloc(ObjKind::Rule));
            self.b.rules.insert(Rule {
                id: xid,
                kind: k,
                tenting: None,
                raw: Vec::new(),
                derived_from: Some(id),
                ..base.clone()
            });
        }
        self.b.rules.insert(base);
    }

    /// Add a rule from its file record (key / value pairs in file order; `ordinal` = the number in front of the
    /// record). Name, priority, scopes, enabled, net scope and the typed kind are derived from the record
    /// ([`crate::rule_record::view`]); extra view rules follow it. Returns the id of the rule itself (since 0.23.0).
    pub fn add_rule_record(&mut self, ordinal: Option<u16>, raw: Vec<(String, String)>) -> RuleId {
        let id = RuleId(self.alloc(ObjKind::Rule));
        self.put_rule_record(id, ordinal, raw);
        id
    }

    /// Replace the record of a file rule and refresh its typed view and extra view rules (which get new ids).
    /// `false` = no such rule, or it is an extra view rule (since 0.23.0).
    pub fn set_rule_record(&mut self, id: RuleId, raw: Vec<(String, String)>) -> bool {
        let Some(old) = self.b.rules.get(id) else {
            return false;
        };
        if old.is_derived() {
            return false;
        }
        let ordinal = old.ordinal;
        let extras: Vec<RuleId> = self
            .b
            .rules
            .iter()
            .filter(|r| r.derived_from == Some(id))
            .map(|r| r.id)
            .collect();
        for x in extras {
            self.remove(x);
        }
        self.b.rules.remove(id);
        self.journal
            .push(Change::Modified(id.into(), ObjKind::Rule));
        self.put_rule_record(id, ordinal, raw);
        true
    }

    /// Set one key of a file rule's record (value text as the file writes it – see
    /// [`crate::rule_record::length_text`] / [`crate::rule_record::bool_text`]) and refresh the typed view.
    /// `false` = no such file rule (a rule without a record cannot be edited this way) (since 0.23.0).
    pub fn set_rule_param(&mut self, id: RuleId, key: &str, value: &str) -> bool {
        let Some(r) = self.b.rules.get(id) else {
            return false;
        };
        if r.is_derived() || r.raw.is_empty() {
            return false;
        }
        let mut raw = r.raw.clone();
        if crate::rule_record::set_key(&mut raw, key, value) {
            self.set_rule_record(id, raw);
        }
        true
    }

    /// Remove a rule together with its extra view rules (since 0.23.0). The priorities of the remaining rules of the
    /// type are closed up to 1…n.
    pub fn remove_rule(&mut self, id: RuleId) -> bool {
        let Some(r) = self.b.rules.get(id) else {
            return false;
        };
        if r.is_derived() {
            return false;
        }
        let ty = r.rule_type();
        let extras: Vec<RuleId> = self
            .b
            .rules
            .iter()
            .filter(|r| r.derived_from == Some(id))
            .map(|r| r.id)
            .collect();
        for x in extras {
            self.remove(x);
        }
        self.remove(id);
        let order = self
            .b
            .rules_of_type(&ty)
            .iter()
            .map(|r| r.id)
            .collect::<Vec<_>>();
        self.set_rule_priorities(&order);
        true
    }

    /// Give the rules `order` (all of one type, highest priority first) the priorities 1…n (since 0.23.0). Rules
    /// without a record get the field only.
    pub fn set_rule_priorities(&mut self, order: &[RuleId]) {
        for (i, id) in order.iter().enumerate() {
            let p = i as u32 + 1;
            let Some(r) = self.b.rules.get(*id) else {
                continue;
            };
            if r.priority == p {
                continue;
            }
            if r.raw.is_empty() {
                if let Some(r) = self.rule_mut(*id) {
                    r.priority = p;
                }
            } else {
                self.set_rule_param(*id, "PRIORITY", &p.to_string());
            }
        }
    }

    /// A copy of file rule `src` as a new rule named `name` with priority `priority` (1 = highest; the rules of the
    /// type at or below it shift down). The copy has NO unique id yet (`UNIQUEID` empty) – the file writer assigns a
    /// fresh one. `None` = `src` is not a file rule (since 0.23.0).
    pub fn duplicate_rule(&mut self, src: RuleId, name: &str, priority: u32) -> Option<RuleId> {
        let r = self.b.rules.get(src)?;
        if r.is_derived() || r.raw.is_empty() {
            return None;
        }
        let (ty, ordinal, mut raw) = (r.rule_type(), r.ordinal, r.raw.clone());
        let mut order: Vec<RuleId> = self.b.rules_of_type(&ty).iter().map(|r| r.id).collect();
        crate::rule_record::set_key(&mut raw, "NAME", name);
        crate::rule_record::set_key(&mut raw, "UNIQUEID", "");
        let id = self.add_rule_record(ordinal, raw);
        let at = (priority.max(1) as usize - 1).min(order.len());
        order.insert(at, id);
        self.set_rule_priorities(&order);
        // the new rule keeps its own number even when it was already right
        self.set_rule_param(id, "PRIORITY", &(at + 1).to_string());
        Some(id)
    }

    /// New rule of a type the board already has a file rule of (rules editor "New Rule"): a copy of the type's
    /// lowest-priority rule with both scopes `All`, a free name (`<Kind>`, `<Kind>_1` …) and priority 1.
    /// `None` = the board has no file rule of the type to copy (built-in templates: later) (since 0.23.0).
    pub fn new_rule(&mut self, ty: &crate::rule_types::RuleType) -> Option<RuleId> {
        let src = self.b.rules_of_type(ty).last().map(|r| r.id)?;
        let base = ty.info().and_then(|i| i.kind)?.to_string();
        let taken = |n: &str| {
            self.b
                .rules
                .iter()
                .any(|r| !r.is_derived() && r.name.eq_ignore_ascii_case(n))
        };
        let mut name = base.clone();
        let mut k = 0;
        while taken(&name) {
            k += 1;
            name = format!("{base}_{k}");
        }
        let id = self.duplicate_rule(src, &name, 1)?;
        self.set_rule_param(id, "SCOPE1EXPRESSION", "All");
        self.set_rule_param(id, "SCOPE2EXPRESSION", "All");
        Some(id)
    }

    /// Add a component 3D body (since 0.3.0). `side` follows the body's layer.
    #[allow(clippy::too_many_arguments)]
    pub fn add_body(
        &mut self,
        component: Option<ComponentId>,
        layer: Layer,
        side: Side,
        model: BodyModel,
        position: Point,
        rotation: [Angle; 3],
        dz: Coord,
    ) -> BodyId {
        let id = BodyId(self.alloc(ObjKind::Body));
        self.b.bodies.insert(ComponentBody {
            id,
            component,
            layer,
            side,
            model,
            position,
            rotation,
            dz,
            outline: Contour::default(),
            standoff: 0,
            overall: 0,
        });
        id
    }
    /// Keep the library records of component `c` (placed from a library footprint – see [`FootprintRecords`]).
    pub fn set_footprint_records(&mut self, c: ComponentId, r: std::sync::Arc<FootprintRecords>) {
        if self.b.components.get(c).is_some() {
            self.b.footprint_records.0.insert(c, r);
        }
    }
    /// Add a copy of component `comp` with copies of `parts` (UX baseline gap 7b – component paste): new IDs (the
    /// component first, then the parts kind by kind in the given order), every part owned by the new component, a
    /// region's custom-pad link (`Region::pad`) moved onto the copy of that pad (a link to a pad outside `parts` is
    /// dropped). Positions, nets and strings are copied as given – the caller moves the copy ([`BoardBuilder::translate`]
    /// on the returned id) and sets nets / designator.
    pub fn add_component_copy(&mut self, comp: &Component, parts: &ComponentParts) -> ComponentId {
        let id = ComponentId(self.alloc(ObjKind::Component));
        let mut c = comp.clone();
        c.id = id;
        // a copy of a component of THIS board that was placed from a library keeps the library records (0.30.0)
        if let Some(r) = self.b.footprint_records.0.get(&comp.id).cloned() {
            if self
                .b
                .components
                .get(comp.id)
                .is_some_and(|x| x.footprint == comp.footprint)
            {
                self.b.footprint_records.0.insert(id, r);
            }
        }
        // a copy is not the schematic part of its template: the link is cut (the PcbDoc writer stores it empty)
        if let Some(s) = &mut c.source {
            s.unique_id.clear();
        }
        self.b.components.insert(c);
        let mut pad_map: BTreeMap<PadId, PadId> = BTreeMap::new();
        for p in &parts.pads {
            let n = PadId(self.alloc(ObjKind::Pad));
            pad_map.insert(p.id, n);
            let mut x = p.clone();
            x.id = n;
            x.component = Some(id);
            self.b.pads.insert(x);
        }
        macro_rules! copy {
            ($list:ident, $store:ident, $Id:ident, $k:ident) => {
                for o in &parts.$list {
                    let n = $Id(self.alloc(ObjKind::$k));
                    let mut x = o.clone();
                    x.id = n;
                    x.component = Some(id);
                    self.b.$store.insert(x);
                }
            };
        }
        copy!(tracks, tracks, TrackId, Track);
        copy!(arcs, arcs, ArcId, Arc);
        copy!(fills, fills, FillId, Fill);
        for o in &parts.regions {
            let n = RegionId(self.alloc(ObjKind::Region));
            let mut x = o.clone();
            x.id = n;
            x.component = Some(id);
            x.pad = x.pad.and_then(|p| pad_map.get(&p).copied());
            self.b.regions.insert(x);
        }
        copy!(texts, texts, TextId, Text);
        copy!(bodies, bodies, BodyId, Body);
        // vias of the footprint: the span counted on this board's stack, the mask opening of a "from rule" via as
        // this board's rules give it (what a file reader gives every via of the board)
        let n = self.b.copper_count();
        for o in &parts.vias {
            let vid = ViaId(self.alloc(ObjKind::Via));
            let mut x = o.clone();
            x.id = vid;
            x.component = Some(id);
            if parts.copper != 0 {
                x.refit(parts.copper, n);
            }
            if x.solder_mask == Expansion::FromRules {
                (x.tented_top, x.tented_bottom) = self.b.via_tenting_by_rule(&x);
            }
            self.b.vias.insert(x);
        }
        id
    }
    /// Register a model embedded in the file (no object ID – models are referenced by their string id).
    pub fn add_embedded_model(&mut self, m: EmbeddedModel) -> &mut Self {
        self.b.models.push(m);
        self
    }

    mut_access!(
        component_mut, components, ComponentId, Component;
        pad_mut, pads, PadId, Pad;
        track_mut, tracks, TrackId, Track;
        arc_mut, arcs, ArcId, Arc;
        via_mut, vias, ViaId, Via;
        fill_mut, fills, FillId, Fill;
        region_mut, regions, RegionId, Region;
        polygon_mut, polygons, PolygonId, Polygon;
        text_mut, texts, TextId, Text;
        body_mut, bodies, BodyId, ComponentBody;
        keepout_mut, keepouts, KeepoutId, Keepout;
        rule_mut, rules, RuleId, Rule;
        net_class_mut, classes, NetClassId, NetClass;
        diff_pair_mut, diff_pairs, DiffPairId, DiffPair;
    );

    /// Move an object by `d` (since 0.5.0, R3 board move). A component moves with everything it owns (pads, tracks,
    /// arcs, fills, regions, texts, 3D bodies); a free primitive moves alone. A polygon pour moves with its copper
    /// (since Q-043; the copper is stale at the new place until the pour is poured again – the editor does that).
    /// Returns false for unknown IDs / kinds that cannot move.
    pub fn translate(&mut self, id: impl Into<ObjectId>, d: Point) -> bool {
        let raw = id.into().0;
        let Some(k) = self.b.kinds.get(&raw).copied() else {
            return false;
        };
        let shape = |s: &Shape| Shape {
            outer: s.outer.translated(d),
            holes: s.holes.iter().map(|h| h.translated(d)).collect(),
        };
        match k {
            ObjKind::Component => {
                let c = ComponentId(raw);
                macro_rules! owned {
                    ($store:ident) => {
                        self.b
                            .$store
                            .iter()
                            .filter(|o| o.component == Some(c))
                            .map(|o| ObjectId::from(o.id))
                            .collect::<Vec<_>>()
                    };
                }
                let mut parts = owned!(pads);
                parts.extend(owned!(tracks));
                parts.extend(owned!(arcs));
                parts.extend(owned!(fills));
                parts.extend(owned!(regions));
                parts.extend(owned!(texts));
                parts.extend(owned!(bodies));
                parts.extend(owned!(vias));
                if let Some(x) = self.component_mut(c) {
                    x.position = x.position + d;
                }
                for p in parts {
                    self.translate(p, d);
                }
            }
            ObjKind::Pad => {
                if let Some(x) = self.pad_mut(PadId(raw)) {
                    x.position = x.position + d;
                }
            }
            ObjKind::Track => {
                if let Some(x) = self.track_mut(TrackId(raw)) {
                    x.start = x.start + d;
                    x.end = x.end + d;
                }
            }
            ObjKind::Arc => {
                if let Some(x) = self.arc_mut(ArcId(raw)) {
                    x.center = x.center + d;
                }
            }
            ObjKind::Via => {
                if let Some(x) = self.via_mut(ViaId(raw)) {
                    x.position = x.position + d;
                }
            }
            ObjKind::Fill => {
                if let Some(x) = self.fill_mut(FillId(raw)) {
                    x.corner1 = x.corner1 + d;
                    x.corner2 = x.corner2 + d;
                }
            }
            ObjKind::Region => {
                if let Some(x) = self.region_mut(RegionId(raw)) {
                    x.shape = shape(&x.shape);
                }
            }
            // a polygon pour moves with its copper (since Q-043; the editor pours it again at the new place)
            ObjKind::Polygon => {
                if let Some(x) = self.polygon_mut(PolygonId(raw)) {
                    x.outline = x.outline.translated(d);
                    x.fill = x.fill.as_ref().map(|f| f.iter().map(&shape).collect());
                }
                // Q-121 part 3: the pour's lattice tracks of the file are its copper and move with it like its fill
                let p = PolygonId(raw);
                let owned: Vec<TrackId> = self
                    .b
                    .tracks
                    .iter()
                    .filter(|t| t.pour == Some(p))
                    .map(|t| t.id)
                    .collect();
                for t in owned {
                    self.translate(t, d);
                }
            }
            ObjKind::Text => {
                if let Some(x) = self.text_mut(TextId(raw)) {
                    x.position = x.position + d;
                }
            }
            ObjKind::Body => {
                if let Some(x) = self.body_mut(BodyId(raw)) {
                    x.position = x.position + d;
                    x.outline = x.outline.translated(d);
                }
            }
            _ => return false,
        }
        true
    }

    /// Rotate a COMPONENT with everything it owns by `deg` (CCW) about `center` (since 0.5.0, R3). Angles of the
    /// component, pads, arcs, fills, texts and 3D bodies are normalised to [0, 360); points use
    /// [`Point::rotated`] (exact for multiples of 90°). A fill keeps its size and turns about its own centre.
    /// Returns false for anything that is not a component.
    pub fn rotate_component(&mut self, id: ComponentId, center: Point, deg: Angle) -> bool {
        use crate::units::norm_deg;
        if self.b.kind_of(id) != Some(ObjKind::Component) {
            return false;
        }
        let c = id;
        let r = |p: Point| p.rotated(center, deg);
        macro_rules! owned {
            ($store:ident) => {
                self.b
                    .$store
                    .iter()
                    .filter(|o| o.component == Some(c))
                    .map(|o| o.id)
                    .collect::<Vec<_>>()
            };
        }
        if let Some(x) = self.component_mut(c) {
            x.position = r(x.position);
            x.rotation = norm_deg(x.rotation + deg);
        }
        for i in owned!(pads) {
            if let Some(x) = self.pad_mut(i) {
                x.position = r(x.position);
                x.rotation = norm_deg(x.rotation + deg);
            }
        }
        for i in owned!(tracks) {
            if let Some(x) = self.track_mut(i) {
                x.start = r(x.start);
                x.end = r(x.end);
            }
        }
        for i in owned!(arcs) {
            if let Some(x) = self.arc_mut(i) {
                x.center = r(x.center);
                x.start_angle = norm_deg(x.start_angle + deg);
                x.end_angle = norm_deg(x.end_angle + deg);
            }
        }
        for i in owned!(fills) {
            if let Some(x) = self.fill_mut(i) {
                let (a, b) = rotate_fill(x.corner1, x.corner2, center, deg);
                x.corner1 = a;
                x.corner2 = b;
                x.rotation = norm_deg(x.rotation + deg);
            }
        }
        for i in owned!(regions) {
            if let Some(x) = self.region_mut(i) {
                x.shape = Shape {
                    outer: x.shape.outer.rotated(center, deg),
                    holes: x
                        .shape
                        .holes
                        .iter()
                        .map(|h| h.rotated(center, deg))
                        .collect(),
                };
            }
        }
        for i in owned!(texts) {
            if let Some(x) = self.text_mut(i) {
                x.position = r(x.position);
                x.rotation = norm_deg(x.rotation + deg);
            }
        }
        for i in owned!(bodies) {
            if let Some(x) = self.body_mut(i) {
                x.outline = x.outline.rotated(center, deg);
                // an extruded body keeps ROTZ: the turn lives in its outline, its origin is the centre of the turned
                // outline's box (RefEDA session Item 6i, Q-319)
                match x.extruded_origin() {
                    Some(o) => x.position = o,
                    None => {
                        x.position = r(x.position);
                        x.rotation[2] = norm_deg(x.rotation[2] + deg);
                    }
                }
            }
        }
        for i in owned!(vias) {
            if let Some(x) = self.via_mut(i) {
                x.position = r(x.position);
            }
        }
        true
    }

    /// Flip a component to the other board side (RefEDA `L`): everything it owns is mirrored in X about the vertical
    /// line through `axis_x` and moved to the opposite layer (copper top ↔ bottom, overlay / paste / mask sides,
    /// a mechanical layer of a pair of `Stackup::mechanical_pairs` ↔ its partner – tracks, arcs, fills, regions and
    /// texts; through-hole stacks swap top / bottom), texts toggle `mirrored`, angles become their mirror images, the
    /// component's side flips and its rotation becomes `180 − rotation` (RefEDA's own flip; see
    /// [`Component::rotation`], since 0.13.1 – was `360 − rotation`); 3D bodies are turned over (`rotation[2] + 180°`, see [`ComponentBody`], since 0.13.1); an extruded body only
    /// mirrors its outline and keeps `rotation` ([`ComponentBody::extruded_origin`], Q-319).
    /// Flipping twice restores every value; pad-only custom shapes go along (Q-289). Since 0.11.0 (additive).
    pub fn flip_component(&mut self, id: ComponentId, axis_x: Coord) -> bool {
        use crate::units::norm_deg;
        if self.b.kind_of(id) != Some(ObjKind::Component) {
            return false;
        }
        let c = id;
        let n = self.b.copper_count();
        let m = |p: Point| p.mirrored_x(axis_x);
        let ma = |a: Angle| norm_deg(-a);
        // a mechanical layer that has a partner (`Stackup::mechanical_pairs`: courtyard, fabrication, … of the two
        // sides) goes to its partner – what the board's own tool does with a paired layer when a part changes sides
        let pairs = self.b.stackup().mechanical_pairs.clone();
        let fl = move |l: Layer| match l {
            Layer::Mechanical(k) => pairs
                .iter()
                .find_map(|&(a, b)| {
                    if a == k {
                        Some(b)
                    } else if b == k {
                        Some(a)
                    } else {
                        None
                    }
                })
                .map_or(l, Layer::Mechanical),
            l => l.flipped(n),
        };
        macro_rules! owned {
            ($store:ident) => {
                self.b
                    .$store
                    .iter()
                    .filter(|o| o.component == Some(c))
                    .map(|o| o.id)
                    .collect::<Vec<_>>()
            };
        }
        if let Some(x) = self.component_mut(c) {
            x.position = m(x.position);
            // RefEDA stores a flipped part as 180° − θ (its own flip, oracle R20261103T0108: 180→0, 0→180, 90→90,
            // 270→270): bottom placement = T · Rz(θ) · MirrorY (see `Component::rotation`). Was 360° − θ before 0.13.1.
            x.rotation = norm_deg(180.0 - x.rotation);
            x.side = x.side.flip();
        }
        for i in owned!(pads) {
            if let Some(x) = self.pad_mut(i) {
                x.position = m(x.position);
                // world = T · R(θ) · local; its mirror image is T' · R(−θ) · Mx · local = T' · R(180° − θ) · My · local.
                // RefEDA stores the second form (its own flip: pad 270° → 270°, i.e. 180° − θ; oracle R20261103T0108),
                // so the pad-local frame is mirrored in Y (offset lands, chamfered corners, custom shapes, hole offset /
                // slot angle – LGEO #21; 0.13.1, was R(−θ) · Mx – the same world geometry).
                x.rotation = norm_deg(180.0 - x.rotation);
                if let Some(h) = x.hole.as_mut() {
                    h.offset.y = -h.offset.y;
                    if let HoleKind::Slot { rotation, .. } = &mut h.kind {
                        *rotation = norm_deg(-*rotation);
                    }
                }
                match &mut x.stack {
                    PadStack::Smd { layer, shape } => {
                        *layer = layer.flipped(n);
                        mirror_pad_local_y(shape);
                    }
                    PadStack::Through {
                        top,
                        mid,
                        bottom,
                        per_layer,
                        ..
                    } => {
                        for s in [&mut *top, &mut *mid, &mut *bottom] {
                            mirror_pad_local_y(s);
                        }
                        for s in per_layer.values_mut() {
                            mirror_pad_local_y(s);
                        }
                        std::mem::swap(top, bottom);
                        if n > 0 {
                            *per_layer = std::mem::take(per_layer)
                                .into_iter()
                                .map(|(k, v)| (n - 1 - k.min(n - 1), v))
                                .collect();
                        }
                    }
                }
            }
        }
        for i in owned!(tracks) {
            if let Some(x) = self.track_mut(i) {
                x.start = m(x.start);
                x.end = m(x.end);
                x.layer = fl(x.layer);
            }
        }
        for i in owned!(arcs) {
            if let Some(x) = self.arc_mut(i) {
                x.center = m(x.center);
                let (s, e) = (x.start_angle, x.end_angle);
                x.start_angle = norm_deg(180.0 - e);
                x.end_angle = norm_deg(180.0 - s);
                x.layer = fl(x.layer);
            }
        }
        for i in owned!(fills) {
            if let Some(x) = self.fill_mut(i) {
                let mid = Point::new(
                    (x.corner1.x + x.corner2.x) / 2,
                    (x.corner1.y + x.corner2.y) / 2,
                );
                let nm = m(mid);
                x.corner1 = nm + (x.corner1 - mid);
                x.corner2 = nm + (x.corner2 - mid);
                x.rotation = ma(x.rotation);
                x.layer = fl(x.layer);
            }
        }
        for i in self.part_regions(c) {
            if let Some(x) = self.region_mut(i) {
                x.shape = Shape {
                    outer: x.shape.outer.mirrored_x(axis_x),
                    holes: x.shape.holes.iter().map(|h| h.mirrored_x(axis_x)).collect(),
                };
                x.layer = fl(x.layer);
            }
        }
        for i in owned!(texts) {
            if let Some(x) = self.text_mut(i) {
                x.position = m(x.position);
                x.rotation = ma(x.rotation);
                x.mirrored = !x.mirrored;
                x.layer = fl(x.layer);
            }
        }
        for i in owned!(bodies) {
            if let Some(x) = self.body_mut(i) {
                let extruded = x.model == crate::BodyModel::Extruded;
                x.position = m(x.position);
                // A 3D body is turned over, not mirrored: the flipped body is the half turn of the unflipped one about
                // the line x = axis in the board mid-plane. With the bottom convention S = Rx(180°) (see
                // `ComponentBody`) and Rx(180°)·Ry(180°) = Rz(180°) that is rotation[2] + 180° in both directions,
                // tilt angles unchanged (L3D 8; 0.13.1 – was 360° − r, which left the body turned 180° on its pads).
                // An extruded body is no model: its outline is mirrored, ROTZ stays and the origin is the centre of
                // the mirrored outline's box (RefEDA session Item 6i, Q-319).
                if !extruded {
                    x.rotation[2] = norm_deg(x.rotation[2] + 180.0);
                }
                x.outline = x.outline.mirrored_x(axis_x);
                if let Some(o) = x.extruded_origin() {
                    x.position = o;
                }
                x.side = x.side.flip();
                x.layer = x.layer.flipped(n);
            }
        }
        // a via of the footprint: mirrored place, the span and the per-layer lands counted from the other side
        for i in owned!(vias) {
            if let Some(x) = self.via_mut(i) {
                x.position = m(x.position);
                if n > 0 {
                    let f = |k: u8| n - 1 - k.min(n - 1);
                    let (a, b) = (f(x.to), f(x.from));
                    x.from = a;
                    x.to = b;
                    x.per_layer = std::mem::take(&mut x.per_layer)
                        .into_iter()
                        .map(|(k, v)| (f(k), v))
                        .collect();
                }
                // a manual mask opening goes over with the via; a "from rule" via keeps what the rules give each side
                if x.solder_mask != Expansion::FromRules {
                    std::mem::swap(&mut x.tented_top, &mut x.tented_bottom);
                }
            }
        }
        true
    }

    /// Remove any object by ID. The ID is never reused. Removing a net clears it from primitives and classes;
    /// removing a component removes its pads and owned primitives. Returns the kind that was removed.
    pub fn remove(&mut self, id: impl Into<ObjectId>) -> Option<ObjKind> {
        let raw = id.into().0;
        let k = self.b.kinds.remove(&raw)?;
        self.journal.push(Change::Removed(ObjectId(raw), k));
        let b = &mut self.b;
        match k {
            ObjKind::Net => {
                let n = NetId(raw);
                b.nets.remove(n);
                for c in b.classes.iter().map(|c| c.id).collect::<Vec<_>>() {
                    b.classes.get_mut(c).unwrap().nets.retain(|x| *x != n);
                }
                macro_rules! clear { ($($s:ident),*) => {$(
                    let ids: Vec<_> = b.$s.iter().filter(|o| o.net == Some(n)).map(|o| o.id).collect();
                    for i in ids { b.$s.get_mut(i).unwrap().net = None; }
                )*}; }
                clear!(pads, tracks, arcs, vias, fills, regions, polygons);
            }
            ObjKind::NetClass => drop(b.classes.remove(NetClassId(raw))),
            ObjKind::DiffPair => drop(b.diff_pairs.remove(DiffPairId(raw))),
            ObjKind::Component => {
                let c = ComponentId(raw);
                b.components.remove(c);
                b.footprint_records.0.remove(&c);
                let mut owned: Vec<u64> = Vec::new();
                owned.extend(
                    b.pads
                        .iter()
                        .filter(|o| o.component == Some(c))
                        .map(|o| o.id.0),
                );
                // the custom shape regions of its pads name the pad, not the component (Q-096)
                let pads: Vec<PadId> = b
                    .pads
                    .iter()
                    .filter(|o| o.component == Some(c))
                    .map(|o| o.id)
                    .collect();
                owned.extend(
                    b.regions
                        .iter()
                        .filter(|o| {
                            o.component != Some(c) && o.pad.is_some_and(|p| pads.contains(&p))
                        })
                        .map(|o| o.id.0),
                );
                owned.extend(
                    b.tracks
                        .iter()
                        .filter(|o| o.component == Some(c))
                        .map(|o| o.id.0),
                );
                owned.extend(
                    b.arcs
                        .iter()
                        .filter(|o| o.component == Some(c))
                        .map(|o| o.id.0),
                );
                owned.extend(
                    b.fills
                        .iter()
                        .filter(|o| o.component == Some(c))
                        .map(|o| o.id.0),
                );
                owned.extend(
                    b.regions
                        .iter()
                        .filter(|o| o.component == Some(c))
                        .map(|o| o.id.0),
                );
                owned.extend(
                    b.texts
                        .iter()
                        .filter(|o| o.component == Some(c))
                        .map(|o| o.id.0),
                );
                owned.extend(
                    b.keepouts
                        .iter()
                        .filter(|o| o.component == Some(c))
                        .map(|o| o.id.0),
                );
                owned.extend(
                    b.bodies
                        .iter()
                        .filter(|o| o.component == Some(c))
                        .map(|o| o.id.0),
                );
                owned.extend(
                    b.vias
                        .iter()
                        .filter(|o| o.component == Some(c))
                        .map(|o| o.id.0),
                );
                for o in owned {
                    self.remove(ObjectId(o));
                }
            }
            ObjKind::Pad => drop(b.pads.remove(PadId(raw))),
            ObjKind::Track => drop(b.tracks.remove(TrackId(raw))),
            ObjKind::Arc => drop(b.arcs.remove(ArcId(raw))),
            ObjKind::Via => drop(b.vias.remove(ViaId(raw))),
            ObjKind::Fill => drop(b.fills.remove(FillId(raw))),
            ObjKind::Region => drop(b.regions.remove(RegionId(raw))),
            ObjKind::Polygon => {
                let p = PolygonId(raw);
                b.polygons.remove(p);
                // Q-121 part 3: the lattice / border tracks a hatched or outline-only pour of a file holds as its
                // copper (`Track::pour`) go with the pour, like a component's primitives
                let owned: Vec<u64> = b
                    .tracks
                    .iter()
                    .filter(|t| t.pour == Some(p))
                    .map(|t| t.id.0)
                    .collect();
                for o in owned {
                    self.remove(ObjectId(o));
                }
            }
            ObjKind::Text => drop(b.texts.remove(TextId(raw))),
            ObjKind::Keepout => drop(b.keepouts.remove(KeepoutId(raw))),
            ObjKind::Rule => drop(b.rules.remove(RuleId(raw))),
            ObjKind::Cutout => b.shape.cutouts.retain(|(i, _)| i.0 != raw),
            ObjKind::Body => drop(b.bodies.remove(BodyId(raw))),
            ObjKind::Outline => {} // never in `kinds` (marker id 0)
        }
        Some(k)
    }
}

/// A fill (`corner1`, `corner2`, turned by its rotation about its centre) rotated by `deg` about `center`: the centre
/// moves, the unrotated extents stay (the caller adds `deg` to the fill's rotation). Used by the reader / writer too.
pub fn rotate_fill(c1: Point, c2: Point, center: Point, deg: Angle) -> (Point, Point) {
    let mid = Point::new((c1.x + c2.x) / 2, (c1.y + c2.y) / 2);
    let nm = mid.rotated(center, deg);
    let d = nm - mid;
    (c1 + d, c2 + d)
}

#[cfg(test)]
#[path = "board_plane_tests.rs"]
mod plane_connection_tests;

/// Description of a copper object for rule resolution without an object id (since 0.6.0, LRT request 15) – e.g. a
/// track the router is drawing. `ObjDesc::of(board, id)` describes an existing object exactly as
/// [`Board::clearance_between`] sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObjDesc {
    pub net: Option<NetId>,
    /// `Pad`, `Track`, `Arc`, `Via`, `Fill`, `Region`, `Polygon` (anything else = generic object).
    pub kind: ObjKind,
    /// For pads: surface-mount (matches `IsSMDPad`).
    pub smd: bool,
    pub component: Option<ComponentId>,
    /// Per-object clearance override (pads); the result is raised to it.
    pub clearance_override: Option<Coord>,
}

impl ObjDesc {
    /// A description of `kind` on `net` (no component, not SMD, no override).
    pub fn new(kind: ObjKind, net: Option<NetId>) -> ObjDesc {
        ObjDesc {
            net,
            kind,
            smd: false,
            component: None,
            clearance_override: None,
        }
    }
    /// Describe an existing object (unknown id → generic object without net).
    pub fn of(board: &Board, id: ObjectId) -> ObjDesc {
        let mut d = ObjDesc::new(board.kind_of(id).unwrap_or(ObjKind::Rule), None);
        match d.kind {
            ObjKind::Pad => {
                if let Some(p) = board.pad(PadId(id.0)) {
                    d.net = p.net;
                    d.component = p.component;
                    d.smd = p.is_smd();
                    d.clearance_override = p.clearance;
                }
            }
            ObjKind::Track => {
                if let Some(t) = board.track(TrackId(id.0)) {
                    d.net = t.net;
                    d.component = t.component;
                }
            }
            ObjKind::Arc => {
                if let Some(t) = board.arc(ArcId(id.0)) {
                    d.net = t.net;
                    d.component = t.component;
                }
            }
            ObjKind::Via => {
                if let Some(v) = board.via(ViaId(id.0)) {
                    d.net = v.net;
                    d.component = v.component;
                }
            }
            ObjKind::Fill => {
                if let Some(f) = board.fill(FillId(id.0)) {
                    d.net = f.net;
                    d.component = f.component;
                }
            }
            ObjKind::Region => {
                if let Some(r) = board.region(RegionId(id.0)) {
                    d.net = r.net;
                    d.component = r.component;
                }
            }
            ObjKind::Polygon => d.net = board.polygon(PolygonId(id.0)).and_then(|p| p.net),
            _ => {}
        }
        d
    }
    /// The kind string the query evaluator uses (`IsPad`, `IsSMDPad`, …).
    pub fn query_kind(&self) -> &'static str {
        match self.kind {
            ObjKind::Pad if self.smd => "SMDPad",
            ObjKind::Pad => "Pad",
            ObjKind::Track => "Track",
            ObjKind::Arc => "Arc",
            ObjKind::Via => "Via",
            ObjKind::Fill => "Fill",
            ObjKind::Region => "Region",
            ObjKind::Polygon => "Polygon",
            ObjKind::Text => "Text",
            _ => "Object",
        }
    }
}

/// Mirror a pad shape about its own local x = 0 (the pad-local half of a flip): offset x negated, chamfered corner bits
/// swapped left ↔ right (bit 0 top-left ↔ bit 1 top-right, bit 2 bottom-left ↔ bit 3 bottom-right), custom contours
/// mirrored (orientation kept by `mirrored_x`).
pub fn mirror_pad_local(s: &mut PadShape) {
    match s {
        PadShape::Simple { kind, offset, .. } => {
            offset.x = -offset.x;
            if let PadShapeKind::Chamfered { corners, .. } = kind {
                let c = *corners;
                *corners = (c & !0x0f)
                    | ((c & 0x01) << 1)
                    | ((c & 0x02) >> 1)
                    | ((c & 0x04) << 1)
                    | ((c & 0x08) >> 1);
            }
        }
        PadShape::Custom { shape } => {
            *shape = Shape {
                outer: shape.outer.mirrored_x(0),
                holes: shape.holes.iter().map(|h| h.mirrored_x(0)).collect(),
            };
        }
    }
}

/// Mirror a pad shape's local frame in Y ((x, y) → (x, −y)): offset, chamfered corners (top ↔ bottom), custom
/// contour. Used by `flip_component` since 0.13.1 (pad rotation 180° − θ, RefEDA's form); [`mirror_pad_local`] is the
/// X variant.
pub fn mirror_pad_local_y(s: &mut PadShape) {
    match s {
        PadShape::Simple { kind, offset, .. } => {
            offset.y = -offset.y;
            if let PadShapeKind::Chamfered { corners, .. } = kind {
                let c = *corners;
                *corners = (c & !0x0f)
                    | ((c & 0x01) << 2)
                    | ((c & 0x04) >> 2)
                    | ((c & 0x02) << 2)
                    | ((c & 0x08) >> 2);
            }
        }
        PadShape::Custom { shape } => {
            // My = R(180°) · Mx
            *shape = Shape {
                outer: shape.outer.mirrored_x(0).rotated(Point::ORIGIN, 180.0),
                holes: shape
                    .holes
                    .iter()
                    .map(|h| h.mirrored_x(0).rotated(Point::ORIGIN, 180.0))
                    .collect(),
            };
        }
    }
}
