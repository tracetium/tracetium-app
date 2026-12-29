//! Properties panel of the objects on a board: regions, dimensions and everything `board_properties` shows.
//! A module of its own (G22 / G23 split of lib.rs).
use super::*;

/// The Layer row of the board Properties form: (ui, salt, current layer or None = mixed) → the picked layer.
type LayerRowFn<'a> =
    dyn Fn(&mut egui::Ui, u64, Option<tr_model::Layer>) -> Option<tr_model::Layer> + 'a;

/// The Net row of a multi-selection: (ui, salt, current net or None = mixed) → the picked net (None = No Net).
type NetRowManyFn<'a> = dyn Fn(&mut egui::Ui, u64, Option<Option<tr_model::NetId>>) -> Option<Option<tr_model::NetId>>
    + 'a;

/// Properties of several free regions (Q-126, UX baseline multi-selection): Kind (the four kinds; a mixed selection
/// shows "*"), Cavity Height when every region is a cavity, Layer unless one is a board cutout (a polygon cutout
/// takes copper layers only – a non-copper pick is not taken, the hint row says why), Net when every region is solid
/// copper, Locked (mixed "Locked *"). Every edit is ONE undo step for all of them; the same rules as one region.
fn regions_properties(
    ui: &mut egui::Ui,
    regions: &[&tr_model::Region],
    rids: &[tr_model::RegionId],
    key: u64,
    layer_row: &LayerRowFn<'_>,
    net_row_many: &NetRowManyFn<'_>,
    cur_copper: Option<tr_model::Layer>,
) -> Option<BoardPropChange> {
    use tr_model::RegionKind as K;
    let mut change = None;
    let kind_name = |k: K| match k {
        K::Copper => "Copper",
        K::PolygonCutout => "Polygon Cutout",
        K::BoardCutout => "Board Cutout",
        K::Cavity => "Cavity",
        K::Named => "Named Region",
    };
    let first = regions.first()?;
    let same_kind = regions
        .iter()
        .all(|r| r.kind == first.kind)
        .then_some(first.kind);
    ui.label("Kind");
    let mut pick: Option<K> = None;
    egui::ComboBox::from_id_salt(("bpm_region_kind", key))
        .selected_text(same_kind.map_or("*", kind_name))
        .show_ui(ui, |ui| {
            for o in [K::Copper, K::PolygonCutout, K::BoardCutout, K::Cavity] {
                if ui
                    .selectable_label(same_kind == Some(o), kind_name(o))
                    .clicked()
                    && same_kind != Some(o)
                {
                    pick = Some(o);
                }
            }
        });
    ui.end_row();
    if let Some(k) = pick {
        let r2 = rids.to_vec();
        change = Some(BoardPropChange::edit("Change Region Kind", move |b| {
            for r in &r2 {
                if let Some(x) = b.region_mut(*r) {
                    pour_edit::set_region_kind(x, k, cur_copper);
                }
            }
        }));
    }
    if same_kind == Some(K::Cavity) {
        let hs: Vec<tr_model::Coord> = regions.iter().map(|r| r.cavity_height).collect();
        let cur = hs.first().copied().filter(|h| hs.iter().all(|x| x == h));
        let shown = cur.map_or("*".to_string(), |h| {
            let t = format!("{:.4}", tr_model::units::to_mm(h));
            format!("{}mm", t.trim_end_matches('0').trim_end_matches('.'))
        });
        ui.label("Cavity Height");
        if let Some(v) = prop_value(ui, ("bpm_cavity_h", key), &shown, "Cavity Height", |t| {
            propfield::unless_star(t, propfield::cavity_height_reason)
        })
        .flatten()
        {
            if Some(v) != cur {
                let r2 = rids.to_vec();
                change = Some(BoardPropChange::edit("Change Cavity Height", move |b| {
                    for r in &r2 {
                        if let Some(x) = b.region_mut(*r) {
                            x.cavity_height = v;
                        }
                    }
                }));
            }
        }
        ui.end_row();
    }
    let any_board_cut = regions.iter().any(|r| r.kind == K::BoardCutout);
    if any_board_cut {
        ui.label("Layer");
        let all = regions.iter().all(|r| r.kind == K::BoardCutout);
        ui.label(if all { "Multi-Layer" } else { "*" });
        ui.end_row();
    } else {
        let ls: Vec<tr_model::Layer> = regions.iter().map(|r| r.layer).collect();
        let cur = ls.first().copied().filter(|l| ls.iter().all(|x| x == l));
        let cut = regions.iter().any(|r| r.kind == K::PolygonCutout);
        let pick = layer_row(ui, key, cur);
        if cut {
            ui.label("");
            ui.weak("a polygon pour cutout stays on a copper layer");
            ui.end_row();
        }
        if let Some(l) = pick {
            if !(cut && !matches!(l, tr_model::Layer::Copper(_))) {
                let r2 = rids.to_vec();
                change = Some(BoardPropChange::edit("Change Region Layer", move |b| {
                    for r in &r2 {
                        if let Some(x) = b.region_mut(*r) {
                            x.layer = l;
                        }
                    }
                }));
            }
        }
    }
    if same_kind == Some(K::Copper) {
        let ns: Vec<Option<tr_model::NetId>> = regions.iter().map(|r| r.net).collect();
        let cur = ns.first().copied().filter(|n| ns.iter().all(|x| x == n));
        if let Some(n) = net_row_many(ui, key, cur) {
            let r2 = rids.to_vec();
            change = Some(BoardPropChange::edit("Change Region Net", move |b| {
                for r in &r2 {
                    if let Some(x) = b.region_mut(*r) {
                        x.net = n;
                    }
                }
            }));
        }
    }
    let lks: Vec<bool> = regions.iter().map(|r| r.flags.locked).collect();
    let all_on = lks.iter().all(|v| *v);
    let mixed = !all_on && lks.iter().any(|v| *v);
    ui.label("");
    let mut on = all_on;
    if ui
        .checkbox(&mut on, if mixed { "Locked *" } else { "Locked" })
        .changed()
    {
        let r2 = rids.to_vec();
        change = Some(BoardPropChange::edit(
            if on { "Lock Regions" } else { "Unlock Regions" },
            move |b| {
                for r in &r2 {
                    if let Some(x) = b.region_mut(*r) {
                        x.flags.locked = on;
                    }
                }
            },
        ));
    }
    ui.end_row();
    change
}

/// A change of the selected dimensions' records: undo label + the key / value changes for one record (QUEUE Q-024).
type DimRecordChange = (String, DimRecordFn);

/// Key / value changes for one dimension record (given the record as it is now).
type DimRecordFn = Box<dyn Fn(&[(String, String)]) -> Vec<(String, String)>>;

/// A dimension edit ready to apply: index, new graphics, new record.
type DimEdit = (usize, tr_model::Dimension, Vec<(String, String)>);

