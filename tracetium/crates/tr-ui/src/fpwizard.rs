//! Tools › IPC Compliant Footprint Wizard… (R5 library wizard): package family, dimensions with tolerances (mm), density
//! level → live land-pattern preview (tr-libgen, the reference wizard's maths) → Finish writes the footprint into the
//! PCB library at once and selects it.
use tr_libgen::{ChipKind, Density, GenFootprint, LineLayer, Package, PadForm, Profile, Range};

/// Package families of the wizard window (button labels).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    Chip,
    Melf,
    Soic,
    Sot23,
    Qfn,
    Qfp,
}

impl Family {
    pub const ALL: [Family; 6] = [
        Family::Chip,
        Family::Melf,
        Family::Soic,
        Family::Sot23,
        Family::Qfn,
        Family::Qfp,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Family::Chip => "Chip",
            Family::Melf => "MELF",
            Family::Soic => "SOIC / SOP",
            Family::Sot23 => "SOT-23",
            Family::Qfn => "QFN",
            Family::Qfp => "QFP",
        }
    }
}

/// One dimension row: caption, min, max (text as typed, mm).
#[derive(Debug, Clone)]
pub struct Dim {
    pub key: &'static str,
    pub caption: &'static str,
    pub min: String,
    pub max: String,
}

fn dim(key: &'static str, caption: &'static str, a: f64, b: f64) -> Dim {
    Dim {
        key,
        caption,
        min: fmt(a),
        max: fmt(b),
    }
}

fn fmt(v: f64) -> String {
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    s.to_string()
}

/// The open wizard window.
#[derive(Debug, Clone)]
pub struct FpWizard {
    /// The PCB library document the footprint goes into.
    pub doc: String,
    pub family: Family,
    pub kind: ChipKind,
    pub density: Density,
    pub dims: Vec<Dim>,
    pub pins: String,
    pub pitch: String,
    pub ep: (String, String),
    /// Footprint name; empty = the IPC-7351B name.
    pub name: String,
    /// Batch CSV path (the reference wizard's batch format) for Import.
    pub batch: String,
}

impl FpWizard {
    pub fn new(doc: &str) -> FpWizard {
        let mut w = FpWizard {
            doc: doc.to_string(),
            family: Family::Chip,
            kind: ChipKind::Resistor,
            density: Density::Nominal,
            dims: Vec::new(),
            pins: String::new(),
            pitch: String::new(),
            ep: (String::new(), String::new()),
            name: String::new(),
            batch: String::new(),
        };
        w.set_family(Family::Chip);
        w
    }

    /// Switch family: example data of a common package of that family (0603 chip, MiniMELF, SOIC-8, SOT-23-3,
    /// QFN-16 3 × 3, TQFP-48 7 × 7).
    /// Something was typed or chosen since the wizard opened.
    pub fn typed(&self) -> bool {
        format!("{self:?}") != format!("{:?}", FpWizard::new(&self.doc))
    }

    pub fn set_family(&mut self, f: Family) {
        self.family = f;
        self.name.clear();
        let (dims, pins, pitch, ep) = match f {
            Family::Chip => (
                vec![
                    dim("L", "Body length L", 1.5, 1.7),
                    dim("W", "Body width W", 0.7, 0.9),
                    dim("T", "Terminal length T", 0.2, 0.5),
                    dim("H", "Height H", 0.45, 0.55),
                ],
                "",
                "",
                None,
            ),
            Family::Melf => (
                vec![
                    dim("L", "Body length L", 3.3, 3.7),
                    dim("D", "Body diameter D", 1.4, 1.6),
                    dim("T", "Terminal length T", 0.25, 0.5),
                ],
                "",
                "",
                None,
            ),
            Family::Soic => (
                vec![
                    dim("E", "Lead span E (tip to tip)", 5.8, 6.2),
                    dim("L", "Foot length L", 0.4, 1.27),
                    dim("b", "Lead width b", 0.31, 0.51),
                    dim("D", "Body length D", 4.8, 5.0),
                    dim("E1", "Body width E1", 3.8, 4.0),
                    dim("H", "Height H", 1.35, 1.75),
                    dim("A1", "Standoff A1", 0.1, 0.25),
                ],
                "8",
                "1.27",
                None,
            ),
            Family::Sot23 => (
                vec![
                    dim("E", "Lead span E (tip to tip)", 2.1, 2.64),
                    dim("L", "Foot length L", 0.3, 0.55),
                    dim("b", "Lead width b", 0.3, 0.5),
                    dim("D", "Body length D", 2.8, 3.04),
                    dim("E1", "Body width E1", 1.2, 1.4),
                    dim("H", "Height H", 0.89, 1.12),
                    dim("A1", "Standoff A1", 0.01, 0.1),
                ],
                "3",
                "0.95",
                None,
            ),
            Family::Qfn => (
                vec![
                    dim("D", "Body size D = E", 2.9, 3.1),
                    dim("L", "Terminal length L", 0.3, 0.5),
                    dim("b", "Terminal width b", 0.18, 0.3),
                    dim("H", "Height H", 0.8, 1.0),
                    dim("A1", "Standoff A1", 0.0, 0.05),
                ],
                "16",
                "0.5",
                Some((1.7, 1.7)),
            ),
            Family::Qfp => (
                vec![
                    dim("E", "Lead span E (tip to tip)", 8.8, 9.2),
                    dim("L", "Foot length L", 0.45, 0.75),
                    dim("b", "Lead width b", 0.17, 0.27),
                    dim("D", "Body size D = E1", 6.9, 7.1),
                    dim("H", "Height H", 1.0, 1.2),
                    dim("A1", "Standoff A1", 0.05, 0.15),
                ],
                "48",
                "0.5",
                None,
            ),
        };
        self.dims = dims;
        self.pins = pins.into();
        self.pitch = pitch.into();
        self.ep = ep.map(|(a, b)| (fmt(a), fmt(b))).unwrap_or_default();
    }

