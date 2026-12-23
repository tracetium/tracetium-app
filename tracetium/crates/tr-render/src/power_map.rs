//! Power map: the result of a DC power analysis ([`tr_pdn::DcResult`]) as a coloured scene over the board
//! (`docs/pdn-ui.md` M2-M6, A1, A2).
//!
//! [`PowerScene::build`] turns the solved fields into triangles in world units with their colours, the scale, the
//! copper above a limit and the via marks. Painting (`paint_*`) only transforms them; the current arrows depend on
//! the zoom and are chosen per view ([`PowerScene::arrows`]). Nothing here computes electrical values: voltages and
//! densities are the solver's, a drop is the difference to a solved pin voltage.

mod lookup;
mod paint;
mod scale;
mod tiles;

pub use paint::{paint_board_with_map, paint_map, paint_scale, Arrow, MapPaintStats, ARROW_CELL};
pub use scale::{MapRange, Scale};

use egui::Color32;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use tr_model::units::UNITS_PER_MM;
use tr_pdn::{
    Barrel, DcProblem, DcResult, DeviceKind, LayerField, LayerIndex, Location, NetKey, Point,
};

/// Internal units per metre.
const UNITS_PER_M: f64 = UNITS_PER_MM as f64 * 1000.0;

/// Share of the copper area whose current density lies inside the automatic scale. The rest are peaks in sharp
/// corners, which grow with a finer mesh (M6).
pub const DENSITY_QUANTILE: f64 = 0.995;

/// The quantity a map shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapKind {
    /// Voltage of the copper.
    Voltage,
    /// Voltage lost since the source, see [`DropReference`].
    Drop,
    /// Magnitude of the current density.
    CurrentDensity,
}

/// The copper layers a map shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapLayers {
    /// One layer: the current layer of the board view.
    One(LayerIndex),
    /// All analysed layers, bottom layer first (the top layer covers the others).
    All,
}

/// What to show and how.
#[derive(Debug, Clone, PartialEq)]
pub struct MapOptions {
    /// Quantity.
    pub kind: MapKind,
    /// Layers.
    pub layers: MapLayers,
    /// Only these nets; `None` = every analysed net.
    pub nets: Option<BTreeSet<NetKey>>,
    /// Range of the scale.
    pub range: MapRange,
    /// The limit of this quantity is an estimate nobody confirmed: the scale says so.
    pub limit_is_estimate: bool,
}

impl MapOptions {
    /// All nets with an automatic range and a confirmed limit.
    pub fn new(kind: MapKind, layers: MapLayers) -> Self {
        Self {
            kind,
            layers,
            nets: None,
            range: MapRange::Auto,
            limit_is_estimate: false,
        }
    }
}

/// Why a result cannot be drawn. A result of the solver for the same problem never causes one of these.
#[derive(Debug, Clone, PartialEq)]
pub enum PowerMapError {
    /// The arrays of a field do not fit together, or it holds a value that is not a number.
    BadField {
        /// Net of the field.
        net: NetKey,
        /// Layer of the field.
        layer: LayerIndex,
        /// What is wrong.
        reason: &'static str,
    },
    /// The result names a barrel the problem does not have.
    UnknownBarrel {
        /// Net of the barrel.
        net: NetKey,
        /// Its identifier.
        id: String,
    },
}

impl fmt::Display for PowerMapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadField { net, layer, reason } => write!(
                f,
                "the result of net {} on copper layer {} cannot be drawn: {reason}",
                net.0, layer.0
            ),
            Self::UnknownBarrel { net, id } => write!(
                f,
                "the result names via {id} of net {}, which is not in the analysis",
                net.0
            ),
        }
    }
}

impl std::error::Error for PowerMapError {}

/// Where the drop of a net is counted from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DropReference {
    /// Rail with a nominal voltage ([`tr_pdn::RailResult`]): the voltage its worst drop is measured from, so that the
    /// largest value of the map is the drop in the table of the rails. The limit is a share of `nominal`.
    Supply {
        /// Voltage without any drop.
        volts: f64,
        /// Nominal voltage of the rail.
        nominal: f64,
    },
    /// Return net: the source's pin on it; the drop is the voltage difference to that pin.
    Return {
        /// Solved voltage of the pin.
        volts: f64,
        /// Nominal voltage of the source, the limit is a share of it.
        source: f64,
    },
    /// Net that is no rail (behind a resistor): the pin where the current enters it. No limit applies, because the
    /// net has no nominal voltage.
    Entry {
        /// Solved voltage of the entry pin.
        volts: f64,
    },
}