/// Properties of the selected dimensions (UX baseline gap 8e, QUEUE Q-024, P-pcb-0416): Layer, value (unit, precision,
/// prefix, suffix), text (font, height, gap, position), lines (dimension / arrow / extension lines) – every field
/// editable, also for several dimensions at once (mixed values shown as "*"); one undo step per edit, the PcbDoc writer
/// saves the edited records. One dimension also lists its references (object + point). Dimensions without a record
/// the generator handles stay read-only.
fn dimension_properties(
    ui: &mut egui::Ui,
    board: &tr_model::Board,
    dims: &[usize],
) -> Option<BoardPropChange> {
    use tr_io_refeda::pcbdoc as pd;
    let mm = |c: tr_model::Coord| {
        let s = format!("{:.4}", tr_model::units::to_mm(c));
        let s = s.trim_end_matches('0').trim_end_matches('.');
        format!("{}mm", if s == "-0" { "0" } else { s })
    };
    let ks: Vec<usize> = dims
        .iter()
        .copied()
        .filter(|k| *k < board.dimensions().len())
        .collect();
    let first = board.dimensions().get(*ks.first()?)?;
    let recs: Option<Vec<Vec<(String, String)>>> = ks
        .iter()
        // the other kinds are shown, moved, copied and deleted; their settings cannot be changed yet
        .filter(|k| board.dimensions()[**k].kind == 1)
        .map(|k| pd::dimension_record_now(board, *k))
        .collect();
    let recs = recs.filter(|r| r.len() == ks.len());
    if ks.len() == 1 {
        let kind = first.kind_name().unwrap_or("Unknown");
        ui.strong(format!("{kind} Dimension"));
    } else {
        ui.strong(format!("{} Dimensions", ks.len()));
    }
    let Some(recs) = recs else {
        ui.label("Delete removes them (one undo step).");
        ui.label(
            egui::RichText::new("Only the settings of linear dimensions can be changed yet")
                .small()
                .weak(),
        );
        return None;
    };
    let get = |r: &[(String, String)], k: &str| -> String {
        r.iter()
            .find(|(kk, _)| kk == k)
            .map(|(_, v)| v.trim().to_string())
            .unwrap_or_default()
    };
    // the value all selected records share, None = mixed
    let common = |k: &str| -> Option<String> {
        let v = get(&recs[0], k);
        recs.iter().all(|r| get(r, k) == v).then_some(v)
    };
    let len_of = |v: &str| parse_length(v, tr_model::units::UNITS_PER_MIL);
    let mut change: Option<DimRecordChange> = None;
    let set = |k: &'static str, v: String| -> DimRecordFn {
        Box::new(move |_| vec![(k.to_string(), v.clone())])
    };
    let salt = ks[0] as u64 * 1000 + ks.len() as u64;
    let mut rotation: Option<f64> = None;
    inspector_section(ui, "PROPERTIES");
    egui::Grid::new(("bp_dim", salt))
        .num_columns(2)
        .show(ui, |ui| {
            // Layer: every layer a dimension record can name
            ui.label("Layer");
            let layers: Vec<tr_model::Layer> = placement_layers(board, false)
                .into_iter()
                .filter(|l| pd::dimension_layer_name(board, *l).is_some())
                .collect();
            let cur: Option<tr_model::Layer> = {
                let l0 = board.dimensions()[ks[0]].layer;
                ks.iter()
                    .all(|k| board.dimensions()[*k].layer == l0)
                    .then_some(l0)
            };
            egui::ComboBox::from_id_salt(("bp_dim_layer", salt))
                .selected_text(cur.map_or("*".to_string(), |l| board.stackup().layer_name(l)))
                .height(320.0)
                .show_ui(ui, |ui| {
                    for l in &layers {
                        if ui
                            .selectable_label(cur == Some(*l), board.stackup().layer_name(*l))
                            .clicked()
                            && cur != Some(*l)
                        {
                            if let Some(n) = pd::dimension_layer_name(board, *l) {
                                change = Some((
                                    "Change Dimension Layer".into(),
                                    Box::new(move |_| {
                                        vec![
                                            ("LAYER".to_string(), n.clone()),
                                            ("DIMENSIONLAYER".to_string(), n.clone()),
                                        ]
                                    }),
                                ));
                            }
                        }
                    }
                });
            ui.end_row();
            ui.label("Value");
            let v0 = first
                .text
                .as_ref()
                .map(|t| t.text.clone())
                .unwrap_or_default();
            let same = ks.iter().all(|k| {
                board.dimensions()[*k]
                    .text
                    .as_ref()
                    .map(|t| t.text.as_str())
                    == Some(v0.as_str())
            });
            ui.label(egui::RichText::new(if same { v0 } else { "*".into() }).monospace());
            ui.end_row();
            // Q-076 (P-pcb-0416): Rotation (degrees, 0.001°) – editable for free dimensions (an associative one is
            // turned by its references); the dimension is measured along the new direction
            ui.label("Rotation");
            let shown = common("ANGLE")
                .and_then(|v| v.trim().parse::<f64>().ok())
                .map_or("*".to_string(), |a| {
                    format!("{:.3}", tr_model::units::norm_deg(a))
                });
            if ks.iter().all(|k| !board.dimension_is_associative(*k)) {
                if let Some(v) = prop_value(ui, ("bp_dim_rot", salt), &shown, "Rotation", |t| {
                    propfield::unless_star(t, propfield::angle_reason)
                })
                .flatten()
                {
                    rotation = Some(tr_model::units::norm_deg((v * 1000.0).round() / 1000.0));
                }
            } else {
                ui.label(shown);
            }
            ui.end_row();
        });
    inspector_section(ui, "VALUE");
    egui::Grid::new(("bp_dim_value", salt))
        .num_columns(2)
        .show(ui, |ui| {
            ui.label("Unit");
            let cu = common("TEXTDIMENSIONUNIT");
            egui::ComboBox::from_id_salt(("bp_dim_unit", salt))
                .selected_text(cu.clone().unwrap_or_else(|| "*".into()))
                .show_ui(ui, |ui| {
                    for (u, _) in pd::DIMENSION_UNITS {
                        if ui.selectable_label(cu.as_deref() == Some(u), u).clicked()
                            && cu.as_deref() != Some(u)
                        {
                            change = Some((
                                "Change Dimension Unit".into(),
                                Box::new(move |r| pd::dimension_unit_changes(r, u)),
                            ));
                        }
                    }
                });
            ui.end_row();
            ui.label("Precision");
            let cp = common("TEXTPRECISION");
            egui::ComboBox::from_id_salt(("bp_dim_prec", salt))
                .selected_text(cp.clone().unwrap_or_else(|| "*".into()))
                .show_ui(ui, |ui| {
                    for n in 0..=5u8 {
                        let s = n.to_string();
                        if ui.selectable_label(cp.as_deref() == Some(&s), &s).clicked()
                            && cp.as_deref() != Some(&s)
                        {
                            change = Some((
                                "Change Dimension Precision".into(),
                                set("TEXTPRECISION", s),
                            ));
                        }
                    }
                });
            ui.end_row();
            for (key, label) in [("TEXTPREFIX", "Prefix"), ("TEXTSUFFIX", "Suffix")] {
                ui.label(label);
                // the text the dimension shows: the plain key can differ from it
                let first = pd::dimension_affix(&recs[0], key);
                let same = recs.iter().all(|r| pd::dimension_affix(r, key) == first);
                let cur = same.then_some(first);
                let shown = cur.clone().unwrap_or_else(|| "*".into());
                if let Some(t) = prop_text(ui, ("bp_dim_affix", key, salt), &shown) {
                    if Some(&t) != cur.as_ref() {
                        if let Some(ch) = pd::dimension_affix_changes(key, &t) {
                            change = Some((
                                format!("Change Dimension {label}"),
                                Box::new(move |_| ch.clone()),
                            ));
                        }
                    }
                }
                ui.end_row();
            }
        });
    // a length row of the record key `key`; mixed values "*"; `zero_ok` allows 0
    let len_row = |ui: &mut egui::Ui,
                   key: &'static str,
                   label: &str,
                   zero_ok: bool,
                   change: &mut Option<DimRecordChange>| {
        ui.label(label);
        let cur = common(key).and_then(|v| len_of(&v));
        let shown = cur.map_or("*".to_string(), mm);
        if let Some(v) = prop_value(ui, ("bp_dim_len", key, salt), &shown, label, |t| {
            propfield::unless_star(t, |t| {
                propfield::board_length_reason(t).and_then(propfield::len_check(
                    |v| v > 0 || (zero_ok && v == 0),
                    if zero_ok {
                        "must not be below 0"
                    } else {
                        "must be above 0"
                    },
                ))
            })
        })
        .flatten()
        .filter(|v| Some(*v) != cur)
        {
            *change = Some((
                format!("Change Dimension {label}"),
                set(key, pd::dimension_length_text(v)),
            ));
        }
        ui.end_row();
    };
    inspector_section(ui, "TEXT");
    egui::Grid::new(("bp_dim_text", salt))
        .num_columns(2)
        .show(ui, |ui| {
            ui.label("Font");
            let tt = common("USETTFONTS").map(|v| v.eq_ignore_ascii_case("TRUE"));
            egui::ComboBox::from_id_salt(("bp_dim_font", salt))
                .selected_text(match tt {
                    Some(true) => "TrueType",
                    Some(false) => "Stroke",
                    None => "*",
                })
                .show_ui(ui, |ui| {
                    for (on, name) in [(true, "TrueType"), (false, "Stroke")] {
                        if ui.selectable_label(tt == Some(on), name).clicked() && tt != Some(on) {
                            change = Some((
                                "Change Dimension Font".into(),
                                set("USETTFONTS", if on { "TRUE" } else { "FALSE" }.into()),
                            ));
                        }
                    }
                });
            ui.end_row();
            if tt == Some(true) {
                ui.label("Font Name");
                let cur = common("FONTNAME");
                let shown = cur.clone().unwrap_or_else(|| "*".into());
                if let Some(Some(t)) =
                    prop_value(ui, ("bp_dim_fontname", salt), &shown, "Font Name", |t| {
                        propfield::text_of_many(t.trim(), cur.is_none(), TextLimits::FONT_NAME)
                    })
                {
                    if Some(&t) != cur.as_ref() {
                        change = Some(("Change Dimension Font".into(), set("FONTNAME", t)));
                    }
                }
                ui.end_row();
                for (key, label) in [("BOLD", "Bold"), ("ITALIC", "Italic")] {
                    ui.label(label);
                    let cur = common(key).map(|v| v.eq_ignore_ascii_case("TRUE"));
                    let mut on = cur.unwrap_or(false);
                    if ui
                        .add(egui::Checkbox::without_text(&mut on).indeterminate(cur.is_none()))
                        .changed()
                    {
                        change = Some((
                            format!("Change Dimension {label}"),
                            set(key, if on { "TRUE" } else { "FALSE" }.into()),
                        ));
                    }
                    ui.end_row();
                }
            }
            len_row(ui, "TEXTHEIGHT", "Text Height", false, &mut change);
            if tt == Some(false) {
                len_row(ui, "TEXTLINEWIDTH", "Text Line Width", false, &mut change);
            }
            len_row(ui, "TEXTGAP", "Text Gap", true, &mut change);
            ui.label("Text Position");
            let cur = common("TEXTPOSITION");
            egui::ComboBox::from_id_salt(("bp_dim_tpos", salt))
                .selected_text(cur.clone().unwrap_or_else(|| "*".into()))
                .show_ui(ui, |ui| {
                    for m in ["Auto", "Manual"] {
                        if ui.selectable_label(cur.as_deref() == Some(m), m).clicked()
                            && cur.as_deref() != Some(m)
                        {
                            change = Some((
                                "Change Dimension Text Position".into(),
                                set("TEXTPOSITION", m.into()),
                            ));
                        }
                    }
                });
            ui.end_row();
        });
    inspector_section(ui, "LINES");
    egui::Grid::new(("bp_dim_lines", salt))
        .num_columns(2)
        .show(ui, |ui| {
            len_row(ui, "LINEWIDTH", "Line Width", false, &mut change);
            len_row(ui, "ARROWSIZE", "Arrow Size", false, &mut change);
            len_row(ui, "ARROWLINEWIDTH", "Arrow Line Width", false, &mut change);
            len_row(ui, "ARROWLENGTH", "Arrow Length", true, &mut change);
            len_row(ui, "EXTENSIONOFFSET", "Extension Offset", true, &mut change);
            len_row(
                ui,
                "EXTENSIONLINEWIDTH",
                "Extension Line Width",
                false,
                &mut change,
            );
            len_row(
                ui,
                "EXTENSIONPICKGAP",
                "Extension Pick Gap",
                true,
                &mut change,
            );
        });
    if let [rec] = recs.as_slice() {
        // references: what the dimension measures (an object string other than NoObject = associative)
        inspector_section(ui, "REFERENCES");
        let org = board.origin();
        egui::Grid::new(("bp_dim_refs", salt))
            .num_columns(2)
            .show(ui, |ui| {
                for r in 0..2 {
                    let obj = get(rec, &format!("REFERENCE{r}OBJECTSTRING"));
                    let x = len_of(&get(rec, &format!("REFERENCE{r}POINTX")));
                    let y = len_of(&get(rec, &format!("REFERENCE{r}POINTY")));
                    ui.label(format!("Reference {}", r + 1));
                    let at = match (x, y) {
                        (Some(x), Some(y)) => format!("{}, {}", mm(x - org.x), mm(y - org.y)),
                        _ => "—".into(),
                    };
                    let what = if obj.is_empty() || obj == "NoObject" {
                        "Free point".to_string()
                    } else {
                        obj
                    };
                    ui.label(format!("{what} @ {at}"));
                    ui.end_row();
                }
            });
        if board.dimension_is_associative(ks[0]) {
            ui.label(
                egui::RichText::new("Associative: measures the referenced objects")
                    .small()
                    .weak(),
            );
        }
    }
    if let Some(a) = rotation {
        let edits: Vec<DimEdit> = ks
            .iter()
            .filter_map(|k| pd::rotate_linear_dimension(board, *k, a).map(|(d, rec)| (*k, d, rec)))
            .collect();
        if !edits.is_empty() {
            return Some(BoardPropChange::edit(
                "Change Dimension Rotation",
                move |b| {
                    for (k, d, rec) in edits {
                        b.replace_dimension(k, d, rec);
                    }
                },
            ));
        }
    }
    let (label, f) = change?;
    let edits: Vec<DimEdit> = ks
        .iter()
        .zip(recs.iter())
        .filter_map(|(k, r)| pd::edit_dimension(board, *k, &f(r)).map(|(d, rec)| (*k, d, rec)))
        .collect();
    if edits.is_empty() {
        return None;
    }
    Some(BoardPropChange::edit(&label, move |b| {
        for (k, d, rec) in edits {
            b.replace_dimension(k, d, rec);
        }
    }))
}