    fn range(&self, key: &str) -> Result<Range, String> {
        let d = self
            .dims
            .iter()
            .find(|d| d.key == key)
            .ok_or_else(|| format!("{key} missing"))?;
        let p = |s: &str, what: &str| -> Result<f64, String> {
            let v: f64 = s
                .trim()
                .trim_end_matches("mm")
                .trim()
                .replace(',', ".")
                .parse()
                .map_err(|_| format!("{} {what}: not a number ({s:?})", d.caption))?;
            if v.is_finite() && v >= 0.0 {
                Ok(v)
            } else {
                Err(format!("{} {what}: must be ≥ 0", d.caption))
            }
        };
        let (a, b) = (p(&d.min, "min")?, p(&d.max, "max")?);
        if a > b {
            return Err(format!("{}: min is larger than max", d.caption));
        }
        Ok(Range::new(a, b))
    }

    fn number(s: &str, what: &str) -> Result<f64, String> {
        s.trim()
            .trim_end_matches("mm")
            .trim()
            .replace(',', ".")
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && *v > 0.0)
            .ok_or_else(|| format!("{what}: not a positive number ({s:?})"))
    }

    /// The package from the fields (or the first field error).
    pub fn package(&self) -> Result<Package, String> {
        let pins = || -> Result<usize, String> {
            self.pins
                .trim()
                .parse::<usize>()
                .ok()
                .filter(|n| *n > 0 && *n <= 1000)
                .ok_or_else(|| format!("Pins: not a pin count ({:?})", self.pins))
        };
        Ok(match self.family {
            Family::Chip => Package::Chip {
                kind: self.kind,
                l: self.range("L")?,
                w: self.range("W")?,
                t: self.range("T")?,
                h: self.range("H")?,
            },
            Family::Melf => Package::Melf {
                kind: if self.kind == ChipKind::Resistor {
                    ChipKind::Resistor
                } else {
                    ChipKind::Diode
                },
                l: self.range("L")?,
                d: self.range("D")?,
                t: self.range("T")?,
            },
            Family::Soic | Family::Sot23 => {
                let n = pins()?;
                let sot = self.family == Family::Sot23;
                if !sot && n % 2 != 0 {
                    return Err("Pins: a dual-row package needs an even pin count".into());
                }
                if sot && n != 3 {
                    return Err("Pins: SOT-23 here is the 3-pin package".into());
                }
                Package::DualRow {
                    pins: n,
                    pitch: Self::number(&self.pitch, "Pitch")?,
                    span: self.range("E")?,
                    foot: self.range("L")?,
                    lead: self.range("b")?,
                    body_len: self.range("D")?,
                    body_wid: self.range("E1")?,
                    h: self.range("H")?,
                    standoff: self.range("A1")?.min,
                    positions: sot.then(|| vec![1, 3, 5]),
                    prefix: if sot { "SOT" } else { "SOIC" }.into(),
                }
            }
            Family::Qfn | Family::Qfp => {
                let n = pins()?;
                if n % 4 != 0 {
                    return Err("Pins: a quad package needs a multiple of 4".into());
                }
                let qfn = self.family == Family::Qfn;
                let ep = if qfn && !(self.ep.0.trim().is_empty() && self.ep.1.trim().is_empty()) {
                    Some((
                        Self::number(&self.ep.0, "Exposed pad X")?,
                        Self::number(&self.ep.1, "Exposed pad Y")?,
                    ))
                } else {
                    None
                };
                let body = self.range("D")?;
                Package::Quad {
                    pins: n,
                    pitch: Self::number(&self.pitch, "Pitch")?,
                    span: if qfn { body } else { self.range("E")? },
                    foot: self.range("L")?,
                    lead: self.range("b")?,
                    body,
                    h: self.range("H")?,
                    standoff: self.range("A1")?.min,
                    no_lead: qfn,
                    ep,
                }
            }
        })
    }

    /// The generated footprint (or why not).
    pub fn generate(&self) -> Result<GenFootprint, String> {
        let pkg = self.package()?;
        let name = self.name.trim();
        let g = tr_libgen::generate(
            &pkg,
            self.density,
            Profile::RefEda,
            (!name.is_empty()).then_some(name),
        );
        if g.land.g <= 0.0 && g.pads.len() > 1 {
            return Err(format!(
                "Pads would touch (G = {:.2} mm) – check the dimensions",
                g.land.g
            ));
        }
        Ok(g)
    }
}