impl DropReference {
    /// The drop at a place with voltage `v`; positive = voltage lost.
    pub fn drop_at(&self, v: f64) -> f64 {
        match *self {
            // a negative rail loses voltage towards zero
            Self::Supply { volts, nominal } if nominal < 0.0 => v - volts,
            Self::Supply { volts, .. } => volts - v,
            Self::Return { volts, .. } | Self::Entry { volts } => (volts - v).abs(),
        }
    }

    /// Largest allowed drop in volts for a limit given as a share of the nominal voltage.
    fn allowed(&self, fraction: Option<f64>) -> Option<f64> {
        match *self {
            Self::Supply { nominal: n, .. } | Self::Return { source: n, .. } => {
                fraction.map(|f| f * n.abs())
            }
            Self::Entry { .. } => None,
        }
    }
}

/// The coloured copper of one net on one layer.
#[derive(Debug, Clone)]
pub struct MapMesh {
    /// Net of the copper.
    pub net: NetKey,
    /// Layer of the copper.
    pub layer: LayerIndex,
    /// Corners in world units. Voltage and drop share the corners of neighbouring triangles (smooth colours); for the
    /// current density only neighbours of the same colour share one (every triangle has one flat colour).
    pub pos: Vec<[f64; 2]>,
    /// Shown value per corner in SI units; empty for the current density, whose values are the lengths of `density`.
    pub values: Vec<f64>,
    /// Colour per corner.
    pub colors: Vec<Color32>,
    /// Triangles as indices into the corners.
    pub triangles: Vec<[u32; 3]>,
    /// Current density vector per triangle, A/m².
    pub density: Vec<[f64; 2]>,
    /// Per triangle: above the limit of the shown quantity, drawn hatched.
    pub above_limit: Vec<bool>,
    /// Border of the copper above the limit, so that a spot smaller than the hatch is visible as well.
    pub limit_border: Vec<[[f64; 2]; 2]>,
    lookup: lookup::Lookup,
    tiles: Vec<tiles::Tile>,
}

/// Direction of the current in a via.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViaFlow {
    /// Towards the top copper.
    Up,
    /// Towards the bottom copper.
    Down,
}

/// A via or plated hole with its current (A2).
#[derive(Debug, Clone, PartialEq)]
pub struct ViaMark {
    /// Identifier of the barrel.
    pub id: String,
    /// Its net.
    pub net: NetKey,
    /// Centre in world units.
    pub at: [f64; 2],
    /// Hole diameter in world units.
    pub drill: f64,
    /// Current in amperes, never negative.
    pub current: f64,
    /// Direction between the two ends of the barrel; `None` without a voltage across it.
    pub flow: Option<ViaFlow>,
    /// The limit, when the current is above it.
    pub over: Option<f64>,
}

impl ViaMark {
    /// The text beside the mark, e.g. `350 mA` or `1.20 A > 0.80 A`.
    pub fn label(&self) -> String {
        match self.over {
            // one unit, so that the two numbers compare at a glance
            Some(limit) => format!("{:.2} A > {:.2} A", self.current, limit),
            None => scale::amperes(self.current),
        }
    }
}

/// A result ready to be painted over the board.
#[derive(Debug, Clone)]
pub struct PowerScene {
    /// Shown quantity.
    pub kind: MapKind,
    /// Coloured copper in drawing order (bottom layer first).
    pub meshes: Vec<MapMesh>,
    /// Vias of the shown nets that reach a shown layer.
    pub vias: Vec<ViaMark>,
    /// The colour scale. An automatic range covers every layer of the shown nets, so that a colour means the same
    /// value after a change of layer.
    pub scale: Scale,
    /// Largest value of the shown nets on any layer; above `scale.high` for peaks of the current density (M6).
    /// `None` = no copper to show.
    pub peak: Option<f64>,
    /// Nets left out of the drop map because no pin feeds them.
    pub without_reference: Vec<NetKey>,
    /// Current density an arrow of full length stands for, A/m².
    pub arrow_full: f64,
}

