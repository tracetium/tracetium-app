//! The map of a result on the board (docs/pdn-ui.md, sections 3.6 and 3.7): what is chosen in the panel, the scene kept
//! between frames, and the values under the pointer for the status bar.

use std::sync::Arc;

use egui::{Align2, Color32, Pos2};
use tr_model::Layer;
use tr_pdn::LayerIndex;
use tr_render::board::BoardScene;
use tr_render::power_map::{
    paint_board_with_map, paint_scale, MapKind, MapLayers, MapOptions, MapPaintStats, MapRange,
    PowerScene,
};
use tr_render::view::View;

use super::run::Analysis;
use super::tables::{density, volts};
use super::value::Unit;

/// The end of the scale the user set, in the unit of its field; `None`: automatic.
pub type Ends = [Option<i64>; 2];

/// The choices of the map. They stay for the next run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapChoice {
    /// `None`: the plain board.
    pub kind: Option<MapKind>,
    pub all_layers: bool,
    pub arrows: bool,
    /// The range of each kind, in the order of [`KINDS`].
    pub ranges: [Ends; 3],
}

pub const KINDS: [(MapKind, &str); 3] = [
    (MapKind::Voltage, "Voltage"),
    (MapKind::Drop, "Drop"),
    (MapKind::CurrentDensity, "Current Density"),
];

impl Default for MapChoice {
    fn default() -> MapChoice {
        MapChoice {
            kind: Some(MapKind::Drop),
            all_layers: false,
            arrows: false,
            ranges: Default::default(),
        }
    }
}

/// Place of a kind in [`KINDS`].
pub fn index(kind: MapKind) -> usize {
    match kind {
        MapKind::Voltage => 0,
        MapKind::Drop => 1,
        MapKind::CurrentDensity => 2,
    }
}

/// The unit the ends of a range are typed in.
pub fn unit(kind: MapKind) -> Unit {
    match kind {
        MapKind::CurrentDensity => Unit::Density,
        _ => Unit::Volt,
    }
}

/// The range of two ends in SI units; `None`: they do not make one.
pub fn range(kind: MapKind, ends: Ends) -> Option<MapRange> {
    let si = |v: i64| match unit(kind) {
        Unit::Density => v as f64,
        _ => v as f64 / 1e6,
    };
    match ends {
        [None, None] => Some(MapRange::Auto),
        [Some(low), Some(high)] => MapRange::fixed(si(low), si(high)),
        _ => None,
    }
}

/// A scene with what it was built for.
pub struct Drawn {
    options: MapOptions,
    pub scene: Result<Arc<PowerScene>, String>,
}

impl Drawn {
    fn new(a: &Analysis, options: MapOptions) -> Drawn {
        let scene = PowerScene::build(&a.problem, &a.result, &options);
        Drawn {
            options,
            scene: scene.map(Arc::new).map_err(|e| e.to_string()),
        }
    }
}

fn options(a: &Analysis, c: &MapChoice, current: Option<Layer>) -> Option<MapOptions> {
    let kind = c.kind?;
    let layers = match current {
        Some(Layer::Copper(l)) if !c.all_layers => MapLayers::One(LayerIndex(l.into())),
        // a layer without copper has no map of its own
        _ => MapLayers::All,
    };
    let limits = a.inputs.limits();
    let limit = match kind {
        MapKind::CurrentDensity => limits.max_current_density,
        _ => limits.max_drop_ppm,
    };
    Some(MapOptions {
        range: range(kind, c.ranges[index(kind)]).unwrap_or(MapRange::Auto),
        limit_is_estimate: limit.is_estimate(),
        ..MapOptions::new(kind, layers)
    })
}

/// Where the board view paints the map.
pub struct Canvas<'a> {
    pub painter: &'a egui::Painter,
    pub view: &'a View,
    pub board: &'a BoardScene,
    pub visible: &'a dyn Fn(Layer) -> bool,
    pub current: Option<Layer>,
    pub pointer: Option<Pos2>,
}

impl super::Pdn {
    /// Paints the map of a board over it. Nothing without a result or with the map switched off.
    pub(crate) fn paint_map(&mut self, doc: &str, on: &Canvas<'_>) -> Option<MapPaintStats> {
        let done = self.runs.by_board.get_mut(doc)?.done.as_mut()?;
        let choice = &self.panel.map;
        let options = options(&done.analysis, choice, on.current)?;
        let known = done.drawn.take().filter(|d| d.options == options);
        let drawn = known.unwrap_or_else(|| Drawn::new(&done.analysis, options));
        let scene = done.drawn.insert(drawn).scene.as_ref().ok()?.clone();
        let stats = paint_board_with_map(
            on.painter,
            on.view,
            on.board,
            on.visible,
            on.current,
            &scene,
            choice.arrows,
        );
        let screen = on.view.screen;
        if done.outdated {
            on.painter
                .rect_filled(screen, 0.0, Color32::from_black_alpha(140));
        }
        let scale = paint_scale(on.painter, screen, Align2::RIGHT_BOTTOM, &scene);
        if done.outdated {
            let pal = crate::theme::palette(on.painter.ctx());
            on.painter.text(
                scale.right_top() - egui::vec2(0.0, 6.0),
                Align2::RIGHT_BOTTOM,
                "Outdated",
                egui::FontId::proportional(14.0),
                pal.wrn,
            );
        }
        let at = on.pointer.map(|p| on.view.to_world(p));
        if let Some(text) = at.and_then(|at| under(&done.analysis, &scene, at)) {
            let ctx = on.painter.ctx();
            let stamp = ctx.cumulative_frame_nr();
            ctx.data_mut(|d| d.insert_temp(egui::Id::new(UNDER), (stamp, text)));
        }
        Some(stats)
    }
}

const UNDER: &str = "pdn_map_under_pointer";

/// `P3V3 – Top – 3.287 V – drop 13 mV – 8.4 A/mm²`; `None` outside the shown copper.
fn under(a: &Analysis, scene: &PowerScene, at: tr_model::Point) -> Option<String> {
    let p = scene.probe(&a.result, [at.x as f64, at.y as f64])?;
    let mut parts = vec![p.net.0.clone(), a.layer(p.layer).into(), volts(p.voltage)];
    parts.extend(p.drop.map(|d| format!("drop {}", volts(d))));
    parts.push(density(p.density));
    Some(parts.join(" – "))
}

/// The values under the pointer as painted in this frame or the one before.
pub fn published(ctx: &egui::Context) -> Option<String> {
    let now = ctx.cumulative_frame_nr();
    ctx.data(|d| d.get_temp::<(u64, String)>(egui::Id::new(UNDER)))
        .filter(|(stamp, _)| now.saturating_sub(*stamp) <= 1)
        .map(|(_, text)| text)
}
