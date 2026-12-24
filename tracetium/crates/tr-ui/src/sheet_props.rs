//! Properties panel of the objects on a schematic sheet: lines, directives, texts, pins and components.
//! A module of its own (G22 / G23 split of lib.rs).
use super::*;

/// Width + Colour of wires / buses / lines (one or many, one undo step per change; mixed values show "*").
pub(crate) fn line_properties(
    ui: &mut egui::Ui,
    ed: &mut tr_edit::SheetEditor,
    objs: &[tr_model::sch::SchObject],
) {
    const WIDTHS: [&str; 4] = ["Smallest", "Small", "Medium", "Large"];
    let ids: Vec<tr_model::sch::SchId> = objs.iter().map(|o| o.id).collect();
    let w0 = objs[0].line_width.min(3);
    let same_w = objs.iter().all(|o| o.line_width.min(3) == w0);
    ui.horizontal(|ui| {
        ui.label("Width");
        let mut picked = None;
        egui::ComboBox::from_id_salt(("pwidth", ids[0].0))
            .selected_text(if same_w { WIDTHS[w0 as usize] } else { "*" })
            .show_ui(ui, |ui| {
                for (k, name) in WIDTHS.iter().enumerate() {
                    if ui
                        .selectable_label(same_w && k as u8 == w0, *name)
                        .clicked()
                    {
                        picked = Some(k as u8);
                    }
                }
            });
        if let Some(w) = picked.filter(|w| !same_w || *w != w0) {
            ed.modify_many(&ids, "Change Width", |x| x.line_width = w);
        }
    });
    let c0 = objs[0].color;
    let same_c = objs.iter().all(|o| o.color == c0);
    ui.horizontal(|ui| {
        ui.label("Colour");
        let mut rgb = [
            (c0 & 0xff) as u8,
            ((c0 >> 8) & 0xff) as u8,
            ((c0 >> 16) & 0xff) as u8,
        ];
        let r = ui.color_edit_button_srgb(&mut rgb);
        if !same_c {
            ui.label("*");
        }
        if r.changed() {
            let bgr = rgb[0] as u32 | (rgb[1] as u32) << 8 | (rgb[2] as u32) << 16;
            ed.modify_many(&ids, "Change Colour", |x| x.color = bgr);
        }
    });
}

/// Properties of Compile Mask directives (QUEUE Q-092, Q-119, Q-133), rows in the reference's order: Width, Height,
/// Border (Smallest..Large = key `LineWidth`), Border / Fill colours, "Collapsed and Disabled" – a collapsed mask is
/// disabled (hides nothing) without being deleted (key `Collapsed=T`, MEASURED Q-133). One undo step per change,
/// mixed values show "*" / an indeterminate box.
pub(crate) fn compile_mask_properties(
    ui: &mut egui::Ui,
    ed: &mut tr_edit::SheetEditor,
    objs: &[tr_model::sch::SchObject],
) {
    let ids: Vec<tr_model::sch::SchId> = objs.iter().map(|o| o.id).collect();
    // Q-119: Width / Height of one or many masks (each keeps its lower-left corner; units accepted like Location,
    // mixed values show "*"), Border and Fill colours (keys `Color` / `AreaColor` of the corpus mask) – one undo step
    // per change
    let size = |o: &tr_model::sch::SchObject| {
        o.corner
            .map(|c| ((c.x - o.location.x).abs(), (c.y - o.location.y).abs()))
            .unwrap_or((0, 0))
    };
    let (w0, h0) = size(&objs[0]);
    let same_w = objs.iter().all(|o| size(o).0 == w0);
    let same_h = objs.iter().all(|o| size(o).1 == h0);
    let fmt_mil = |v: i64| format!("{}mil", fmt_num(tr_model::units::to_mil(v)));
    egui::Grid::new(("pcm_size", ids[0].0))
        .num_columns(2)
        .show(ui, |ui| {
            for (label, same, v0, width) in
                [("Width", same_w, w0, true), ("Height", same_h, h0, false)]
            {
                ui.label(label);
                let shown = if same { fmt_mil(v0) } else { "*".to_string() };
                let len = |t: &str| match t.trim() {
                    "*" => Ok(None),
                    t => propfield::length_reason(t, tr_model::units::UNITS_PER_MIL).map(Some),
                };
                if let Some(Some(v)) =
                    prop_value(ui, ("pcm_size", label, ids[0].0), &shown, label, len)
                {
                    if width {
                        place::set_mask_size(ed, &ids, Some(v), None);
                    } else {
                        place::set_mask_size(ed, &ids, None, Some(v));
                    }
                }
                ui.end_row();
            }
        });
    let colour_row = |ui: &mut egui::Ui, ed: &mut tr_edit::SheetEditor, label: &str, fill: bool| {
        let get = |o: &tr_model::sch::SchObject| if fill { o.area_color } else { o.color };
        let c0 = get(&objs[0]);
        let same = objs.iter().all(|o| get(o) == c0);
        ui.horizontal(|ui| {
            ui.label(label);
            let mut rgb = refeda_color_rgb(c0);
            let r = ui.color_edit_button_srgb(&mut rgb);
            if !same {
                ui.label("*");
            }
            if r.changed() {
                let c = rgb_refeda_color(rgb);
                ed.modify_many(&ids, &format!("Change {label}"), |x| {
                    if fill {
                        x.area_color = c;
                        x.props.set("AreaColor", c.to_string());
                    } else {
                        x.color = c;
                        x.props.set("Color", c.to_string());
                    }
                });
            }
        });
    };
    // Q-133: Border = key LineWidth (Medium = 2 measured; the key only when not Smallest)
    const WIDTHS: [&str; 4] = ["Smallest", "Small", "Medium", "Large"];
    let w0 = objs[0].line_width.min(3);
    let same_w = objs.iter().all(|o| o.line_width.min(3) == w0);
    ui.horizontal(|ui| {
        ui.label("Border");
        let mut picked = None;
        egui::ComboBox::from_id_salt(("pcm_border", ids[0].0))
            .selected_text(if same_w { WIDTHS[w0 as usize] } else { "*" })
            .show_ui(ui, |ui| {
                for (k, name) in WIDTHS.iter().enumerate() {
                    if ui
                        .selectable_label(same_w && k as u8 == w0, *name)
                        .clicked()
                    {
                        picked = Some(k as u8);
                    }
                }
            });
        if let Some(w) = picked {
            place::set_masks_border(ed, &ids, w);
        }
    });
    colour_row(ui, ed, "Border Colour", false);
    colour_row(ui, ed, "Fill Colour", true);
    let col = |o: &tr_model::sch::SchObject| !tr_conn::mask::is_active(o);
    let c0 = col(&objs[0]);
    let same = objs.iter().all(|o| col(o) == c0);
    ui.horizontal(|ui| {
        let mut v = c0 && same;
        let r = ui
            .add(egui::Checkbox::new(&mut v, "Collapsed and Disabled").indeterminate(!same))
            .on_hover_text(
                "A collapsed mask hides nothing from the compiler; it is kept on the sheet",
            );
        if r.changed() {
            place::set_masks_collapsed(ed, &ids, v);
        }
    });
    let hidden = tr_conn::mask::masked_ids(&ed.sheet).len();
    let pins = tr_conn::mask::masked_pins(&ed.sheet).len();
    ui.label(format!(
        "Objects hidden from the compiler on this sheet: {hidden}"
    ));
    ui.label(format!("Pins of partly covered parts hidden: {pins}"))
        .on_hover_text("A part partly under an active mask stays; its pins whose connection end is under the mask are left out of the netlist");
}

