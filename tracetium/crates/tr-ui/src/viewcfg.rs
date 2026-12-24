//! View Configuration – saved configurations (QUEUE Q-146, P-pcb-0040): the look of the board canvas (layer
//! colours, system colours, visibility and transparency of each object kind, [`tr_render::viewcfg::ViewStyle`]) is
//! one configuration chosen from a list – the built-in "Standard 2D" (the default look) and "Transparent 2D"
//! (polygon pours 70 % see-through) and the user's own, made with Save As New, changed with Save, removed with Delete.
//! The look in use and the list are one set for every board; with [`crate::TracetiumApp::persist_view_cfgs`] on they
//! are kept in [`VIEW_CONFIGS_FILE`] in the per-user config folder. Layer visibility stays per board (layer tabs).

use std::collections::BTreeMap;
use tr_render::viewcfg::{ObjClass, ObjLook, SysColor, ViewStyle};

/// File of [`ViewConfigs`] in the per-user config folder.
pub const VIEW_CONFIGS_FILE: &str = "view_configurations.json";
/// Built-in configuration: the default look.
pub const STANDARD: &str = "Standard 2D";
/// Built-in configuration: polygon pours 70 % see-through.
pub const TRANSPARENT: &str = "Transparent 2D";

/// The configurations and the look in use.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ViewConfigs {
    /// Name of the chosen configuration.
    pub active: String,
    /// The look in use (differs from the stored configuration while it is modified and not saved).
    pub current: ViewStyle,
    /// The user's own configurations by name.
    pub user: BTreeMap<String, ViewStyle>,
}

impl Default for ViewConfigs {
    fn default() -> Self {
        ViewConfigs {
            active: STANDARD.to_string(),
            current: ViewStyle::default(),
            user: BTreeMap::new(),
        }
    }
}

/// A built-in configuration (cannot be saved over or deleted).
pub fn is_builtin(name: &str) -> bool {
    name == STANDARD || name == TRANSPARENT
}

impl ViewConfigs {
    /// Every configuration name: the built-in ones, then the user's own (sorted).
    pub fn names(&self) -> Vec<String> {
        let mut v = vec![STANDARD.to_string(), TRANSPARENT.to_string()];
        v.extend(self.user.keys().cloned());
        v
    }

    /// The stored look of configuration `name`.
    pub fn stored(&self, name: &str) -> Option<ViewStyle> {
        match name {
            STANDARD => Some(ViewStyle::default()),
            TRANSPARENT => Some(ViewStyle::transparent_2d()),
            n => self.user.get(n).cloned(),
        }
    }

    /// The look in use differs from the stored configuration.
    pub fn modified(&self) -> bool {
        self.stored(&self.active).as_ref() != Some(&self.current)
    }

    /// Choose configuration `name`: its stored look is put in use (unsaved changes of the old one are dropped).
    pub fn select(&mut self, name: &str) -> Result<String, String> {
        let s = self
            .stored(name)
            .ok_or_else(|| format!("View Configuration: no configuration \"{name}\""))?;
        self.current = s;
        self.active = name.to_string();
        Ok(format!("View Configuration: \"{name}\" in use"))
    }

    /// Save As New: the look in use becomes the new configuration `name`, which is chosen.
    pub fn create(&mut self, name: &str) -> Result<String, String> {
        let n = name.trim();
        if n.is_empty() {
            return Err("View Configuration: type a name for the new configuration".into());
        }
        if is_builtin(n) || self.user.contains_key(n) {
            return Err(format!(
                "View Configuration: a configuration \"{n}\" exists already – choose another name"
            ));
        }
        self.user.insert(n.to_string(), self.current.clone());
        self.active = n.to_string();
        Ok(format!("View Configuration: \"{n}\" created"))
    }

    /// Save: the look in use is stored in the chosen (user's own) configuration.
    pub fn save(&mut self) -> Result<String, String> {
        if is_builtin(&self.active) {
            return Err(format!(
                "View Configuration: \"{}\" is built in – use Save As New to keep the changes",
                self.active
            ));
        }
        self.user.insert(self.active.clone(), self.current.clone());
        Ok(format!("View Configuration: \"{}\" saved", self.active))
    }

