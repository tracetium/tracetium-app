//! Undo / redo for the multi-board assembly document (`.TrMbd`).
//!
//! An edit is a **transaction**: a label (shown by Edit › Undo / Redo) and a list of commands. Commands carry the
//! objects they add or take out, never a snapshot of the whole assembly – an assembly with many pin maps stays cheap
//! to edit. Undo runs the inverse commands in reverse order; redo runs the commands again. Objects keep their IDs
//! through undo / redo: a removed board entry is put back with [`Assembly::restore_board`], the same object.
//!
//! Removing a board takes out its dependants first (the connections that use one of its connectors, then its
//! connector references) and undo restores them in reverse order, so the model's "refused while referenced" rule
//! holds at every step.
//!
//! Dirty tracking: every content state has a number ([`AssemblyEditor::revision`]); a new transaction gets a new
//! number, undo / redo go back to the number the state had. The document is modified while the revision differs from
//! the one saved last ([`AssemblyEditor::mark_saved`]) – undoing back to the saved state makes it clean again.
//!
//! Phase 3 (spec §7c): connector references and connections. Import Connectors adds references to components of
//! a board, Connect Direct joins two of them (default pin map: equal pin numbers), the pin map is replaced as a
//! whole, and a reload of a board stores what [`tr_model::assembly_link::resolve`] found (a followed designator,
//! a changed pin list) as one transaction. Removing a connector reference takes its connections out first.
//! Phase 4b (spec §7e): the place of a board's block in the block view. Moving a block is one transaction; the
//! first move also stores the automatic places of the blocks that had none, so no block shifts because another one
//! was placed. Phase 5 (spec §7f): the placement of a board in space. Setting the origin, a quarter turn and
//! setting the three angles are one transaction each; the stored `side_up` follows the rotation in the same step.
//!
//! Harness files: a change of a harness document (`.TrHar`) the assembly refers to is a step of the same history
//! ([`AssemblyEditor::edit_harness_file`]); the contents changed here are kept per file until the tab writes them.
//!
//! Licence: MIT OR Apache-2.0.

use std::collections::BTreeMap;

use tr_model::assembly::{
    check_block, check_origin, Assembly, AssemblyError, Axis, BoardEntry, Connection, ConnectorRef,
    ConnectorState, ErrorKind, SideUp, Transform,
};
use tr_model::assembly_harness::{HarnessUse, Via};
use tr_model::assembly_link::{is_referenced_by, BoardComponent, Resolved};
use tr_model::assembly_part::PartUse;
use tr_model::assembly_part_connector::PartConnector;
use tr_model::assembly_view;
use tr_model::harness::{Harness, HarnessError};
use tr_model::our_id::{IdSource, OsIds, OurId};
use tr_model::units::Coord;

/// One reversible step of an assembly edit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssemblyCommand {
    /// Puts the board entry in (undo takes it out again).
    AddBoard(BoardEntry),
    /// Takes the board entry out together with its dependants: `connections` (those using one of its connectors) go
    /// first, then `connectors`, then the entry; undo restores them in the reverse order.
    RemoveBoard {
        entry: BoardEntry,
        connectors: Vec<ConnectorRef>,
        connections: Vec<Connection>,
    },
    /// Changes the designator of board entry `id` from `old` to `new`.
    SetDesignator { id: OurId, old: String, new: String },
    /// Puts the connector reference in (undo takes it out again).
    AddConnector(ConnectorRef),
    /// Takes the connector reference out; the `connections` using it go first and undo restores them last.
    RemoveConnector {
        entry: ConnectorRef,
        connections: Vec<Connection>,
    },
    /// Changes what connector reference `id` stores about its component (designator, source key, pins).
    SetConnector {
        id: OurId,
        old: ConnectorState,
        new: ConnectorState,
    },
    /// Puts the connection in (undo takes it out again).
    AddConnection(Connection),
    /// Takes the connection out (undo puts the same object back).
    RemoveConnection(Connection),
    /// Replaces the pin map of connection `id`.
    SetPinMap {
        id: OurId,
        old: Vec<(String, String)>,
        new: Vec<(String, String)>,
    },
    /// Changes the stored place of board entry `id`'s block in the block view (`None` = not placed).
    SetBlock {
        id: OurId,
        old: Option<[Coord; 2]>,
        new: Option<[Coord; 2]>,
    },
    /// Puts a harness entry in (`old` is `None`), takes it out (`new` is `None`) or replaces it by another state.
    SetHarness {
        old: Option<HarnessUse>,
        new: Option<HarnessUse>,
    },
    /// Puts a mechanical part in (`old` is `None`), takes it out (`new` is `None`) or replaces it by another state.
    SetPart {
        old: Option<PartUse>,
        new: Option<PartUse>,
    },
    /// Changes the content of the harness file `file` (relative to the assembly file).
    SetHarnessFile {
        file: String,
        old: Box<Harness>,
        new: Box<Harness>,
    },
    /// Changes the placement of board entry `id` in space: the transform and the side that faces up.
    SetPlacement {
        id: OurId,
        old: (Transform, SideUp),
        new: (Transform, SideUp),
    },
}

/// A labelled list of commands: one Undo step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssemblyTxn {
    pub label: String,
    pub commands: Vec<AssemblyCommand>,
    /// Revision of the content before / after the transaction.
    before: u64,
    after: u64,
}

/// An assembly with its undo / redo history and its modified state.
pub struct AssemblyEditor {
    asm: Assembly,
    undo: Vec<AssemblyTxn>,
    redo: Vec<AssemblyTxn>,
    /// Number of the current content state (changes on every edit, undo and redo).
    revision: u64,
    /// The revision written to the file last; `None` = no saved state is reachable any more.
    saved_revision: Option<u64>,
    /// The next unused revision number.
    next_revision: u64,
    /// The harness files a step of the history has changed, with their content now.
    harness_files: BTreeMap<String, Harness>,
    /// Where the IDs of new objects come from.
    ids: Box<dyn IdSource>,
}

