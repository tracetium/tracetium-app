//! The commands of the multi-board assembly in one table (QUEUE Q-295 step 2/6, G27 D4): label, shortcut text,
//! hover, the reason shown while a command is greyed, and when it is enabled. The Assembly menu is drawn from this
//! table, View › System Nets takes its text from it; the tab toolbar and the right-click menus of the later steps use
//! the same entries, so the places cannot drift apart.
//!
//! The menu acts on [`crate::TracetiumApp::assembly_target`]: the focused assembly tab, else the only open assembly.
//! Without a target every item is greyed with what to do first ([`crate::assembly_doc::NONE_OPEN`] /
//! [`crate::assembly_doc::NONE_FOCUSED`]).

use crate::assembly_canvas::ViewMode;
use crate::assembly_doc::AssemblyDoc;
use crate::AssemblyCommandKind;

/// One command of the assembly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AsmCmd {
    AddBoard,
    RemoveBoard,
    OpenBoard,
    BoardPlacement,
    PutOnConnected,
    ReloadBoards,
    ImportConnectors,
    ConnectDirect,
    Disconnect,
    RemoveConnector,
    ConnectHarness,
    AddHarness,
    RemoveHarness,
    WireList,
    AddPart,
    RemovePart,
    CheckAssembly,
    ExportStep,
    ExportBom,
    SystemNets,
}

impl AsmCmd {
    /// Every command, in menu order.
    pub const ALL: [AsmCmd; 20] = [
        AsmCmd::AddBoard,
        AsmCmd::RemoveBoard,
        AsmCmd::OpenBoard,
        AsmCmd::BoardPlacement,
        AsmCmd::PutOnConnected,
        AsmCmd::ReloadBoards,
        AsmCmd::ImportConnectors,
        AsmCmd::ConnectDirect,
        AsmCmd::Disconnect,
        AsmCmd::RemoveConnector,
        AsmCmd::ConnectHarness,
        AsmCmd::AddHarness,
        AsmCmd::RemoveHarness,
        AsmCmd::WireList,
        AsmCmd::AddPart,
        AsmCmd::RemovePart,
        AsmCmd::CheckAssembly,
        AsmCmd::ExportStep,
        AsmCmd::ExportBom,
        AsmCmd::SystemNets,
    ];

    /// The items of the Assembly menu (System Nets is listed under View).
    pub const MENU: [AsmCmd; 19] = [
        AsmCmd::AddBoard,
        AsmCmd::RemoveBoard,
        AsmCmd::OpenBoard,
        AsmCmd::BoardPlacement,
        AsmCmd::PutOnConnected,
        AsmCmd::ReloadBoards,
        AsmCmd::ImportConnectors,
        AsmCmd::ConnectDirect,
        AsmCmd::Disconnect,
        AsmCmd::RemoveConnector,
        AsmCmd::ConnectHarness,
        AsmCmd::AddHarness,
        AsmCmd::RemoveHarness,
        AsmCmd::WireList,
        AsmCmd::AddPart,
        AsmCmd::RemovePart,
        AsmCmd::CheckAssembly,
        AsmCmd::ExportStep,
        AsmCmd::ExportBom,
    ];