impl PowerScene {
    /// Builds the scene of `result`, which must be the solution of `problem`.
    pub fn build(
        problem: &DcProblem,
        result: &DcResult,
        options: &MapOptions,
    ) -> Result<PowerScene, PowerMapError> {
        let wanted = |net: &NetKey| options.nets.as_ref().is_none_or(|n| n.contains(net));
        let layer_shown = |l: LayerIndex| match options.layers {
            MapLayers::One(one) => l == one,
            MapLayers::All => true,
        };
        let mut fields: Vec<&LayerField> =
            result.fields.iter().filter(|f| wanted(&f.net)).collect();
        for f in &fields {
            check_field(f)?;
        }

        let nets: BTreeSet<&NetKey> = fields.iter().map(|f| &f.net).collect();
        let references: BTreeMap<&NetKey, DropReference> = nets
            .iter()
            .filter_map(|n| drop_reference(problem, result, n).map(|r| (*n, r)))
            .collect();
        let mut without_reference = Vec::new();
        if options.kind == MapKind::Drop {
            fields.retain(|f| references.contains_key(&f.net));
            without_reference = nets
                .iter()
                .filter(|n| !references.contains_key(*n))
                .map(|n| (*n).clone())
                .collect();
        }

        let density = DensityStats::of(&fields);
        let (auto, peak) = match options.kind {
            MapKind::CurrentDensity => ((0.0, density.high), density.peak),
            MapKind::Voltage => {
                let r = extent(fields.iter().flat_map(|f| f.voltage.iter().copied()));
                (r.unwrap_or((0.0, 0.0)), r.map(|r| r.1))
            }
            MapKind::Drop => {
                let r = extent(fields.iter().flat_map(|f| {
                    let reference = references[&f.net];
                    f.voltage.iter().map(move |v| reference.drop_at(*v))
                }));
                let (low, high) = r.unwrap_or((0.0, 0.0));
                ((low.min(0.0), high.max(0.0)), r.map(|r| r.1))
            }
        };
        let limits = &problem.limits;
        let scale = Scale::new(
            options.kind,
            options.range,
            auto,
            match options.kind {
                MapKind::CurrentDensity => limits.max_current_density,
                MapKind::Voltage | MapKind::Drop => limits.max_drop_fraction,
            },
            options.limit_is_estimate,
        );

        fields.retain(|f| layer_shown(f.layer));
        // bottom layer first, as the board; nets in a fixed order
        fields.sort_by(|a, b| b.layer.cmp(&a.layer).then_with(|| a.net.cmp(&b.net)));
        let meshes = fields
            .iter()
            .map(|f| match options.kind {
                MapKind::CurrentDensity => flat_mesh(f, &scale, limits.max_current_density),
                MapKind::Voltage | MapKind::Drop => smooth_mesh(
                    f,
                    options.kind,
                    references.get(&f.net),
                    &scale,
                    limits.max_drop_fraction,
                ),
            })
            .collect();

        let mut vias = Vec::new();
        for b in result.barrels.iter().filter(|b| wanted(&b.net)) {
            let barrel = find_barrel(problem, &b.net, &b.id).ok_or_else(|| {
                PowerMapError::UnknownBarrel {
                    net: b.net.clone(),
                    id: b.id.clone(),
                }
            })?;
            let reaches = match options.layers {
                MapLayers::One(l) => barrel.from <= l && l <= barrel.to,
                MapLayers::All => true,
            };
            if !reaches {
                continue;
            }
            let current = b.current.abs();
            vias.push(ViaMark {
                id: b.id.clone(),
                net: b.net.clone(),
                at: world(barrel.at),
                drill: barrel.drill_m * UNITS_PER_M,
                current,
                // the drop counts from the upper to the lower end: current runs from high to low voltage
                flow: if b.voltage_drop > 0.0 {
                    Some(ViaFlow::Down)
                } else if b.voltage_drop < 0.0 {
                    Some(ViaFlow::Up)
                } else {
                    None
                },
                over: limits.max_barrel_current.filter(|l| current > *l),
            });
        }
        Ok(PowerScene {
            kind: options.kind,
            meshes,
            vias,
            scale,
            peak,
            without_reference,
            arrow_full: density.high,
        })
    }
}

fn world(p: Point) -> [f64; 2] {
    [p.x * UNITS_PER_M, p.y * UNITS_PER_M]
}

fn find_barrel<'a>(problem: &'a DcProblem, net: &NetKey, id: &str) -> Option<&'a Barrel> {
    problem
        .nets
        .iter()
        .find(|n| n.net == *net)?
        .barrels
        .iter()
        .find(|b| b.id == id)
}