/// Said in Properties in place of the fields of a designator / comment string on a KiCad board.
const OWN_STRING_KICAD: &str =
    "It moves and turns with its component. Placing it alone cannot be saved to a KiCad file yet.";

pub(crate) fn board_properties(
    ui: &mut egui::Ui,
    board: &tr_model::Board,
    sel: &[tr_model::ObjectId],
    dims: &[usize],
    cur_copper: Option<tr_model::Layer>,
    harness: (&harness_use::LibsInUse, &[String]),
) -> Option<BoardPropChange> {
    // owner click-test #4 item 2 on the board: editable fields (mm by default, any unit typed – "10mil", "0.5mm");
    // Enter / leaving a field applies ONE undo step; X / Y relative to the board origin like the status bar
    let mut change = None;
    let org = board.origin();
    let mm_text = |c: tr_model::Coord| {
        let s = format!("{:.4}", tr_model::units::to_mm(c));
        let s = s.trim_end_matches('0').trim_end_matches('.');
        format!("{}mm", if s == "-0" { "0" } else { s })
    };
    // typed lengths snap to the file resolution (0.0001 mil) – a value the PcbDoc cannot hold would fail the
    // writer's read-back self-check on save
    let len_in = |t: &str| propfield::board_length_reason(t);
    let copper: Vec<tr_model::Layer> = (0..board.copper_count())
        .map(tr_model::Layer::Copper)
        .collect();
    // X / Y rows: a typed value moves the objects so the reference point lands there
    let xy_rows = |ui: &mut egui::Ui,
                   key: u64,
                   p: tr_model::Point,
                   ids: Vec<tr_model::ObjectId>,
                   change: &mut Option<BoardPropChange>| {
        for (axis, label) in [(0, "X"), (1, "Y")] {
            ui.label(label);
            let cur = if axis == 0 { p.x - org.x } else { p.y - org.y };
            if let Some(v) = prop_value(ui, ("bpxy", key, axis), &mm_text(cur), label, len_in) {
                let d = if axis == 0 {
                    tr_model::Point::new(v - cur, 0)
                } else {
                    tr_model::Point::new(0, v - cur)
                };
                if d != tr_model::Point::ORIGIN {
                    *change = Some(BoardPropChange::Move(ids.clone(), d));
                }
            }
            ui.end_row();
        }
    };
    let net_name = |n: Option<tr_model::NetId>| board.net_name(n).unwrap_or("No Net").to_string();
    // net picker: "No Net" + every net of the board
    let net_row = |ui: &mut egui::Ui,
                   key: u64,
                   cur: Option<tr_model::NetId>|
     -> Option<Option<tr_model::NetId>> {
        let mut out = None;
        ui.label("Net");
        egui::ComboBox::from_id_salt(("bpnet", key))
            .selected_text(net_name(cur))
            .height(320.0)
            .show_ui(ui, |ui| {
                if ui.selectable_label(cur.is_none(), "No Net").clicked() && cur.is_some() {
                    out = Some(None);
                }
                for n in board.nets().iter() {
                    if ui.selectable_label(cur == Some(n.id), &n.name).clicked()
                        && cur != Some(n.id)
                    {
                        out = Some(Some(n.id));
                    }
                }
            });
        ui.end_row();
        out
    };
    let layer_row =
        |ui: &mut egui::Ui, key: u64, cur: Option<tr_model::Layer>| -> Option<tr_model::Layer> {
            let mut out = None;
            ui.label("Layer");
            let shown = cur.map_or("*".to_string(), |l| board.stackup().layer_name(l));
            egui::ComboBox::from_id_salt(("bplayer", key))
                .selected_text(shown)
                .show_ui(ui, |ui| {
                    for l in &copper {
                        if ui
                            .selectable_label(cur == Some(*l), board.stackup().layer_name(*l))
                            .clicked()
                            && cur != Some(*l)
                        {
                            out = Some(*l);
                        }
                    }
                });
            ui.end_row();
            out
        };
    // a length row; `cur` None = mixed values ("*")
    let len_row =
        |ui: &mut egui::Ui, key: (&str, u64), label: &str, cur: Option<tr_model::Coord>| {
            ui.label(label);
            let shown = cur.map_or("*".to_string(), mm_text);
            let r = prop_value(ui, ("bplen", key.0, key.1), &shown, label, |t| {
                propfield::unless_star(t, |t| len_in(t).and_then(propfield::above_zero))
            })
            .flatten()
            .filter(|v| Some(*v) != cur);
            ui.end_row();
            r
        };
    let common = |v: Vec<tr_model::Coord>| -> Option<tr_model::Coord> {
        v.first().copied().filter(|x| v.iter().all(|y| y == x))
    };
    match sel {
        [] if !dims.is_empty() => change = dimension_properties(ui, board, dims),
        [] => {
            ui.label("Nothing selected");
        }
        [id] => match board.kind_of(*id) {
            Some(tr_model::ObjKind::Component) => {
                if let Some(c) = board.component(tr_model::ComponentId(id.0)) {
                    ui.strong("Component");
                    inspector_section(ui, "GENERAL");
                    egui::Grid::new(("bp_comp", id.0))
                        .num_columns(2)
                        .show(ui, |ui| {
                            // editable when the component has its own designator / comment text (writer v4 saves
                            // the string); special strings (".Designator") stay read-only
                            for (role, label, cur, salt) in [
                                (
                                    tr_model::TextRole::Designator,
                                    "Designator",
                                    &c.designator,
                                    "bpdes",
                                ),
                                (tr_model::TextRole::Comment, "Comment", &c.comment, "bpcom"),
                            ] {
                                ui.label(label);
                                let own = board.texts().iter().any(|t| {
                                    t.component == Some(c.id)
                                        && t.role == role
                                        && !t.text.starts_with('.')
                                });
                                if own {
                                    if let Some(t) = prop_value(ui, (salt, id.0), cur, label, |t| {
                                        text_reason(t.trim(), TextLimits::BOARD_NAME)
                                    }) {
                                        if &t != cur {
                                            change = Some(BoardPropChange::Text(c.id, role, t));
                                        }
                                    }
                                } else {
                                    ui.label(cur);
                                }
                                ui.end_row();
                            }
                            ui.label("Footprint");
                            ui.label(&c.footprint);
                            ui.end_row();
                            ui.label("Layer");
                            let top = c.side == tr_model::Side::Top;
                            let mut pick = top;
                            egui::ComboBox::from_id_salt(("bpside", id.0))
                                .selected_text(if top { "Top Layer" } else { "Bottom Layer" })
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(&mut pick, true, "Top Layer");
                                    ui.selectable_value(&mut pick, false, "Bottom Layer");
                                });
                            if pick != top {
                                change = Some(BoardPropChange::Flip(*id));
                            }
                            ui.end_row();
                        });
                    inspector_section(ui, "PLACEMENT");
                    egui::Grid::new(("bp_comp_place", id.0))
                        .num_columns(2)
                        .show(ui, |ui| {
                            xy_rows(ui, id.0, c.position, vec![*id], &mut change);
                            ui.label("Rotation");
                            let cur = fmt_num(c.rotation);
                            if let Some(v) = propfield::rotation(ui, ("bprot", id.0), &cur) {
                                // any angle (R20261102T1725): other than 90° steps the rotated coordinates are snapped
                                // to the file resolution (tr_io_refeda::pcbwrite::snap_component_to_file_grid)
                                let d = tr_model::units::norm_deg(v - c.rotation);
                                if d.abs() > 1e-9 {
                                    change = Some(BoardPropChange::Rotate(*id, d));
                                }
                            }
                            ui.end_row();
                        });
                    let mut locked = c.locked;
                    if ui.checkbox(&mut locked, "Locked").changed() {
                        change = Some(BoardPropChange::Locked(c.id, locked));
                    }
                    for (role, label) in [
                        (tr_model::TextRole::Designator, "Show Designator"),
                        (tr_model::TextRole::Comment, "Show Comment"),
                    ] {
                        let t = board.texts().iter().find(|t| {
                            t.component == Some(c.id) && t.role == role && !t.text.starts_with('.')
                        });
                        if let Some(t) = t {
                            let mut on = !t.hidden;
                            if ui.checkbox(&mut on, label).changed() {
                                change = Some(BoardPropChange::TextShown(c.id, role, on));
                            }
                        }
                    }
                    // Q-216 ph3: the connector's family and mating housings from the harness libraries in use
                    if let Some(v) = harness_use::connector_view(harness.0, harness.1, board, c) {
                        harness_use::connector_ui(ui, &v, id.0);
                    }
                    inspector_section(ui, &format!("PARAMETERS ({})", c.parameters.len()));
                    if !c.parameters.is_empty() {
                        egui::Grid::new(("bp_comp_params", id.0))
                            .num_columns(2)
                            .show(ui, |ui| {
                                for (k, v) in &c.parameters {
                                    ui.label(k);
                                    ui.label(egui::RichText::new(v).monospace());
                                    ui.end_row();
                                }
                            });
                    }
                }
            }
            Some(tr_model::ObjKind::Pad) => {
                if let Some(p) = board.pad(tr_model::PadId(id.0)) {
                    ui.strong("Pad");
                    egui::Grid::new(("bp_pad", id.0))
                        .num_columns(2)
                        .show(ui, |ui| {
                            ui.label("Designator");
                            if p.component.is_none() {
                                if let Some(t) = prop_value(
                                    ui,
                                    ("pad_designator", id.0),
                                    &p.name,
                                    "Designator",
                                    |t| text_reason(t, TextLimits::NOT_EMPTY),
                                ) {
                                    change = Some(BoardPropChange::PadName(p.id, t));
                                }
                            } else {
                                ui.label(&p.name);
                            }
                            ui.end_row();
                            if p.component.is_none() {
                                xy_rows(ui, id.0, p.position, vec![*id], &mut change);
                            } else {
                                ui.label("X / Y");
                                ui.label(format!(
                                    "{} / {}",
                                    mm_text(p.position.x - org.x),
                                    mm_text(p.position.y - org.y)
                                ));
                                ui.end_row();
                            }
                            if p.component.is_none() {
                                let pid = p.id;
                                if let Some(edit) = pad_edit::rows(ui, board, id.0, &[p]) {
                                    let f = move |b: &mut tr_model::BoardBuilder| {
                                        pad_edit::edit_pads(b, &[pid], edit)
                                    };
                                    change = Some(BoardPropChange::edit(edit.label(), f));
                                }
                            } else {
                                pad_edit::read_only_rows(ui, board, p);
                            }
                            // a free pad takes its net here (Q-099: the GND pad of a pour); a component's pad
                            // gets its net from the schematic (Design › Update PCB Document)
                            if p.component.is_none() {
                                let pid = p.id;
                                if let Some(n) = net_row(ui, id.0, p.net) {
                                    change =
                                        Some(BoardPropChange::edit("Change Pad Net", move |b| {
                                            if let Some(x) = b.pad_mut(pid) {
                                                x.net = n;
                                            }
                                        }));
                                }
                            } else {
                                ui.label("Net");
                                ui.label(net_name(p.net));
                                ui.end_row();
                            }
                        });
                    if p.component.is_none() {
                        let pid = p.id;
                        let mut lk = p.flags.locked;
                        if ui.checkbox(&mut lk, "Locked").changed() {
                            change = Some(BoardPropChange::edit(
                                if lk { "Lock Pad" } else { "Unlock Pad" },
                                move |b| {
                                    if let Some(x) = b.pad_mut(pid) {
                                        x.flags.locked = lk;
                                    }
                                },
                            ));
                        }
                    }
                }
            }
            Some(tr_model::ObjKind::Fill) => {
                if let Some(f) = board.fills().get(tr_model::FillId(id.0)) {
                    ui.strong("Fill");
                    let free = f.component.is_none() && !f.flags.polygon_fill;
                    let fid = f.id;
                    egui::Grid::new(("bp_fill", id.0))
                        .num_columns(2)
                        .show(ui, |ui| {
                            if !free {
                                for (label, c) in
                                    [("Corner 1 X / Y", f.corner1), ("Corner 2 X / Y", f.corner2)]
                                {
                                    ui.label(label);
                                    ui.label(format!(
                                        "{} / {}",
                                        mm_text(c.x - org.x),
                                        mm_text(c.y - org.y)
                                    ));
                                    ui.end_row();
                                }
                                ui.label("Net");
                                ui.label(net_name(f.net));
                                ui.end_row();
                                return;
                            }
                            // UX baseline gap 8b slice 2: every field editable, one undo step each (X / Y relative to
                            // the board origin, any unit typed, snapped to the file resolution)
                            for (k, label, second) in [
                                (0u8, "Corner 1 X", false),
                                (1, "Corner 1 Y", false),
                                (2, "Corner 2 X", true),
                                (3, "Corner 2 Y", true),
                            ] {
                                ui.label(label);
                                let c = if second { f.corner2 } else { f.corner1 };
                                let (cur, o) = if k % 2 == 0 {
                                    (c.x, org.x)
                                } else {
                                    (c.y, org.y)
                                };
                                if let Some(v) = prop_value(
                                    ui,
                                    ("bpfill", id.0, k),
                                    &mm_text(cur - o),
                                    label,
                                    len_in,
                                ) {
                                    let v = v + o;
                                    if v != cur {
                                        change = Some(BoardPropChange::edit(
                                            "Change Fill Corner",
                                            move |b| {
                                                if let Some(x) = b.fill_mut(fid) {
                                                    let p = if second {
                                                        &mut x.corner2
                                                    } else {
                                                        &mut x.corner1
                                                    };
                                                    if k % 2 == 0 {
                                                        p.x = v;
                                                    } else {
                                                        p.y = v;
                                                    }
                                                }
                                            },
                                        ));
                                    }
                                }
                                ui.end_row();
                            }
                            ui.label("Rotation");
                            if let Some(a) =
                                propfield::rotation(ui, ("bpfillrot", id.0), &fmt_num(f.rotation))
                            {
                                let a = a.rem_euclid(360.0);
                                if a != f.rotation {
                                    change = Some(BoardPropChange::edit(
                                        "Change Fill Rotation",
                                        move |b| {
                                            if let Some(x) = b.fill_mut(fid) {
                                                x.rotation = a;
                                            }
                                        },
                                    ));
                                }
                            }
                            ui.end_row();
                            if let Some(l) = layer_row(ui, id.0, Some(f.layer)) {
                                change =
                                    Some(BoardPropChange::edit("Change Fill Layer", move |b| {
                                        if let Some(x) = b.fill_mut(fid) {
                                            x.layer = l;
                                        }
                                    }));
                            }
                            if let Some(n) = net_row(ui, id.0, f.net) {
                                change = Some(BoardPropChange::edit("Change Fill Net", move |b| {
                                    if let Some(x) = b.fill_mut(fid) {
                                        x.net = n;
                                    }
                                }));
                            }
                        });
                    if f.component.is_none() {
                        let mut lk = f.flags.locked;
                        if ui.checkbox(&mut lk, "Locked").changed() {
                            change = Some(BoardPropChange::edit(
                                if lk { "Lock Fill" } else { "Unlock Fill" },
                                move |b| {
                                    if let Some(x) = b.fill_mut(fid) {
                                        x.flags.locked = lk;
                                    }
                                },
                            ));
                        }
                    }
                }
            }
            Some(tr_model::ObjKind::Region) => {
                if let Some(r) = board.regions().get(tr_model::RegionId(id.0)) {
                    // a solid region (board Place › Solid Region); editing Kind / Net / vertices → TASKS gap 8b
                    ui.strong("Region");
                    egui::Grid::new(("bp_region", id.0))
                        .num_columns(2)
                        .show(ui, |ui| {
                            ui.label("Kind");
                            let kind_name = |k: tr_model::RegionKind| match k {
                                tr_model::RegionKind::Copper => "Copper",
                                tr_model::RegionKind::PolygonCutout => "Polygon Cutout",
                                tr_model::RegionKind::BoardCutout => "Board Cutout",
                                tr_model::RegionKind::Cavity => "Cavity",
                                tr_model::RegionKind::Named => "Named Region",
                            };
                            if r.component.is_none() && r.pad.is_none() {
                                // Q-053 spec §4.1: the three kinds of a free region; a board cutout lives on
                                // Multi-Layer and has no net, the other two need a copper layer
                                let rid = r.id;
                                let mut k = r.kind;
                                egui::ComboBox::from_id_salt(("bp_region_kind", id.0))
                                    .selected_text(kind_name(k))
                                    .show_ui(ui, |ui| {
                                        for o in [
                                            tr_model::RegionKind::Copper,
                                            tr_model::RegionKind::PolygonCutout,
                                            tr_model::RegionKind::BoardCutout,
                                            tr_model::RegionKind::Cavity,
                                        ] {
                                            ui.selectable_value(&mut k, o, kind_name(o));
                                        }
                                    });
                                if k != r.kind {
                                    change = Some(BoardPropChange::edit(
                                        "Change Region Kind",
                                        move |b| {
                                            if let Some(x) = b.region_mut(rid) {
                                                pour_edit::set_region_kind(x, k, cur_copper);
                                            }
                                        },
                                    ));
                                }
                            } else {
                                ui.label(kind_name(r.kind));
                            }
                            ui.end_row();
                            // Q-109: the depth of a cavity (any unit typed; 0 … 10 mm)
                            if r.kind == tr_model::RegionKind::Cavity {
                                let rid = r.id;
                                let cur = format!("{:.4}", tr_model::units::to_mm(r.cavity_height));
                                let cur =
                                    cur.trim_end_matches('0').trim_end_matches('.').to_string();
                                ui.label("Cavity Height");
                                if let Some(v) = prop_value(
                                    ui,
                                    ("bp_cavity_h", id.0),
                                    &format!("{cur}mm"),
                                    "Cavity Height",
                                    propfield::cavity_height_reason,
                                ) {
                                    if v != r.cavity_height {
                                        change = Some(BoardPropChange::edit(
                                            "Change Cavity Height",
                                            move |b| {
                                                if let Some(x) = b.region_mut(rid) {
                                                    x.cavity_height = v;
                                                }
                                            },
                                        ));
                                    }
                                }
                                ui.end_row();
                            }
                            let free = r.component.is_none() && r.pad.is_none();
                            let rid = r.id;
                            // Q-109: Layer and Net of a free region are editable (one undo step each; the cutout
                            // watch repours around a cutout): a board cutout stays on Multi-Layer, a polygon cutout
                            // needs a copper layer, only solid copper carries a net
                            if free && r.kind != tr_model::RegionKind::BoardCutout {
                                let cut = r.kind == tr_model::RegionKind::PolygonCutout;
                                let pick = layer_row(ui, id.0, Some(r.layer));
                                if cut {
                                    // a non-copper choice is not taken
                                    ui.label("");
                                    ui.weak("a polygon pour cutout stays on a copper layer");
                                    ui.end_row();
                                }
                                if let Some(l) = pick {
                                    if cut && !matches!(l, tr_model::Layer::Copper(_)) {
                                        // not taken (the hint row says why)
                                    } else if l != r.layer {
                                        change = Some(BoardPropChange::edit(
                                            "Change Region Layer",
                                            move |b| {
                                                if let Some(x) = b.region_mut(rid) {
                                                    x.layer = l;
                                                }
                                            },
                                        ));
                                    }
                                }
                            } else {
                                ui.label("Layer");
                                ui.label(board.stackup().layer_name(r.layer));
                                ui.end_row();
                            }
                            if free && r.kind == tr_model::RegionKind::Copper {
                                if let Some(n) = net_row(ui, id.0, r.net) {
                                    change = Some(BoardPropChange::edit(
                                        "Change Region Net",
                                        move |b| {
                                            if let Some(x) = b.region_mut(rid) {
                                                x.net = n;
                                            }
                                        },
                                    ));
                                }
                            } else {
                                ui.label("Net");
                                ui.label(net_name(r.net));
                                ui.end_row();
                            }
                            ui.label("Outline Vertices");
                            ui.label(r.shape.outer.len().to_string());
                            ui.end_row();
                            let a = r.shape.outer.signed_area2().unsigned_abs() as f64
                                / 2.0
                                / (tr_model::units::mm(1.0) as f64).powi(2);
                            ui.label("Area");
                            ui.label(format!("{a:.3} mm²"));
                            ui.end_row();
                        });
                }
            }
            Some(tr_model::ObjKind::Text) => {
                if let Some(t) = board.texts().get(tr_model::TextId(id.0)) {
                    if t.component.is_some() && t.role != tr_model::TextRole::Free {
                        let designator = t.role == tr_model::TextRole::Designator;
                        ui.strong(if designator { "Designator" } else { "Comment" });
                        if tr_edit::board::strings_stay(board) {
                            ui.weak(OWN_STRING_KICAD);
                        } else {
                            let tid = t.id;
                            egui::Grid::new(("bp_owntext", id.0))
                                .num_columns(2)
                                .show(ui, |ui| {
                                    xy_rows(ui, id.0, t.position, vec![*id], &mut change);
                                    ui.label("Rotation");
                                    let shown = fmt_num(t.rotation);
                                    let typed =
                                        propfield::rotation(ui, ("bpowntrot", id.0), &shown);
                                    if let Some(a) = typed.map(|a| a.rem_euclid(360.0)) {
                                        if a != t.rotation {
                                            change = Some(BoardPropChange::edit(
                                                "Change String Rotation",
                                                move |b| {
                                                    b.turn_string(tid, a);
                                                },
                                            ));
                                        }
                                    }
                                    ui.end_row();
                                });
                        }
                    }
                    if t.component.is_none() {
                        // a free string (board Place › String) – UX baseline gap 8c slice 2: every field editable,
                        // one undo step each (X / Y relative to the board origin, any unit typed, snapped to the file
                        // resolution)
                        ui.strong("String");
                        let tid = t.id;
                        egui::Grid::new(("bp_text", id.0))
                            .num_columns(2)
                            .show(ui, |ui| {
                                ui.label("Text");
                                if let Some(v) =
                                    prop_value(ui, ("bptext", id.0), &t.text, "Text", |s| {
                                        text_reason(s, TextLimits::BOARD_STRING)
                                    })
                                {
                                    // the PcbDoc record cannot hold an empty or special string (".Designator" …) or more than 255
                                    // characters – such input is refused with the reason (Q-327)
                                    if v != t.text {
                                        change = Some(BoardPropChange::edit(
                                            "Change String Text",
                                            move |b| {
                                                if let Some(x) = b.text_mut(tid) {
                                                    x.text = v.clone();
                                                }
                                            },
                                        ));
                                    }
                                }
                                ui.end_row();
                                xy_rows(ui, id.0, t.position, vec![*id], &mut change);
                                for (label, kind, cur) in [
                                    ("Text Height", 0u8, t.height),
                                    ("Stroke Width", 1, t.stroke_width),
                                ] {
                                    if let Some(v) = len_row(
                                        ui,
                                        ("bptxt", id.0 * 4 + kind as u64),
                                        label,
                                        Some(cur),
                                    ) {
                                        change = Some(BoardPropChange::edit(
                                            if kind == 0 {
                                                "Change String Height"
                                            } else {
                                                "Change String Stroke Width"
                                            },
                                            move |b| {
                                                if let Some(x) = b.text_mut(tid) {
                                                    if kind == 0 {
                                                        x.height = v;
                                                    } else {
                                                        x.stroke_width = v;
                                                    }
                                                }
                                            },
                                        ));
                                    }
                                }
                                ui.label("Rotation");
                                if let Some(a) = propfield::rotation(
                                    ui,
                                    ("bptextrot", id.0),
                                    &fmt_num(t.rotation),
                                ) {
                                    let a = a.rem_euclid(360.0);
                                    if a != t.rotation {
                                        change = Some(BoardPropChange::edit(
                                            "Change String Rotation",
                                            move |b| {
                                                if let Some(x) = b.text_mut(tid) {
                                                    x.rotation = a;
                                                }
                                            },
                                        ));
                                    }
                                }
                                ui.end_row();
                                ui.label("Mirror");
                                let mut m = t.mirrored;
                                if ui.checkbox(&mut m, "Mirrored").changed() {
                                    change = Some(BoardPropChange::edit(
                                        "Change String Mirror",
                                        move |b| {
                                            if let Some(x) = b.text_mut(tid) {
                                                x.mirrored = m;
                                            }
                                        },
                                    ));
                                }
                                ui.end_row();
                                // layer: every layer a string can be written to (copper, overlay, paste, solder
                                // mask, keep-out, Mechanical 1–16)
                                ui.label("Layer");
                                let mut layers = copper.clone();
                                for sd in [tr_model::Side::Top, tr_model::Side::Bottom] {
                                    layers.extend([
                                        tr_model::Layer::Overlay(sd),
                                        tr_model::Layer::Paste(sd),
                                        tr_model::Layer::SolderMask(sd),
                                    ]);
                                }
                                layers.push(tr_model::Layer::KeepOut);
                                layers.extend((1..=16).map(tr_model::Layer::Mechanical));
                                egui::ComboBox::from_id_salt(("bptextlayer", id.0))
                                    .selected_text(board.stackup().layer_name(t.layer))
                                    .height(320.0)
                                    .show_ui(ui, |ui| {
                                        for l in layers {
                                            if ui
                                                .selectable_label(
                                                    t.layer == l,
                                                    board.stackup().layer_name(l),
                                                )
                                                .clicked()
                                                && t.layer != l
                                            {
                                                change = Some(BoardPropChange::edit(
                                                    "Change String Layer",
                                                    move |b| {
                                                        if let Some(x) = b.text_mut(tid) {
                                                            x.layer = l;
                                                        }
                                                    },
                                                ));
                                            }
                                        }
                                    });
                                ui.end_row();
                            });
                    }
                }
            }
            Some(tr_model::ObjKind::Via) => {
                if let Some(v) = board.via(tr_model::ViaId(id.0)) {
                    ui.strong("Via");
                    let vid = v.id;
                    egui::Grid::new(("bp_via", id.0))
                        .num_columns(2)
                        .show(ui, |ui| {
                            xy_rows(ui, id.0, v.position, vec![*id], &mut change);
                            if let Some(d) = len_row(ui, ("vd", id.0), "Diameter", Some(v.diameter))
                            {
                                change =
                                    Some(BoardPropChange::edit("Change Via Diameter", move |b| {
                                        if let Some(x) = b.via_mut(vid) {
                                            x.diameter = d;
                                        }
                                    }));
                            }
                            if let Some(h) = len_row(ui, ("vh", id.0), "Hole Size", Some(v.hole)) {
                                change =
                                    Some(BoardPropChange::edit("Change Via Hole Size", move |b| {
                                        if let Some(x) = b.via_mut(vid) {
                                            x.hole = h;
                                        }
                                    }));
                            }
                            if let Some(n) = net_row(ui, id.0, v.net) {
                                change = Some(BoardPropChange::edit("Change Via Net", move |b| {
                                    if let Some(x) = b.via_mut(vid) {
                                        x.net = n;
                                    }
                                }));
                            }
                        });
                    let mut lk = v.flags.locked;
                    if ui.checkbox(&mut lk, "Locked").changed() {
                        change = Some(BoardPropChange::edit(
                            if lk { "Lock Via" } else { "Unlock Via" },
                            move |b| {
                                if let Some(x) = b.via_mut(vid) {
                                    x.flags.locked = lk;
                                }
                            },
                        ));
                    }
                }
            }
            Some(tr_model::ObjKind::Track) => {
                if let Some(t) = board.track(tr_model::TrackId(id.0)) {
                    ui.strong("Track");
                    let tid = t.id;
                    let free = t.component.is_none();
                    egui::Grid::new(("bp_track", id.0))
                        .num_columns(2)
                        .show(ui, |ui| {
                            if free {
                                xy_rows(ui, id.0, t.start, vec![*id], &mut change);
                            }
                            ui.label("Length");
                            ui.label(mm_text((t.end - t.start).len().round() as tr_model::Coord));
                            ui.end_row();
                            if !free {
                                ui.label("Width");
                                ui.label(mm_text(t.width));
                                ui.end_row();
                                return;
                            }
                            if let Some(w) = len_row(ui, ("tw", id.0), "Width", Some(t.width)) {
                                change =
                                    Some(BoardPropChange::edit("Change Track Width", move |b| {
                                        if let Some(x) = b.track_mut(tid) {
                                            x.width = w;
                                        }
                                    }));
                            }
                            if let Some(l) = layer_row(ui, id.0, Some(t.layer)) {
                                change =
                                    Some(BoardPropChange::edit("Change Track Layer", move |b| {
                                        if let Some(x) = b.track_mut(tid) {
                                            x.layer = l;
                                        }
                                    }));
                            }
                            if let Some(n) = net_row(ui, id.0, t.net) {
                                change =
                                    Some(BoardPropChange::edit("Change Track Net", move |b| {
                                        if let Some(x) = b.track_mut(tid) {
                                            x.net = n;
                                        }
                                    }));
                            }
                        });
                    if free {
                        let mut lk = t.flags.locked;
                        if ui.checkbox(&mut lk, "Locked").changed() {
                            change = Some(BoardPropChange::edit(
                                if lk { "Lock Track" } else { "Unlock Track" },
                                move |b| {
                                    if let Some(x) = b.track_mut(tid) {
                                        x.flags.locked = lk;
                                    }
                                },
                            ));
                        }
                    }
                }
            }
            Some(tr_model::ObjKind::Arc) => {
                if let Some(a) = board.arcs().get(tr_model::ArcId(id.0)) {
                    ui.strong("Arc");
                    let aid = a.id;
                    let free = a.component.is_none();
                    egui::Grid::new(("bp_arc", id.0))
                        .num_columns(2)
                        .show(ui, |ui| {
                            if free {
                                xy_rows(ui, id.0, a.center, vec![*id], &mut change);
                            }
                            ui.label("Angles");
                            ui.label(format!(
                                "{}° → {}°",
                                fmt_num(a.start_angle),
                                fmt_num(a.end_angle)
                            ));
                            ui.end_row();
                            if !free {
                                ui.label("Radius / Width");
                                ui.label(format!("{} / {}", mm_text(a.radius), mm_text(a.width)));
                                ui.end_row();
                                return;
                            }
                            if let Some(r) = len_row(ui, ("ar", id.0), "Radius", Some(a.radius)) {
                                change =
                                    Some(BoardPropChange::edit("Change Arc Radius", move |b| {
                                        if let Some(x) = b.arc_mut(aid) {
                                            x.radius = r;
                                        }
                                    }));
                            }
                            if let Some(w) = len_row(ui, ("aw", id.0), "Width", Some(a.width)) {
                                change =
                                    Some(BoardPropChange::edit("Change Arc Width", move |b| {
                                        if let Some(x) = b.arc_mut(aid) {
                                            x.width = w;
                                        }
                                    }));
                            }
                            if let Some(l) = layer_row(ui, id.0, Some(a.layer)) {
                                change =
                                    Some(BoardPropChange::edit("Change Arc Layer", move |b| {
                                        if let Some(x) = b.arc_mut(aid) {
                                            x.layer = l;
                                        }
                                    }));
                            }
                            if let Some(n) = net_row(ui, id.0, a.net) {
                                change = Some(BoardPropChange::edit("Change Arc Net", move |b| {
                                    if let Some(x) = b.arc_mut(aid) {
                                        x.net = n;
                                    }
                                }));
                            }
                        });
                    if free {
                        let mut lk = a.flags.locked;
                        if ui.checkbox(&mut lk, "Locked").changed() {
                            change = Some(BoardPropChange::edit(
                                if lk { "Lock Arc" } else { "Unlock Arc" },
                                move |b| {
                                    if let Some(x) = b.arc_mut(aid) {
                                        x.flags.locked = lk;
                                    }
                                },
                            ));
                        }
                    }
                }
            }
            Some(tr_model::ObjKind::Polygon) => {
                // Q-043 spec §4.1: every field editable (pour_edit::properties)
                if let Some(g) = board.polygon(tr_model::PolygonId(id.0)) {
                    change = pour_edit::properties(ui, board, &[g]);
                }
            }
            // Q-473: a free 3D body picked by a click – what it is, read-only (no field of it is edited here yet)
            Some(tr_model::ObjKind::Body) => {
                if let Some(b) = board.bodies().get(tr_model::BodyId(id.0)) {
                    ui.strong("3D Body");
                    egui::Grid::new(("bp_body", id.0))
                        .num_columns(2)
                        .show(ui, |ui| {
                            ui.label("Layer");
                            ui.label(board.stackup().layer_name(b.layer));
                            ui.end_row();
                            ui.label("Model");
                            ui.label(match &b.model {
                                tr_model::BodyModel::Extruded => "Extruded".to_string(),
                                tr_model::BodyModel::Step { model_id } => {
                                    format!("STEP {model_id}")
                                }
                            });
                            ui.end_row();
                            if b.model == tr_model::BodyModel::Extruded {
                                ui.label("Standoff Height");
                                ui.label(mm_text(b.standoff));
                                ui.end_row();
                                ui.label("Overall Height");
                                ui.label(mm_text(b.overall));
                                ui.end_row();
                            }
                        });
                    ui.weak("Read-only: the fields of a 3D body cannot be edited here yet.");
                }
            }
            Some(k) => {
                ui.strong(format!("{k:?}"));
            }
            None => {
                ui.label("Nothing selected");
            }
        },
        many if many
            .iter()
            .all(|i| board.kind_of(*i) == Some(tr_model::ObjKind::Polygon)) =>
        {
            // several pours: the same form, mixed values as "*"
            let polys: Vec<&tr_model::Polygon> = many
                .iter()
                .filter_map(|i| board.polygon(tr_model::PolygonId(i.0)))
                .collect();
            change = pour_edit::properties(ui, board, &polys);
        }
        many => {
            ui.label(format!("{} objects selected", many.len()));
            // common fields of a multi-selection: free tracks + arcs share Width / Layer / Net, vias share Diameter /
            // Hole / Net; mixed values show "*", a typed value applies to all of them as ONE undo step
            let tracks: Vec<&tr_model::Track> = many
                .iter()
                .filter(|i| board.kind_of(**i) == Some(tr_model::ObjKind::Track))
                .filter_map(|i| board.track(tr_model::TrackId(i.0)))
                .filter(|t| t.component.is_none())
                .collect();
            let arcs: Vec<&tr_model::Arc> = many
                .iter()
                .filter(|i| board.kind_of(**i) == Some(tr_model::ObjKind::Arc))
                .filter_map(|i| board.arcs().get(tr_model::ArcId(i.0)))
                .filter(|a| a.component.is_none())
                .collect();
            let vias: Vec<&tr_model::Via> = many
                .iter()
                .filter(|i| board.kind_of(**i) == Some(tr_model::ObjKind::Via))
                .filter_map(|i| board.via(tr_model::ViaId(i.0)))
                .collect();
            let key = many
                .iter()
                .fold(0u64, |h, i| h.wrapping_mul(31).wrapping_add(i.0));
            let tids: Vec<tr_model::TrackId> = tracks.iter().map(|t| t.id).collect();
            let aids: Vec<tr_model::ArcId> = arcs.iter().map(|a| a.id).collect();
            let vids: Vec<tr_model::ViaId> = vias.iter().map(|v| v.id).collect();
            // QUEUE Q-026 (UX baseline 8b / 8c): several free fills share Rotation / Layer / Net / Locked, several free
            // strings Text / Text Height / Stroke Width / Rotation / Mirror / Layer – mixed values "*", one undo step
            let fills: Vec<&tr_model::Fill> = many
                .iter()
                .filter(|i| board.kind_of(**i) == Some(tr_model::ObjKind::Fill))
                .filter_map(|i| board.fills().get(tr_model::FillId(i.0)))
                .filter(|f| f.component.is_none() && !f.flags.polygon_fill)
                .collect();
            let texts: Vec<&tr_model::Text> = many
                .iter()
                .filter(|i| board.kind_of(**i) == Some(tr_model::ObjKind::Text))
                .filter_map(|i| board.texts().get(tr_model::TextId(i.0)))
                .filter(|t| t.component.is_none())
                .collect();
            let fids: Vec<tr_model::FillId> = fills.iter().map(|f| f.id).collect();
            let xids: Vec<tr_model::TextId> = texts.iter().map(|t| t.id).collect();
            // Q-126: several free regions share Kind / Cavity Height / Layer / Net / Locked (mixed "*")
            let regions: Vec<&tr_model::Region> = many
                .iter()
                .filter(|i| board.kind_of(**i) == Some(tr_model::ObjKind::Region))
                .filter_map(|i| board.regions().get(tr_model::RegionId(i.0)))
                .filter(|r| r.component.is_none() && r.pad.is_none())
                .collect();
            // several free pads share Layer / Shape / X Size / Y Size / Corner Radius / Hole Size / Plated
            let pads: Vec<&tr_model::Pad> = many
                .iter()
                .filter(|i| board.kind_of(**i) == Some(tr_model::ObjKind::Pad))
                .filter_map(|i| board.pad(tr_model::PadId(i.0)))
                .filter(|p| p.component.is_none())
                .collect();
            let rids: Vec<tr_model::RegionId> = regions.iter().map(|r| r.id).collect();
            let same = |v: Vec<String>| -> Option<String> {
                v.first().cloned().filter(|x| v.iter().all(|y| y == x))
            };
            let angle_row =
                |ui: &mut egui::Ui, key: (&str, u64), cur: Option<f64>| -> Option<f64> {
                    ui.label("Rotation");
                    let shown = cur.map_or("*".to_string(), fmt_num);
                    let r = prop_value(ui, ("bpmang", key.0, key.1), &shown, "Rotation", |t| {
                        propfield::unless_star(t, propfield::angle_reason)
                    })
                    .flatten()
                    .map(|a| a.rem_euclid(360.0))
                    .filter(|a| Some(*a) != cur);
                    ui.end_row();
                    r
                };
            // net picker with a mixed state ("*")
            let net_row_many = |ui: &mut egui::Ui,
                                key: u64,
                                cur: Option<Option<tr_model::NetId>>|
             -> Option<Option<tr_model::NetId>> {
                let mut out = None;
                ui.label("Net");
                egui::ComboBox::from_id_salt(("bpmnet", key))
                    .selected_text(cur.map_or("*".to_string(), net_name))
                    .height(320.0)
                    .show_ui(ui, |ui| {
                        if ui.selectable_label(cur == Some(None), "No Net").clicked()
                            && cur != Some(None)
                        {
                            out = Some(None);
                        }
                        for n in board.nets().iter() {
                            if ui
                                .selectable_label(cur == Some(Some(n.id)), &n.name)
                                .clicked()
                                && cur != Some(Some(n.id))
                            {
                                out = Some(Some(n.id));
                            }
                        }
                    });
                ui.end_row();
                out
            };
            // a check box with a mixed state ("<label> *"); a click on a mixed box sets every object to on
            let check_row = |ui: &mut egui::Ui, label: &str, vals: Vec<bool>| -> Option<bool> {
                let all_on = vals.iter().all(|v| *v);
                let mixed = !all_on && vals.iter().any(|v| *v);
                ui.label("");
                let mut on = all_on;
                let text = if mixed {
                    format!("{label} *")
                } else {
                    label.to_string()
                };
                let changed = ui.checkbox(&mut on, text).changed();
                ui.end_row();
                changed.then_some(on)
            };
            egui::Grid::new(("bp_many", key))
                .num_columns(2)
                .show(ui, |ui| {
                    if tracks.len() + arcs.len() == many.len() {
                        let w = common(
                            tracks
                                .iter()
                                .map(|t| t.width)
                                .chain(arcs.iter().map(|a| a.width))
                                .collect(),
                        );
                        if let Some(w) = len_row(ui, ("mw", key), "Width", w) {
                            let (t2, a2) = (tids.clone(), aids.clone());
                            change = Some(BoardPropChange::edit("Change Width", move |b| {
                                for t in &t2 {
                                    if let Some(x) = b.track_mut(*t) {
                                        x.width = w;
                                    }
                                }
                                for a in &a2 {
                                    if let Some(x) = b.arc_mut(*a) {
                                        x.width = w;
                                    }
                                }
                            }));
                        }
                        let layers: Vec<tr_model::Layer> = tracks
                            .iter()
                            .map(|t| t.layer)
                            .chain(arcs.iter().map(|a| a.layer))
                            .collect();
                        let cur = layers
                            .first()
                            .copied()
                            .filter(|x| layers.iter().all(|y| y == x));
                        if let Some(l) = layer_row(ui, key, cur) {
                            let (t2, a2) = (tids.clone(), aids.clone());
                            change = Some(BoardPropChange::edit("Change Layer", move |b| {
                                for t in &t2 {
                                    if let Some(x) = b.track_mut(*t) {
                                        x.layer = l;
                                    }
                                }
                                for a in &a2 {
                                    if let Some(x) = b.arc_mut(*a) {
                                        x.layer = l;
                                    }
                                }
                            }));
                        }
                    } else if !pads.is_empty() && pads.len() == many.len() {
                        if let Some(edit) = pad_edit::rows(ui, board, key, &pads) {
                            let ids: Vec<tr_model::PadId> = pads.iter().map(|p| p.id).collect();
                            let f = move |b: &mut tr_model::BoardBuilder| {
                                pad_edit::edit_pads(b, &ids, edit)
                            };
                            change = Some(BoardPropChange::edit(edit.label(), f));
                        }
                    } else if !fills.is_empty() && fills.len() == many.len() {
                        let rot: Vec<f64> = fills.iter().map(|f| f.rotation).collect();
                        let cur = rot.first().copied().filter(|x| rot.iter().all(|y| y == x));
                        if let Some(a) = angle_row(ui, ("mfill", key), cur) {
                            let f2 = fids.clone();
                            change =
                                Some(BoardPropChange::edit("Change Fill Rotation", move |b| {
                                    for f in &f2 {
                                        if let Some(x) = b.fill_mut(*f) {
                                            x.rotation = a;
                                        }
                                    }
                                }));
                        }
                        let ls: Vec<tr_model::Layer> = fills.iter().map(|f| f.layer).collect();
                        let cur = ls.first().copied().filter(|x| ls.iter().all(|y| y == x));
                        if let Some(l) = layer_row(ui, key, cur) {
                            let f2 = fids.clone();
                            change = Some(BoardPropChange::edit("Change Fill Layer", move |b| {
                                for f in &f2 {
                                    if let Some(x) = b.fill_mut(*f) {
                                        x.layer = l;
                                    }
                                }
                            }));
                        }
                        let ns: Vec<Option<tr_model::NetId>> =
                            fills.iter().map(|f| f.net).collect();
                        let cur = ns.first().copied().filter(|x| ns.iter().all(|y| y == x));
                        if let Some(n) = net_row_many(ui, key, cur) {
                            let f2 = fids.clone();
                            change = Some(BoardPropChange::edit("Change Fill Net", move |b| {
                                for f in &f2 {
                                    if let Some(x) = b.fill_mut(*f) {
                                        x.net = n;
                                    }
                                }
                            }));
                        }
                        if let Some(lk) =
                            check_row(ui, "Locked", fills.iter().map(|f| f.flags.locked).collect())
                        {
                            let f2 = fids.clone();
                            change = Some(BoardPropChange::edit(
                                if lk { "Lock Fill" } else { "Unlock Fill" },
                                move |b| {
                                    for f in &f2 {
                                        if let Some(x) = b.fill_mut(*f) {
                                            x.flags.locked = lk;
                                        }
                                    }
                                },
                            ));
                        }
                    } else if !regions.is_empty() && regions.len() == many.len() {
                        change = regions_properties(
                            ui,
                            &regions,
                            &rids,
                            key,
                            &layer_row,
                            &net_row_many,
                            cur_copper,
                        );
                    } else if !texts.is_empty() && texts.len() == many.len() {
                        ui.label("Text");
                        let cur = same(texts.iter().map(|t| t.text.clone()).collect());
                        if let Some(Some(v)) = prop_value(
                            ui,
                            ("bpmtext", key),
                            cur.as_deref().unwrap_or("*"),
                            "Text",
                            |s| {
                                propfield::unless_star(s, |s| {
                                    text_reason(s, TextLimits::BOARD_STRING)
                                })
                            },
                        ) {
                            // the same limits as one string, said when broken (Q-327); an untouched "*" changes nothing
                            if Some(&v) != cur.as_ref() {
                                let x2 = xids.clone();
                                change =
                                    Some(BoardPropChange::edit("Change String Text", move |b| {
                                        for t in &x2 {
                                            if let Some(x) = b.text_mut(*t) {
                                                x.text = v.clone();
                                            }
                                        }
                                    }));
                            }
                        }
                        ui.end_row();
                        for (label, kind) in [("Text Height", 0u8), ("Stroke Width", 1)] {
                            let cur = common(
                                texts
                                    .iter()
                                    .map(|t| if kind == 0 { t.height } else { t.stroke_width })
                                    .collect(),
                            );
                            if let Some(v) =
                                len_row(ui, ("mtxt", key * 4 + kind as u64), label, cur)
                            {
                                let x2 = xids.clone();
                                change = Some(BoardPropChange::edit(
                                    if kind == 0 {
                                        "Change String Height"
                                    } else {
                                        "Change String Stroke Width"
                                    },
                                    move |b| {
                                        for t in &x2 {
                                            if let Some(x) = b.text_mut(*t) {
                                                if kind == 0 {
                                                    x.height = v;
                                                } else {
                                                    x.stroke_width = v;
                                                }
                                            }
                                        }
                                    },
                                ));
                            }
                        }
                        let rot: Vec<f64> = texts.iter().map(|t| t.rotation).collect();
                        let cur = rot.first().copied().filter(|x| rot.iter().all(|y| y == x));
                        if let Some(a) = angle_row(ui, ("mtext", key), cur) {
                            let x2 = xids.clone();
                            change =
                                Some(BoardPropChange::edit("Change String Rotation", move |b| {
                                    for t in &x2 {
                                        b.turn_string(*t, a);
                                    }
                                }));
                        }
                        if let Some(m) =
                            check_row(ui, "Mirror", texts.iter().map(|t| t.mirrored).collect())
                        {
                            let x2 = xids.clone();
                            change =
                                Some(BoardPropChange::edit("Change String Mirror", move |b| {
                                    for t in &x2 {
                                        if let Some(x) = b.text_mut(*t) {
                                            x.mirrored = m;
                                        }
                                    }
                                }));
                        }
                        // layer: every layer a string can be written to (as for one string)
                        ui.label("Layer");
                        let mut layers = copper.clone();
                        for sd in [tr_model::Side::Top, tr_model::Side::Bottom] {
                            layers.extend([
                                tr_model::Layer::Overlay(sd),
                                tr_model::Layer::Paste(sd),
                                tr_model::Layer::SolderMask(sd),
                            ]);
                        }
                        layers.push(tr_model::Layer::KeepOut);
                        layers.extend((1..=16).map(tr_model::Layer::Mechanical));
                        let ls: Vec<tr_model::Layer> = texts.iter().map(|t| t.layer).collect();
                        let cur = ls.first().copied().filter(|x| ls.iter().all(|y| y == x));
                        egui::ComboBox::from_id_salt(("bpmtextlayer", key))
                            .selected_text(
                                cur.map_or("*".to_string(), |l| board.stackup().layer_name(l)),
                            )
                            .height(320.0)
                            .show_ui(ui, |ui| {
                                for l in layers {
                                    if ui
                                        .selectable_label(
                                            cur == Some(l),
                                            board.stackup().layer_name(l),
                                        )
                                        .clicked()
                                        && cur != Some(l)
                                    {
                                        let x2 = xids.clone();
                                        change = Some(BoardPropChange::edit(
                                            "Change String Layer",
                                            move |b| {
                                                for t in &x2 {
                                                    if let Some(x) = b.text_mut(*t) {
                                                        x.layer = l;
                                                    }
                                                }
                                            },
                                        ));
                                    }
                                }
                            });
                        ui.end_row();
                    } else if vias.len() == many.len() {
                        let d = common(vias.iter().map(|v| v.diameter).collect());
                        if let Some(d) = len_row(ui, ("md", key), "Diameter", d) {
                            let v2 = vids.clone();
                            change = Some(BoardPropChange::edit("Change Via Diameter", move |b| {
                                for v in &v2 {
                                    if let Some(x) = b.via_mut(*v) {
                                        x.diameter = d;
                                    }
                                }
                            }));
                        }
                        let h = common(vias.iter().map(|v| v.hole).collect());
                        if let Some(h) = len_row(ui, ("mh", key), "Hole Size", h) {
                            let v2 = vids.clone();
                            change =
                                Some(BoardPropChange::edit("Change Via Hole Size", move |b| {
                                    for v in &v2 {
                                        if let Some(x) = b.via_mut(*v) {
                                            x.hole = h;
                                        }
                                    }
                                }));
                        }
                    }
                });
        }
    }
    change
}