    /// Delete the chosen (user's own) configuration; Standard 2D is chosen instead.
    pub fn delete(&mut self) -> Result<String, String> {
        if is_builtin(&self.active) {
            return Err(format!(
                "View Configuration: \"{}\" is built in and cannot be deleted",
                self.active
            ));
        }
        let gone = self.active.clone();
        self.user.remove(&gone);
        self.active = STANDARD.to_string();
        self.current = ViewStyle::default();
        Ok(format!(
            "View Configuration: \"{gone}\" deleted – \"{STANDARD}\" in use"
        ))
    }

    /// A free name for Save As New ("My Configuration 1", 2, …).
    pub fn free_name(&self) -> String {
        (1..)
            .map(|i| format!("My Configuration {i}"))
            .find(|n| !self.user.contains_key(n))
            .unwrap_or_default()
    }

    /// Read the stored configurations; `None` when the file is missing or broken (the defaults stay). A chosen
    /// configuration that no longer exists falls back to Standard 2D.
    pub fn load(dir: &std::path::Path) -> Option<ViewConfigs> {
        let t = std::fs::read_to_string(dir.join(VIEW_CONFIGS_FILE)).ok()?;
        let mut c: ViewConfigs = serde_json::from_str(&t).ok()?;
        if c.stored(&c.active).is_none() {
            c.active = STANDARD.to_string();
        }
        Some(c)
    }

    pub fn save_to(&self, dir: &std::path::Path) -> Result<(), String> {
        let t = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(dir)
            .and_then(|_| std::fs::write(dir.join(VIEW_CONFIGS_FILE), t))
            .map_err(|e| {
                format!(
                    "View configurations not saved ({}): {e}",
                    dir.join(VIEW_CONFIGS_FILE).display()
                )
            })
    }
}

/// Default colour of a system item (shown on its swatch while no colour is set).
pub fn system_default(s: SysColor, ctx: &egui::Context) -> egui::Color32 {
    match s {
        SysColor::Background => tr_render::palette::PCB_BG,
        SysColor::BoardOutline => tr_render::palette::PCB_OUTLINE,
        SysColor::Holes => tr_render::board::HOLE_COLOR,
        SysColor::Selection => egui::Color32::WHITE,
        SysColor::Violations => crate::theme::palette(ctx).err,
    }
}

/// A `#RRGGBB` field: Enter returns the typed colour (the field is emptied); a typed text that is no colour is
/// reported beside it. `id` keeps the text between frames.
fn hex_field(ui: &mut egui::Ui, id: egui::Id) -> (Option<[u8; 3]>, bool) {
    let mut t: String = ui.data(|d| d.get_temp(id)).unwrap_or_default();
    let r = ui.add(
        egui::TextEdit::singleline(&mut t)
            .desired_width(72.0)
            .hint_text("#RRGGBB"),
    );
    let mut out = None;
    if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
        out = crate::connections::parse_hex(&t);
        if out.is_some() {
            t.clear();
        }
    }
    let bad = !t.trim().is_empty() && crate::connections::parse_hex(&t).is_none();
    ui.data_mut(|d| d.insert_temp(id, t));
    (out, bad)
}