/// Properties of placed Generic No ERC markers (QUEUE Q-100): Colour, Suppress All Violations (record 22 key
/// `SuppressAll`) and Symbol (key `Symbol`, the styles of [`place::NO_ERC_SYMBOLS`]; a marker without the key shows
/// the factory Checkbox) – one undo step per change for one or many markers, mixed values show "*".
pub(crate) fn no_erc_properties(
    ui: &mut egui::Ui,
    ed: &mut tr_edit::SheetEditor,
    objs: &[tr_model::sch::SchObject],
) {
    let ids: Vec<tr_model::sch::SchId> = objs.iter().map(|o| o.id).collect();
    let c0 = objs[0].color;
    let same_c = objs.iter().all(|o| o.color == c0);
    ui.horizontal(|ui| {
        ui.label("Colour");
        let mut rgb = refeda_color_rgb(c0);
        let r = ui.color_edit_button_srgb(&mut rgb);
        if !same_c {
            ui.label("*");
        }
        if r.changed() {
            let c = rgb_refeda_color(rgb);
            ed.modify_many(&ids, "Change Colour", |x| x.color = c);
        }
    });
    let sup = |o: &tr_model::sch::SchObject| o.props.get("SuppressAll") == Some("T");
    let s0 = sup(&objs[0]);
    let same_s = objs.iter().all(|o| sup(o) == s0);
    ui.horizontal(|ui| {
        let mut v = s0 && same_s;
        let r =
            ui.add(egui::Checkbox::new(&mut v, "Suppress All Violations").indeterminate(!same_s));
        if r.changed() {
            ed.modify_many(&ids, "Change Suppress All Violations", |x| {
                if v {
                    x.props.set("SuppressAll", "T");
                } else {
                    x.props.remove("SuppressAll");
                }
            });
        }
    });
    let sym = |o: &tr_model::sch::SchObject| {
        o.props
            .get("Symbol")
            .unwrap_or(place::NO_ERC_SYMBOLS[0])
            .to_string()
    };
    let y0 = sym(&objs[0]);
    let same_y = objs.iter().all(|o| sym(o) == y0);
    ui.horizontal(|ui| {
        ui.label("Symbol");
        let mut picked = None;
        egui::ComboBox::from_id_salt(("pnoerc_symbol", ids[0].0))
            .selected_text(if same_y { y0.clone() } else { "*".to_string() })
            .show_ui(ui, |ui| {
                for name in place::NO_ERC_SYMBOLS {
                    if ui.selectable_label(same_y && y0 == name, name).clicked() {
                        picked = Some(name);
                    }
                }
            });
        if let Some(n) = picked.filter(|n| !same_y || *n != y0) {
            ed.modify_many(&ids, "Change Symbol", |x| x.props.set("Symbol", n));
        }
    });
}

