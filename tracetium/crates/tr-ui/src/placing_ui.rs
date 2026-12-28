//! Properties panel while an object is being placed (Tab): sheet objects, parts and board objects.
//! A module of its own (G22 / G23 split of lib.rs).
use super::*;

/// Properties of the sheet net label / port / power port / text string being placed while the placement is paused by
/// Tab (UX baseline gap 17 slice 2): the name / text (and the power port orientation); Resume (or Tab) continues.
/// Returns false for tools without a paused panel.
pub fn placement_sheet_ui(
    ui: &mut egui::Ui,
    d: &mut SheetPlaceDefaults,
    tool: &mut Tool,
    count: u32,
    paused: &mut bool,
) -> bool {
    if let Tool::BusEntry(o) = tool {
        // gap 17 slice 7: the bus entry on the cursor – Rotation (Space / Shift+Space turn it too)
        ui.strong("Bus Entry");
        inspector_section(ui, "PLACEMENT · PAUSED (Tab resumes)");
        egui::Grid::new("place_bentry_props")
            .num_columns(2)
            .show(ui, |ui| {
                ui.label("Rotation");
                let names = ["0", "90", "180", "270"];
                egui::ComboBox::from_id_salt("pl_be_rot")
                    .selected_text(names[(*o % 4) as usize])
                    .show_ui(ui, |ui| {
                        for (k, nm) in names.iter().enumerate() {
                            ui.selectable_value(o, k as u8, *nm);
                        }
                    });
                ui.end_row();
            });
        ui.add_space(6.0);
        if ui.button("Resume placement").clicked() {
            *paused = false;
        }
        return true;
    }
    if let Tool::Pin(o) = tool {
        // Q-010: library Place › Pin – Designator / Name (typed values count up), Pin Length, Rotation (Space too);
        // `count` = the highest numeric pin designator of the component (the automatic designator is count + 1)
        ui.strong("Pin");
        inspector_section(ui, "PLACEMENT · PAUSED (Tab resumes)");
        let des = d.pin_designator.clone().unwrap_or(count.to_string());
        let name = d.pin_name.clone().unwrap_or_else(|| des.clone());
        egui::Grid::new("place_pin_props")
            .num_columns(2)
            .show(ui, |ui| {
                ui.label("Designator");
                if let Some(t) = prop_value(ui, "pl_pin_des", &des, "Designator", |t| {
                    text_reason(t.trim(), TextLimits::NAME)
                }) {
                    d.pin_designator = Some(t);
                }
                ui.end_row();
                ui.label("Name");
                if let Some(t) = prop_value(ui, "pl_pin_name", &name, "Name", |t| {
                    text_reason(t.trim(), TextLimits::NAME)
                }) {
                    d.pin_name = Some(t);
                }
                ui.end_row();
                pin_place::paused_rows(ui, d);
                ui.label("Pin Length");
                let cur = format!("{}mil", fmt_num(tr_model::units::to_mil(d.pin_length)));
                if let Some(v) = prop_value(
                    ui,
                    "pl_pin_len",
                    &cur,
                    "Pin Length",
                    propfield::pin_length_reason,
                ) {
                    d.pin_length = v;
                }
                ui.end_row();
                ui.label("Rotation");
                let names = ["0", "90", "180", "270"];
                egui::ComboBox::from_id_salt("pl_pin_rot")
                    .selected_text(names[(*o % 4) as usize])
                    .show_ui(ui, |ui| {
                        for (k, nm) in names.iter().enumerate() {
                            ui.selectable_value(o, k as u8, *nm);
                        }
                    });
                ui.end_row();
            });
        ui.add_space(6.0);
        if ui.button("Resume placement").clicked() {
            *paused = false;
        }
        return true;
    }
    if placement_sheet_extra_ui(ui, d, tool, count) {
        ui.add_space(6.0);
        if ui.button("Resume placement").clicked() {
            *paused = false;
        }
        return true;
    }
    let (title, field) = match tool {
        Tool::NetLabel => ("Net Label", "Net Name"),
        Tool::Port => ("Port", "Name"),
        Tool::PowerPort(_) => ("Power Port", "Name"),
        Tool::OffSheet(_) => (tr_conn::off_sheet::KIND, "Name"),
        Tool::Text => ("Text", "Text"),
        _ => return false,
    };
    ui.strong(title);
    inspector_section(ui, "PLACEMENT · PAUSED (Tab resumes)");
    let n = count + 1;
    let cur = match tool {
        Tool::NetLabel => d.net_label.clone().unwrap_or(format!("NetLabel{n}")),
        Tool::Port => d.port.clone().unwrap_or(format!("Port{n}")),
        Tool::PowerPort(_) => d.power_port.clone(),
        Tool::OffSheet(_) => d.off_sheet.clone().unwrap_or(format!("OffSheet{n}")),
        _ => d.text.clone(),
    };
    egui::Grid::new("place_sheet_props")
        .num_columns(2)
        .show(ui, |ui| {
            ui.label(field);
            if let Some(t) = prop_value(ui, ("pl_sch", title), &cur, field, |t| {
                text_reason(t.trim(), TextLimits::STRING.on_sheet())
            }) {
                match tool {
                    Tool::NetLabel => d.net_label = Some(t),
                    Tool::Port => d.port = Some(t),
                    Tool::PowerPort(_) => d.power_port = t,
                    Tool::OffSheet(_) => d.off_sheet = Some(t),
                    _ => d.text = t,
                }
            }
            ui.end_row();
            let connector = matches!(tool, Tool::OffSheet(_));
            if let Tool::PowerPort(o) | Tool::OffSheet(o) = tool {
                ui.label("Style");
                if connector {
                    let id = "pl_os_style";
                    if let Some(st) = off_sheet_style_combo(ui, id, d.off_sheet_style) {
                        d.off_sheet_style = st;
                    }
                } else if let Some(st) = power_style_combo(ui, "pl_pp_style", d.power_style) {
                    d.power_style = st;
                }
                ui.end_row();
                ui.label("Rotation");
                let names = ["0", "90", "180", "270"];
                egui::ComboBox::from_id_salt("pl_pp_rot")
                    .selected_text(names[(*o % 4) as usize])
                    .show_ui(ui, |ui| {
                        for (k, nm) in names.iter().enumerate() {
                            ui.selectable_value(o, k as u8, *nm);
                        }
                    });
                ui.end_row();
            }
        });
    ui.add_space(6.0);
    if ui.button("Resume placement").clicked() {
        *paused = false;
    }
    true
}