impl std::fmt::Debug for AssemblyEditor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AssemblyEditor")
            .field("asm", &self.asm)
            .field("undo", &self.undo.len())
            .field("redo", &self.redo.len())
            .field("revision", &self.revision)
            .field("saved_revision", &self.saved_revision)
            .finish_non_exhaustive()
    }
}

impl AssemblyEditor {
    /// An editor for an assembly as read from its file (or just created and saved): clean, no history; new IDs come
    /// from the operating system's random source.
    pub fn new(asm: Assembly) -> AssemblyEditor {
        AssemblyEditor::with_ids(asm, Box::new(OsIds))
    }

    /// As [`AssemblyEditor::new`] with a given ID source (tests and samples use a seeded one).
    pub fn with_ids(asm: Assembly, ids: Box<dyn IdSource>) -> AssemblyEditor {
        AssemblyEditor {
            asm,
            undo: Vec::new(),
            redo: Vec::new(),
            revision: 0,
            saved_revision: Some(0),
            next_revision: 1,
            harness_files: BTreeMap::new(),
            ids,
        }
    }

    /// The assembly as it is now.
    pub fn assembly(&self) -> &Assembly {
        &self.asm
    }

    /// Number of the current content state: differs whenever the content may differ (UI caches compare it).
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The revision written to the file last (`None` when that state can no longer be reached by undo / redo).
    pub fn saved_revision(&self) -> Option<u64> {
        self.saved_revision
    }

    /// The content differs from the file written last.
    pub fn is_dirty(&self) -> bool {
        self.saved_revision != Some(self.revision)
    }

