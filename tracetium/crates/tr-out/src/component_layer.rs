//! Gerber X2 **component layers** (`%TF.FileFunction,Component,L<n>,Top|Bot*%`): one file per assembly side with
//! the fitted components of a variant, for assembly / AOI machines that read Gerber instead of a separate
//! pick-and-place file. Layout per the public Gerber Layer Format Specification (section "Component layers"):
//!
//! * one flash per component at its reference point, aperture function `ComponentMain` (0.3 mm circle), carrying
//!   the component object attributes `.C` (refdes), `.CRot` (degrees CCW as seen from the top – the model's
//!   rotation), `.CVal` (comment), `.CMfr` / `.CMPN` (parameters `Manufacturer` / `MPN` when present), `.CMnt`
//!   (`TH` if any pad has a hole, `SMD` if it has only SMD pads, else `Other`), `.CFtp` (footprint) and `.CHgt`
//!   (component height, else the tallest body, mm; omitted when unknown);
//! * one zero-size flash per pin at the pin centre, aperture function `ComponentPin`, attributes `.C` + `.P`;
//! * the 3D body outline (tr-model `ComponentBody::outline`) as draws, aperture function `ComponentOutline,Body`
//!   (0.1 mm). No body → no outline (tr-out does not invent footprint / courtyard outlines here).
//!
//! Coordinates are board coordinates seen from the top on both sides (no mirroring). The aperture sizes are lane
//! choices; the specification's recommendations were not available in the sandbox to confirm (DESIGN §1b).

use tr_model::{Board, Side};

use crate::assembly::Variant;
use crate::fmt::push_mm;
use crate::geom::{pt, Pt};
use crate::gerber::{push_attr_field, GerberOptions};
use crate::pads::{pad_geom, ARC_TOL};

const D_MAIN: &[u8] = b"D10*\n";
const D_OUTLINE: &[u8] = b"D11*\n";
const D_PIN: &[u8] = b"D12*\n";

fn xy(out: &mut Vec<u8>, p: Pt) {
    out.push(b'X');
    crate::fmt::push_coord(out, p.x);
    out.push(b'Y');
    crate::fmt::push_coord(out, p.y);
}

fn attr(out: &mut Vec<u8>, name: &str, value: &str) {
    out.extend_from_slice(b"%TO.");
    out.extend_from_slice(name.as_bytes());
    out.push(b',');
    push_attr_field(out, value);
    out.extend_from_slice(b"*%\n");
}

/// File name of a component layer: `component_top.gbr` / `component_bot.gbr`.
pub fn component_layer_name(side: Side) -> &'static str {
    match side {
        Side::Top => "component_top.gbr",
        Side::Bottom => "component_bot.gbr",
    }
}

/// Gerber X2 component layer of `side` for the fitted components of `variant`.
pub fn component_layer(
    board: &Board,
    variant: &Variant,
    side: Side,
    opts: &GerberOptions,
) -> Vec<u8> {
    let n = board.copper_count();
    let mut out = Vec::new();
    out.extend_from_slice(
        b"G04 Tracetium tr-out Gerber X2 component layer*\n%TF.GenerationSoftware,Tracetium,tr-out,",
    );
    push_attr_field(&mut out, &opts.software_version);
    out.extend_from_slice(b"*%\n");
    if let Some(d) = &opts.creation_date {
        out.extend_from_slice(b"%TF.CreationDate,");
        push_attr_field(&mut out, d);
        out.extend_from_slice(b"*%\n");
    }
    if let Some(p) = &opts.project_id {
        out.extend_from_slice(b"%TF.ProjectId,");
        push_attr_field(&mut out, p);
        out.extend_from_slice(b",,*%\n");
    }
    let (layer_no, pos) = match side {
        Side::Top => (1, "Top"),
        Side::Bottom => (n.max(1), "Bot"),
    };
    out.extend_from_slice(
        format!(
            "%TF.SameCoordinates,Original*%\n%TF.FileFunction,Component,L{layer_no},{pos}*%\n\
             %TF.FilePolarity,Positive*%\n%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\n\
             %TA.AperFunction,ComponentMain*%\n%ADD10C,0.300000*%\n\
             %TA.AperFunction,ComponentOutline,Body*%\n%ADD11C,0.100000*%\n\
             %TA.AperFunction,ComponentPin*%\n%ADD12C,0*%\n%TD.AperFunction*%\nG01*\n"
        )
        .as_bytes(),
    );
    for c in board
        .components()
        .iter()
        .filter(|c| c.side == side && variant.fitted(c))
    {
        let pads: Vec<_> = board.pads_of(c.id).collect();
        attr(&mut out, "C", &c.designator);
        out.extend_from_slice(b"%TO.CRot,");
        let r = c.rotation.rem_euclid(360.0);
        push_mm(&mut out, (r * 1e6).round() as i64);
        out.extend_from_slice(b"*%\n");
        if !c.comment.is_empty() {
            attr(&mut out, "CVal", &c.comment);
        }
        if let Some(m) = c.parameters.get("Manufacturer").filter(|s| !s.is_empty()) {
            attr(&mut out, "CMfr", m);
        }
        if let Some(m) = c.parameters.get("MPN").filter(|s| !s.is_empty()) {
            attr(&mut out, "CMPN", m);
        }
        let mnt = if pads.iter().any(|p| p.hole.is_some()) {
            "TH"
        } else if !pads.is_empty() {
            "SMD"
        } else {
            "Other"
        };
        attr(&mut out, "CMnt", mnt);
        if !c.footprint.is_empty() {
            attr(&mut out, "CFtp", &c.footprint);
        }
        let h = if c.height > 0 {
            c.height
        } else {
            board.bodies_of(c.id).map(|b| b.overall).max().unwrap_or(0)
        };
        if h > 0 {
            out.extend_from_slice(b"%TO.CHgt,");
            push_mm(&mut out, crate::geom::nm(h));
            out.extend_from_slice(b"*%\n");
        }
        out.extend_from_slice(D_MAIN);
        xy(&mut out, pt(c.position));
        out.extend_from_slice(b"D03*\n");
        let mut first = true;
        for b in board.bodies_of(c.id) {
            let v = b.outline.flatten(ARC_TOL);
            if v.len() < 3 {
                continue;
            }
            if first {
                out.extend_from_slice(D_OUTLINE);
                first = false;
            }
            xy(&mut out, pt(v[0]));
            out.extend_from_slice(b"D02*\n");
            for q in v[1..].iter().chain(std::iter::once(&v[0])) {
                xy(&mut out, pt(*q));
                out.extend_from_slice(b"D01*\n");
            }
        }
        out.extend_from_slice(D_PIN);
        for p in &pads {
            let shape = p
                .shape_on(0, n)
                .or_else(|| p.shape_on(n.saturating_sub(1), n))
                .or_else(|| (0..n).find_map(|i| p.shape_on(i, n)));
            let at = match shape {
                Some(s) => pt(p.position) + pad_geom(s, p.rotation, 0).offset,
                None => pt(p.position),
            };
            out.extend_from_slice(b"%TO.P,");
            push_attr_field(&mut out, &c.designator);
            out.push(b',');
            push_attr_field(&mut out, &p.name);
            out.extend_from_slice(b"*%\n");
            xy(&mut out, at);
            out.extend_from_slice(b"D03*\n");
        }
        out.extend_from_slice(b"%TD*%\n");
    }
    out.extend_from_slice(b"M02*\n");
    out
}