/// Paused Properties of sheet Place › Wire / Bus (Width), Place › Sheet Symbol (Designator, File Name) and Place ›
/// Text Frame (Text) – UX baseline gap 17 [UX-BASE placement Tab] slice 6. Returns false for other tools.
fn placement_sheet_extra_ui(
    ui: &mut egui::Ui,
    d: &mut SheetPlaceDefaults,
    tool: &Tool,
    count: u32,
) -> bool {
    const WIDTHS: [&str; 4] = ["Smallest", "Small", "Medium", "Large"];
    match tool {
        Tool::Wire(_) | Tool::Bus(_) => {
            let bus = matches!(tool, Tool::Bus(_));
            ui.strong(if bus { "Bus" } else { "Wire" });
            inspector_section(ui, "PLACEMENT · PAUSED (Tab resumes)");
            let w = if bus {
                &mut d.bus_width
            } else {
                &mut d.wire_width
            };
            egui::Grid::new("place_wire_props")
                .num_columns(2)
                .show(ui, |ui| {
                    ui.label("Width");
                    egui::ComboBox::from_id_salt("pl_wire_w")
                        .selected_text(WIDTHS[(*w).min(3) as usize])
                        .show_ui(ui, |ui| {
                            for (k, nm) in WIDTHS.iter().enumerate() {
                                ui.selectable_value(w, k as u8, *nm);
                            }
                        });
                    ui.end_row();
                });
            true
        }
        Tool::SheetEntry => {
            ui.strong("Sheet Entry");
            inspector_section(ui, "PLACEMENT · PAUSED (Tab resumes)");
            let cur = d.entry.clone().unwrap_or(format!("Entry{}", count + 1));
            egui::Grid::new("place_entry_props")
                .num_columns(2)
                .show(ui, |ui| {
                    ui.label("Name");
                    if let Some(t) = prop_value(ui, ("pl_sch", "Sheet Entry"), &cur, "Name", |t| {
                        text_reason(t.trim(), TextLimits::STRING.on_sheet())
                    }) {
                        d.entry = Some(t);
                    }
                    ui.end_row();
                    ui.label("I/O Type");
                    egui::ComboBox::from_id_salt("pl_entry_io")
                        .selected_text(place::ENTRY_IO_TYPES[(d.entry_io.min(3)) as usize])
                        .show_ui(ui, |ui| {
                            for (k, nm) in place::ENTRY_IO_TYPES.iter().enumerate() {
                                ui.selectable_value(&mut d.entry_io, k as u8, *nm);
                            }
                        });
                    ui.end_row();
                });
            true
        }
        Tool::SheetSymbol(_) => {
            ui.strong("Sheet Symbol");
            inspector_section(ui, "PLACEMENT · PAUSED (Tab resumes)");
            let n = count + 1;
            let name = d.sheet_name.clone().unwrap_or(format!("Sheet{n}"));
            let file = d.sheet_file.clone().unwrap_or(format!("{name}.SchDoc"));
            egui::Grid::new("place_sheet_sym_props")
                .num_columns(2)
                .show(ui, |ui| {
                    ui.label("Designator");
                    if let Some(t) = prop_value(ui, "pl_shs_name", &name, "Designator", |t| {
                        text_reason(t.trim(), TextLimits::NAME)
                    }) {
                        d.sheet_name = Some(t);
                    }
                    ui.end_row();
                    ui.label("File Name");
                    if let Some(t) = prop_value(ui, "pl_shs_file", &file, "File Name", |t| {
                        text_reason(t.trim(), TextLimits::NAME)
                    }) {
                        d.sheet_file = Some(t);
                    }
                    ui.end_row();
                });
            true
        }
        Tool::CompileMask(_) => {
            // Q-119: the next compile mask – Collapsed, Border and Fill colours (kept like the other defaults)
            ui.strong("Compile Mask");
            inspector_section(ui, "PLACEMENT · PAUSED (Tab resumes)");
            egui::Grid::new("place_cmask_props")
                .num_columns(2)
                .show(ui, |ui| {
                    ui.label("State");
                    ui.checkbox(&mut d.mask_collapsed, "Collapsed (placed disabled)");
                    ui.end_row();
                    for (label, c) in [
                        ("Border Colour", &mut d.mask_border_color),
                        ("Fill Colour", &mut d.mask_fill_color),
                    ] {
                        ui.label(label);
                        let mut rgb = refeda_color_rgb(*c);
                        if ui.color_edit_button_srgb(&mut rgb).changed() {
                            *c = rgb_refeda_color(rgb);
                        }
                        ui.end_row();
                    }
                });
            true
        }
        Tool::TextFrame(_) => {
            ui.strong("Text Frame");
            inspector_section(ui, "PLACEMENT · PAUSED (Tab resumes)");
            let cur = d
                .text_frame
                .clone()
                .unwrap_or_else(|| tr_io_refeda::schdoc::new::DEFAULT_TEXT_FRAME_TEXT.to_string());
            egui::Grid::new("place_tframe_props")
                .num_columns(2)
                .show(ui, |ui| {
                    ui.label("Text");
                    if let Some(t) = prop_value(ui, "pl_tframe_text", &cur, "Text", |t| {
                        text_reason(t.trim(), TextLimits::TEXT_FRAME)
                            .and_then(|_| text_reason(t, TextLimits::TEXT_FRAME))
                    }) {
                        d.text_frame = Some(t);
                    }
                    ui.end_row();
                });
            true
        }
        Tool::SchLine(..)
        | Tool::SchPolygon(_)
        | Tool::SchRect(_)
        | Tool::SchEllipse(..)
        | Tool::SchArc(..) => {
            let Some(k) = draw_tool_index(tool) else {
                return false;
            };
            ui.strong(["Line", "Polygon", "Rectangle", "Ellipse", "Arc"][k]);
            inspector_section(ui, "PLACEMENT · PAUSED (Tab resumes)");
            egui::Grid::new("place_draw_props")
                .num_columns(2)
                .show(ui, |ui| {
                    ui.label(if (1..=3).contains(&k) {
                        "Border Width"
                    } else {
                        "Width"
                    });
                    let w = &mut d.draw_width[k];
                    egui::ComboBox::from_id_salt("pl_draw_w")
                        .selected_text(WIDTHS[(*w).min(3) as usize])
                        .show_ui(ui, |ui| {
                            for (j, nm) in WIDTHS.iter().enumerate() {
                                ui.selectable_value(w, j as u8, *nm);
                            }
                        });
                    ui.end_row();
                    if (1..=3).contains(&k) {
                        ui.label("Fill");
                        ui.checkbox(&mut d.draw_solid[k - 1], "Filled");
                        ui.end_row();
                    }
                });
            true
        }
        Tool::LibLine(_) | Tool::LibRect(_) => {
            // Q-010: library Place › Line / Rectangle – Width (Border Width) and the rectangle's fill
            let rect = matches!(tool, Tool::LibRect(_));
            ui.strong(if rect { "Rectangle" } else { "Line" });
            inspector_section(ui, "PLACEMENT · PAUSED (Tab resumes)");
            egui::Grid::new("place_lib_props")
                .num_columns(2)
                .show(ui, |ui| {
                    ui.label(if rect { "Border Width" } else { "Width" });
                    let w = &mut d.lib_width[usize::from(rect)];
                    egui::ComboBox::from_id_salt("pl_lib_w")
                        .selected_text(WIDTHS[(*w).min(3) as usize])
                        .show_ui(ui, |ui| {
                            for (j, nm) in WIDTHS.iter().enumerate() {
                                ui.selectable_value(w, j as u8, *nm);
                            }
                        });
                    ui.end_row();
                    if rect {
                        ui.label("Fill");
                        ui.checkbox(&mut d.lib_rect_solid, "Filled");
                        ui.end_row();
                    }
                });
            true
        }
        Tool::Directive(pair, _) => {
            // Q-054: Place › Directives › Parameter Set / Differential Pair – the class names the next directive
            // carries (blank = none; they can be added in Properties afterwards)
            ui.strong(if *pair {
                "Differential Pair"
            } else {
                "Parameter Set"
            });
            inspector_section(ui, "PLACEMENT · PAUSED (Tab resumes)");
            egui::Grid::new("place_directive_props")
                .num_columns(2)
                .show(ui, |ui| {
                    ui.label("Net Class Name");
                    if let Some(t) = prop_value(
                        ui,
                        "pl_dir_class",
                        &d.directive_net_class,
                        "Net Class Name",
                        |t| text_reason(t, TextLimits::CLASS_NAME),
                    ) {
                        d.directive_net_class = t.trim().to_string();
                    }
                    ui.end_row();
                    if *pair {
                        ui.label("Diff. Pair Class Name");
                        if let Some(t) = prop_value(
                            ui,
                            "pl_dir_pair",
                            &d.directive_pair_class,
                            "Diff. Pair Class Name",
                            |t| text_reason(t, TextLimits::CLASS_NAME),
                        ) {
                            d.directive_pair_class = t.trim().to_string();
                        }
                        ui.end_row();
                    }
                });
            true
        }
        Tool::Junction | Tool::NoErc => {
            // Q-010: Place › Junction / Generic No ERC – Color (and No ERC Suppress All Violations)
            let erc = matches!(tool, Tool::NoErc);
            ui.strong(if erc { "Generic No ERC" } else { "Junction" });
            inspector_section(ui, "PLACEMENT · PAUSED (Tab resumes)");
            egui::Grid::new("place_junc_props")
                .num_columns(2)
                .show(ui, |ui| {
                    ui.label("Color");
                    let c = if erc {
                        &mut d.no_erc_color
                    } else {
                        &mut d.junction_color
                    };
                    let mut rgb = refeda_color_rgb(*c);
                    if egui::color_picker::color_edit_button_srgb(ui, &mut rgb).changed() {
                        *c = rgb_refeda_color(rgb);
                    }
                    ui.end_row();
                    if erc {
                        ui.label("Suppress All");
                        ui.checkbox(&mut d.no_erc_suppress_all, "Suppress All Violations");
                        ui.end_row();
                        // Symbol style (Q-027), the values the corpus stores
                        ui.label("Symbol");
                        egui::ComboBox::from_id_salt("place_noerc_symbol")
                            .selected_text(d.no_erc_symbol.clone())
                            .show_ui(ui, |ui| {
                                for sym in place::NO_ERC_SYMBOLS {
                                    if ui.selectable_label(d.no_erc_symbol == sym, sym).clicked() {
                                        d.no_erc_symbol = sym.to_string();
                                    }
                                }
                            });
                        ui.end_row();
                    }
                });
            true
        }
        _ => false,
    }
}