    /// The name of the command (the same on every button and menu item).
    pub fn label(self) -> &'static str {
        match self {
            AsmCmd::AddBoard => "Add Board Project…",
            AsmCmd::RemoveBoard => "Remove Board",
            AsmCmd::OpenBoard => "Open Board Project",
            AsmCmd::BoardPlacement => "Board Placement…",
            AsmCmd::PutOnConnected => "Put on Connected Board",
            AsmCmd::ReloadBoards => "Reload Boards",
            AsmCmd::ImportConnectors => "Import Connectors…",
            AsmCmd::ConnectDirect => "Connect Direct",
            AsmCmd::Disconnect => "Disconnect",
            AsmCmd::RemoveConnector => "Remove Connector",
            AsmCmd::ConnectHarness => "Connect with Harness",
            AsmCmd::AddHarness => "Add Harness File…",
            AsmCmd::RemoveHarness => "Remove Harness",
            AsmCmd::WireList => "Wire List",
            AsmCmd::AddPart => "Add Mechanical Part…",
            AsmCmd::RemovePart => "Remove Mechanical Part",
            AsmCmd::CheckAssembly => "Check Assembly",
            AsmCmd::ExportStep => "Export STEP",
            AsmCmd::ExportBom => "Assembly BOM",
            AsmCmd::SystemNets => "System Nets",
        }
    }

    /// The key of the command in the focused assembly tab, if it has one.
    pub fn shortcut(self) -> Option<&'static str> {
        match self {
            AsmCmd::RemoveBoard
            | AsmCmd::Disconnect
            | AsmCmd::RemoveConnector
            | AsmCmd::RemoveHarness
            | AsmCmd::RemovePart => Some("Del"),
            _ => None,
        }
    }

    /// The text of the menu item: the label, then the shortcut after two spaces (`Remove Board  Del`).
    pub fn menu_text(self) -> String {
        match self.shortcut() {
            Some(key) => format!("{}  {key}", self.label()),
            None => self.label().to_string(),
        }
    }

    /// What the command does (hover of the enabled item).
    pub fn hover(self) -> &'static str {
        match self {
            AsmCmd::AddBoard => {
                "Reference a board of a board project (.PrjPcb / .kicad_pro); the project is only read"
            }
            AsmCmd::RemoveBoard => {
                "Remove the selected board entry from the assembly (the board files stay)"
            }
            AsmCmd::OpenBoard => {
                "Open the project of the selected board with that board in front; the assembly stays open"
            }
            AsmCmd::BoardPlacement => {
                "Where the selected board or part is in the space of the assembly: X / Y / Z and rotation, in Properties"
            }
            AsmCmd::PutOnConnected => {
                "Move and turn the selected board so that its connectors plug into the ones of the board it is connected to"
            }
            AsmCmd::ReloadBoards => "Read the board projects again and refresh the Status column",
            AsmCmd::ImportConnectors => {
                "Take the connectors of the boards into the assembly (the boards are only read)"
            }
            AsmCmd::ConnectDirect => "Join the two selected connectors pin to pin",
            AsmCmd::Disconnect => "Remove the selected connection (the connectors stay)",
            AsmCmd::RemoveConnector => {
                "Remove the selected connectors and their connections from the assembly (the boards stay)"
            }
            AsmCmd::ConnectHarness => {
                "Join the two selected connectors with a cable in a new harness file; a selected direct connection becomes a cable with the same pin map"
            }
            AsmCmd::AddHarness => {
                "Use an existing harness file (.TrHar) in this assembly; its connectors are plugged in under Harnesses"
            }
            AsmCmd::RemoveHarness => {
                "Remove the selected harness from the assembly (the harness file stays)"
            }
            AsmCmd::WireList => {
                "Write the wires of all harnesses and the parts they are made from as two tables (CSV)"
            }
            AsmCmd::AddPart => {
                "Put a STEP file into the assembly: a chassis, a bracket, a battery; the file is only read"
            }
            AsmCmd::RemovePart => {
                "Remove the selected mechanical part from the assembly (its file stays)"
            }
            AsmCmd::CheckAssembly => {
                "Check connectors, pin maps and joined nets against the boards as read last; findings go to Messages"
            }
            AsmCmd::ExportStep => {
                "Write all boards with their parts and the mechanical parts as one STEP file, placed as in the 3D view, for a mechanical CAD (into Project Outputs beside the assembly)"
            }
            AsmCmd::ExportBom => {
                "Write one bill of materials for all boards, mechanical parts and cables, equal parts on one line and named with their board (MB1:R5), as CSV and Excel (into Project Outputs beside the assembly)"
            }
            AsmCmd::SystemNets => {
                "List the board nets that the connections and harnesses of the assembly join into one system net"
            }
        }
    }

    /// What to do first while the command is greyed although an assembly is the target (empty: never greyed then).
    pub fn needs(self) -> &'static str {
        match self {
            AsmCmd::AddBoard | AsmCmd::ReloadBoards | AsmCmd::AddPart | AsmCmd::SystemNets => "",
            AsmCmd::RemoveBoard | AsmCmd::OpenBoard => "Select a board row first",
            AsmCmd::BoardPlacement => "Select a board or a mechanical part first",
            AsmCmd::RemovePart => "Select a mechanical part first",
            AsmCmd::PutOnConnected => {
                "Select a board that a direct connection joins to another board first"
            }
            AsmCmd::ImportConnectors | AsmCmd::AddHarness | AsmCmd::CheckAssembly => {
                "Add a board first"
            }
            AsmCmd::ConnectHarness => {
                "Select two connectors without a connection, or a direct connection, first"
            }
            AsmCmd::RemoveHarness => "Select a harness first",
            AsmCmd::ExportStep | AsmCmd::ExportBom => {
                "Add a board or a mechanical part first; while an export runs, wait or cancel it in the tab"
            }
            AsmCmd::WireList => "Add a harness first",
            AsmCmd::ConnectDirect => "Select two connectors first (Ctrl+click adds the second)",
            AsmCmd::Disconnect => "Select a connection first",
            AsmCmd::RemoveConnector => "Select a connector first",
        }
    }

    /// Whether the command can run on `doc` as it is now.
    pub fn enabled(self, doc: &AssemblyDoc) -> bool {
        match self {
            AsmCmd::AddBoard | AsmCmd::ReloadBoards | AsmCmd::AddPart | AsmCmd::SystemNets => true,
            AsmCmd::RemoveBoard | AsmCmd::OpenBoard => doc.selected_board().is_some(),
            AsmCmd::BoardPlacement => doc.selected.is_some(),
            AsmCmd::RemovePart => doc.selected_part().is_some(),
            AsmCmd::PutOnConnected => !doc.mate_targets().is_empty(),
            AsmCmd::ImportConnectors | AsmCmd::AddHarness | AsmCmd::CheckAssembly => {
                doc.assembly().boards().next().is_some()
            }
            AsmCmd::ExportStep | AsmCmd::ExportBom => {
                let a = doc.assembly();
                let something = a.boards().next().is_some() || a.parts().next().is_some();
                doc.export_job.is_none() && something
            }
            AsmCmd::ConnectDirect => doc.connect_pair().is_ok(),
            AsmCmd::Disconnect => doc.sel_connection.is_some(),
            AsmCmd::RemoveConnector => !doc.sel_connectors.is_empty(),
            AsmCmd::ConnectHarness => doc.can_connect_harness().is_ok(),
            AsmCmd::RemoveHarness => doc.sel_harness.is_some(),
            AsmCmd::WireList => doc.assembly().harnesses().next().is_some(),
        }
    }

    /// A separator goes above this item in a menu (the groups boards / connectors / harnesses / parts / check).
    pub fn starts_group(self) -> bool {
        matches!(
            self,
            AsmCmd::ImportConnectors
                | AsmCmd::ConnectHarness
                | AsmCmd::AddPart
                | AsmCmd::CheckAssembly
        )
    }
}