/// Refuses a field whose arrays would be indexed out of range or whose values cannot be coloured.
fn check_field(f: &LayerField) -> Result<(), PowerMapError> {
    let bad = |reason| {
        Err(PowerMapError::BadField {
            net: f.net.clone(),
            layer: f.layer,
            reason,
        })
    };
    if f.voltage.len() != f.nodes.len() {
        return bad("the number of voltages differs from the number of mesh nodes");
    }
    if f.current_density.len() != f.triangles.len() {
        return bad("the number of current densities differs from the number of triangles");
    }
    // corners are counted in u32, three per triangle at most
    if u32::try_from(f.triangles.len()).map_or(true, |n| n > u32::MAX / 3) {
        return bad("the mesh is too large to be drawn");
    }
    let known = |i: &u32| usize::try_from(*i).is_ok_and(|i| i < f.nodes.len());
    if !f.triangles.iter().flatten().all(known) {
        return bad("a triangle refers to a mesh node that does not exist");
    }
    let numbers = f.nodes.iter().all(|p| p.x.is_finite() && p.y.is_finite())
        && f.voltage.iter().all(|v| v.is_finite())
        && f.current_density.iter().flatten().all(|v| v.is_finite());
    if !numbers {
        return bad("a value is not a number");
    }
    Ok(())
}

/// Smallest and largest value; `None` for no values.
fn extent(values: impl Iterator<Item = f64>) -> Option<(f64, f64)> {
    values.fold(None, |r: Option<(f64, f64)>, v| {
        Some(r.map_or((v, v), |(a, b)| (a.min(v), b.max(v))))
    })
}

/// Current density over the copper of all shown nets.
struct DensityStats {
    /// Value that [`DENSITY_QUANTILE`] of the area does not exceed.
    high: f64,
    peak: Option<f64>,
}

impl DensityStats {
    /// Weighted by area, not by triangle count: the mesh is finest at the corners that peak, and a share of the
    /// triangles would move with the mesh settings.
    fn of(fields: &[&LayerField]) -> DensityStats {
        let mut v: Vec<(f64, f64)> = Vec::new();
        for f in fields {
            for (t, j) in f.triangles.iter().zip(&f.current_density) {
                let [a, b, c] = t.map(|i| f.nodes[i as usize]);
                let area = ((b.x - a.x) * (c.y - a.y) - (c.x - a.x) * (b.y - a.y)).abs() / 2.0;
                v.push((j[0].hypot(j[1]), area));
            }
        }
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        let target = v.iter().map(|x| x.1).sum::<f64>() * DENSITY_QUANTILE;
        let peak = v.last().map(|x| x.0);
        let mut sum = 0.0;
        let high = v
            .iter()
            .find(|x| {
                sum += x.1;
                sum >= target
            })
            .map(|x| x.0)
            .or(peak)
            .unwrap_or(0.0);
        DensityStats { high, peak }
    }
}

/// The voltage the drop of `net` is counted from, `None` when no pin feeds the net.
fn drop_reference(problem: &DcProblem, result: &DcResult, net: &NetKey) -> Option<DropReference> {
    let rail = result
        .rails
        .iter()
        .filter(|r| r.net == *net && r.nominal != 0.0)
        .max_by(|a, b| a.nominal.abs().total_cmp(&b.nominal.abs()));
    if let Some((rail, v)) = rail.and_then(|r| Some((r, voltage_at(result, &r.worst_at)?))) {
        return Some(DropReference::Supply {
            volts: v + rail.worst_drop.copysign(rail.nominal),
            nominal: rail.nominal,
        });
    }

    let pins = || result.pins.iter().filter(|p| p.net == *net);
    // a voltage source before a regulator; of several sources the lowest voltage, which has the strictest limit
    let source_pin = problem
        .devices
        .iter()
        .filter_map(|d| {
            let (regulator, v, pos, neg) = match &d.kind {
                DeviceKind::VoltageSource { v, pos, neg, .. } => (false, *v, pos, neg),
                DeviceKind::Regulator {
                    v_out,
                    out_pos,
                    out_neg,
                    ..
                } => (true, *v_out, out_pos, out_neg),
                DeviceKind::CurrentSink { .. }
                | DeviceKind::Resistor { .. }
                | DeviceKind::Series { .. } => return None,
            };
            let t = [neg, pos].into_iter().find(|t| t.net == *net)?;
            let volts = pins().find(|p| t.pins.contains(&p.pin))?.voltage;
            Some((regulator, v, volts))
        })
        .min_by(|a, b| (a.0.cmp(&b.0)).then_with(|| a.1.abs().total_cmp(&b.1.abs())));
    if let Some((_, source, volts)) = source_pin {
        return Some(DropReference::Return { volts, source });
    }
    pins()
        .filter(|p| p.current < 0.0)
        .map(|p| p.voltage)
        .max_by(|a, b| a.abs().total_cmp(&b.abs()))
        .map(|volts| DropReference::Entry { volts })
}