impl Family {
    /// The family of a plain key (`chip`, `melf`, `soic`, `sot23`, `qfn`, `qfp`; case and `-` / `_` / space ignored;
    /// `sop` = SOIC), as a tool names it.
    pub fn from_key(s: &str) -> Option<Family> {
        let k: String = s
            .chars()
            .filter(|c| !matches!(c, '-' | '_' | ' '))
            .collect::<String>()
            .to_ascii_lowercase();
        Some(match k.as_str() {
            "chip" => Family::Chip,
            "melf" => Family::Melf,
            "soic" | "sop" => Family::Soic,
            "sot23" => Family::Sot23,
            "qfn" => Family::Qfn,
            "qfp" => Family::Qfp,
            _ => return None,
        })
    }
}

/// The wizard's input without the window (Q-300, MCP `footprint_wizard`): the same choices and fields as plain values.
/// [`WizardSpec::wizard`] types them into a [`FpWizard`] exactly as a user would, so [`FpWizard::generate`] – the
/// window's own maths and field checks – makes the footprint. Anything not given keeps the window's value after
/// choosing the family (its example package, Resistor, Nominal, the IPC-7351B name).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WizardSpec {
    /// Package family key (see [`Family::from_key`]).
    pub family: String,
    /// Component of a Chip (resistor, capacitor, inductor, diode, led, fuse) or MELF (resistor, diode).
    pub kind: Option<String>,
    /// Density level: L, N or M (also least / nominal / most).
    pub density: Option<String>,
    /// (dimension key of the window – e.g. `L`, `E1`, `A1` –, min, max) in mm; a missing min or max keeps the
    /// window's value.
    pub dims: Vec<(String, Option<f64>, Option<f64>)>,
    pub pins: Option<u64>,
    /// Pin pitch e (mm).
    pub pitch: Option<f64>,
    /// QFN exposed pad X × Y (mm): `Some(None)` = no exposed pad, `None` = the window's example pad.
    pub ep: Option<Option<(f64, f64)>>,
    /// Footprint name; none / empty = the IPC-7351B name.
    pub name: Option<String>,
}

/// A number as field text: the shortest text that parses back to the same `f64` (the window parses the field with
/// `str::parse`, so the footprint gets exactly this value – not the 3-decimal example format).
fn field(v: f64) -> String {
    format!("{v}")
}

