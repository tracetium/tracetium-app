//! The layer stack-up of a `.kicad_pcb` file: `(setup (stackup …))` → [`tr_model::Stackup`].
//!
//! Format source: the public file format documentation of the board file, real public files, and files loaded and
//! saved again by the tool (version 7). One `(layer "NAME" (type …) (thickness …) …)` per layer, top to bottom:
//! - copper layers carry their canonical name (`F.Cu`, `In1.Cu` …), so they are matched by name, never by position;
//! - a dielectric made of several plies repeats its values in the SAME list, separated by the bare word
//!   `addsublayer` – each ply becomes its own entry, as the tool's own job file lists them (`… (1/2)`, `… (2/2)`);
//! - a thickness may carry the word `locked` after the number.
//!
//! The stack-up is optional in the file. Without one the default of [`Stackup::simple`] stays. Nothing is guessed
//! silently: every value that is not in the file, or that cannot be used, gives a note for the user. A stack-up
//! whose layers or dielectric thicknesses are unusable is not taken over in part, because a mix of real and invented
//! distances would look like measured data.

use crate::num::{decimal, mm_to_coord};
use crate::sexpr::Node;
use std::collections::{BTreeSet, HashMap, HashSet};
use tr_model::layer::{UNSET_DF, UNSET_DK};
use tr_model::units::{um, Coord, UNITS_PER_MM};
use tr_model::{CopperKind, DielectricKind, MaskCoat, StackEntry, Stackup};

/// The word between the plies of one dielectric.
const NEXT_PLY: &str = "addsublayer";
/// Copper of a layer without a thickness: 35 µm, as in [`Stackup::simple`] (the tool saves the same value).
const DEFAULT_COPPER_UM: f64 = 35.0;
/// Limits of a believable value. A layer thicker than 100 mm is a damaged number, and the limit keeps every sum of
/// thicknesses far from the end of the number range.
const MAX_THICKNESS: Coord = 100 * UNITS_PER_MM;
/// A finished board thinner than 10 µm is a damaged number too.
const MIN_BOARD: Coord = UNITS_PER_MM / 100;
/// Board thickness of a file that does not state a usable one.
const DEFAULT_BOARD: Coord = 16 * UNITS_PER_MM / 10;
const MAX_DK: f64 = 1000.0;
const MAX_DF: f64 = 10.0;

/// The board thickness of the general settings.
pub(crate) struct BoardThickness {
    /// The value of the file, when it is believable.
    stated: Option<Coord>,
    /// What a stack without a stack-up in the file divides: `stated`, or the default when that leaves no dielectric.
    pub(crate) divided: Coord,
    /// The file has a value that cannot be used.
    damaged: bool,
}

impl BoardThickness {
    /// The value of the board list `root` with `copper` copper layers.
    pub(crate) fn read(root: &Node, src: &str, copper: u8) -> BoardThickness {
        let node = root
            .child(src, "general")
            .and_then(|g| g.child(src, "thickness"));
        let stated = node
            .and_then(|t| mm_to_coord(&t.arg(src, 0)?))
            .filter(|t| (MIN_BOARD..=MAX_THICKNESS).contains(t));
        // every dielectric of the default stack gets at least one unit
        let least = (um(DEFAULT_COPPER_UM) + 1) * Coord::from(copper);
        BoardThickness {
            stated,
            divided: stated
                .filter(|t| *t >= least)
                .unwrap_or(DEFAULT_BOARD.max(least)),
            damaged: node.is_some() && stated.is_none(),
        }
    }
}

/// Take the stack-up of the board list `root` over into `stack` (the default stack, which already has the copper
/// names of the file). `copper` finds the copper index of a layer name, `total` is the file's general board
/// thickness. Returns the notes for the user: what is not in the file or could not be used.
pub(crate) fn read_stackup(
    root: &Node,
    src: &str,
    copper: impl Fn(&str) -> Option<u8>,
    total: &BoardThickness,
    stack: &mut Stackup,
) -> Vec<String> {
    stack.finished_thickness = total.stated;
    let mut notes = match layers_of_file(root, src, copper, total.stated, stack) {
        Ok(notes) => notes,
        Err(why) => {
            let mut notes = vec![why];
            if total.stated.is_some_and(|t| t != total.divided) {
                notes.push(
                    "the board thickness of the file is too small for the default copper, the default layers are thicker"
                        .into(),
                );
            }
            notes
        }
    };
    if total.damaged {
        notes.push(
            "the board thickness of the file cannot be used, the sum of the layers counts".into(),
        );
    }
    notes
}