    /// The current content was written to the file.
    pub fn mark_saved(&mut self) {
        self.saved_revision = Some(self.revision);
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo_label(&self) -> Option<&str> {
        self.undo.last().map(|t| t.label.as_str())
    }

    pub fn redo_label(&self) -> Option<&str> {
        self.redo.last().map(|t| t.label.as_str())
    }

    /// Number of undo steps.
    pub fn undo_depth(&self) -> usize {
        self.undo.len()
    }

    /// Adds a board entry (next free designator `MB<n>`, identity transform, top side up) as one transaction
    /// "Add Board MB<n>". `project` is relative to the assembly file, `board` as the project lists it, both with
    /// `/`. Refused – nothing changed, no transaction – when a path is not valid.
    pub fn add_board(&mut self, project: &str, board: &str) -> Result<OurId, AssemblyError> {
        // the model builds the entry (ID, designator, defaults); it is taken out again and put in by the command,
        // so the forward step of the transaction and its redo are the same code
        let id = self.asm.add_board(self.ids.as_mut(), project, board)?;
        let entry = self.asm.remove_board(id)?;
        let label = format!("Add Board {}", entry.designator);
        self.run(&label, vec![AssemblyCommand::AddBoard(entry)])?;
        Ok(id)
    }

    /// Removes board entry `id` with its connector references and the connections using them, as one transaction
    /// "Remove Board <designator>".
    pub fn remove_board(&mut self, id: OurId) -> Result<(), AssemblyError> {
        let entry = self
            .asm
            .board(id)
            .cloned()
            .ok_or_else(|| unknown("boards", id, "no such board entry"))?;
        let connectors: Vec<ConnectorRef> = self
            .asm
            .connectors()
            .filter(|c| c.board() == id)
            .cloned()
            .collect();
        let connections: Vec<Connection> = self
            .asm
            .connections()
            .filter(|n| {
                connectors
                    .iter()
                    .any(|c| n.a() == c.id() || n.b() == Some(c.id()))
            })
            .cloned()
            .collect();
        let label = format!("Remove Board {}", entry.designator);
        let gone: Vec<OurId> = connectors.iter().map(ConnectorRef::id).collect();
        let mut commands = self.unplug_from(&gone);
        commands.push(AssemblyCommand::RemoveBoard {
            entry,
            connectors,
            connections,
        });
        self.run(&label, commands)
    }

    /// Renames board entry `id` as one transaction "Rename <old> to <new>". Refused – nothing changed, no
    /// transaction – when `new` is empty, holds a control character or is the designator of another entry; the same
    /// name again is no edit (`Ok`, no transaction).
    pub fn rename_board(&mut self, id: OurId, new: &str) -> Result<(), AssemblyError> {
        let old = self
            .asm
            .board(id)
            .map(|b| b.designator.clone())
            .ok_or_else(|| unknown("boards", id, "no such board entry"))?;
        if new == old {
            return Ok(());
        }
        let label = format!("Rename {old} to {new}");
        self.run(
            &label,
            vec![AssemblyCommand::SetDesignator {
                id,
                old,
                new: new.to_string(),
            }],
        )
    }

    /// Puts the block of board entry `id` at `to` (top-left corner, snapped to the grid of the block view) as one
    /// transaction "Move Block <designator>". Blocks that have no stored place yet get their automatic place stored
    /// in the same transaction, so they stay where the user sees them. The place the block already has is no edit
    /// (`Ok`, no transaction); a place outside the view's range is refused and changes nothing.
    pub fn move_block(&mut self, id: OurId, to: [Coord; 2]) -> Result<(), AssemblyError> {
        let entry = self
            .asm
            .board(id)
            .ok_or_else(|| unknown("boards", id, "no such board entry"))?;
        let to = [assembly_view::snap(to[0]), assembly_view::snap(to[1])];
        if entry.block == Some(to) {
            return Ok(());
        }
        let label = format!("Move Block {}", entry.designator);
        let old = entry.block;
        let mut commands: Vec<AssemblyCommand> = assembly_view::layout(&self.asm)
            .blocks
            .iter()
            .filter(|b| !b.placed && b.board != id)
            .map(|b| AssemblyCommand::SetBlock {
                id: b.board,
                old: None,
                new: Some(b.at),
            })
            .collect();
        commands.push(AssemblyCommand::SetBlock {
            id,
            old,
            new: Some(to),
        });
        self.run(&label, commands)
    }

    /// Puts the origin of board entry `id` at `origin` (X / Y / Z of the assembly, internal units) as one
    /// transaction "Move <designator>"; the rotation stays. The place it already has is no edit (`Ok`, no
    /// transaction); a place further than the placement limit from the assembly's origin is refused.
    pub fn set_origin(&mut self, id: OurId, origin: [Coord; 3]) -> Result<(), AssemblyError> {
        let (name, now) = self.placed(id)?;
        let label = format!("Move {name}");
        let to = Transform {
            origin,
            rotation: now.rotation,
        };
        self.set_placement(id, &label, to)
    }

    /// Turns board entry `id` by `quarters` × 90° about `axis` of the assembly through the board's origin as one
    /// transaction "Rotate <designator> 90° about X" (the angle named is the turn made: 90°, 180° or −90°).
    /// Exact – four turns give the first matrix again. A whole number of full turns is no edit.
    pub fn turn_board(
        &mut self,
        id: OurId,
        axis: Axis,
        quarters: i32,
    ) -> Result<(), AssemblyError> {
        let (name, now) = self.placed(id)?;
        let angle = match quarters.rem_euclid(4) {
            0 => return Ok(()),
            1 => "90°",
            2 => "180°",
            _ => "−90°",
        };
        let label = format!("Rotate {name} {angle} about {}", axis.as_str());
        let to = now.quarter_turned(axis, quarters);
        self.set_placement(id, &label, to)
    }

    /// Sets the rotation of board entry `id` from three angles in degrees (about X first, then Y, then Z of the
    /// assembly – [`Transform::rotation_of_angles`]) as one transaction "Rotate <designator>"; the origin stays.
    /// The rotation it already has is no edit; an angle that is not a number is refused.
    pub fn set_angles(&mut self, id: OurId, degrees: [f64; 3]) -> Result<(), AssemblyError> {
        let (name, now) = self.placed(id)?;
        let label = format!("Rotate {name}");
        let rotation = Transform::rotation_of_angles(degrees).map_err(|why| AssemblyError {
            kind: ErrorKind::Value,
            field: self.transform_field(id, "rotation"),
            line: None,
            message: why,
        })?;
        let to = Transform {
            origin: now.origin,
            rotation,
        };
        self.set_placement(id, &label, to)
    }

    /// Puts board entry `id` back where a new board entry is: origin at the assembly's origin, no rotation, top
    /// side up – one transaction "Reset Placement <designator>". A board that is there already is no edit.
    pub fn reset_placement(&mut self, id: OurId) -> Result<(), AssemblyError> {
        let label = format!("Reset Placement {}", self.placed(id)?.0);
        self.set_placement(id, &label, Transform::IDENTITY)
    }

    /// Gives board entry `id` the placement `to` on the board named `other` as one transaction "Put <designator> on
    /// <other>". The placement it already has is no edit; a place out of range is refused.
    pub fn put_board_on(
        &mut self,
        id: OurId,
        other: &str,
        to: Transform,
    ) -> Result<(), AssemblyError> {
        let label = format!("Put {} on {other}", self.placed(id)?.0);
        self.set_placement(id, &label, to)
    }

    /// Gives board entry or part `id` the placement `to` it has in the program `other` as one transaction "Place
    /// <designator> as in <other>". The placement it already has is no edit; a place out of range is refused.
    pub fn place_as_in(
        &mut self,
        id: OurId,
        other: &str,
        to: Transform,
    ) -> Result<(), AssemblyError> {
        let label = format!("Place {} as in {other}", self.placed(id)?.0);
        self.set_placement(id, &label, to)
    }

    /// Designator and placement of a board entry or a mechanical part.
    fn placed(&self, id: OurId) -> Result<(&str, Transform), AssemblyError> {
        self.asm.placed(id).ok_or_else(|| no_board(id))
    }

    /// The field of `what` (origin, rotation) in the transform of board entry or mechanical part `id`, for an error.
    fn transform_field(&self, id: OurId, what: &str) -> String {
        let list = if self.asm.part(id).is_some() {
            "parts"
        } else {
            "boards"
        };
        format!("{list}[{id}].transform.{what}")
    }

    /// One transaction `label` that gives board entry `id` the transform `to` and the side up that follows from
    /// it. Nothing to change = no transaction; an origin out of range is refused.
    fn set_placement(
        &mut self,
        id: OurId,
        label: &str,
        to: Transform,
    ) -> Result<(), AssemblyError> {
        self.placed(id)?;
        if let Err(why) = check_origin(to.origin) {
            return Err(AssemblyError {
                kind: ErrorKind::Value,
                field: self.transform_field(id, "origin"),
                line: None,
                message: why,
            });
        }
        if let Some(old) = self.asm.part(id).cloned() {
            let mut new = old.clone();
            new.transform = to;
            return self.change_part(label, Some(old), Some(new));
        }
        let entry = self.asm.board(id).ok_or_else(|| no_board(id))?;
        let old = (entry.transform, entry.side_up);
        let new = (to, to.side_up());
        if old == new {
            return Ok(());
        }
        self.run(label, vec![AssemblyCommand::SetPlacement { id, old, new }])
    }

    /// Adds a mechanical part: an entry named after `name` that refers to the STEP file `file` (relative to the
    /// assembly file), placed at `at`, as one transaction "Add Part Chassis".
    pub fn add_part(
        &mut self,
        name: &str,
        file: &str,
        at: Transform,
    ) -> Result<OurId, AssemblyError> {
        let name = self.asm.next_part_designator(name);
        let mut new = PartUse::new(self.ids.as_mut(), &name, file);
        new.transform = at;
        let id = new.id();
        self.change_part(&format!("Add Part {name}"), None, Some(new))?;
        Ok(id)
    }

    /// Takes part `id` out of the assembly as one transaction "Remove Part Chassis". The STEP file stays.
    pub fn remove_part(&mut self, id: OurId) -> Result<(), AssemblyError> {
        let old = self.part(id)?;
        let label = format!("Remove Part {}", old.designator);
        let gone: Vec<OurId> = old.connectors.iter().map(|c| c.id()).collect();
        let mut commands = self.unplug_from(&gone);
        commands.push(AssemblyCommand::SetPart {
            old: Some(old),
            new: None,
        });
        self.run(&label, commands)
    }

    /// Changes part `id` by `change` as one transaction "<what> <designator>"; nothing changed = no transaction.
    pub fn edit_part(
        &mut self,
        id: OurId,
        what: &str,
        change: impl FnOnce(&mut PartUse),
    ) -> Result<(), AssemblyError> {
        let old = self.part(id)?;
        let mut new = old.clone();
        change(&mut new);
        let label = format!("{what} {}", old.designator);
        self.change_part(&label, Some(old), Some(new))
    }

    /// Adds a connector to part `id` at `at`, with the pins 1 and 2 and the cable leaving along `out` (both in the
    /// coordinates of its file), as one transaction "Add Connector Motor:J1".
    pub fn add_part_connector(
        &mut self,
        id: OurId,
        at: [Coord; 3],
        out: [f64; 3],
    ) -> Result<OurId, AssemblyError> {
        let old = self.part(id)?;
        let mut new = old.clone();
        let mut c = PartConnector::new(self.ids.as_mut(), &old.next_connector(), at);
        c.set_pins(vec!["1".to_string(), "2".to_string()]);
        c.point_along(out);
        let made = c.id();
        let label = format!("Add Connector {}:{}", old.designator, c.designator);
        new.connectors.push(c);
        self.change_part(&label, Some(old), Some(new))?;
        Ok(made)
    }

    /// Changes connector `id` of a part by `change` as one transaction "<what> Motor:J1".
    pub fn edit_part_connector(
        &mut self,
        id: OurId,
        what: &str,
        change: impl FnOnce(&mut PartConnector),
    ) -> Result<(), AssemblyError> {
        let part = self.asm.part_connector(id).map(|(p, _)| p.clone());
        let old = part.ok_or_else(|| unknown("parts", id, "no such connector"))?;
        let mut new = old.clone();
        if let Some(c) = new.connectors.iter_mut().find(|c| c.id() == id) {
            change(c);
        }
        let label = format!("{what} {}", self.end_name(id));
        self.change_part(&label, Some(old), Some(new))
    }

    /// Takes connector `id` off its part as one transaction "Remove Connector Motor:J1". A harness plugged into it
    /// is pulled out.
    pub fn remove_part_connector(&mut self, id: OurId) -> Result<(), AssemblyError> {
        let part = self.asm.part_connector(id).map(|(p, _)| p.clone());
        let old = part.ok_or_else(|| unknown("parts", id, "no such connector"))?;
        let mut new = old.clone();
        new.connectors.retain(|c| c.id() != id);
        let label = format!("Remove Connector {}", self.end_name(id));
        let mut commands = self.unplug_from(&[id]);
        commands.push(AssemblyCommand::SetPart {
            old: Some(old),
            new: Some(new),
        });
        self.run(&label, commands)
    }

    fn part(&self, id: OurId) -> Result<PartUse, AssemblyError> {
        let part = self.asm.part(id).cloned();
        part.ok_or_else(|| unknown("parts", id, "no such part"))
    }

    fn change_part(
        &mut self,
        label: &str,
        old: Option<PartUse>,
        new: Option<PartUse>,
    ) -> Result<(), AssemblyError> {
        if old == new {
            return Ok(());
        }
        self.run(label, vec![AssemblyCommand::SetPart { old, new }])
    }

    /// Import Connectors: adds a connector reference on board entry `board` for each of `components` that the
    /// board entry does not reference yet (same source key, or – when one side has no key – same designator), as
    /// one transaction "Import Connectors <board> (<n>)". Returns the new references in the order given; nothing
    /// new = no transaction.
    pub fn import_connectors(
        &mut self,
        board: OurId,
        components: &[BoardComponent],
    ) -> Result<Vec<OurId>, AssemblyError> {
        let name = self
            .asm
            .board(board)
            .map(|b| b.designator.clone())
            .ok_or_else(|| unknown("boards", board, "no such board entry"))?;
        let mut entries: Vec<ConnectorRef> = Vec::new();
        for component in components {
            let known = self
                .asm
                .connectors()
                .filter(|c| c.board() == board)
                .chain(entries.iter())
                .any(|c| is_referenced_by(component, &c.designator, c.source_key.as_deref()));
            if known {
                continue;
            }
            let pins: Vec<&str> = component.pins.iter().map(String::as_str).collect();
            // built by the model (ID, checks), taken out again and put in by the command – as `add_board`
            let id = self.asm.add_connector(
                self.ids.as_mut(),
                board,
                &component.designator,
                component.source_key.as_deref(),
                &pins,
            )?;
            entries.push(self.asm.remove_connector(id)?);
        }
        let ids: Vec<OurId> = entries.iter().map(ConnectorRef::id).collect();
        let label = format!("Import Connectors {name} ({})", entries.len());
        self.run(
            &label,
            entries
                .into_iter()
                .map(AssemblyCommand::AddConnector)
                .collect(),
        )?;
        Ok(ids)
    }

    /// Removes connector reference `id` with the connections using it, as one transaction
    /// "Remove Connector <board>:<designator>".
    pub fn remove_connector(&mut self, id: OurId) -> Result<(), AssemblyError> {
        let entry = self
            .asm
            .connector(id)
            .cloned()
            .ok_or_else(|| unknown("connectors", id, "no such connector reference"))?;
        let connections: Vec<Connection> = self
            .asm
            .connections()
            .filter(|n| n.a() == id || n.b() == Some(id))
            .cloned()
            .collect();
        let label = format!("Remove Connector {}", self.end_name(id));
        let mut commands = self.unplug_from(&[id]);
        commands.push(AssemblyCommand::RemoveConnector { entry, connections });
        self.run(&label, commands)
    }

    /// The commands that pull every harness out of the connector references `gone` (the harnesses stay).
    fn unplug_from(&self, gone: &[OurId]) -> Vec<AssemblyCommand> {
        let mut commands = Vec::new();
        for old in self.asm.harnesses() {
            let mut new = old.clone();
            for (end, connector) in old.ends() {
                if gone.contains(connector) {
                    new.plug(*end, None);
                }
            }
            if new != *old {
                commands.push(AssemblyCommand::SetHarness {
                    old: Some(old.clone()),
                    new: Some(new),
                });
            }
        }
        commands
    }

    /// Adds a harness: an entry that refers to `file` (relative to the assembly file) with the next free designator,
    /// its connectors plugged in as `ends` says (harness connector, connector reference), as one transaction
    /// "Add Harness W1".
    pub fn add_harness(
        &mut self,
        file: &str,
        ends: &[(OurId, OurId)],
    ) -> Result<OurId, AssemblyError> {
        self.harness_instead(file, ends, None)
    }

    /// [`Self::add_harness`] that takes connection `instead` out in the same transaction.
    pub fn harness_instead(
        &mut self,
        file: &str,
        ends: &[(OurId, OurId)],
        instead: Option<OurId>,
    ) -> Result<OurId, AssemblyError> {
        let mut commands = Vec::new();
        if let Some(id) = instead {
            let entry = self.asm.connection(id).cloned();
            let entry = entry.ok_or_else(|| unknown("connections", id, "no such connection"))?;
            commands.push(AssemblyCommand::RemoveConnection(entry));
        }
        let name = self.asm.next_harness_designator();
        let mut entry = HarnessUse::new(self.ids.as_mut(), &name, file);
        for (end, connector) in ends {
            entry.plug(*end, Some(*connector));
        }
        let id = entry.id();
        commands.push(AssemblyCommand::SetHarness {
            old: None,
            new: Some(entry),
        });
        self.run(&format!("Add Harness {name}"), commands)?;
        Ok(id)
    }

    /// Takes harness `id` out of the assembly as one transaction "Remove Harness W1". The harness file stays.
    pub fn remove_harness(&mut self, id: OurId) -> Result<(), AssemblyError> {
        let old = self.harness(id)?;
        let label = format!("Remove Harness {}", old.designator);
        self.change_harness(&label, Some(old), None)
    }

    /// Renames harness `id` as one transaction "Rename W1 to MAIN".
    pub fn rename_harness(&mut self, id: OurId, name: &str) -> Result<(), AssemblyError> {
        let old = self.harness(id)?;
        let label = format!("Rename {} to {name}", old.designator);
        let mut new = old.clone();
        new.designator = name.to_string();
        self.change_harness(&label, Some(old), Some(new))
    }

    /// Plugs connector `end` of harness `id` into connector reference `into`, or pulls it out (`None`), as one
    /// transaction "Plug W1 into MB1:J1" / "Unplug W1 from MB1:J1". The routes of that end are forgotten: they led
    /// to the old place.
    pub fn plug_harness(
        &mut self,
        id: OurId,
        end: OurId,
        into: Option<OurId>,
    ) -> Result<(), AssemblyError> {
        let old = self.harness(id)?;
        let mut new = old.clone();
        let before = new.plug(end, into);
        if before == into {
            return Ok(());
        }
        let label = match (into, before) {
            (Some(c), _) => format!("Plug {} into {}", old.designator, self.end_name(c)),
            (None, Some(c)) => format!("Unplug {} from {}", old.designator, self.end_name(c)),
            (None, None) => return Ok(()),
        };
        self.change_harness(&label, Some(old), Some(new))
    }

    /// Stores routes – harness, its two connectors, the points between them or `None` for no route – as one
    /// transaction named `label`. The same routes again are no edit.
    pub fn set_routes(
        &mut self,
        label: &str,
        routes: Vec<(OurId, [OurId; 2], Option<Via>)>,
    ) -> Result<(), AssemblyError> {
        let mut changed: Vec<(HarnessUse, HarnessUse)> = Vec::new();
        for (id, [a, b], via) in routes {
            if !changed.iter().any(|(old, _)| old.id() == id) {
                let old = self.harness(id)?;
                changed.push((old.clone(), old));
            }
            if let Some((_, new)) = changed.iter_mut().find(|(old, _)| old.id() == id) {
                new.set_route(a, b, via);
            }
        }
        let commands = changed
            .into_iter()
            .filter(|(old, new)| old != new)
            .map(|(old, new)| AssemblyCommand::SetHarness {
                old: Some(old),
                new: Some(new),
            })
            .collect();
        self.run(label, commands)
    }

    fn harness(&self, id: OurId) -> Result<HarnessUse, AssemblyError> {
        self.asm
            .harness(id)
            .cloned()
            .ok_or_else(|| unknown("harnesses", id, "no such harness"))
    }

    fn change_harness(
        &mut self,
        label: &str,
        old: Option<HarnessUse>,
        new: Option<HarnessUse>,
    ) -> Result<(), AssemblyError> {
        if old == new {
            return Ok(());
        }
        self.run(label, vec![AssemblyCommand::SetHarness { old, new }])
    }

    /// Connect Direct: joins connector references `a` and `b` with the default pin map (every pin number both
    /// have, paired with itself) as one transaction "Connect <a> – <b>".
    pub fn connect_direct(&mut self, a: OurId, b: OurId) -> Result<OurId, AssemblyError> {
        let id = self.asm.connect_direct(self.ids.as_mut(), a, b)?;
        let entry = self.asm.remove_connection(id)?;
        let label = format!("Connect {}", self.connection_name(&entry));
        self.run(&label, vec![AssemblyCommand::AddConnection(entry)])?;
        Ok(id)
    }

    /// Removes connection `id` as one transaction "Disconnect <a> – <b>".
    pub fn disconnect(&mut self, id: OurId) -> Result<(), AssemblyError> {
        let entry = self
            .asm
            .connection(id)
            .cloned()
            .ok_or_else(|| unknown("connections", id, "no such connection"))?;
        let label = format!("Disconnect {}", self.connection_name(&entry));
        self.run(&label, vec![AssemblyCommand::RemoveConnection(entry)])
    }

    /// Replaces the pin map of connection `id` (pairs in any order) as one transaction
    /// "Change Pin Map <a> – <b>". The same map again is no edit (`Ok`, no transaction); a pair named twice or an
    /// unusable pin text is refused.
    pub fn set_pin_map(&mut self, id: OurId, pairs: &[(&str, &str)]) -> Result<(), AssemblyError> {
        let entry = self
            .asm
            .connection(id)
            .cloned()
            .ok_or_else(|| unknown("connections", id, "no such connection"))?;
        // the canonical form of the new map, from a scratch copy
        let mut scratch = entry.clone();
        scratch.set_pin_map(pairs)?;
        if scratch.pin_map() == entry.pin_map() {
            return Ok(());
        }
        let label = format!("Change Pin Map {}", self.connection_name(&entry));
        self.run(
            &label,
            vec![AssemblyCommand::SetPinMap {
                id,
                old: entry.pin_map().to_vec(),
                new: scratch.pin_map().to_vec(),
            }],
        )
    }

    /// After board entry `board` was read again: stores what the resolution found for each resolved reference
    /// whose stored state differs (designator followed, key taken over, pins changed) as one transaction
    /// "Update Connectors <board>". Unresolved references and references of other board entries are left alone.
    /// Returns the number of references changed; 0 = no transaction, the document stays as it was.
    pub fn apply_resolution(
        &mut self,
        board: OurId,
        resolved: &[Resolved],
    ) -> Result<usize, AssemblyError> {
        let name = self
            .asm
            .board(board)
            .map(|b| b.designator.clone())
            .ok_or_else(|| unknown("boards", board, "no such board entry"))?;
        let mut commands = Vec::new();
        for r in resolved.iter().filter(|r| r.is_resolved()) {
            let Some(stored) = self.asm.connector(r.connector) else {
                continue;
            };
            if stored.board() != board {
                continue;
            }
            // compare in the stored (canonical) form
            let mut scratch = stored.clone();
            scratch.set_state(&r.state)?;
            if scratch != *stored {
                commands.push(AssemblyCommand::SetConnector {
                    id: r.connector,
                    old: stored.state(),
                    new: scratch.state(),
                });
            }
        }
        let changed = commands.len();
        self.run(&format!("Update Connectors {name}"), commands)?;
        Ok(changed)
    }

    /// `<board designator>:<connector designator>` of connector reference `id` (the text of labels and lists).
    pub fn end_name(&self, id: OurId) -> String {
        end_name(&self.asm, id)
    }

    /// `<a> – <b>` of a connection; a harness connection reads `<a> – harness`.
    pub fn connection_name(&self, connection: &Connection) -> String {
        let b = match connection.b() {
            Some(b) => end_name(&self.asm, b),
            None => "harness".to_string(),
        };
        format!("{} – {b}", end_name(&self.asm, connection.a()))
    }

    /// Applies `commands` in order as ONE transaction named `label`. When a command is refused, the commands
    /// already applied are undone and the error is returned: the assembly is unchanged and no transaction is
    /// recorded. A successful transaction clears the redo history.
    pub fn run(
        &mut self,
        label: &str,
        commands: Vec<AssemblyCommand>,
    ) -> Result<(), AssemblyError> {
        if commands.is_empty() {
            return Ok(());
        }
        for (done, command) in commands.iter().enumerate() {
            if let Err(error) = forward(&mut self.asm, command) {
                for applied in commands[..done].iter().rev() {
                    backward(&mut self.asm, applied).expect("undo of a command just applied");
                }
                return Err(error);
            }
        }
        keep_files(&mut self.harness_files, commands.iter(), true);
        let before = self.revision;
        let after = self.fresh_revision();
        self.revision = after;
        self.undo.push(AssemblyTxn {
            label: label.to_string(),
            commands,
            before,
            after,
        });
        // a saved state that only redo could reach is gone with the redo history
        if let Some(saved) = self.saved_revision {
            if self.redo.iter().any(|t| t.after == saved) {
                self.saved_revision = None;
            }
        }
        self.redo.clear();
        Ok(())
    }

    /// Undoes the last transaction; `false` when there is none.
    pub fn undo(&mut self) -> bool {
        let Some(txn) = self.undo.pop() else {
            return false;
        };
        for command in txn.commands.iter().rev() {
            backward(&mut self.asm, command).expect("undo of a recorded command");
        }
        keep_files(&mut self.harness_files, txn.commands.iter().rev(), false);
        self.revision = txn.before;
        self.redo.push(txn);
        true
    }

    /// Redoes the transaction undone last; `false` when there is none.
    pub fn redo(&mut self) -> bool {
        let Some(txn) = self.redo.pop() else {
            return false;
        };
        for command in &txn.commands {
            forward(&mut self.asm, command).expect("redo of a recorded command");
        }
        keep_files(&mut self.harness_files, txn.commands.iter(), true);
        self.revision = txn.after;
        self.undo.push(txn);
        true
    }

    /// Changes the content of the harness file `file` from `old` to `new` as one transaction named `label`; the same
    /// content is no step. Refused when `new` breaks an invariant of the harness document.
    pub fn edit_harness_file(
        &mut self,
        label: &str,
        file: &str,
        old: &Harness,
        mut new: Harness,
    ) -> Result<(), HarnessError> {
        new.validate()?;
        // in the order of the file, so that it equals what is read back from there
        new.normalize();
        if *old != new {
            let command = AssemblyCommand::SetHarnessFile {
                file: file.to_string(),
                old: Box::new(old.clone()),
                new: Box::new(new),
            };
            self.run(label, vec![command])
                .expect("the assembly itself is not changed");
        }
        Ok(())
    }

    /// The harness files a step of the history has changed, with their content now.
    pub fn harness_files(&self) -> &BTreeMap<String, Harness> {
        &self.harness_files
    }

    /// The history ends here: no step can be undone or redone, and no content of a harness file is kept (another
    /// program wrote one, so the steps no longer fit it).
    pub fn forget_history(&mut self) {
        if self.is_dirty() {
            self.saved_revision = None;
        }
        self.undo.clear();
        self.redo.clear();
        self.harness_files.clear();
    }

    fn fresh_revision(&mut self) -> u64 {
        let r = self.next_revision;
        self.next_revision += 1;
        r
    }
}

/// Keeps the contents of the harness files after (`new`) or before the commands.
fn keep_files<'a>(
    files: &mut BTreeMap<String, Harness>,
    commands: impl Iterator<Item = &'a AssemblyCommand>,
    forward: bool,
) {
    for command in commands {
        if let AssemblyCommand::SetHarnessFile { file, old, new } = command {
            let now = if forward { new } else { old };
            files.insert(file.clone(), (**now).clone());
        }
    }
}