/// Text frame / note properties (owner 2026-11-07, text frames were not editable): Text (single
/// selection, multi-line – a line break is stored as `~1`), Text Colour, Word Wrap, Clip to Area, Border on / off +
/// width + colour, Fill on / off + colour, Text Margin. One undo step per change, for one or many frames (mixed values
/// show "*" / an indeterminate check box). Font (sheet font table) and Alignment (Left / Centre / Right) too.
/// Properties › Font rows (font name, size, Bold / Italic / Underline) for text objects: one undo step for all `objs`,
/// an equal sheet font-table entry is reused, a new combination appended (mixed values show "*").
fn font_rows(
    ui: &mut egui::Ui,
    ed: &mut tr_edit::SheetEditor,
    objs: &[tr_model::sch::SchObject],
    ids: &[tr_model::sch::SchId],
) {
    // Font (sheet font table entry: name, size, bold / italic / underline) – an equal table entry is reused, a new
    // combination is appended to the sheet's font table (one undo step with the frames)
    let f0 = ed
        .sheet
        .font(objs[0].font_id)
        .cloned()
        .unwrap_or(tr_model::sch::SchFont {
            name: "Arial".into(),
            size: 10,
            bold: false,
            italic: false,
            underline: false,
            rotation: 0,
        });
    let same_f = objs.iter().all(|o| o.font_id == objs[0].font_id);
    let f0 = tr_model::sch::SchFont { rotation: 0, ..f0 };
    let mut nf = f0.clone();
    ui.horizontal(|ui| {
        ui.label("Font");
        let mut names: Vec<String> = [
            "Arial",
            "Times New Roman",
            "Courier New",
            "Calibri",
            "Verdana",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        for f in &ed.sheet.fonts {
            if !names.contains(&f.name) {
                names.push(f.name.clone());
            }
        }
        egui::ComboBox::from_id_salt(("ptf_font", ids[0].0))
            .selected_text(if same_f { f0.name.as_str() } else { "*" })
            .show_ui(ui, |ui| {
                for n in &names {
                    if ui.selectable_label(same_f && *n == f0.name, n).clicked() {
                        nf.name = n.clone();
                    }
                }
            });
        const SIZES: [u16; 14] = [6, 7, 8, 9, 10, 11, 12, 14, 16, 18, 20, 24, 28, 36];
        egui::ComboBox::from_id_salt(("ptf_fsize", ids[0].0))
            .width(48.0)
            .selected_text(if same_f {
                f0.size.to_string()
            } else {
                "*".to_string()
            })
            .show_ui(ui, |ui| {
                for z in SIZES {
                    if ui
                        .selectable_label(same_f && z == f0.size, z.to_string())
                        .clicked()
                    {
                        nf.size = z;
                    }
                }
            });
    });
    if same_f {
        // QUEUE Q-055: which face the sheet draws this font with (installed family or bundled substitute)
        let face = tr_render::sheet_fonts::face(&f0.name, f0.bold);
        ui.weak(match face.source {
            tr_render::sheet_fonts::Source::System => {
                format!("Drawn with {} (installed)", face.family)
            }
            tr_render::sheet_fonts::Source::Bundled => {
                format!("Drawn with {} (bundled, same widths)", face.family)
            }
        });
    }
    ui.horizontal(|ui| {
        for (label, on) in [
            ("Bold", f0.bold),
            ("Italic", f0.italic),
            ("Underline", f0.underline),
        ] {
            if ui.selectable_label(same_f && on, label).clicked() {
                match label {
                    "Bold" => nf.bold = !(same_f && on),
                    "Italic" => nf.italic = !(same_f && on),
                    _ => nf.underline = !(same_f && on),
                }
            }
        }
    });
    if nf != f0 {
        ed.set_font(ids, &nf, "Change Font");
    }
}

/// RefEDA text justification codes (record `Justification`) in the order of the 3 × 3 picker: top row first.
const JUSTIFY_GRID: [[u8; 3]; 3] = [[6, 7, 8], [3, 4, 5], [0, 1, 2]];

/// Properties of text strings, designators and parameters (UX baseline gap 6): Font, Rotation (0 / 90 / 180 / 270,
/// record `Orientation`) and Justification (3 × 3 picker, record `Justification` 0 … 8) – one undo step each, for one
/// or several objects (mixed values show "*" / no highlighted cell).
pub(crate) fn text_string_properties(
    ui: &mut egui::Ui,
    ed: &mut tr_edit::SheetEditor,
    objs: &[tr_model::sch::SchObject],
) {
    if objs.is_empty() {
        return;
    }
    let ids: Vec<tr_model::sch::SchId> = objs.iter().map(|o| o.id).collect();
    font_rows(ui, ed, objs, &ids);
    let r0 = objs[0].orientation & 3;
    let same_r = objs.iter().all(|o| o.orientation & 3 == r0);
    ui.horizontal(|ui| {
        ui.label("Rotation");
        let mut picked = None;
        egui::ComboBox::from_id_salt(("pts_rot", ids[0].0))
            .selected_text(if same_r {
                format!("{} Degrees", r0 as u32 * 90)
            } else {
                "*".to_string()
            })
            .show_ui(ui, |ui| {
                for k in 0..4u8 {
                    if ui
                        .selectable_label(same_r && k == r0, format!("{} Degrees", k as u32 * 90))
                        .clicked()
                    {
                        picked = Some(k);
                    }
                }
            });
        if let Some(k) = picked.filter(|k| !same_r || *k != r0) {
            ed.modify_many(&ids, "Change Rotation", |x| x.orientation = k);
        }
    });
    let j0 = objs[0].justification;
    let same_j = objs.iter().all(|o| o.justification == j0);
    ui.horizontal(|ui| {
        ui.label("Justification");
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(2.0, 2.0);
            // compact cell captions (top-left … bottom-right); the hover text spells them out
            let names = [["TL", "T", "TR"], ["L", "C", "R"], ["BL", "B", "BR"]];
            for (row, nrow) in JUSTIFY_GRID.iter().zip(names.iter()) {
                ui.horizontal(|ui| {
                    for (code, name) in row.iter().zip(nrow.iter()) {
                        let on = same_j && *code == j0;
                        let b = ui
                            .add(
                                egui::Button::new(*name)
                                    .selected(on)
                                    .min_size(egui::vec2(28.0, 0.0)),
                            )
                            .on_hover_text(*name);
                        if b.clicked() && !on {
                            let c = *code;
                            ed.modify_many(&ids, "Change Justification", |x| {
                                x.justification = c;
                                if c == 0 {
                                    x.props.remove("Justification");
                                } else {
                                    x.props.set("Justification", c.to_string());
                                }
                            });
                        }
                    }
                });
            }
        });
    });
}