/// The stack-up list into `stack`; `Err` = the note why the default stack stays.
fn layers_of_file(
    root: &Node,
    src: &str,
    copper: impl Fn(&str) -> Option<u8>,
    total: Option<Coord>,
    stack: &mut Stackup,
) -> Result<Vec<String>, String> {
    let Some(list) = root
        .child(src, "setup")
        .and_then(|s| s.child(src, "stackup"))
    else {
        return Err(
            "no layer stack-up in the file, default thicknesses and dielectric values used".into(),
        );
    };
    let mut r = StackReader {
        src,
        entries: Vec::new(),
        names: HashSet::new(),
        next_number: HashMap::new(),
        masks: [None, None],
        mask_listed: [false; 2],
        notes: BTreeSet::new(),
    };
    let count = stack
        .entries
        .iter()
        .filter(|e| matches!(e, StackEntry::Copper { .. }))
        .count();
    if let Err(why) = r.layers(list, &copper, count) {
        return Err(format!(
            "layer stack-up of the file not used ({why}), default thicknesses and dielectric values used"
        ));
    }
    r.compare_total(total);
    stack.entries = r.entries;
    stack.solder_mask = r.masks;
    Ok(r.notes.into_iter().collect())
}

struct StackReader<'a> {
    src: &'a str,
    entries: Vec<StackEntry>,
    /// Dielectric names in use, in lower case, and the number to try next behind a repeated one: a damaged file may
    /// repeat one name thousands of times.
    names: HashSet<String>,
    next_number: HashMap<String, usize>,
    /// Top and bottom.
    masks: [Option<MaskCoat>; 2],
    mask_listed: [bool; 2],
    notes: BTreeSet<String>,
}