fn no_board(id: OurId) -> AssemblyError {
    unknown("boards", id, "no such board entry")
}

fn unknown(list: &str, id: OurId, message: &str) -> AssemblyError {
    AssemblyError {
        kind: ErrorKind::UnknownReference,
        field: format!("{list}[{id}]"),
        line: None,
        message: message.to_string(),
    }
}

fn designator_error(id: OurId, message: String) -> AssemblyError {
    AssemblyError {
        kind: ErrorKind::Value,
        field: format!("boards[{id}].designator"),
        line: None,
        message,
    }
}

fn end_name(asm: &Assembly, id: OurId) -> String {
    asm.plug_name(id).unwrap_or_else(|| id.to_string())
}

fn set_connector(
    asm: &mut Assembly,
    id: OurId,
    state: &ConnectorState,
) -> Result<(), AssemblyError> {
    asm.connector_mut(id)
        .ok_or_else(|| unknown("connectors", id, "no such connector reference"))?
        .set_state(state)
}

fn set_pin_map(
    asm: &mut Assembly,
    id: OurId,
    pairs: &[(String, String)],
) -> Result<(), AssemblyError> {
    let pairs: Vec<(&str, &str)> = pairs
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    asm.connection_mut(id)
        .ok_or_else(|| unknown("connections", id, "no such connection"))?
        .set_pin_map(&pairs)
}