/// Voltage of the mesh node nearest to a place the solver reports.
fn voltage_at(result: &DcResult, at: &Location) -> Option<f64> {
    let away = |p: &Point| (p.x - at.at.x).hypot(p.y - at.at.y);
    result
        .fields
        .iter()
        .filter(|f| f.net == at.net && f.layer == at.layer)
        .flat_map(|f| f.nodes.iter().zip(&f.voltage))
        .min_by(|a, b| away(a.0).total_cmp(&away(b.0)))
        .map(|(_, v)| *v)
}

/// Voltage or drop: one value per mesh node, colours blend inside a triangle (M5).
fn smooth_mesh(
    f: &LayerField,
    kind: MapKind,
    reference: Option<&DropReference>,
    scale: &Scale,
    fraction: Option<f64>,
) -> MapMesh {
    let drops = reference.map(|r| f.voltage.iter().map(|v| r.drop_at(*v)).collect::<Vec<_>>());
    let allowed = reference.and_then(|r| r.allowed(fraction));
    // a triangle counts as above the limit as soon as one corner is: a place over the limit is never left unmarked
    let above_limit = f
        .triangles
        .iter()
        .map(|t| match (&drops, allowed) {
            (Some(d), Some(max)) => t.iter().any(|i| d[*i as usize] > max),
            _ => false,
        })
        .collect::<Vec<bool>>();
    let values = match (kind, drops) {
        (MapKind::Drop, Some(d)) => d,
        _ => f.voltage.clone(),
    };
    let pos: Vec<[f64; 2]> = f.nodes.iter().map(|p| world(*p)).collect();
    MapMesh {
        net: f.net.clone(),
        layer: f.layer,
        lookup: lookup::Lookup::new(&pos, &f.triangles),
        tiles: tiles::Tile::split(&pos, &f.triangles, &above_limit),
        pos,
        colors: values.iter().map(|v| scale.color(*v)).collect(),
        values,
        triangles: f.triangles.clone(),
        density: f.current_density.clone(),
        limit_border: border(f, &above_limit),
        above_limit,
    }
}

/// Current density: one value and one colour per triangle, as it is computed (M5).
fn flat_mesh(f: &LayerField, scale: &Scale, limit: Option<f64>) -> MapMesh {
    const NONE: u32 = u32::MAX;
    let (mut pos, mut colors) = (Vec::new(), Vec::<Color32>::new());
    let mut triangles = Vec::with_capacity(f.triangles.len());
    let mut above_limit = Vec::with_capacity(f.triangles.len());
    // corners made for a mesh node so far, one per colour, as a chain: node -> first corner -> next corner. Large
    // areas of one colour then need far fewer corners than three per triangle.
    let mut first = vec![NONE; f.nodes.len()];
    let mut next: Vec<u32> = Vec::new();
    for (t, j) in f.triangles.iter().zip(&f.current_density) {
        let v = j[0].hypot(j[1]);
        let c = scale.color(v);
        triangles.push(t.map(|node| {
            let node = node as usize;
            let mut k = first[node];
            while k != NONE && colors[k as usize] != c {
                k = next[k as usize];
            }
            if k == NONE {
                k = colors.len() as u32;
                pos.push(world(f.nodes[node]));
                colors.push(c);
                next.push(first[node]);
                first[node] = k;
            }
            k
        }));
        above_limit.push(limit.is_some_and(|l| v > l));
    }
    MapMesh {
        net: f.net.clone(),
        layer: f.layer,
        lookup: lookup::Lookup::new(&pos, &triangles),
        tiles: tiles::Tile::split(&pos, &triangles, &above_limit),
        pos,
        values: Vec::new(),
        colors,
        triangles,
        density: f.current_density.clone(),
        limit_border: border(f, &above_limit),
        above_limit,
    }
}

/// Edges that belong to exactly one of the marked triangles.
fn border(f: &LayerField, marked: &[bool]) -> Vec<[[f64; 2]; 2]> {
    let mut edges: BTreeMap<(u32, u32), usize> = BTreeMap::new();
    for t in f.triangles.iter().zip(marked).filter(|x| *x.1).map(|x| x.0) {
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            *edges.entry((a.min(b), a.max(b))).or_insert(0) += 1;
        }
    }
    edges
        .into_iter()
        .filter(|(_, n)| *n == 1)
        .map(|((a, b), _)| [world(f.nodes[a as usize]), world(f.nodes[b as usize])])
        .collect()
}