impl WizardSpec {
    /// The wizard window for library document `doc` with this input typed into it, or the first input it cannot take
    /// (sentences of the window where the window has one).
    pub fn wizard(&self, doc: &str) -> Result<FpWizard, String> {
        let family = Family::from_key(&self.family).ok_or_else(|| {
            format!(
                "Package {:?}: one of chip, melf, soic, sot23, qfn, qfp",
                self.family
            )
        })?;
        let mut w = FpWizard::new(doc);
        w.set_family(family);
        if let Some(k) = &self.kind {
            let kinds: &[ChipKind] = match family {
                Family::Chip => &ChipKind::ALL,
                Family::Melf => &[ChipKind::Resistor, ChipKind::Diode],
                _ => &[],
            };
            let names = || {
                kinds
                    .iter()
                    .map(|k| k.label().to_ascii_lowercase())
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            if kinds.is_empty() {
                return Err(format!(
                    "Component: only Chip and MELF have a component kind, not {}",
                    family.label()
                ));
            }
            w.kind = *kinds
                .iter()
                .find(|c| c.label().eq_ignore_ascii_case(k.trim()))
                .ok_or_else(|| format!("Component {k:?}: one of {}", names()))?;
        }
        if let Some(d) = &self.density {
            w.density = match d.trim().to_ascii_lowercase().as_str() {
                "most" => Some(Density::Most),
                "nominal" => Some(Density::Nominal),
                "least" => Some(Density::Least),
                s if s.len() == 1 => Density::from_letter(s),
                _ => None,
            }
            .ok_or_else(|| format!("Density {d:?}: L, N or M"))?;
        }
        for (key, min, max) in &self.dims {
            let keys = w.dims.iter().map(|d| d.key).collect::<Vec<_>>().join(", ");
            let Some(d) = w.dims.iter_mut().find(|d| d.key == key.trim()) else {
                return Err(format!("Dimension {key:?}: {} has {keys}", family.label()));
            };
            if let Some(v) = min {
                d.min = field(*v);
            }
            if let Some(v) = max {
                d.max = field(*v);
            }
        }
        let counted = !w.pins.is_empty();
        if let Some(n) = self.pins {
            if !counted {
                return Err(format!("Pins: {} has no pin count", family.label()));
            }
            w.pins = n.to_string();
        }
        if let Some(e) = self.pitch {
            if !counted {
                return Err(format!("Pitch: {} has no pin pitch", family.label()));
            }
            w.pitch = field(e);
        }
        if let Some(ep) = self.ep {
            if family != Family::Qfn {
                return Err(format!(
                    "Exposed pad: only QFN has one, not {}",
                    family.label()
                ));
            }
            w.ep = ep.map(|(x, y)| (field(x), field(y))).unwrap_or_default();
        }
        if let Some(n) = &self.name {
            w.name = n.trim().to_string();
        }
        Ok(w)
    }

    /// The footprint the window would make from this input (or why not).
    pub fn generate(&self) -> Result<GenFootprint, String> {
        self.wizard("")?.generate()
    }
}

/// What the window asks for this frame.
pub enum WizardAnswer {
    Keep,
    Cancel,
    Finish(Box<GenFootprint>),
    /// Batch import of the reference wizard's CSV format (path as typed, quotes trimmed).
    Import(String),
}

/// Draw the wizard window's content.
pub fn wizard_ui(ui: &mut egui::Ui, w: &mut FpWizard, error: Option<&str>) -> WizardAnswer {
    let mut answer = WizardAnswer::Keep;
    ui.label(format!(
        "IPC-7351B land pattern into {} – dimensions in mm (min / max)",
        w.doc
    ));
    ui.horizontal_wrapped(|ui| {
        ui.label("Package:");
        for f in Family::ALL {
            if ui.selectable_label(w.family == f, f.label()).clicked() && w.family != f {
                w.set_family(f);
            }
        }
    });
    if matches!(w.family, Family::Chip | Family::Melf) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Component:");
            let kinds: &[ChipKind] = if w.family == Family::Chip {
                &ChipKind::ALL
            } else {
                &[ChipKind::Resistor, ChipKind::Diode]
            };
            for k in kinds {
                ui.selectable_value(&mut w.kind, *k, k.label());
            }
        });
    }
    egui::Grid::new("fpwizard_dims")
        .num_columns(3)
        .show(ui, |ui| {
            ui.label("");
            ui.strong("min");
            ui.strong("max");
            ui.end_row();
            for d in w.dims.iter_mut() {
                ui.label(d.caption);
                ui.add(egui::TextEdit::singleline(&mut d.min).desired_width(70.0));
                ui.add(egui::TextEdit::singleline(&mut d.max).desired_width(70.0));
                ui.end_row();
            }
            if !w.pins.is_empty() || !w.pitch.is_empty() {
                ui.label("Pins / Pitch e");
                ui.add(egui::TextEdit::singleline(&mut w.pins).desired_width(70.0));
                ui.add(egui::TextEdit::singleline(&mut w.pitch).desired_width(70.0));
                ui.end_row();
            }
            if w.family == Family::Qfn {
                ui.label("Exposed pad X / Y (empty = none)");
                ui.add(egui::TextEdit::singleline(&mut w.ep.0).desired_width(70.0));
                ui.add(egui::TextEdit::singleline(&mut w.ep.1).desired_width(70.0));
                ui.end_row();
            }
        });
    ui.horizontal(|ui| {
        ui.label("Density:");
        for d in Density::ALL {
            ui.selectable_value(&mut w.density, d, d.label());
        }
    });
    let g = w.generate();
    ui.horizontal(|ui| {
        ui.label("Name:");
        let hint = g.as_ref().map(|g| g.name.clone()).unwrap_or_default();
        ui.add(
            egui::TextEdit::singleline(&mut w.name)
                .hint_text(hint)
                .desired_width(220.0),
        );
    });
    ui.separator();
    match &g {
        Ok(g) => {
            let p1 = &g.pads[0];
            ui.strong(format!("Footprint {}", g.name));
            ui.label(format!(
                "Z {:.2} · G {:.2} · X {:.2} mm – {} pads {:.2} × {:.2} mm, {}",
                g.land.z,
                g.land.g,
                g.land.x,
                g.pads.len(),
                p1.extent().0,
                p1.extent().1,
                match p1.form {
                    PadForm::Round => "round ends".to_string(),
                    PadForm::Rect => "rectangular".to_string(),
                    PadForm::RoundedRect(p) => format!("rounded {p} %"),
                }
            ));
            ui.label(format!(
                "Courtyard, assembly outline, silkscreen, {} 3D bod{}; height {:.2} mm",
                g.bodies.len(),
                if g.bodies.len() == 1 { "y" } else { "ies" },
                g.height
            ));
            if !g.fills.is_empty() {
                // the reference wizard's paste array: separate openings, the pad's own opening closed
                ui.label(format!(
                    "Exposed pad paste: {} openings (40 % of the pad area)",
                    g.fills.len()
                ));
            } else if let Some(e) = g.pads.iter().find_map(|p| p.paste) {
                ui.label(format!(
                    "Exposed pad paste {e:.3} mm (40 % of the pad area)"
                ));
            }
            preview(ui, g);
        }
        Err(e) => {
            ui.colored_label(crate::theme::palette(ui.ctx()).err, e.as_str());
        }
    }
    if let Some(e) = error {
        ui.colored_label(crate::theme::palette(ui.ctx()).err, e);
    }
    ui.horizontal(|ui| {
        if ui
            .add_enabled(g.is_ok(), egui::Button::new("Finish"))
            .clicked()
        {
            if let Ok(g) = g {
                answer = WizardAnswer::Finish(Box::new(g));
            }
        }
        if ui.button("Cancel").clicked() {
            answer = WizardAnswer::Cancel;
        }
    });
    ui.separator();
    ui.horizontal(|ui| {
        ui.label("Batch CSV:");
        ui.add(
            egui::TextEdit::singleline(&mut w.batch)
                .hint_text("path of a wizard batch file (.csv)")
                .desired_width(260.0),
        );
        let path = w.batch.trim().trim_matches('"').trim().to_string();
        if ui
            .add_enabled(!path.is_empty(), egui::Button::new("Import CSV"))
            .clicked()
        {
            answer = WizardAnswer::Import(path);
        }
    });
    answer
}