fn set_block(asm: &mut Assembly, id: OurId, at: Option<[Coord; 2]>) -> Result<(), AssemblyError> {
    if let Some(Err(why)) = at.map(check_block) {
        return Err(AssemblyError {
            kind: ErrorKind::Value,
            field: format!("boards[{id}].block"),
            line: None,
            message: why,
        });
    }
    asm.board_mut(id)
        .ok_or_else(|| unknown("boards", id, "no such board entry"))?
        .block = at;
    Ok(())
}

fn set_placement(
    asm: &mut Assembly,
    id: OurId,
    to: &(Transform, SideUp),
) -> Result<(), AssemblyError> {
    if let Err(why) = to.0.check() {
        return Err(AssemblyError {
            kind: ErrorKind::Value,
            field: format!("boards[{id}].transform.rotation"),
            line: None,
            message: why,
        });
    }
    let entry = asm
        .board_mut(id)
        .ok_or_else(|| unknown("boards", id, "no such board entry"))?;
    entry.transform = to.0;
    entry.side_up = to.1;
    Ok(())
}

/// Mechanical part `from` becomes `to`; `None` = the part is not there.
fn set_part(
    asm: &mut Assembly,
    from: Option<&PartUse>,
    to: Option<&PartUse>,
) -> Result<(), AssemblyError> {
    match (from, to) {
        (Some(_), Some(to)) => asm.set_part(to.clone()),
        (None, Some(to)) => asm.restore_part(to.clone()),
        (Some(from), None) => asm.remove_part(from.id()).map(|_| ()),
        (None, None) => Ok(()),
    }
}