/// The key of a view of the assembly tab, as on a board tab: 2 = block view, 3 = 3D view.
pub fn view_key(mode: ViewMode) -> Option<&'static str> {
    match mode {
        ViewMode::BlockView => Some("2"),
        ViewMode::View3d => Some("3"),
        ViewMode::Tables | ViewMode::Both => None,
    }
}

/// The View menu item of a view: the name of the `Show:` switch, then its key after two spaces (`Block View  2`).
pub fn view_menu_text(mode: ViewMode) -> String {
    match view_key(mode) {
        Some(key) => format!("{}  {key}", mode.label()),
        None => mode.label().to_string(),
    }
}

/// The view asked for by a key pressed in this frame, while the assembly tab has the keyboard. Nothing while a text
/// field has the keyboard or a modifier is held (Ctrl+3 and the 0 of the 3D view keep their own meaning).
pub fn view_from_keys(ui: &egui::Ui) -> Option<ViewMode> {
    if ui.ctx().egui_wants_keyboard_input() {
        return None;
    }
    ui.input(|i| {
        if i.modifiers.any() {
            return None;
        }
        i.events.iter().find_map(|e| match e {
            egui::Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } if !modifiers.any() => match key {
                egui::Key::Num2 => Some(ViewMode::BlockView),
                egui::Key::Num3 => Some(ViewMode::View3d),
                _ => None,
            },
            _ => None,
        })
    })
}

impl crate::TracetiumApp {
    /// View › Tables / Block View / 3D / Both: the views of the focused assembly tab, the current one marked – the
    /// same as its `Show:` switch. Nothing is listed while no assembly tab is in front.
    pub(crate) fn assembly_view_items(&mut self, ui: &mut egui::Ui) {
        let Some(doc) = self
            .focused_assembly()
            .and_then(|k| self.assembly_docs.get_mut(&k))
        else {
            return;
        };
        ui.separator();
        for m in ViewMode::ALL {
            if ui
                .add(egui::Button::selectable(
                    doc.view_mode == m,
                    view_menu_text(m),
                ))
                .on_hover_text(m.hint())
                .clicked()
            {
                doc.set_view_mode(m);
                ui.close();
            }
        }
    }

