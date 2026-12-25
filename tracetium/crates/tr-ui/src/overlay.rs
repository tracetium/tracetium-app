//! Floating overlays painted over a document canvas (the tool bar, the editor beta notice). Each one records its
//! rectangle here every pass, so tests can check the whole set at once: no two overlays of one canvas overlap, each
//! stays inside its canvas, and its text fits inside its own box. The record costs one small `Vec` per pass.
use egui::{Context, Id, Rect};

/// One overlay drawn in the current pass.
#[derive(Clone, Debug, PartialEq)]
pub struct Overlay {
    /// What it is, e.g. "tool bar" or "beta notice" (test messages only).
    pub name: &'static str,
    /// The document whose canvas it covers.
    pub doc: String,
    /// The canvas rectangle it is painted over (screen points).
    pub canvas: Rect,
    /// Its outer box (screen points).
    pub rect: Rect,
    /// Where its text or icons are drawn; must lie inside `rect`.
    pub content: Rect,
}

#[derive(Clone, Default)]
struct Pass {
    nr: u64,
    list: Vec<Overlay>,
}

fn id() -> Id {
    Id::new("tr_canvas_overlays")
}

/// Record `o` for the current pass (a new pass starts an empty list).
pub fn record(ctx: &Context, o: Overlay) {
    let nr = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| {
        let p = d.get_temp_mut_or_default::<Pass>(id());
        if p.nr != nr {
            p.nr = nr;
            p.list.clear();
        }
        if let Some(old) = p
            .list
            .iter_mut()
            .find(|x| x.name == o.name && x.doc == o.doc)
        {
            *old = o;
        } else {
            p.list.push(o);
        }
    });
}

/// Overlays recorded in the last pass that recorded any.
pub fn last(ctx: &Context) -> Vec<Overlay> {
    ctx.data(|d| d.get_temp::<Pass>(id()))
        .map(|p| p.list)
        .unwrap_or_default()
}

/// Overlays on the canvas of `doc` recorded so far in this pass, without the one called `but`.
pub(crate) fn drawn(ctx: &Context, doc: &str, but: &str) -> Vec<Overlay> {
    let nr = ctx.cumulative_pass_nr();
    let mut list = ctx.data(|d| d.get_temp::<Pass>(id())).unwrap_or_default();
    list.list
        .retain(|o| list.nr == nr && o.doc == doc && o.name != but);
    list.list
}

/// Every layout problem among `list`: overlapping overlays of one canvas, an overlay leaving its canvas, content
/// leaving its box. Empty when the layout is clean. `slack` points of rounding are tolerated.
pub fn problems(list: &[Overlay], slack: f32) -> Vec<String> {
    let mut out = Vec::new();
    for (i, a) in list.iter().enumerate() {
        if !a.canvas.expand(slack).contains_rect(a.rect) {
            out.push(format!(
                "{} on {} leaves its canvas: {:?} not in {:?}",
                a.name, a.doc, a.rect, a.canvas
            ));
        }
        if !a.rect.expand(slack).contains_rect(a.content) {
            out.push(format!(
                "{} on {}: content {:?} spills out of its box {:?}",
                a.name, a.doc, a.content, a.rect
            ));
        }
        for b in &list[i + 1..] {
            if a.doc == b.doc && a.rect.shrink(slack).intersects(b.rect.shrink(slack)) {
                out.push(format!(
                    "{} {:?} overlaps {} {:?} on {}",
                    a.name, a.rect, b.name, b.rect, a.doc
                ));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, Rect};

    fn o(name: &'static str, r: Rect) -> Overlay {
        Overlay {
            name,
            doc: "A".into(),
            canvas: Rect::from_min_max(pos2(0.0, 0.0), pos2(500.0, 400.0)),
            rect: r,
            content: r,
        }
    }

    #[test]
    fn problems_finds_overlap_spill_and_leaving_the_canvas() {
        let bar = o(
            "bar",
            Rect::from_min_max(pos2(200.0, 8.0), pos2(300.0, 40.0)),
        );
        let ok = o(
            "note",
            Rect::from_min_max(pos2(8.0, 48.0), pos2(400.0, 70.0)),
        );
        assert!(problems(&[bar.clone(), ok.clone()], 0.5).is_empty());
        let hit = o(
            "note",
            Rect::from_min_max(pos2(8.0, 6.0), pos2(250.0, 30.0)),
        );
        assert_eq!(problems(&[bar.clone(), hit], 0.5).len(), 1);
        let mut spill = ok.clone();
        spill.content = Rect::from_min_max(pos2(8.0, 48.0), pos2(450.0, 70.0));
        assert_eq!(problems(&[spill], 0.5).len(), 1);
        let out = o(
            "note",
            Rect::from_min_max(pos2(8.0, 48.0), pos2(520.0, 70.0)),
        );
        assert_eq!(problems(&[out], 0.5).len(), 1);
        // touching edges is not an overlap
        let touch = o(
            "note",
            Rect::from_min_max(pos2(8.0, 40.0), pos2(400.0, 60.0)),
        );
        assert!(problems(&[bar, touch], 0.5).is_empty());
    }
}