/// Properties of the library part being placed while Place › Part is paused by Tab (UX baseline gap 17
/// [UX-BASE placement Tab] slice 4): Design Item (read-only), Designator and – when the library part has one – the
/// Comment parameter; edits change the part on the cursor (every later copy uses them; a designator ending in a number
/// counts up per placement). Resume (or Tab) continues.
pub fn placement_part_ui(
    ui: &mut egui::Ui,
    name: &str,
    clip: &mut [tr_model::sch::SchObject],
    paused: &mut bool,
) {
    use tr_model::sch::SchKind;
    ui.strong("Part");
    inspector_section(ui, "PLACEMENT · PAUSED (Tab resumes)");
    egui::Grid::new("place_part_props")
        .num_columns(2)
        .show(ui, |ui| {
            ui.label("Design Item");
            ui.label(name);
            ui.end_row();
            if let Some(d) = clip.iter_mut().find(|o| o.kind == SchKind::Designator) {
                ui.label("Designator");
                if let Some(t) = prop_value(ui, "pl_part_des", &d.text, "Designator", |t| {
                    text_reason(t.trim(), TextLimits::NAME)
                }) {
                    d.text = t;
                    d.touch();
                }
                ui.end_row();
            }
            // Q-015: which part of a multi-part component is on the cursor (PartCount = parts + 1)
            if let Some((c, kids)) = clip
                .split_first()
                .filter(|(c, _)| c.kind == SchKind::Component && c.part_count > 2)
            {
                ui.label("Part");
                let cur = c.current_part.max(1);
                let pick = crate::part_properties::part_combo(ui, "pl_part_part", c, kids.iter());
                if let Some(pick) = pick.filter(|p| *p != cur) {
                    set_clip_part(clip, pick);
                }
                ui.end_row();
            }
            match clip
                .iter_mut()
                .find(|o| o.kind == SchKind::Parameter && o.name.eq_ignore_ascii_case("Comment"))
            {
                Some(c) => {
                    ui.label("Comment");
                    if let Some(t) = prop_value(ui, "pl_part_cmt", &c.text, "Comment", |t| {
                        text_reason(t.trim(), TextLimits::NAME)
                    }) {
                        c.text = t;
                        c.touch();
                    }
                    ui.end_row();
                }
                None => {
                    ui.label("Comment");
                    ui.weak("— (none in the library part)");
                    ui.end_row();
                }
            }
            // gap 17 slice 8: Rotation / Mirrored of the part on the cursor (Space / Shift+Space / X / Y do the same)
            if let Some(first) = clip.first() {
                let (cur, mir) = (first.orientation % 4, first.mirrored);
                let names = ["0", "90", "180", "270"];
                ui.label("Rotation");
                let mut pick = cur;
                egui::ComboBox::from_id_salt("pl_part_rot")
                    .selected_text(names[cur as usize])
                    .show_ui(ui, |ui| {
                        for (k, nm) in names.iter().enumerate() {
                            ui.selectable_value(&mut pick, k as u8, *nm);
                        }
                    });
                ui.end_row();
                if pick != cur {
                    turn_clip(clip, (pick + 4 - cur) % 4);
                }
                ui.label("Mirror");
                let mut m = mir;
                if ui.checkbox(&mut m, "Mirrored").changed() {
                    mirror_clip(clip, true);
                }
                ui.end_row();
            }
        });
    ui.add_space(6.0);
    if ui.button("Resume placement").clicked() {
        *paused = false;
    }
}