/// The lower part of the View Configuration window (Q-146): System Colours, Object Visibility and the saved
/// configurations. Changes go to the look in use at once; `notes` collects the lines for Messages.
pub fn sections(ui: &mut egui::Ui, vc: &mut ViewConfigs, notes: &mut Vec<String>) {
    egui::CollapsingHeader::new("System Colours")
        .id_salt("vc_system")
        .default_open(false)
        .show(ui, |ui| {
            for s in SysColor::ALL {
                ui.horizontal_wrapped(|ui| {
                    let set = vc.current.system_colors.get(&s).copied();
                    let mut c = set.map_or(system_default(s, ui.ctx()), |[r, g, b]| {
                        egui::Color32::from_rgb(r, g, b)
                    });
                    if egui::color_picker::color_edit_button_srgba(
                        ui,
                        &mut c,
                        egui::color_picker::Alpha::Opaque,
                    )
                    .on_hover_text(format!("Colour of {}", s.name()))
                    .changed()
                    {
                        vc.current.system_colors.insert(s, [c.r(), c.g(), c.b()]);
                    }
                    ui.label(s.name());
                    let (typed, bad) = hex_field(ui, egui::Id::new(("vc_sys_hex", s)));
                    if let Some(rgb) = typed {
                        vc.current.system_colors.insert(s, rgb);
                    }
                    if bad {
                        ui.label("not a colour (#RRGGBB)");
                    } else {
                        ui.label(set.map_or("Default".to_string(), crate::connections::hex_text));
                    }
                    if set.is_some()
                        && ui
                            .small_button("Default")
                            .on_hover_text(format!("{}: back to the default colour", s.name()))
                            .clicked()
                    {
                        vc.current.system_colors.remove(&s);
                    }
                });
            }
        });
    egui::CollapsingHeader::new("Object Visibility")
        .id_salt("vc_objects")
        .default_open(false)
        .show(ui, |ui| {
            let mut all = ObjClass::ALL.iter().all(|k| !vc.current.look(*k).hidden);
            if ui
                .checkbox(&mut all, "All Objects")
                .on_hover_text("Show or hide every object kind")
                .changed()
            {
                for k in ObjClass::ALL {
                    let l = vc.current.look(k);
                    vc.current.set_look(k, ObjLook { hidden: !all, ..l });
                }
            }
            // Q-232 ph1: in a narrow docked panel the typed percentage stays in view – it comes right after the
            // name and the slider (last) gets the width that is left
            let left = ui.available_width() - 190.0;
            ui.spacing_mut().slider_width = left.clamp(30.0, 100.0);
            egui::Grid::new("vc_objects_grid").show(ui, |ui| {
                for k in ObjClass::ALL {
                    let mut l = vc.current.look(k);
                    let mut on = !l.hidden;
                    if ui
                        .checkbox(&mut on, k.name())
                        .on_hover_text(format!("Show {}", k.name()))
                        .changed()
                    {
                        l.hidden = !on;
                    }
                    // the percentage typed (Enter applies it)
                    let id = egui::Id::new(("vc_obj_pct", k));
                    let mut txt: String = ui.data(|d| d.get_temp(id)).unwrap_or_default();
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut txt)
                            .desired_width(36.0)
                            .hint_text(l.transparency.to_string()),
                    );
                    let parsed = txt.trim().trim_end_matches('%').trim().parse::<u8>().ok();
                    if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        if let Some(v) = parsed.filter(|v| *v <= 100) {
                            l.transparency = v;
                            txt.clear();
                        }
                    }
                    let bad = !txt.trim().is_empty() && parsed.is_none_or(|v| v > 100);
                    ui.data_mut(|d| d.insert_temp(id, txt));
                    ui.label(if bad {
                        "0 … 100".to_string()
                    } else {
                        format!("{} %", l.transparency)
                    });
                    let mut t = l.transparency;
                    if ui
                        .add(egui::Slider::new(&mut t, 0..=100).show_value(false))
                        .on_hover_text(format!(
                            "Transparency of {}: 0 % solid, 100 % invisible",
                            k.name()
                        ))
                        .changed()
                    {
                        l.transparency = t;
                    }
                    ui.end_row();
                    if l != vc.current.look(k) {
                        vc.current.set_look(k, l);
                    }
                }
            });
            // Q-437: the draft look is measured for 3D bodies only, so only they offer it
            let mut l = vc.current.look(ObjClass::Bodies);
            if ui
                .checkbox(&mut l.draft, "3D Bodies: Draft")
                .on_hover_text("Draw 3D bodies as an outline without the hatch")
                .changed()
            {
                vc.current.set_look(ObjClass::Bodies, l);
            }
        });
    egui::CollapsingHeader::new("Configurations")
        .id_salt("vc_configs")
        .default_open(true)
        .show(ui, |ui| {
            let modified = vc.modified();
            let mut pick: Option<String> = None;
            // one row per configuration (the chosen one highlighted); a click puts it in use
            ui.horizontal_wrapped(|ui| {
                ui.label("Configuration");
                if modified {
                    ui.label("modified – not saved");
                }
            });
            for n in vc.names() {
                if ui
                    .selectable_label(n == vc.active, n.as_str())
                    .on_hover_text(if is_builtin(&n) {
                        "Built-in configuration"
                    } else {
                        "Your own configuration"
                    })
                    .clicked()
                    && n != vc.active
                {
                    pick = Some(n);
                }
            }
            if let Some(n) = pick {
                match vc.select(&n) {
                    Ok(m) | Err(m) => notes.push(m),
                }
            }
            let builtin = is_builtin(&vc.active);
            let name_id = egui::Id::new("vc_new_name");
            let mut naming: Option<String> = ui.data(|d| d.get_temp(name_id));
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(modified && !builtin, egui::Button::new("Save Changes"))
                    .on_hover_text("Store the look in use in this configuration")
                    .on_disabled_hover_text(if builtin {
                        "A built-in configuration is not changed – Save As New keeps the look under a new name"
                    } else {
                        "Nothing changed since the configuration was saved"
                    })
                    .clicked()
                {
                    match vc.save() {
                        Ok(m) | Err(m) => notes.push(m),
                    }
                }
                if ui
                    .button("Save As New…")
                    .on_hover_text("Keep the look in use as a new configuration")
                    .clicked()
                {
                    naming = Some(vc.free_name());
                }
                if ui
                    .add_enabled(!builtin, egui::Button::new("Delete Configuration"))
                    .on_hover_text("Delete this configuration (Standard 2D is used instead)")
                    .on_disabled_hover_text("A built-in configuration cannot be deleted")
                    .clicked()
                {
                    match vc.delete() {
                        Ok(m) | Err(m) => notes.push(m),
                    }
                }
            });
            if let Some(mut n) = naming.take() {
                let mut keep = true;
                ui.horizontal_wrapped(|ui| {
                    ui.label("New configuration name");
                    let r = ui.add(egui::TextEdit::singleline(&mut n).desired_width(150.0));
                    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if ui.button("Create").clicked() || enter {
                        match vc.create(&n) {
                            Ok(m) => {
                                notes.push(m);
                                keep = false;
                            }
                            Err(m) => notes.push(m),
                        }
                    }
                    if ui.button("Cancel").clicked() {
                        keep = false;
                    }
                });
                if keep {
                    naming = Some(n);
                }
            }
            match naming {
                Some(n) => ui.data_mut(|d| {
                    d.insert_temp(name_id, n);
                }),
                None => ui.data_mut(|d| d.remove::<String>(name_id)),
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_save_select_delete() {
        let mut c = ViewConfigs::default();
        assert!(!c.modified());
        c.current.set_look(
            ObjClass::Tracks,
            ObjLook {
                draft: false,
                hidden: true,
                transparency: 0,
            },
        );
        assert!(c.modified());
        assert!(c.save().is_err(), "built-in");
        assert!(c.create(" ").is_err());
        assert!(c.create(TRANSPARENT).is_err());
        c.create("Review").unwrap();
        assert_eq!(c.active, "Review");
        assert!(!c.modified());
        assert!(c.create("Review").is_err(), "exists");
        c.select(TRANSPARENT).unwrap();
        assert_eq!(c.current.look(ObjClass::Polygons).transparency, 70);
        assert!(!c.current.look(ObjClass::Tracks).hidden);
        c.select("Review").unwrap();
        assert!(c.current.look(ObjClass::Tracks).hidden);
        c.current
            .layer_colors
            .insert("Top Layer".into(), [0, 255, 0]);
        assert!(c.modified());
        c.save().unwrap();
        assert!(!c.modified());
        assert_eq!(c.user["Review"].layer_colors["Top Layer"], [0, 255, 0]);
        assert_eq!(c.free_name(), "My Configuration 1");
        c.delete().unwrap();
        assert_eq!(c.active, STANDARD);
        assert!(c.user.is_empty());
        assert!(c.delete().is_err(), "built-in");
    }

    #[test]
    fn kept_in_the_config_folder() {
        let dir = std::env::temp_dir().join(format!("tr_viewcfg_unit_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(ViewConfigs::load(&dir).is_none());
        let mut c = ViewConfigs::default();
        c.current
            .system_colors
            .insert(tr_render::viewcfg::SysColor::Background, [10, 20, 30]);
        c.create("Night").unwrap();
        c.save_to(&dir).unwrap();
        let back = ViewConfigs::load(&dir).unwrap();
        assert_eq!(back, c);
        // a chosen configuration that is gone falls back to Standard 2D
        let mut broken = c.clone();
        broken.active = "Gone".into();
        broken.save_to(&dir).unwrap();
        assert_eq!(ViewConfigs::load(&dir).unwrap().active, STANDARD);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