pub(crate) fn text_frame_properties(
    ui: &mut egui::Ui,
    ed: &mut tr_edit::SheetEditor,
    objs: &[tr_model::sch::SchObject],
) {
    let ids: Vec<tr_model::sch::SchId> = objs.iter().map(|o| o.id).collect();
    inspector_section(ui, "TEXT FRAME");
    if let [o] = objs {
        ui.label("Text");
        let shown = o.text.replace("~1", "\n");
        if let Some(t) = prop_field_multi(ui, ("ptf_text", o.id.0), &shown) {
            let stored = t.replace("\r\n", "\n").replace('\n', "~1");
            ed.modify(o.id, "Edit Text", |x| {
                x.text = stored.clone();
                x.props.set("Text", stored.clone());
            });
        }
    }
    let flag = |o: &tr_model::sch::SchObject, k: &str| o.props.flag(k);
    let check = |ui: &mut egui::Ui, ed: &mut tr_edit::SheetEditor, key: &str, label: &str| {
        let v0 = flag(&objs[0], key);
        let same = objs.iter().all(|o| flag(o, key) == v0);
        let mut v = v0 && same;
        let r = ui.add(egui::Checkbox::new(&mut v, label).indeterminate(!same));
        if r.changed() {
            let k = key.to_string();
            ed.modify_many(&ids, &format!("Change {label}"), |x| {
                if v {
                    x.props.set(&k, "T".to_string());
                } else {
                    x.props.remove(&k);
                }
                if k == "IsSolid" {
                    x.solid = v;
                }
            });
        }
    };
    let colour = |ui: &mut egui::Ui,
                  ed: &mut tr_edit::SheetEditor,
                  label: &str,
                  get: &dyn Fn(&tr_model::sch::SchObject) -> u32,
                  set: &dyn Fn(&mut tr_model::sch::SchObject, u32)| {
        let c0 = get(&objs[0]);
        let same = objs.iter().all(|o| get(o) == c0);
        ui.horizontal(|ui| {
            ui.label(label);
            let mut rgb = [
                (c0 & 0xff) as u8,
                ((c0 >> 8) & 0xff) as u8,
                ((c0 >> 16) & 0xff) as u8,
            ];
            let r = ui.color_edit_button_srgb(&mut rgb);
            if !same {
                ui.label("*");
            }
            if r.changed() {
                let bgr = rgb[0] as u32 | (rgb[1] as u32) << 8 | (rgb[2] as u32) << 16;
                ed.modify_many(&ids, &format!("Change {label}"), |x| set(x, bgr));
            }
        });
    };
    colour(
        ui,
        ed,
        "Text Colour",
        &|o| o.props.get_i64("TextColor").unwrap_or(0) as u32,
        &|x, c| x.props.set("TextColor", c.to_string()),
    );
    font_rows(ui, ed, objs, &ids);
    // Alignment (record `Alignment` = the reference tool's horizontal-align enum: absent / 0 = centre, 1 = left,
    // 2 = right – oracle probe A20261109T1123). Index = file value; the list shows Left, Centre, Right.
    const ALIGN: [&str; 3] = ["Centre", "Left", "Right"];
    const ORDER: [usize; 3] = [1, 0, 2];
    let a = |o: &tr_model::sch::SchObject| {
        o.props.get_i64("Alignment").unwrap_or(0).clamp(0, 2) as usize
    };
    let a0 = a(&objs[0]);
    let same_a = objs.iter().all(|o| a(o) == a0);
    ui.horizontal(|ui| {
        ui.label("Alignment");
        let mut picked = None;
        egui::ComboBox::from_id_salt(("ptf_align", ids[0].0))
            .selected_text(if same_a { ALIGN[a0] } else { "*" })
            .show_ui(ui, |ui| {
                for k in ORDER {
                    if ui.selectable_label(same_a && k == a0, ALIGN[k]).clicked() {
                        picked = Some(k);
                    }
                }
            });
        if let Some(k) = picked.filter(|k| !same_a || *k != a0) {
            ed.modify_many(&ids, "Change Alignment", |x| {
                if k == 0 {
                    x.props.remove("Alignment");
                } else {
                    x.props.set("Alignment", k.to_string());
                }
            });
        }
    });
    check(ui, ed, "WordWrap", "Word Wrap");
    check(ui, ed, "ClipToRect", "Clip to Area");
    check(ui, ed, "ShowBorder", "Border");
    const WIDTHS: [&str; 4] = ["Smallest", "Small", "Medium", "Large"];
    let w0 = objs[0].line_width.min(3);
    let same_w = objs.iter().all(|o| o.line_width.min(3) == w0);
    ui.horizontal(|ui| {
        ui.label("Border Width");
        let mut picked = None;
        egui::ComboBox::from_id_salt(("ptf_width", ids[0].0))
            .selected_text(if same_w { WIDTHS[w0 as usize] } else { "*" })
            .show_ui(ui, |ui| {
                for (k, name) in WIDTHS.iter().enumerate() {
                    if ui
                        .selectable_label(same_w && k as u8 == w0, *name)
                        .clicked()
                    {
                        picked = Some(k as u8);
                    }
                }
            });
        if let Some(w) = picked.filter(|w| !same_w || *w != w0) {
            ed.modify_many(&ids, "Change Border Width", |x| x.line_width = w);
        }
    });
    colour(ui, ed, "Border Colour", &|o| o.color, &|x, c| {
        x.color = c;
        x.props.set("Color", c.to_string());
    });
    check(ui, ed, "IsSolid", "Fill");
    colour(ui, ed, "Fill Colour", &|o| o.area_color, &|x, c| {
        x.area_color = c;
        x.props.set("AreaColor", c.to_string());
    });
    // Text Margin: 10 mil units + a 1/100000 fraction in the record
    let m = |o: &tr_model::sch::SchObject| {
        tr_model::units::mil(10.0) * o.props.get_i64("TextMargin").unwrap_or(0)
            + tr_model::units::mil(10.0) * o.props.get_i64("TextMargin_Frac").unwrap_or(0) / 100_000
    };
    let m0 = m(&objs[0]);
    let same_m = objs.iter().all(|o| m(o) == m0);
    ui.horizontal(|ui| {
        ui.label("Text Margin");
        let shown = if same_m {
            format!("{}mil", fmt_num(tr_model::units::to_mil(m0)))
        } else {
            "*".to_string()
        };
        let len = |t: &str| {
            propfield::length_reason(t, tr_model::units::UNITS_PER_MIL).and_then(|v| {
                if v >= 0 {
                    Ok(v)
                } else {
                    Err("must be 0 or more".into())
                }
            })
        };
        if let Some(v) = prop_value(ui, ("ptf_margin", ids[0].0), &shown, "Text Margin", len) {
            let unit = tr_model::units::mil(10.0);
            let (whole, frac) = (v / unit, (v % unit) * 100_000 / unit);
            ed.modify_many(&ids, "Change Text Margin", |x| {
                x.props.set("TextMargin", whole.to_string());
                if frac == 0 {
                    x.props.remove("TextMargin_Frac");
                } else {
                    x.props.set("TextMargin_Frac", frac.to_string());
                }
            });
        }
    });
}

