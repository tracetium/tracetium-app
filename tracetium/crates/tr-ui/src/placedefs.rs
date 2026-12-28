//! Placement defaults kept across restarts (QUEUE Q-010, UX baseline gap 17 [UX-BASE placement Tab]): what was edited
//! in Properties while a placement was paused by Tab – sheet names / widths / fills, library pin and graphics, board
//! string / track / via / arc / pad – is stored as JSON in `placement.json` in the per-user config folder (see
//! [`crate::recent::config_dir`]) and read back at the next start. A file that does not parse keeps the factory
//! defaults; values out of range are put back to the factory value one by one.
use crate::{BoardPlaceDefaults, BoardStringDefaults, SheetPlaceDefaults};
use std::path::Path;

pub const FILE: &str = "placement.json";

/// The three default sets as stored.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Stored {
    #[serde(default)]
    pub sheet: SheetPlaceDefaults,
    #[serde(default)]
    pub board: BoardPlaceDefaults,
    #[serde(default)]
    pub string: BoardStringDefaults,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Saved {
    version: u32,
    #[serde(flatten)]
    stored: Stored,
}

/// Write the file (creates the config folder). Errors are returned as a readable sentence.
pub fn save(dir: &Path, s: &Stored) -> Result<(), String> {
    let text = serde_json::to_string_pretty(&Saved {
        version: 1,
        stored: s.clone(),
    })
    .map_err(|e| format!("Placement defaults not saved: {e}"))?;
    std::fs::create_dir_all(dir)
        .map_err(|e| format!("Placement defaults not saved ({}): {e}", dir.display()))?;
    std::fs::write(dir.join(FILE), text).map_err(|e| {
        format!(
            "Placement defaults not saved ({}): {e}",
            dir.join(FILE).display()
        )
    })
}

/// Read the file; `None` when it is missing or does not parse. Out-of-range values become the factory values.
pub fn load(dir: &Path) -> Option<Stored> {
    let text = std::fs::read_to_string(dir.join(FILE)).ok()?;
    let saved: Saved = serde_json::from_str(&text).ok()?;
    let mut s = saved.stored;
    sanitize(&mut s);
    Some(s)
}

fn name_ok(t: &str) -> bool {
    let t = t.trim();
    !t.is_empty() && t.chars().count() <= 255 && !t.contains('|')
}