/// Properties of the board string being placed while the placement is paused by Tab (UX baseline gap 17
/// [UX-BASE placement Tab]): Text, Text Height, Stroke Width, Rotation, Mirrored – the values become the defaults of
/// every later string; Resume (or Tab) continues the placement.
pub fn placement_string_ui(
    ui: &mut egui::Ui,
    d: &mut BoardStringDefaults,
    rot: &mut f64,
    mir: &mut bool,
    paused: &mut bool,
) {
    ui.strong("String");
    inspector_section(ui, "PLACEMENT · PAUSED (Tab resumes)");
    let mm_text = |c: tr_model::Coord| {
        let s = format!("{:.4}", tr_model::units::to_mm(c));
        let s = s.trim_end_matches('0').trim_end_matches('.');
        format!("{}mm", if s == "-0" { "0" } else { s })
    };
    let len_in = |t: &str| propfield::board_length_reason(t).and_then(propfield::above_zero);
    egui::Grid::new("place_string_props")
        .num_columns(2)
        .show(ui, |ui| {
            ui.label("Text");
            if let Some(t) = prop_value(ui, "pl_str_text", &d.text, "Text", |t| {
                text_reason(t, TextLimits::STRING)
            }) {
                // the same limits as Properties › String (non-empty, ≤ 255 characters), said when broken (Q-327)
                d.text = t;
            }
            ui.end_row();
            ui.label("Text Height");
            if let Some(v) = prop_value(ui, "pl_str_h", &mm_text(d.height), "Text Height", len_in) {
                d.height = v;
            }
            ui.end_row();
            ui.label("Stroke Width");
            if let Some(v) = prop_value(
                ui,
                "pl_str_w",
                &mm_text(d.stroke_width),
                "Stroke Width",
                len_in,
            ) {
                d.stroke_width = v;
            }
            ui.end_row();
            ui.label("Rotation");
            if let Some(v) = propfield::rotation(ui, "pl_str_rot", &fmt_num(*rot)) {
                *rot = v.rem_euclid(360.0);
            }
            ui.end_row();
            ui.label("Mirrored");
            ui.checkbox(mir, "");
            ui.end_row();
        });
    ui.add_space(6.0);
    if ui.button("Resume placement").clicked() {
        *paused = false;
    }
}