    /// Runs `cmd` on the assembly `key` (the menu, and later the toolbar and the right-click menus, call this).
    pub fn assembly_run(&mut self, key: &str, cmd: AsmCmd) {
        match cmd {
            AsmCmd::AddBoard => self.open_add_board(key),
            AsmCmd::RemoveBoard => {
                self.assembly_remove_selected(key);
            }
            AsmCmd::OpenBoard => {
                if let Some(id) = self.assembly_docs.get(key).and_then(|d| d.selected_board()) {
                    self.assembly_open_board(key, id);
                }
            }
            AsmCmd::BoardPlacement => self.assembly_show_placement(key),
            AsmCmd::PutOnConnected => self.assembly_put_on(key),
            AsmCmd::ReloadBoards => self.assembly_reload(key),
            AsmCmd::ImportConnectors => self.open_import_connectors(key),
            AsmCmd::ConnectDirect => {
                self.assembly_command(key, AssemblyCommandKind::ConnectDirect);
            }
            AsmCmd::Disconnect => {
                self.assembly_command(key, AssemblyCommandKind::Disconnect);
            }
            AsmCmd::RemoveConnector => {
                self.assembly_command(key, AssemblyCommandKind::RemoveConnector);
            }
            AsmCmd::ConnectHarness => self.assembly_harness_command(key, false),
            AsmCmd::RemoveHarness => self.assembly_harness_command(key, true),
            AsmCmd::WireList => {
                self.assembly_wire_list(key);
            }
            AsmCmd::AddHarness => {
                if let Some(doc) = self.assembly_docs.get_mut(key) {
                    doc.open_add_harness();
                }
            }
            AsmCmd::AddPart => {
                if let Some(doc) = self.assembly_docs.get_mut(key) {
                    doc.open_add_part();
                }
            }
            AsmCmd::RemovePart => {
                if let Some(doc) = self.assembly_docs.get_mut(key) {
                    self.messages.extend(doc.remove_selected_part().err());
                }
            }
            AsmCmd::CheckAssembly => {
                self.assembly_check(key);
            }
            AsmCmd::ExportStep => {
                self.assembly_export_step(key);
            }
            AsmCmd::ExportBom => {
                self.assembly_export_bom(key);
            }
            AsmCmd::SystemNets => {
                self.assembly_toggle_system_nets(key);
            }
        }
    }

    /// Q-215 ph2 (c) (spec §7b.5): the Assembly menu of the menu bar, drawn from [`AsmCmd::MENU`]. Q-295 (G27 D4):
    /// always listed; it acts on the focused assembly, else on the only open one (fronted on use); without one every
    /// item is greyed with the reason.
    pub(crate) fn assembly_menu(&mut self, ui: &mut egui::Ui) {
        let target = self.assembly_target();
        let none = target.as_ref().err().copied();
        let k = target.clone().unwrap_or_default();
        let mut used = None;
        ui.menu_button("Assembly", |ui| {
            let doc = self.assembly_docs.get(&k);
            for cmd in AsmCmd::MENU {
                if cmd.starts_group() {
                    ui.separator();
                }
                let on = none.is_none() && doc.is_some_and(|d| cmd.enabled(d));
                if ui
                    .add_enabled(on, egui::Button::new(cmd.menu_text()))
                    .on_hover_text(cmd.hover())
                    .on_disabled_hover_text(none.unwrap_or(cmd.needs()))
                    .clicked()
                {
                    used = Some(cmd);
                }
            }
            if used.is_some() {
                ui.close();
            }
            ui.separator();
            self.solidcraft_live_item(ui);
            self.fusion_addin_item(ui);
        });
        if let Some(cmd) = used {
            self.assembly_run(&k, cmd);
            if cmd != AsmCmd::OpenBoard && self.focused_assembly().as_deref() != Some(k.as_str()) {
                self.show_assembly(&k);
            }
        }
    }
}

