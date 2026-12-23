//! Component Clearance parts of the Constraints form (QUEUE Q-135, RefEDA measured – reports/refeda-session Item 6f):
//! Vertical Clearance Mode Infinite / Specified (Infinite = `VERTICALGAP=100000mil`, no mode key) and the check boxes
//! whose key the record holds only while ticked ([`rf::FieldKind::Flag`]).

use super::{get, pick, RulesEditor};
use tr_model::rule_fields as rf;

impl RulesEditor {
    /// A key-only check box ([`rf::FieldKind::Flag`]): ticked writes `KEY=TRUE`, unticked removes the key.
    pub fn commit_flag(&mut self, key: u32, record_key: &str, on: bool) -> bool {
        self.edit(key, |raw| rf::set_flag(raw, record_key, on))
    }

    /// Vertical Clearance Mode of a Component Clearance rule: Some(true) = Infinite; None = no `VERTICALGAP` key.
    pub fn vertical_infinite(&self, key: u32) -> Option<bool> {
        self.rule(key)
            .filter(|r| get(&r.raw, "VERTICALGAP").is_some())
            .map(|r| rf::vertical_infinite(&r.raw))
    }

    /// Pick Vertical Clearance Mode Infinite / Specified of a Component Clearance rule.
    pub fn set_vertical_infinite(&mut self, key: u32, infinite: bool) -> bool {
        self.edit(key, |raw| rf::set_vertical_infinite(raw, infinite))
    }

    /// The "Vertical Clearance Mode" row of the form grid; true = Infinite (the vertical value row is not shown).
    pub(super) fn vertical_mode_row(&mut self, ui: &mut egui::Ui, key: u32) -> bool {
        let infinite = self.vertical_infinite(key) == Some(true);
        ui.label("Vertical Clearance Mode");
        let list = ["Infinite".to_string(), "Specified".to_string()];
        let cur = if infinite { "Infinite" } else { "Specified" };
        if let Some(v) = pick(
            ui,
            ("rule_vmode", key),
            "Vertical Clearance Mode drop-down",
            cur,
            &list,
        ) {
            self.set_vertical_infinite(key, v == "Infinite");
        }
        ui.end_row();
        infinite
    }

    /// A [`rf::FieldKind::Flag`] row: a check box shown also while its key is absent (= unticked).
    pub(super) fn flag_row(
        &mut self,
        ui: &mut egui::Ui,
        key: u32,
        text: &str,
        record_key: &str,
        value: &str,
        label: &str,
    ) {
        let mut on = value.trim().eq_ignore_ascii_case("TRUE");
        let r = ui.checkbox(&mut on, text);
        let enabled = r.enabled();
        r.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::Checkbox, enabled, on, label)
        });
        if r.changed() {
            self.commit_flag(key, record_key, on);
        }
        ui.end_row();
    }
}