/// Properties of the board track / via being placed while the placement is paused by Tab (UX baseline gap 17
/// [UX-BASE placement Tab] slice 3): Place › Line – Width; Place › Via – Diameter, Hole Size. `rules` = (track width,
/// via diameter, via hole) of the board's design rules, shown while not overridden; an edited value becomes the default
/// of every later track / via in the session ("Use rule" goes back to the rules). Resume (or Tab) continues.
pub fn placement_board_ui(
    ui: &mut egui::Ui,
    d: &mut BoardPlaceDefaults,
    via: bool,
    rules: (tr_model::Coord, tr_model::Coord, tr_model::Coord),
    paused: &mut bool,
) {
    ui.strong(if via { "Via" } else { "Track" });
    inspector_section(ui, "PLACEMENT · PAUSED (Tab resumes)");
    let mm_text = |c: tr_model::Coord| {
        let s = format!("{:.4}", tr_model::units::to_mm(c));
        let s = s.trim_end_matches('0').trim_end_matches('.');
        format!("{}mm", if s == "-0" { "0" } else { s })
    };
    let len_in = propfield::width_reason;
    egui::Grid::new("place_board_props")
        .num_columns(2)
        .show(ui, |ui| {
            if via {
                let dia = d.via_diameter.unwrap_or(rules.1);
                let hole = d.via_hole.unwrap_or(rules.2).min(dia);
                ui.label("Diameter");
                if let Some(v) = prop_value(ui, "pl_via_d", &mm_text(dia), "Diameter", |t| {
                    len_in(t).and_then(propfield::len_check(
                        |v| v > hole,
                        "must be larger than the hole size",
                    ))
                }) {
                    // the hole must stay smaller than the diameter
                    if v > hole {
                        d.via_diameter = Some(v);
                    }
                }
                ui.end_row();
                ui.label("Hole Size");
                if let Some(v) = prop_value(ui, "pl_via_h", &mm_text(hole), "Hole Size", |t| {
                    len_in(t).and_then(propfield::len_check(
                        |v| v < dia,
                        "must be smaller than the diameter",
                    ))
                }) {
                    if v < dia {
                        d.via_hole = Some(v);
                    }
                }
                ui.end_row();
            } else {
                ui.label("Width");
                if let Some(v) = prop_value(
                    ui,
                    "pl_trk_w",
                    &mm_text(d.track_width.unwrap_or(rules.0)),
                    "Width",
                    len_in,
                ) {
                    d.track_width = Some(v);
                }
                ui.end_row();
            }
        });
    let overridden = if via {
        d.via_diameter.is_some() || d.via_hole.is_some()
    } else {
        d.track_width.is_some()
    };
    ui.add_space(4.0);
    // always there: a button that appeared when a typed value is taken would move the one below it away from the click
    // that ends the typing
    let from_rule = egui::Button::new("Use rule");
    if ui.add_enabled(overridden, from_rule).clicked() {
        if via {
            d.via_diameter = None;
            d.via_hole = None;
        } else {
            d.track_width = None;
        }
    }
    ui.add_space(6.0);
    if ui.button("Resume placement").clicked() {
        *paused = false;
    }
}