/// Harness entry `from` becomes `to`; `None` = the entry is not there.
fn set_harness(
    asm: &mut Assembly,
    from: Option<&HarnessUse>,
    to: Option<&HarnessUse>,
) -> Result<(), AssemblyError> {
    match (from, to) {
        (Some(_), Some(to)) => asm.set_harness(to.clone()),
        (None, Some(to)) => asm.restore_harness(to.clone()),
        (Some(from), None) => asm.remove_harness(from.id()).map(|_| ()),
        (None, None) => Ok(()),
    }
}

/// Forward step of [`AssemblyCommand::RemoveConnector`]; on a refusal the connections already taken out are put
/// back.
fn remove_connector_with_connections(
    asm: &mut Assembly,
    entry: &ConnectorRef,
    connections: &[Connection],
) -> Result<(), AssemblyError> {
    let mut gone = Vec::new();
    let result = (|| {
        for n in connections {
            gone.push(asm.remove_connection(n.id())?);
        }
        asm.remove_connector(entry.id()).map(|_| ())
    })();
    if result.is_err() {
        for n in gone {
            asm.restore_connection(n)
                .expect("put back a connection just taken out");
        }
    }
    result
}

/// Changes the designator of `id` to `new` after checking it (the model leaves plain fields to the caller).
fn set_designator(asm: &mut Assembly, id: OurId, new: &str) -> Result<(), AssemblyError> {
    if new.is_empty() {
        return Err(designator_error(
            id,
            "a designator must not be empty".into(),
        ));
    }
    if new.chars().any(char::is_control) {
        return Err(designator_error(
            id,
            "a designator must not contain control characters".into(),
        ));
    }
    if asm.boards().any(|b| b.id() != id && b.designator == new) {
        return Err(designator_error(
            id,
            format!("designator '{new}' is already used"),
        ));
    }
    let entry = asm
        .board_mut(id)
        .ok_or_else(|| unknown("boards", id, "no such board entry"))?;
    entry.designator = new.to_string();
    Ok(())
}