/// Multi-line variant of [`prop_text`]: the edited text is applied when the field is left (Enter inserts a line).
fn prop_field_multi(
    ui: &mut egui::Ui,
    salt: impl std::hash::Hash + std::fmt::Debug,
    value: &str,
) -> Option<String> {
    let id = ui.make_persistent_id(salt);
    let mut buf = ui
        .data(|d| d.get_temp::<String>(id))
        .unwrap_or_else(|| value.to_string());
    let r = ui.add(
        egui::TextEdit::multiline(&mut buf)
            .id(id.with("edit"))
            .desired_rows(3)
            .desired_width(180.0),
    );
    if r.has_focus() || r.changed() || buf != value {
        ui.data_mut(|d| d.insert_temp(id, buf.clone()));
    }
    if r.lost_focus() {
        ui.data_mut(|d| d.remove::<String>(id));
        if buf != value {
            return Some(buf);
        }
    }
    None
}

/// Component rows of the schematic Properties grid (owner click-test #4 item 2): Rotation, Mirrored, Designator
/// (+ visible), Comment (+ visible), Description, Library reference, part of a multi-part component. Each change =
/// one undo step.
/// Pin rows of the Properties grid (owner click-test #4 item 2, library editor): Designator (pin number), Name,
/// Electrical Type, Pin Length (any unit, 10 mil grid – the SchLib pin record holds whole 10 mil steps), Show Name /
/// Show Designator; each change one undo step.
pub(crate) fn pin_properties(
    ui: &mut egui::Ui,
    ed: &mut tr_edit::SheetEditor,
    o: &tr_model::sch::SchObject,
) {
    use tr_model::sch::PinElectrical as E;
    ui.label("Designator");
    if let Some(t) = prop_text(ui, ("pin_des", o.id.0), &o.text) {
        ed.modify(o.id, "Change Pin Designator", |x| x.text = t.clone());
    }
    ui.end_row();
    ui.label("Name");
    if let Some(t) = prop_text(ui, ("pin_name", o.id.0), &o.name) {
        ed.modify(o.id, "Change Pin Name", |x| x.name = t.clone());
    }
    ui.end_row();
    pin_place::rotation_row(ui, ed, o);
    ui.label("Electrical Type");
    let cur = o.electrical.unwrap_or(E::Passive);
    let names = [
        (E::Input, "Input"),
        (E::Io, "I/O"),
        (E::Output, "Output"),
        (E::OpenCollector, "Open Collector"),
        (E::Passive, "Passive"),
        (E::HiZ, "HiZ"),
        (E::OpenEmitter, "Open Emitter"),
        (E::Power, "Power"),
    ];
    let mut pick = cur;
    egui::ComboBox::from_id_salt(("pin_el", o.id.0))
        .selected_text(
            names
                .iter()
                .find(|n| n.0 == cur)
                .map(|n| n.1)
                .unwrap_or("Passive"),
        )
        .show_ui(ui, |ui| {
            for (e, n) in names {
                ui.selectable_value(&mut pick, e, n);
            }
        });
    if pick != cur {
        ed.modify(o.id, "Change Electrical Type", |x| {
            x.electrical = Some(pick)
        });
    }
    ui.end_row();
    ui.label("Pin Length");
    let fmt = format!("{}mil", fmt_num(tr_model::units::to_mil(o.pin_length)));
    let len = |t: &str| propfield::length_reason(t, tr_model::units::UNITS_PER_MIL);
    if let Some(v) = prop_value(ui, ("pin_len", o.id.0), &fmt, "Pin Length", len) {
        let step = tr_model::units::mil(10.0);
        let v = ((v as f64 / step as f64).round() as i64).max(1) * step;
        if v != o.pin_length {
            ed.modify(o.id, "Change Pin Length", |x| x.pin_length = v);
        }
    }
    ui.end_row();
    for (label, on) in [
        ("Show Name", o.show_name),
        ("Show Designator", o.show_designator),
    ] {
        ui.label("");
        let mut v = on;
        if ui.checkbox(&mut v, label).changed() {
            let name = label == "Show Name";
            ed.modify(o.id, label, move |x| {
                if name {
                    x.show_name = v;
                } else {
                    x.show_designator = v;
                }
            });
        }
        ui.end_row();
    }
}