/// Pads (copper colour), silkscreen, assembly and courtyard lines of the generated footprint, fitted into 300 × 220.
fn preview(ui: &mut egui::Ui, g: &GenFootprint) {
    let (resp, painter) = ui.allocate_painter(egui::vec2(300.0, 220.0), egui::Sense::hover());
    let r = resp.rect;
    painter.rect_filled(r, 4.0, tr_render::palette::PCB_BG);
    let mut ext: f64 = 0.5;
    for l in &g.lines {
        ext = ext
            .max(l.a.0.abs())
            .max(l.a.1.abs())
            .max(l.b.0.abs())
            .max(l.b.1.abs());
    }
    let s = (r.width().min(r.height()) as f64 - 20.0) / (2.0 * ext);
    let at = |x: f64, y: f64| r.center() + egui::vec2((x * s) as f32, (-y * s) as f32);
    for p in &g.pads {
        let (ex, ey) = p.extent();
        let rect = egui::Rect::from_two_pos(
            at(p.x - ex / 2.0, p.y - ey / 2.0),
            at(p.x + ex / 2.0, p.y + ey / 2.0),
        );
        let rad = match p.form {
            PadForm::Round => rect.width().min(rect.height()) / 2.0,
            PadForm::Rect => 0.0,
            PadForm::RoundedRect(pct) => rect.width().min(rect.height()) / 2.0 * pct as f32 / 100.0,
        };
        painter.rect_filled(rect, rad, tr_render::palette::PCB_TOP);
    }
    for l in &g.lines {
        let c = match l.layer {
            LineLayer::Silk => tr_render::palette::PCB_TOP_OVERLAY,
            LineLayer::Assembly => tr_render::palette::PCB_PASTE,
            LineLayer::Courtyard => tr_render::palette::PCB_MECH,
        };
        painter.line_segment(
            [at(l.a.0, l.a.1), at(l.b.0, l.b.1)],
            egui::Stroke::new(((l.width * s) as f32).max(1.0), c),
        );
    }
}