impl crate::TracetiumApp {
    /// An export of the assembly as `label` where the same export of a board is: File › Export › Assembly STEP,
    /// Reports › Assembly BOM.
    pub(crate) fn export_assembly_item(&mut self, ui: &mut egui::Ui, cmd: AsmCmd, label: &str) {
        let target = self.assembly_target();
        let on = target
            .as_ref()
            .is_ok_and(|k| self.assembly_docs.get(k).is_some_and(|d| cmd.enabled(d)));
        let why = target.as_ref().err().copied().unwrap_or(cmd.needs());
        if ui
            .add_enabled(on, egui::Button::new(label))
            .on_hover_text(cmd.hover())
            .on_disabled_hover_text(why)
            .clicked()
        {
            if let Ok(k) = target {
                self.assembly_run(&k, cmd);
                self.show_assembly(&k);
            }
            ui.close();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_model::assembly::Assembly;
    use tr_model::our_id::SeededIds;

    fn doc(boards: usize, connectors: usize) -> AssemblyDoc {
        let mut ids = SeededIds::new(7);
        let mut asm = Assembly::new("Sys", &mut ids).unwrap();
        let mut bs = Vec::new();
        for i in 0..boards {
            bs.push(
                asm.add_board(&mut ids, &format!("b{i}.PrjPcb"), &format!("b{i}.PcbDoc"))
                    .unwrap(),
            );
        }
        for i in 0..connectors {
            asm.add_connector(
                &mut ids,
                bs[i % bs.len()],
                &format!("J{i}"),
                None,
                &["1", "2"],
            )
            .unwrap();
        }
        let dir = std::env::temp_dir().join(format!("tr-asm-cmds-{}", std::process::id()));
        AssemblyDoc::with_ids(dir.join("Sys.TrMbd"), asm, Box::new(SeededIds::new(9)))
    }

    fn on(d: &AssemblyDoc) -> Vec<AsmCmd> {
        AsmCmd::ALL.into_iter().filter(|c| c.enabled(d)).collect()
    }

    #[test]
    fn an_empty_assembly_offers_add_reload_parts_and_system_nets_only() {
        let d = doc(0, 0);
        assert_eq!(
            on(&d),
            vec![
                AsmCmd::AddBoard,
                AsmCmd::ReloadBoards,
                AsmCmd::AddPart,
                AsmCmd::SystemNets
            ]
        );
    }

    #[test]
    fn a_board_enables_import_and_check_a_selected_row_remove_board() {
        let mut d = doc(1, 0);
        assert_eq!(
            on(&d),
            vec![
                AsmCmd::AddBoard,
                AsmCmd::ReloadBoards,
                AsmCmd::ImportConnectors,
                AsmCmd::AddHarness,
                AsmCmd::AddPart,
                AsmCmd::CheckAssembly,
                AsmCmd::ExportStep,
                AsmCmd::ExportBom,
                AsmCmd::SystemNets
            ]
        );
        let first = d.assembly().boards().next().map(|b| b.id());
        d.selected = first;
        assert!(AsmCmd::RemoveBoard.enabled(&d));
        assert!(AsmCmd::OpenBoard.enabled(&d));
        assert!(AsmCmd::BoardPlacement.enabled(&d));
    }

    #[test]
    fn connector_selection_drives_connect_remove_and_disconnect() {
        let mut d = doc(2, 2);
        let cs: Vec<_> = d.assembly().connectors().map(|c| c.id()).collect();
        assert!(!AsmCmd::ConnectDirect.enabled(&d));
        assert!(!AsmCmd::RemoveConnector.enabled(&d));
        d.sel_connectors = vec![cs[0]];
        assert!(!AsmCmd::ConnectDirect.enabled(&d));
        assert!(AsmCmd::RemoveConnector.enabled(&d));
        d.sel_connectors = cs.clone();
        assert!(AsmCmd::ConnectDirect.enabled(&d));
        assert!(!AsmCmd::Disconnect.enabled(&d));
        let c = d.connect_selected().unwrap();
        assert_eq!(d.sel_connection, Some(c));
        assert!(AsmCmd::Disconnect.enabled(&d));
    }

    #[test]
    fn labels_are_unique_and_menu_texts_keep_the_known_labels() {
        let labels: std::collections::BTreeSet<_> = AsmCmd::ALL.iter().map(|c| c.label()).collect();
        assert_eq!(labels.len(), AsmCmd::ALL.len());
        let menu: Vec<String> = AsmCmd::MENU.iter().map(|c| c.menu_text()).collect();
        assert_eq!(
            menu,
            [
                "Add Board Project…",
                "Remove Board  Del",
                "Open Board Project",
                "Board Placement…",
                "Put on Connected Board",
                "Reload Boards",
                "Import Connectors…",
                "Connect Direct",
                "Disconnect  Del",
                "Remove Connector  Del",
                "Connect with Harness",
                "Add Harness File…",
                "Remove Harness  Del",
                "Wire List",
                "Add Mechanical Part…",
                "Remove Mechanical Part  Del",
                "Check Assembly",
                "Export STEP",
                "Assembly BOM",
            ]
        );
        // every greyed state says what to do, unless the command is always enabled with a target
        for c in AsmCmd::ALL {
            let always = matches!(
                c,
                AsmCmd::AddBoard | AsmCmd::ReloadBoards | AsmCmd::AddPart | AsmCmd::SystemNets
            );
            assert_eq!(c.needs().is_empty(), always, "{c:?}");
            assert!(!c.hover().is_empty(), "{c:?}");
        }
    }
}