#[cfg(test)]
mod t {
    use super::*;
    use tr_model::{mm, BodyModel, Contour, Hole, Layer, PadShape, Point, Rect};

    #[test]
    fn records_and_attributes() {
        let mut b = Board::builder(4, mm(1.6));
        let u = b.add_component("U1", "SO-8", Point::mm(10.0, 10.0), 90.0, Side::Top);
        {
            let c = b.component_mut(u).unwrap();
            c.comment = "OPAMP, dual".into();
            c.parameters.insert("MPN".into(), "X*1".into());
        }
        b.add_smd_pad(
            Some(u),
            "1",
            Point::mm(9.0, 8.0),
            Layer::Copper(0),
            PadShape::rect(mm(0.6), mm(1.5)),
            None,
        );
        b.add_smd_pad(
            Some(u),
            "2",
            Point::mm(11.0, 8.0),
            Layer::Copper(0),
            PadShape::rect(mm(0.6), mm(1.5)),
            None,
        );
        let body = b.add_body(
            Some(u),
            Layer::Overlay(Side::Top),
            Side::Top,
            BodyModel::Extruded,
            Point::mm(10.0, 10.0),
            [0.0; 3],
            0,
        );
        {
            let bm = b.body_mut(body).unwrap();
            bm.outline = Contour::rect(Rect::new(Point::mm(8.0, 9.0), Point::mm(12.0, 11.0)));
            bm.overall = mm(1.75);
        }
        let j = b.add_component("J1", "HDR", Point::mm(30.0, 10.0), 0.0, Side::Bottom);
        b.add_th_pad(
            Some(j),
            "1",
            Point::mm(30.0, 10.0),
            PadShape::round(mm(1.7)),
            Hole::round(mm(1.0), true),
            None,
        );
        let r = b.add_component("R9", "R0603", Point::mm(40.0, 10.0), 0.0, Side::Top);
        let mut v = Variant::default();
        v.not_fitted.insert("R9".into());
        let _ = r;
        let board = b.build();
        let o = GerberOptions::default();
        let top = String::from_utf8(component_layer(&board, &v, Side::Top, &o)).unwrap();
        assert!(top.contains("%TF.FileFunction,Component,L1,Top*%"));
        assert!(top.contains("%TO.C,U1*%\n%TO.CRot,90*%\n%TO.CVal,OPAMP\\u002C dual*%\n%TO.CMPN,X\\u002A1*%\n%TO.CMnt,SMD*%\n%TO.CFtp,SO-8*%\n%TO.CHgt,1.75*%\nD10*\nX10000000Y10000000D03*\n"), "{top}");
        assert!(top.contains("D11*\nX8000000Y9000000D02*\nX12000000Y9000000D01*\n"));
        assert!(top.contains("D12*\n%TO.P,U1,1*%\nX9000000Y8000000D03*\n%TO.P,U1,2*%\nX11000000Y8000000D03*\n%TD*%\n"));
        assert!(!top.contains("R9"), "not fitted");
        assert!(!top.contains("J1"));
        assert!(top.ends_with("M02*\n"));
        let bot = String::from_utf8(component_layer(&board, &v, Side::Bottom, &o)).unwrap();
        assert!(bot.contains("%TF.FileFunction,Component,L4,Bot*%"));
        assert!(bot.contains("%TO.CMnt,TH*%"));
        assert!(!bot.contains("D11*\nX"), "no body → no outline draws");
    }
}