fn forward(asm: &mut Assembly, command: &AssemblyCommand) -> Result<(), AssemblyError> {
    match command {
        AssemblyCommand::AddBoard(entry) => asm.restore_board(entry.clone()),
        AssemblyCommand::RemoveBoard {
            entry,
            connectors,
            connections,
        } => remove_with_dependants(asm, entry, connectors, connections),
        AssemblyCommand::SetDesignator { id, new, .. } => set_designator(asm, *id, new),
        AssemblyCommand::AddConnector(entry) => asm.restore_connector(entry.clone()),
        AssemblyCommand::RemoveConnector { entry, connections } => {
            remove_connector_with_connections(asm, entry, connections)
        }
        AssemblyCommand::SetConnector { id, new, .. } => set_connector(asm, *id, new),
        AssemblyCommand::AddConnection(entry) => asm.restore_connection(entry.clone()),
        AssemblyCommand::RemoveConnection(entry) => asm.remove_connection(entry.id()).map(|_| ()),
        AssemblyCommand::SetPinMap { id, new, .. } => set_pin_map(asm, *id, new),
        AssemblyCommand::SetBlock { id, new, .. } => set_block(asm, *id, *new),
        AssemblyCommand::SetPlacement { id, new, .. } => set_placement(asm, *id, new),
        AssemblyCommand::SetHarness { old, new } => set_harness(asm, old.as_ref(), new.as_ref()),
        AssemblyCommand::SetPart { old, new } => set_part(asm, old.as_ref(), new.as_ref()),
        // the content is kept beside the assembly (`keep_files`)
        AssemblyCommand::SetHarnessFile { .. } => Ok(()),
    }
}

