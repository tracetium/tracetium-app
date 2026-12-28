//! Edit Net (Q-102, Q-123 – P-pcb-0801): the Connection Color of a board net (the colour of its connection lines,
//! RefEDA `Nets6` `COLOR`; Default = no colour of its own, the Connection Lines system colour) and its switches –
//! Hide Connections and Remove Loops (automatic loop removal of Interactive Routing for this net; RefEDA `Nets6`
//! `LOOPREMOVAL`). Opened with right-click › Net Actions › Edit Net… on copper of a net. OK applies everything as
//! ONE undo step "Edit Net"; Cancel, Esc and × close without a change.

/// The open window: the board, the net and the switches as they are in the window.
#[derive(Clone, Debug, PartialEq)]
pub struct EditNet {
    pub doc: String,
    pub net: tr_model::NetId,
    pub name: String,
    pub hide_connections: bool,
    pub remove_loops: bool,
    /// Connection Color as RefEDA stores it (0x00BBGGRR); `None` = the system colour.
    pub color: Option<u32>,
    /// The Connection Color typed as `#RRGGBB` (applied to `color` as soon as it is a colour).
    pub hex: String,
}

impl EditNet {
    pub fn new(doc: &str, board: &tr_model::Board, net: tr_model::NetId) -> Option<EditNet> {
        let n = board.net(net)?;
        Some(EditNet {
            doc: doc.to_string(),
            net,
            name: n.name.clone(),
            hide_connections: n.hide_connections,
            remove_loops: !n.keep_loops,
            color: n.color,
            hex: String::new(),
        })
    }

    /// OK would change the net.
    pub fn changes(&self, board: &tr_model::Board) -> bool {
        board.net(self.net).is_some_and(|n| {
            n.hide_connections != self.hide_connections
                || n.keep_loops == self.remove_loops
                || n.color != self.color
        })
    }
}

/// Apply the window's switches to the net as ONE undo step; false when nothing changes (no undo step).
pub fn apply(ed: &mut tr_edit::BoardEditor, w: &EditNet) -> bool {
    if !w.changes(&ed.board) {
        return false;
    }
    let (hide, keep, color) = (w.hide_connections, !w.remove_loops, w.color);
    ed.edit_with("Edit Net", |b| {
        if let Some(x) = b.net_mut(w.net) {
            x.hide_connections = hide;
            x.keep_loops = keep;
            x.color = color;
        }
    });
    true
}

impl crate::TracetiumApp {
    /// Right-click › Net Actions › Edit Net… for net `net` of board `doc`.
    pub fn open_edit_net(&mut self, doc: &str, net: tr_model::NetId) -> bool {
        let w = self
            .project
            .as_mut()
            .and_then(|p| p.load_board(doc).as_ref().ok())
            .and_then(|lb| EditNet::new(doc, lb.board(), net));
        self.edit_net = w;
        self.edit_net.is_some()
    }

    /// OK of the Edit Net window: the switches go to the net (one undo step), the window closes.
    pub fn edit_net_ok(&mut self) -> bool {
        let Some(w) = self.edit_net.take() else {
            return false;
        };
        let Some(Some(Ok(lb))) = self.project.as_mut().map(|p| p.boards.get_mut(&w.doc)) else {
            return false;
        };
        let changed = apply(&mut lb.ed, &w);
        if changed {
            lb.refresh();
            self.messages.push(format!(
                "Edit Net {}: Hide Connections {}, Remove Loops {}, Connection Color {}",
                w.name,
                if w.hide_connections { "on" } else { "off" },
                if w.remove_loops { "on" } else { "off" },
                color_text(w.color)
            ));
        }
        changed
    }

    /// The Edit Net window (not modal).
    pub(crate) fn edit_net_window(&mut self, ui: &mut egui::Ui) {
        let Some(mut w) = self.edit_net.take() else {
            return;
        };
        // the colour a net without its own is drawn in (View Configuration › Connection Lines of that board)
        let system = self
            .project
            .as_ref()
            .and_then(|p| p.layers.get(&w.doc))
            .map_or(tr_render::palette::PCB_CONNECTION, |st| {
                st.line_look().system
            });
        let mut open = true;
        let (mut ok, mut cancel) = (false, false);
        let dlg = crate::dialog_window(ui.ctx(), format!("Edit Net – {}", w.name))
            .id(egui::Id::new("edit_net"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ui.ctx(), |ui| {
                egui::Grid::new("edit_net_grid").num_columns(2).show(ui, |ui| {
                    ui.label("Net Name");
                    ui.label(&w.name);
                    ui.end_row();
                    ui.label("Connection Color");
                    ui.horizontal(|ui| {
                        let mut c = w
                            .color
                            .map_or(system, crate::connections::refeda_color);
                        if egui::color_picker::color_edit_button_srgba(
                            ui,
                            &mut c,
                            egui::color_picker::Alpha::Opaque,
                        )
                        .on_hover_text("Colour of this net's connection lines")
                        .changed()
                        {
                            w.color = Some(to_refeda(c));
                            // R-Q-123 (review S3-1): the text field follows the picked colour
                            w.hex = format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b());
                        }
                        ui.label(color_text(w.color));
                        let r = ui.add(
                            egui::TextEdit::singleline(&mut w.hex)
                                .desired_width(80.0)
                                .hint_text("#RRGGBB"),
                        );
                        if r.changed() {
                            if let Some([red, g, b]) = crate::connections::parse_hex(&w.hex) {
                                w.color = Some(to_refeda(egui::Color32::from_rgb(red, g, b)));
                            }
                        }
                        if w.color.is_some()
                            && ui
                                .small_button("Default")
                                .on_hover_text("No colour of its own: the Connection Lines system colour (View Configuration)")
                                .clicked()
                        {
                            w.color = None;
                            // R-Q-123 (review S3-1): no stale #RRGGBB beside Default
                            w.hex.clear();
                        }
                    });
                    ui.end_row();
                });
                ui.separator();
                ui.checkbox(&mut w.hide_connections, "Hide Connections")
                    .on_hover_text("The connection lines of this net are not drawn (View › Connections).");
                ui.checkbox(&mut w.remove_loops, "Remove Loops").on_hover_text(
                    "Interactive Routing removes the old route of this net when a new one closes a loop with it (with Tools › PCB Preferences › Interactive Routing › Automatically Remove Loops on).",
                );
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("OK").on_hover_text("Enter").clicked() {
                        ok = true;
                    }
                    if ui.button("Cancel").on_hover_text("Esc").clicked() {
                        cancel = true;
                    }
                });
                if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    ok = true;
                }
            });
        crate::esc_closes(ui.ctx(), &dlg, &mut open);
        if !open || cancel {
            return;
        }
        self.edit_net = Some(w);
        if ok {
            self.edit_net_ok();
        }
    }
}

/// A colour as RefEDA stores it (0x00BBGGRR).
pub fn to_refeda(c: egui::Color32) -> u32 {
    c.r() as u32 | (c.g() as u32) << 8 | (c.b() as u32) << 16
}

/// `#RRGGBB` of a stored net colour, `Default` without one.
pub fn color_text(c: Option<u32>) -> String {
    match c {
        Some(v) => {
            let k = crate::connections::refeda_color(v);
            format!("#{:02X}{:02X}{:02X}", k.r(), k.g(), k.b())
        }
        None => "Default".to_string(),
    }
}