/// Layers offered by the paused board Place › Arc / Fill / Solid Region (copper, overlay, paste, solder mask, keep-out,
/// Mechanical 1–16 – the layers a free primitive can be written to) or Place › Polygon Pour (copper only).
pub fn placement_layers(board: &tr_model::Board, copper_only: bool) -> Vec<tr_model::Layer> {
    let mut layers: Vec<tr_model::Layer> = (0..board.copper_count())
        .map(tr_model::Layer::Copper)
        .collect();
    if !copper_only {
        for sd in [tr_model::Side::Top, tr_model::Side::Bottom] {
            layers.extend([
                tr_model::Layer::Overlay(sd),
                tr_model::Layer::Paste(sd),
                tr_model::Layer::SolderMask(sd),
            ]);
        }
        layers.push(tr_model::Layer::KeepOut);
        layers.extend((1..=16).map(tr_model::Layer::Mechanical));
    }
    layers
}

/// Properties of the board arc / fill / solid region / polygon pour being placed while the placement is paused by Tab
/// (UX baseline gap 17 [UX-BASE placement Tab] slice 5): Layer – the layer the next object goes to, i.e. the current
/// layer (the layer tab follows); Place › Arc also Width (default 10 mil, kept for the session). Resume (or Tab)
/// continues.
pub fn placement_shape_ui(
    ui: &mut egui::Ui,
    name: &str,
    layers: &[(tr_model::Layer, String)],
    layer: &mut tr_model::Layer,
    arc_width: Option<&mut Option<tr_model::Coord>>,
    paused: &mut bool,
) {
    ui.strong(name);
    inspector_section(ui, "PLACEMENT · PAUSED (Tab resumes)");
    let shown = layers
        .iter()
        .find(|(l, _)| l == layer)
        .map(|(_, n)| n.clone())
        .unwrap_or_else(|| "—".to_string());
    egui::Grid::new("place_shape_props")
        .num_columns(2)
        .show(ui, |ui| {
            ui.label("Layer");
            egui::ComboBox::from_id_salt("pl_shape_layer")
                .selected_text(shown)
                .height(320.0)
                .show_ui(ui, |ui| {
                    for (l, n) in layers {
                        if ui.selectable_label(*layer == *l, n).clicked() {
                            *layer = *l;
                        }
                    }
                });
            ui.end_row();
            if let Some(w) = arc_width {
                let cur = w.unwrap_or(tr_model::units::mil(10.0));
                let s = format!("{:.4}", tr_model::units::to_mm(cur));
                let s = s.trim_end_matches('0').trim_end_matches('.').to_string();
                ui.label("Width");
                if let Some(v) = prop_value(
                    ui,
                    "pl_arc_w",
                    &format!("{s}mm"),
                    "Width",
                    propfield::width_reason,
                ) {
                    *w = Some(v);
                }
                ui.end_row();
            }
        });
    ui.add_space(6.0);
    if ui.button("Resume placement").clicked() {
        *paused = false;
    }
}