pub(crate) fn component_properties(
    ui: &mut egui::Ui,
    ed: &mut tr_edit::SheetEditor,
    o: &tr_model::sch::SchObject,
) {
    ui.label("Rotation");
    let mut rot = o.orientation & 3;
    egui::ComboBox::from_id_salt(("prot", o.id.0))
        .selected_text(format!("{} Degrees", rot as u32 * 90))
        .show_ui(ui, |ui| {
            for k in 0..4u8 {
                ui.selectable_value(&mut rot, k, format!("{} Degrees", k as u32 * 90));
            }
        });
    if rot != o.orientation & 3 {
        ed.rotate_quarters(
            &[o.id],
            o.location,
            (rot + 4 - (o.orientation & 3)) % 4,
            "Rotate",
        );
    }
    ui.end_row();
    ui.label("Mirrored");
    let mut m = o.mirrored;
    if ui.checkbox(&mut m, "").changed() {
        ed.mirror(&[o.id], o.location, true, "Mirror X");
    }
    ui.end_row();
    let child = |kind: SchKindAlias, name: Option<&str>| {
        ed.sheet
            .children(o.id)
            .find(|c| {
                !c.deleted && c.kind == kind && name.is_none_or(|n| c.name.eq_ignore_ascii_case(n))
            })
            .cloned()
    };
    let texts = [
        ("Designator", child(SchKindAlias::Designator, None)),
        ("Comment", child(SchKindAlias::Parameter, Some("Comment"))),
    ];
    for (label, found) in texts {
        ui.label(label);
        match found {
            Some(c) if c.kind == SchKindAlias::Parameter => params_grid::comment_cell(ui, ed, &c),
            Some(c) => {
                ui.horizontal(|ui| {
                    if let Some(t) = prop_text(ui, ("ptxt", c.id.0), &c.text) {
                        ed.modify(c.id, &format!("Change {label}"), |x| x.text = t.clone());
                    }
                    let mut vis = !c.hidden;
                    if ui.checkbox(&mut vis, "Visible").changed() {
                        ed.modify(
                            c.id,
                            &format!("{} {label}", if vis { "Show" } else { "Hide" }),
                            |x| x.hidden = !vis,
                        );
                    }
                });
            }
            None => {
                ui.label("–");
            }
        }
        ui.end_row();
    }
    ui.label("Description");
    let desc = o
        .props
        .get("ComponentDescription")
        .unwrap_or("")
        .to_string();
    if let Some(t) = prop_text(ui, ("pdesc", o.id.0), &desc) {
        ed.modify(o.id, "Change Description", |x| {
            if t.is_empty() {
                x.props.remove("ComponentDescription");
            } else {
                x.props.set("ComponentDescription", t.clone());
            }
        });
    }
    ui.end_row();
    ui.label("Library reference");
    ui.label(&o.name);
    ui.end_row();
    // the footprint the part goes to the board with: the name of its current PCB model (Q-050 – the property that
    // Design › Update Schematics takes back from a board); a part without a PCB model shows "–"
    ui.label("Footprint");
    // read and written through place.rs – a caller without a pointer (the MCP tool set_footprint) does the same
    match place::current_footprint(&ed.sheet, o.id) {
        Some((_, name)) => {
            if let Some(t) = prop_text(ui, ("pfoot", o.id.0), &name) {
                place::change_footprint(ed, o.id, &t);
            }
        }
        None => {
            ui.label("–")
                .on_hover_text("The part has no PCB footprint model");
        }
    }
    ui.end_row();
    if o.part_count > 2 {
        // PartCount is stored as parts + 1; Q-015: the drop-down picks the part this symbol shows (one undo step)
        let (n, cur) = (o.part_count - 1, o.current_part.max(1));
        ui.label("Part");
        let pick = part_combo(ui, ("ppart", o.id.0), n, cur);
        if pick != cur {
            ed.modify(o.id, "Change Part", |x| x.current_part = pick);
        }
        ui.end_row();
    }
}