fn backward(asm: &mut Assembly, command: &AssemblyCommand) -> Result<(), AssemblyError> {
    match command {
        AssemblyCommand::AddBoard(entry) => asm.remove_board(entry.id()).map(|_| ()),
        AssemblyCommand::RemoveBoard {
            entry,
            connectors,
            connections,
        } => {
            asm.restore_board(entry.clone())?;
            for c in connectors {
                asm.restore_connector(c.clone())?;
            }
            for n in connections {
                asm.restore_connection(n.clone())?;
            }
            Ok(())
        }
        AssemblyCommand::SetDesignator { id, old, .. } => set_designator(asm, *id, old),
        AssemblyCommand::AddConnector(entry) => asm.remove_connector(entry.id()).map(|_| ()),
        AssemblyCommand::RemoveConnector { entry, connections } => {
            asm.restore_connector(entry.clone())?;
            for n in connections {
                asm.restore_connection(n.clone())?;
            }
            Ok(())
        }
        AssemblyCommand::SetConnector { id, old, .. } => set_connector(asm, *id, old),
        AssemblyCommand::AddConnection(entry) => asm.remove_connection(entry.id()).map(|_| ()),
        AssemblyCommand::RemoveConnection(entry) => asm.restore_connection(entry.clone()),
        AssemblyCommand::SetPinMap { id, old, .. } => set_pin_map(asm, *id, old),
        AssemblyCommand::SetBlock { id, old, .. } => set_block(asm, *id, *old),
        AssemblyCommand::SetPlacement { id, old, .. } => set_placement(asm, *id, old),
        AssemblyCommand::SetHarness { old, new } => set_harness(asm, new.as_ref(), old.as_ref()),
        AssemblyCommand::SetPart { old, new } => set_part(asm, new.as_ref(), old.as_ref()),
        AssemblyCommand::SetHarnessFile { .. } => Ok(()),
    }
}

/// Forward step of [`AssemblyCommand::RemoveBoard`]; on a refusal the parts already taken out are put back.
fn remove_with_dependants(
    asm: &mut Assembly,
    entry: &BoardEntry,
    connectors: &[ConnectorRef],
    connections: &[Connection],
) -> Result<(), AssemblyError> {
    let mut gone_connections = Vec::new();
    let mut gone_connectors = Vec::new();
    let result = (|| {
        for n in connections {
            gone_connections.push(asm.remove_connection(n.id())?);
        }
        for c in connectors {
            gone_connectors.push(asm.remove_connector(c.id())?);
        }
        asm.remove_board(entry.id()).map(|_| ())
    })();
    if result.is_err() {
        for c in gone_connectors {
            asm.restore_connector(c)
                .expect("put back a connector just taken out");
        }
        for n in gone_connections {
            asm.restore_connection(n)
                .expect("put back a connection just taken out");
        }
    }
    result
}