/// Put every value outside what the Properties fields accept back to its factory default.
pub fn sanitize(s: &mut Stored) {
    let f = SheetPlaceDefaults::default();
    let d = &mut s.sheet;
    for slot in [
        &mut d.net_label,
        &mut d.port,
        &mut d.off_sheet,
        &mut d.sheet_name,
        &mut d.sheet_file,
        &mut d.pin_designator,
        &mut d.pin_name,
    ] {
        if slot.as_deref().is_some_and(|t| !name_ok(t)) {
            *slot = None;
        }
    }
    for step in [&mut d.pin_des_step, &mut d.pin_name_step] {
        if *step == 0 || step.abs() > 1000 {
            *step = 1;
        }
    }
    if !name_ok(&d.power_port) {
        d.power_port = f.power_port.clone();
    }
    if tr_render::power::style_name(d.power_style).is_none() {
        d.power_style = f.power_style;
    }
    d.off_sheet_style = tr_render::off_sheet::drawn_style(d.off_sheet_style).0;
    if !name_ok(&d.text) {
        d.text = f.text.clone();
    }
    if d.text_frame
        .as_deref()
        .is_some_and(|t| t.trim().is_empty() || t.chars().count() > 8000 || t.contains('|'))
    {
        d.text_frame = None;
    }
    let w = |v: &mut u8, def: u8| {
        if *v > 3 {
            *v = def;
        }
    };
    w(&mut d.wire_width, f.wire_width);
    w(&mut d.bus_width, f.bus_width);
    for (v, def) in d.draw_width.iter_mut().zip(f.draw_width) {
        w(v, def);
    }
    for (v, def) in d.lib_width.iter_mut().zip(f.lib_width) {
        w(v, def);
    }
    if !(tr_model::units::mil(1.0)..=tr_model::units::mil(10000.0)).contains(&d.pin_length) {
        d.pin_length = f.pin_length;
    }
    if d.junction_color > 0xFF_FFFF {
        d.junction_color = f.junction_color;
    }
    if d.no_erc_color > 0xFF_FFFF {
        d.no_erc_color = f.no_erc_color;
    }
    if !crate::place::NO_ERC_SYMBOLS.contains(&d.no_erc_symbol.as_str()) {
        d.no_erc_symbol = f.no_erc_symbol.clone();
    }
    let b = &mut s.board;
    let len_ok =
        |v: &Option<tr_model::Coord>| v.is_none_or(|v| v > 0 && v <= tr_model::units::mm(100.0));
    for slot in [
        &mut b.track_width,
        &mut b.via_diameter,
        &mut b.via_hole,
        &mut b.arc_width,
        &mut b.slice_width,
    ] {
        if !len_ok(slot) {
            *slot = None;
        }
    }
    if let (Some(dia), Some(h)) = (b.via_diameter, b.via_hole) {
        if h >= dia {
            b.via_hole = None;
        }
    }
    // the rule of the Place › Pad Designator field (Q-537: Windows-1252 only, as the pad record stores it)
    let pad_ok = |t: &str| {
        crate::propfield::text_reason(t.trim(), crate::propfield::TextLimits::PAD_NAME).is_ok()
    };
    if b.pad_designator.as_deref().is_some_and(|t| !pad_ok(t)) {
        b.pad_designator = None;
    }
    // Interactive Differential Pair Routing width / gap typed while paused (Q-027)
    let wg_max = tr_model::units::mm(crate::route::PairPrefs::MAX_WIDTH_GAP_MM);
    for slot in [&mut b.pair.width, &mut b.pair.gap] {
        if slot.is_some_and(|v| v <= 0 || v > wg_max) {
            *slot = None;
        }
    }
    let sd = BoardStringDefaults::default();
    let st = &mut s.string;
    if st.text.is_empty() || st.text.chars().count() > 255 {
        st.text = sd.text.clone();
    }
    if st.height <= 0 || st.height > tr_model::units::mm(100.0) {
        st.height = sd.height;
    }
    if st.stroke_width <= 0 || st.stroke_width > tr_model::units::mm(100.0) {
        st.stroke_width = sd.stroke_width;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("tr_placedefs_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn a_bad_pin_step_loads_as_one() {
        for (v, want) in [(0, 1), (5000, 1), (-5000, 1), (-1, -1), (2, 2)] {
            let mut s = Stored::default();
            (s.sheet.pin_des_step, s.sheet.pin_name_step) = (v, v);
            sanitize(&mut s);
            assert_eq!(
                (s.sheet.pin_des_step, s.sheet.pin_name_step),
                (want, want),
                "{v}"
            );
        }
    }

    /// Q-537: a stored pad designator loads back only when the Place › Pad field would take it (Windows-1252).
    #[test]
    fn a_stored_pad_designator_outside_the_code_page_loads_as_none() {
        for (v, kept) in [
            ("Ž1", true),
            ("€", true),
            ("A|1", true),
            ("Ω1", false),
            ("", false),
        ] {
            let mut s = Stored::default();
            s.board.pad_designator = Some(v.into());
            sanitize(&mut s);
            assert_eq!(s.board.pad_designator.is_some(), kept, "{v:?}");
        }
    }

    #[test]
    fn round_trip_keeps_every_edited_value() {
        let dir = tmp("rt");
        let mut s = Stored::default();
        s.sheet.net_label = Some("SIG1".into());
        s.sheet.wire_width = 3;
        s.sheet.pin_designator = Some("A1".into());
        s.sheet.pin_length = tr_model::units::mil(200.0);
        (s.sheet.pin_des_step, s.sheet.pin_name_step) = (2, -1);
        s.sheet.lib_width = [2, 0];
        s.sheet.lib_rect_solid = false;
        s.sheet.no_erc_suppress_all = false;
        s.sheet.junction_color = 0x00FF00;
        s.sheet.no_erc_symbol = "Thin Cross".into();
        s.board.pair.width = Some(tr_model::units::mm(0.2));
        s.board.pair.gap = Some(tr_model::units::mm(0.15));
        s.board.via_diameter = Some(tr_model::units::mm(0.8));
        s.board.pad_designator = Some("P5".into());
        s.string.text = "REV".into();
        save(&dir, &s).unwrap();
        assert_eq!(load(&dir), Some(s));
    }

    #[test]
    fn colour_numbers_and_pin_names() {
        assert_eq!(crate::refeda_color_rgb(128), [128, 0, 0]);
        assert_eq!(crate::rgb_refeda_color([0, 255, 0]), 0x00FF00);
        assert_eq!(
            crate::rgb_refeda_color(crate::refeda_color_rgb(8388608)),
            8388608
        );
        let mut sheet = tr_model::sch::Sheet {
            file_name: "T.SchLib".into(),
            width: 0,
            height: 0,
            fonts: Vec::new(),
            snap_grid: 0,
            visible_grid: 0,
            area_color: 0,
            border: false,
            objects: Vec::new(),
            header: Default::default(),
            raw_header: None,
            additional: Vec::new(),
        };
        let mut d = SheetPlaceDefaults::default();
        // empty component: designator 1, name follows it
        assert_eq!(
            crate::pin_place::take_pin_names(&mut d, &sheet, &mut Vec::new()),
            ("1".into(), "1".into(), None)
        );
        let mut pin =
            tr_model::sch::SchObject::new(tr_model::sch::SchId(0), tr_model::sch::SchKind::Pin);
        pin.props.set("Designator", "7");
        sheet.objects.push(pin);
        assert_eq!(
            crate::pin_place::take_pin_names(&mut d, &sheet, &mut Vec::new()),
            ("8".into(), "8".into(), None)
        );
        // typed values are used and count up
        d.pin_designator = Some("A1".into());
        d.pin_name = Some("IN".into());
        assert_eq!(
            crate::pin_place::take_pin_names(&mut d, &sheet, &mut Vec::new()),
            ("A1".into(), "IN".into(), None)
        );
        assert_eq!(d.pin_designator.as_deref(), Some("A2"));
        assert_eq!(d.pin_name.as_deref(), Some("IN"));
    }

    #[test]
    fn missing_or_broken_file_gives_none_and_bad_values_fall_back() {
        let dir = tmp("bad");
        assert_eq!(load(&dir), None);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(FILE), "{ not json").unwrap();
        assert_eq!(load(&dir), None);
        std::fs::write(
            dir.join(FILE),
            r#"{"version":1,"sheet":{"wire_width":9,"net_label":"a|b","pin_length":-5},"board":{"via_diameter":10,"via_hole":20},"string":{"text":""}}"#,
        )
        .unwrap();
        let s = load(&dir).unwrap();
        let f = Stored::default();
        assert_eq!(s.sheet.wire_width, f.sheet.wire_width);
        assert_eq!(s.sheet.net_label, None);
        assert_eq!(s.sheet.pin_length, f.sheet.pin_length);
        assert_eq!(s.board.via_diameter, Some(10));
        assert_eq!(s.board.via_hole, None);
        assert_eq!(s.string.text, f.string.text);
        // an old file without the newer fields reads with their factory values
        std::fs::write(dir.join(FILE), r#"{"version":1,"sheet":{"port":"P7"}}"#).unwrap();
        let s = load(&dir).unwrap();
        assert_eq!(s.sheet.port.as_deref(), Some("P7"));
        assert_eq!(s.sheet.lib_width, f.sheet.lib_width);
        assert!(s.sheet.no_erc_suppress_all);
        assert_eq!(s.sheet.no_erc_symbol, "Checkbox");
        assert_eq!(s.board.pair.width, None);
        // Q-027: an unknown No ERC symbol and an out-of-range pair width / gap get their factory values
        std::fs::write(
            dir.join(FILE),
            r#"{"version":1,"sheet":{"no_erc_symbol":"Star"},"board":{"pair":{"width":0,"gap":999999999999}}}"#,
        )
        .unwrap();
        let s = load(&dir).unwrap();
        assert_eq!(s.sheet.no_erc_symbol, "Checkbox");
        assert_eq!((s.board.pair.width, s.board.pair.gap), (None, None));
    }
}