/// Properties › Part: `Part AA` (`Part 27` with a numeric suffix style), then `of Parts 60` (measured, Q-305; the
/// texts of the open list are UNVERIFIED). Returns the picked part, `cur` when nothing was picked.
pub(crate) fn part_combo(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    n: i32,
    cur: i32,
) -> i32 {
    let text = |k| {
        let style = tr_model::sch::part_suffix_style();
        format!("Part {}", tr_model::sch::part_name_in(k, style))
    };
    let mut pick = cur;
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt(id)
            .width(64.0)
            .selected_text(text(cur))
            .show_ui(ui, |ui| {
                for k in 1..=n {
                    ui.selectable_value(&mut pick, k, text(k));
                }
            });
        ui.label(format!("of Parts {n}"));
    });
    pick
}

/// Properties of a Parameter Set directive (QUEUE Q-054): its Label and what it gives the net it touches – Net
/// Class Name, Differential Pair, Diff. Pair Class Name. Each is a parameter of the directive (`ClassName`,
/// `DifferentialPair`, `DifferentialPairClassName`): typing a name adds / changes the parameter, an empty field
/// removes it; the table below lists every parameter. One undo step per change. A field is read-only while the value
/// of its parameter is locked in one of the directives (the table unlocks it).
pub(crate) fn directive_properties(
    ui: &mut egui::Ui,
    ed: &mut tr_edit::SheetEditor,
    objs: &[tr_model::sch::SchObject],
) {
    // QUEUE Q-171: one directive or several (a multi-selection shows "*" for differing values; each change is ONE
    // undo step for all of them)
    if objs.is_empty() {
        return;
    }
    let ids: Vec<tr_model::sch::SchId> = objs.iter().map(|o| o.id).collect();
    let salt = (ids[0].0, ids.len());
    let child = |ed: &tr_edit::SheetEditor,
                 o: &tr_model::sch::SchObject,
                 name: &str|
     -> Option<tr_model::sch::SchObject> {
        ed.sheet
            .children(o.id)
            .find(|c| {
                !c.deleted && c.kind == SchKindAlias::Parameter && c.name.eq_ignore_ascii_case(name)
            })
            .cloned()
    };
    let shown = |vals: &[String]| -> String {
        if vals.iter().all(|v| *v == vals[0]) {
            vals[0].clone()
        } else {
            "*".to_string()
        }
    };
    let locked = |have: &[Option<tr_model::sch::SchObject>]| {
        have.iter().flatten().find(|c| c.value_locked()).cloned()
    };
    ui.separator();
    inspector_section(ui, "DIRECTIVE");
    egui::Grid::new(("sch_directive", salt))
        .num_columns(2)
        .show(ui, |ui| {
            ui.label("Label");
            let names: Vec<String> = objs.iter().map(|o| o.name.clone()).collect();
            let cur = shown(&names);
            if let Some(Some(t)) = prop_value(ui, ("pdl", salt), &cur, "Label", |t| propfield::text_of_many(t, objs.len() > 1, TextLimits::CLASS_NAME)) {
                    ed.modify_many(&ids, "Edit Label", |x| {
                        x.name = t.clone();
                        x.props.set("Name", t.clone());
                    });
            }
            ui.end_row();
            for (label, key, s) in [
                ("Net Class Name", place::DIRECTIVE_NET_CLASS, "pdn"),
                ("Diff. Pair Class Name", place::DIRECTIVE_PAIR_CLASS, "pdc"),
            ] {
                let have: Vec<Option<tr_model::sch::SchObject>> =
                    objs.iter().map(|o| child(ed, o, key)).collect();
                ui.label(label);
                let vals: Vec<String> = have
                    .iter()
                    .map(|c| c.as_ref().map(|c| c.text.clone()).unwrap_or_default())
                    .collect();
                let cur = shown(&vals);
                if let Some(c) = locked(&have) {
                    crate::params_grid::read_only_value(ui, &cur, &c);
                } else if let Some(Some(t)) = prop_value(ui, (s, salt), &cur, label, |t| propfield::text_of_many(t.trim(), objs.len() > 1, TextLimits::CLASS_NAME)) {
                        let mut changed = Vec::new();
                        let mut added = Vec::new();
                        for (o, c) in objs.iter().zip(&have) {
                            match (c, t.is_empty()) {
                                (Some(c), true) => {
                                    let mut n = c.clone();
                                    n.deleted = true;
                                    changed.push(n);
                                }
                                (Some(c), false) => {
                                    let mut n = c.clone();
                                    n.text = t.clone();
                                    changed.push(n);
                                }
                                (None, false) => added.push(tr_io_refeda::schdoc::new::parameter(
                                    o.id, o.location, key, &t,
                                )),
                                (None, true) => {}
                            }
                        }
                        let what = if t.is_empty() {
                            "Remove"
                        } else if have.iter().all(Option::is_none) {
                            "Add"
                        } else {
                            "Change"
                        };
                        ed.change_and_add(changed, added, &format!("{what} {label}"));
                }
                ui.end_row();
            }
            let pairs: Vec<Option<tr_model::sch::SchObject>> = objs
                .iter()
                .map(|o| child(ed, o, place::DIRECTIVE_PAIR))
                .collect();
            let is_on = |c: &Option<tr_model::sch::SchObject>| {
                c.as_ref()
                    .is_some_and(|c| c.text.trim().eq_ignore_ascii_case("true"))
            };
            let all_on = pairs.iter().all(is_on);
            let mixed = !all_on && pairs.iter().any(is_on);
            let mut on = all_on;
            ui.label("Differential Pair");
            let lock = locked(&pairs);
            let half = egui::Checkbox::new(&mut on, "Half of a differential pair").indeterminate(mixed);
            let mut half = ui.add_enabled(lock.is_none(), half);
            if let Some(c) = &lock {
                half = half.on_disabled_hover_text(crate::params_grid::read_only_hint(c));
            }
            if half
                .on_hover_text(
                    "Two nets named alike with the suffixes _P / _N (or the project's own) that both carry this \
                     become a differential pair on the board at Design › Update PCB Document.",
                )
                .changed()
            {
                let mut changed = Vec::new();
                let mut added = Vec::new();
                for (o, c) in objs.iter().zip(&pairs) {
                    match (c, on) {
                        (Some(c), true) => {
                            let mut n = c.clone();
                            n.text = "True".into();
                            changed.push(n);
                        }
                        (Some(c), false) => {
                            let mut n = c.clone();
                            n.deleted = true;
                            changed.push(n);
                        }
                        (None, true) => added.push(tr_io_refeda::schdoc::new::parameter(
                            o.id,
                            o.location,
                            place::DIRECTIVE_PAIR,
                            "True",
                        )),
                        (None, false) => {}
                    }
                }
                let label = if on {
                    "Set Differential Pair"
                } else {
                    "Clear Differential Pair"
                };
                ed.change_and_add(changed, added, label);
            }
            ui.end_row();
        });
}