impl StackReader<'_> {
    /// Read every layer; `Err` = the reason why the stack-up cannot be used at all.
    fn layers(
        &mut self,
        list: &Node,
        copper: &impl Fn(&str) -> Option<u8>,
        count: usize,
    ) -> Result<(), String> {
        let src = self.src;
        let mut seen = 0usize;
        for l in list.children(src, "layer") {
            let name = l.arg(src, 0).unwrap_or_default().into_owned();
            let kind = l.prop(src, "type").unwrap_or_default().to_ascii_lowercase();
            if let Some(index) = copper(&name) {
                if !matches!(kind.as_str(), "" | "copper") {
                    return Err(format!("{name} is listed as {kind}"));
                }
                if usize::from(index) != seen {
                    return Err(format!(
                        "{name} stands where copper layer {} is expected",
                        seen + 1
                    ));
                }
                if seen > 0 && !matches!(self.entries.last(), Some(StackEntry::Dielectric { .. })) {
                    return Err(format!("no dielectric above {name}"));
                }
                seen += 1;
                self.copper(l, name, index);
            } else if kind == "copper" || name.to_ascii_lowercase().ends_with(".cu") {
                return Err(format!("the board has no copper layer {name}"));
            } else if seen > 0 && seen < count {
                if !is_dielectric(&name, &kind) {
                    return Err(format!("{name} between the copper layers is no dielectric"));
                }
                self.dielectric(l, &name, &kind)?;
            } else if kind.ends_with("solder mask") {
                self.mask(l, &name, &kind, usize::from(seen > 0));
            } else if l.child(src, "thickness").is_some() {
                self.notes
                    .insert(format!("stack-up layer {name} outside the copper not used"));
            }
        }
        if seen != count {
            return Err(format!("it lists {seen} of {count} copper layers"));
        }
        Ok(())
    }

    fn copper(&mut self, l: &Node, name: String, index: u8) {
        let thickness = thickness(l.args(), self.src).unwrap_or_else(|| {
            self.notes.insert(format!(
                "no usable copper thickness of {name} in the stack-up, {DEFAULT_COPPER_UM} µm used"
            ));
            um(DEFAULT_COPPER_UM)
        });
        self.entries.push(StackEntry::Copper {
            index,
            name,
            kind: CopperKind::Signal,
            thickness,
            plane_net: None,
        });
    }

    /// The name of a dielectric, with a number behind it when an earlier one has the same: the manufacturing outputs
    /// find a dielectric by its name.
    fn unique(&mut self, name: &str) -> String {
        let mut out = name.to_string();
        let k = self
            .next_number
            .entry(name.to_ascii_lowercase())
            .or_insert(2);
        while self.names.contains(&out.to_ascii_lowercase()) {
            out = format!("{name} #{k}");
            *k += 1;
        }
        // the plies of `X` are called `X (1/2)` …, so a layer called that way takes `X` too
        let used = out.to_ascii_lowercase();
        if let Some(at) = used.rfind(" (") {
            self.names.insert(used[..at].to_string());
        }
        self.names.insert(used);
        out
    }

    /// One dielectric layer: an entry per ply.
    fn dielectric(&mut self, l: &Node, name: &str, kind: &str) -> Result<(), String> {
        let src = self.src;
        let kind = match kind {
            "core" => DielectricKind::Core,
            "prepreg" => DielectricKind::Prepreg,
            _ => DielectricKind::Other,
        };
        let name = self.unique(name);
        let plies: Vec<&[Node]> = l.args().split(|n| n.raw(src) == Some(NEXT_PLY)).collect();
        for (i, ply) in plies.iter().enumerate() {
            let name = match plies.len() {
                1 => name.clone(),
                n => format!("{name} ({}/{n})", i + 1),
            };
            let thickness =
                thickness(ply, src).ok_or_else(|| format!("no usable thickness of {name}"))?;
            let dk = self.value(ply, "epsilon_r", 1.0..=MAX_DK);
            let df = self.value(ply, "loss_tangent", 0.0..=MAX_DF);
            for (missing, what) in [
                (dk.is_none(), "dielectric constant"),
                (df.is_none(), "loss tangent"),
            ] {
                if missing {
                    self.notes.insert(format!(
                        "no usable {what} of {name} in the stack-up, it stays not set"
                    ));
                }
            }
            self.names.insert(name.to_ascii_lowercase());
            self.entries.push(StackEntry::Dielectric {
                name,
                kind,
                thickness,
                dk: dk.unwrap_or(UNSET_DK),
                df: df.unwrap_or(UNSET_DF),
                material: text(ply, src, "material"),
            });
        }
        Ok(())
    }

    /// A solder mask above (`place` 0) or below (1) the copper. Its type names the side; the place must agree.
    fn mask(&mut self, l: &Node, name: &str, kind: &str, place: usize) {
        let side = match kind {
            k if k.starts_with("top") => 0,
            k if k.starts_with("bottom") => 1,
            _ => place,
        };
        if side != place {
            self.notes.insert(format!(
                "{name} ({kind}) stands on the other side of the copper in the stack-up, coating left out"
            ));
            return;
        }
        if std::mem::replace(&mut self.mask_listed[side], true) {
            self.notes.insert(format!(
                "a second solder mask on the {} side of the stack-up ({name}) not used",
                ["top", "bottom"][side]
            ));
            return;
        }
        match thickness(l.args(), self.src) {
            Some(thickness) => {
                self.masks[side] = Some(MaskCoat {
                    thickness,
                    material: text(l.args(), self.src, "material"),
                });
            }
            // a mask without a thickness is normal; one that is written but unusable is not
            None if l.child(self.src, "thickness").is_some() => {
                self.notes.insert(format!(
                    "no usable thickness of {name} in the stack-up, coating left out"
                ));
            }
            None => {}
        }
    }

    fn value(
        &self,
        items: &[Node],
        name: &str,
        range: std::ops::RangeInclusive<f64>,
    ) -> Option<f64> {
        decimal(&find(items, self.src, name)?.arg(self.src, 0)?).filter(|v| range.contains(v))
    }

    /// The file states the board thickness twice (stack-up and general settings): the stack-up gives the geometry, the
    /// general value goes into the manufacturing data, as the tool writes it (MEASURED, version 7). The masks are
    /// part of the general value (MEASURED: real files add up exactly with them). A difference above 10 %, the usual
    /// tolerance of a finished board, is worth a note.
    fn compare_total(&mut self, total: Option<Coord>) {
        let Some(total) = total else {
            return;
        };
        let sum: i128 =
            self.entries
                .iter()
                .map(|e| match e {
                    StackEntry::Copper { thickness, .. }
                    | StackEntry::Dielectric { thickness, .. } => *thickness,
                })
                .chain(self.masks.iter().flatten().map(|m| m.thickness))
                .map(i128::from)
                .sum();
        if (sum - i128::from(total)).abs() * 10 > i128::from(total) {
            let mm = |v: i128| v as f64 / UNITS_PER_MM as f64;
            self.notes.insert(format!(
                "the stack-up adds up to {:.3} mm but the board thickness is set to {:.3} mm; \
                 manufacturing data state the latter",
                mm(sum),
                mm(i128::from(total))
            ));
        }
    }
}

/// Whether a layer that is no copper insulates: the file calls it a core, a prepreg or `dielectric N`.
fn is_dielectric(name: &str, kind: &str) -> bool {
    matches!(kind, "core" | "prepreg")
        || (name.to_ascii_lowercase().starts_with("dielectric") && !kind.ends_with("solder mask"))
}

fn find<'a>(items: &'a [Node], src: &str, name: &str) -> Option<&'a Node> {
    items.iter().find(|n| n.is(src, name))
}

/// A thickness that can be used: a number above zero and within the limit.
fn thickness(items: &[Node], src: &str) -> Option<Coord> {
    mm_to_coord(&find(items, src, "thickness")?.arg(src, 0)?)
        .filter(|t| (1..=MAX_THICKNESS).contains(t))
}

fn text(items: &[Node], src: &str, name: &str) -> String {
    find(items, src, name)
        .and_then(|n| n.arg(src, 0))
        .unwrap_or_default()
        .into_owned()
}
