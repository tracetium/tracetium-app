//! The bright copy of some objects over a dimmed board – highlighted nets, a masked result – made from the scene that is
//! on the screen already. Cutting a large pour into triangles takes seconds, and the shown scene holds them; every other
//! object is tessellated again, which is quick.

use crate::board::{draw_order, scene_of, BoardScene, Only};
use crate::board_cuts::Cuts;
use crate::viewcfg::ObjClass;
use std::collections::BTreeSet;
use tr_model::{Board, Layer, NetId, Polygon};

/// [`build_net_scene`](crate::board::build_net_scene) with the pours out of `shown`, the scene of the same board.
pub fn net_scene(board: &Board, shown: Option<&BoardScene>, nets: &BTreeSet<NetId>) -> BoardScene {
    part(board, shown, Only::Nets(nets), &|g| {
        g.net.is_some_and(|n| nets.contains(&n))
    })
}

/// [`build_id_scene`](crate::board::build_id_scene) with the pours out of `shown`, the scene of the same board.
pub fn id_scene(board: &Board, shown: Option<&BoardScene>, ids: &BTreeSet<u64>) -> BoardScene {
    part(board, shown, Only::Ids(ids), &|g| ids.contains(&g.id.0))
}

fn part(
    board: &Board,
    shown: Option<&BoardScene>,
    only: Only,
    wanted: &dyn Fn(&Polygon) -> bool,
) -> BoardScene {
    shown
        .and_then(|s| with_pours_of(board, s, only, wanted))
        .unwrap_or_else(|| scene_of(board, Some(only), &[], &Cuts::default(), None))
}

/// `None` when `shown` does not hold the pours of `board` as they are (one of them is drawn ghosted).
fn with_pours_of(
    board: &Board,
    shown: &BoardScene,
    only: Only,
    wanted: &dyn Fn(&Polygon) -> bool,
) -> Option<BoardScene> {
    let pours = || board.polygons().iter();
    let skip: Vec<_> = pours().filter(|g| wanted(g)).map(|g| g.id).collect();
    let layers: BTreeSet<Layer> = pours().filter(|g| wanted(g)).map(|g| g.layer).collect();
    let mut out = scene_of(board, Some(only), &skip, &Cuts::default(), None);
    let order = draw_order(board);
    let level = |l: Layer| order.iter().position(|x| *x == l);
    for layer in layers {
        // one entry per shape of the mesh, in the order `scene_of` made them: a ring without an area has none
        let keep: Vec<bool> = pours()
            .filter(|g| g.layer == layer)
            .flat_map(|g| g.fill.iter().flatten().map(move |s| (g, s)))
            .filter(|(_, s)| crate::board::ring(&s.outer).len() >= 3)
            .map(|(g, _)| wanted(g))
            .collect();
        if !keep.contains(&true) {
            continue;
        }
        let mesh = (shown.layers.iter())
            .find(|m| m.layer == layer && m.kind == Some(ObjClass::Polygons))?;
        let mesh = crate::board_cull::part_of_mesh(mesh, &keep)?;
        // its place in the drawing order: over the other copper of its layer, below the pads and vias
        let above = |m: &crate::board::LayerMesh| {
            level(m.layer) > level(layer)
                || m.layer == layer && matches!(m.kind, Some(ObjClass::Pads | ObjClass::Vias))
        };
        let at = out.layers.iter().position(above);
        out.layers.insert(at.unwrap_or(out.layers.len()), mesh);
    }
    Some(out)
}