/// Properties of the footprint pad being placed while Place › Pad is paused by Tab (Q-010): Designator – `next` (the
/// next free number) until a value is typed; a typed value ending in a number counts up after each pad.
pub fn placement_pad_ui(
    ui: &mut egui::Ui,
    d: &mut BoardPlaceDefaults,
    next: u32,
    paused: &mut bool,
    sized: bool,
) {
    ui.strong("Pad");
    inspector_section(ui, "PLACEMENT · PAUSED (Tab resumes)");
    let cur = d.pad_designator.clone().unwrap_or_else(|| next.to_string());
    egui::Grid::new("place_pad_props")
        .num_columns(2)
        .show(ui, |ui| {
            ui.label("Designator");
            if let Some(t) = prop_value(ui, "pl_pad_des", &cur, "Designator", |t| {
                text_reason(t.trim(), TextLimits::NAME)
            }) {
                d.pad_designator = Some(t);
            }
            ui.end_row();
            if sized {
                // board pads (Q-071) and the first pad of an empty footprint: round through-hole, size and hole in any unit (mm default)
                let mm_t = |c: tr_model::Coord| {
                    let s = format!("{:.4}", tr_model::units::to_mm(c));
                    format!("{}mm", s.trim_end_matches('0').trim_end_matches('.'))
                };
                let size = d.pad_size.unwrap_or(tr_model::units::mil(60.0));
                let hole = d.pad_hole.unwrap_or(tr_model::units::mil(30.0));
                ui.label("Size");
                if let Some(v) = prop_value(ui, "pl_pad_size", &mm_t(size), "Size", |t| {
                    propfield::length_reason(t, tr_model::units::UNITS_PER_MM)
                        .and_then(propfield::above_zero)
                }) {
                    d.pad_size = Some(crate::route::file_len(v));
                }
                ui.end_row();
                ui.label("Hole Size");
                if let Some(v) = prop_value(ui, "pl_pad_hole", &mm_t(hole), "Hole Size", |t| {
                    propfield::length_reason(t, tr_model::units::UNITS_PER_MM)
                        .and_then(propfield::above_zero)
                }) {
                    d.pad_hole = Some(crate::route::file_len(v));
                }
                ui.end_row();
            }
        });
    ui.add_space(4.0);
    // (always there: see `placement_board_ui`)
    let next_free = egui::Button::new("Use next free number");
    if (ui.add_enabled(d.pad_designator.is_some(), next_free)).clicked() {
        d.pad_designator = None;
    }
    ui.add_space(6.0);
    if ui.button("Resume placement").clicked() {
        *paused = false;
    }
}