/// Display name of a sheet object: its kind, except an Off Sheet Connector, which the file stores as a power port.
pub(crate) fn object_kind_name(o: &tr_model::sch::SchObject) -> String {
    if o.is_off_sheet_connector() {
        tr_conn::off_sheet::KIND.to_string()
    } else {
        crate::kind_name(o.kind)
    }
}

/// Properties › Style of one or more power ports (QUEUE Q-056): one undo step for all, mixed styles show "*". The
/// record keeps `Style` (a missing key reads as 0 = Circle). Off Sheet Connectors have two styles of their own (QUEUE
/// Q-400): Left (0, also shown for the stored values the reference draws that way) and Right (1). A selection of both
/// kinds has no common style.
pub(crate) fn power_port_properties(
    ui: &mut egui::Ui,
    ed: &mut tr_edit::SheetEditor,
    objs: &[tr_model::sch::SchObject],
) {
    let Some(first) = objs.first() else {
        return;
    };
    let connector = first.is_off_sheet_connector();
    if objs.iter().any(|o| o.is_off_sheet_connector() != connector) {
        return;
    }
    let shown = |o: &tr_model::sch::SchObject| {
        if connector {
            tr_render::off_sheet::drawn_style(o.style).0
        } else {
            o.style
        }
    };
    let cur = shown(first);
    let same = objs.iter().all(|o| shown(o) == cur);
    let ids: Vec<tr_model::sch::SchId> = objs.iter().map(|o| o.id).collect();
    ui.horizontal(|ui| {
        ui.label("Style");
        let id = ("pstyle", first.id.0, objs.len());
        let mixed = (!same).then_some("*");
        let picked = if connector {
            style_combo(ui, id, cur, mixed, &tr_render::off_sheet::STYLES)
        } else {
            style_combo(ui, id, cur, mixed, &tr_render::power::STYLES)
        };
        if let Some(st) = picked {
            ed.modify_many(&ids, "Change Style", |x| {
                x.style = st;
                if connector && st == 0 {
                    x.props.remove("Style"); // the reference stores Left without the key
                } else {
                    x.props.set("Style", st.to_string());
                }
            });
        }
    });
}

/// Style drop-down of a power port (QUEUE Q-056): the 11 styles in the reference's list order; `Some(style)` when the
/// user picked another one. An unknown stored ordinal (e.g. Custom from an import) shows as "Custom (<n>)".
pub(crate) fn power_style_combo(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    cur: i32,
) -> Option<i32> {
    style_combo(ui, id, cur, None, &tr_render::power::STYLES)
}

/// Style drop-down of an Off Sheet Connector (QUEUE Q-400).
pub(crate) fn off_sheet_style_combo(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    cur: i32,
) -> Option<i32> {
    style_combo(ui, id, cur, None, &tr_render::off_sheet::STYLES)
}

/// [`power_style_combo`] over any list of styles, with the shown text overridden (`Some("*")` for a multi-selection
/// with mixed styles).
fn style_combo(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    cur: i32,
    shown: Option<&str>,
    styles: &[(i32, &'static str)],
) -> Option<i32> {
    // with an overridden text (mixed styles) every pick applies, also the first object's own style
    let any = shown.is_some();
    let shown = shown.map(str::to_string).unwrap_or_else(|| {
        styles
            .iter()
            .find(|(st, _)| *st == cur)
            .map(|(_, name)| name.to_string())
            .unwrap_or_else(|| format!("Custom ({cur})"))
    });
    let mut picked = None;
    // tall enough for all 11 power styles without scrolling
    egui::ComboBox::from_id_salt(id)
        .selected_text(shown)
        .height(400.0)
        .show_ui(ui, |ui| {
            for (st, name) in styles {
                if ui.selectable_label(*st == cur && !any, *name).clicked() && (*st != cur || any) {
                    picked = Some(*st);
                }
            }
        });
    picked
}
