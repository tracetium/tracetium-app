//! Where a layer mesh of the board goes instead of the painter (QUEUE Q-445): the app keeps large meshes on the
//! graphics card and draws them with the view of the frame. Without a sink, or when the sink does not take a mesh, the
//! painter gets the triangles near the window ([`crate::board_cull`]).

use crate::board::LayerMesh;
use crate::view::View;
use egui::{Color32, Context, Painter};
use std::sync::Arc;

/// Below this number of shown triangles the painter is as good.
const FEW: usize = 4096;

/// A mesh goes to the painter when at most this part of it (1 / `PART`) shows: the card would work through all of it.
const PART: usize = 16;

/// Draws whole layer meshes from memory of its own.
pub trait MeshSink: Send + Sync {
    /// Add `mesh` in `color` to `painter` at this place of the drawing order, as the same picture the painter would
    /// give. False = not taken, nothing was added.
    fn add(&self, painter: &Painter, view: &View, mesh: &LayerMesh, color: Color32) -> bool;
}

#[derive(Clone)]
struct Slot(Arc<dyn MeshSink>);

fn slot() -> egui::Id {
    egui::Id::new("tr_board_mesh_sink")
}

/// From now on the boards painted in `ctx` offer their large meshes to `sink`.
pub fn set_mesh_sink(ctx: &Context, sink: Arc<dyn MeshSink>) {
    ctx.data_mut(|d| d.insert_temp(slot(), Slot(sink)));
}

/// Offer `mesh` to the sink of the painter's context. An output (PDF) and a faded painter need the triangles.
pub(crate) fn offer(painter: &Painter, view: &View, mesh: &LayerMesh, color: Color32) -> bool {
    let total = mesh.idx.len() / 3;
    if total < FEW || painter.opacity() != 1.0 || crate::palette::in_output() {
        return false;
    }
    let Some(Slot(sink)) = painter.ctx().data(|d| d.get_temp(slot())) else {
        return false;
    };
    let shown = mesh.pieces.shown_triangles(view, painter.clip_rect());
    shown >= FEW && shown > total / PART && sink.add(painter, view, mesh, color)
}