/// Properties of the linear dimension being placed while Place › Dimension › Linear is paused by Tab (Q-010): Layer
/// (= the current layer, the layer tab follows) and Direction – the measuring direction (0 horizontal / 90 vertical;
/// Space turns it too).
pub fn placement_dimension_ui(
    ui: &mut egui::Ui,
    layers: &[(tr_model::Layer, String)],
    layer: &mut tr_model::Layer,
    direction: Option<&mut f64>,
    paused: &mut bool,
) {
    ui.strong("Linear Dimension");
    inspector_section(ui, "PLACEMENT · PAUSED (Tab resumes)");
    let shown = layers
        .iter()
        .find(|(l, _)| l == layer)
        .map(|(_, n)| n.clone())
        .unwrap_or_else(|| "—".to_string());
    egui::Grid::new("place_dim_props")
        .num_columns(2)
        .show(ui, |ui| {
            ui.label("Layer");
            egui::ComboBox::from_id_salt("pl_dim_layer")
                .selected_text(shown)
                .height(320.0)
                .show_ui(ui, |ui| {
                    for (l, n) in layers {
                        if ui.selectable_label(*layer == *l, n).clicked() {
                            *layer = *l;
                        }
                    }
                });
            ui.end_row();
            if let Some(a) = direction {
                ui.label("Direction");
                let vertical = ((a.rem_euclid(180.0)) - 90.0).abs() < 1e-6;
                egui::ComboBox::from_id_salt("pl_dim_dir")
                    .selected_text(if vertical { "90" } else { "0" })
                    .show_ui(ui, |ui| {
                        if ui.selectable_label(!vertical, "0").clicked() {
                            *a = 0.0;
                        }
                        if ui.selectable_label(vertical, "90").clicked() {
                            *a = 90.0;
                        }
                    });
                ui.end_row();
            }
        });
    ui.add_space(6.0);
    if ui.button("Resume placement").clicked() {
        *paused = false;
    }
}

/// Properties while Place › Work Guides is paused by Tab (Q-110): the kind of guide the clicks place, its colour and
/// whether it is placed switched on (Enabled); every later guide of the session uses them.
pub fn placement_guide_ui(
    ui: &mut egui::Ui,
    kind: &mut tr_model::GuideKind,
    d: &mut BoardPlaceDefaults,
    paused: &mut bool,
) {
    ui.strong("Work Guide");
    inspector_section(ui, "PLACEMENT · PAUSED (Tab resumes)");
    egui::Grid::new("place_guide_props")
        .num_columns(2)
        .show(ui, |ui| {
            // the five kinds as buttons (the narrow panel wraps them)
            ui.label("Kind");
            ui.horizontal_wrapped(|ui| {
                for k in tr_model::GuideKind::ALL {
                    if ui.selectable_label(*kind == k, k.label()).clicked() {
                        *kind = k;
                    }
                }
            });
            ui.end_row();
            ui.label("Color");
            let mut c = grids::color_of(d.guide_color.unwrap_or(tr_model::grid::GUIDE_COLOR));
            if ui
                .color_edit_button_srgba(&mut c)
                .on_hover_text("Colour of the next guides")
                .changed()
            {
                d.guide_color = Some(grids::color_code(c));
            }
            ui.end_row();
            ui.label("Enabled");
            let mut on = !d.guide_disabled;
            if ui
                .checkbox(&mut on, "")
                .on_hover_text(
                    "Off: the next guides are placed switched off (drawn and snapped only when on)",
                )
                .changed()
            {
                d.guide_disabled = !on;
            }
            ui.end_row();
        });
    ui.add_space(6.0);
    if ui.button("Resume placement").clicked() {
        *paused = false;
    }
}
