//! Drill and rout files **in Gerber X2 format** – the alternative the Gerber specification recommends over
//! Excellon: one file per [`Span`] (same split and file stems as the Excellon set), `.FileFunction`
//! `Plated,<from>,<to>,PTH|Blind|Buried` or `NonPlated,1,<n>,NPTH` plus the optional label `Drill` / `Mixed`, round drill-tool apertures with
//! `.AperFunction` `ViaDrill` / `ComponentDrill` / `MechanicalDrill`; holes are flashes, slots are D01 draws of
//! the tool between the two end-circle centres. Hole set, tool sizes and coordinates come from the same
//! [`drill_sets`] the Excellon writer uses, so both formats describe identical holes (checked in tests).

use tr_model::Board;

use crate::excellon::{drill_sets, DrillFunc, DrillSet, Hit, Span};
use crate::gerber::{
    write_gerber, ApFunc, ApShape, ApertureTable, GerberOptions, LayerImage, Prim,
};
use crate::OutFile;

fn ap_func(f: DrillFunc) -> ApFunc {
    match f {
        DrillFunc::ViaDrill => ApFunc::ViaDrill,
        DrillFunc::ComponentDrill => ApFunc::ComponentDrill,
        DrillFunc::MechanicalDrill => ApFunc::MechanicalDrill,
    }
}

/// `.FileFunction` value of a drill span.
pub fn file_function(span: Span, copper: u8) -> String {
    let (a, b) = span.layers(copper);
    match span {
        Span::Pth => format!("Plated,{a},{b},PTH"),
        Span::Npth => format!("NonPlated,{a},{b},NPTH"),
        Span::Blind(..) => format!("Plated,{a},{b},Blind"),
        Span::Buried(..) => format!("Plated,{a},{b},Buried"),
    }
}

/// File name: the Excellon name with `.gbr` (`drill_pth.gbr`, `drill_l1_l2.gbr`, ...).
pub fn file_name(span: Span) -> String {
    let n = span.file_name();
    format!("{}.gbr", n.strip_suffix(".drl").unwrap_or(&n))
}

/// Optional `.FileFunction` label of a drill set (Gerber spec §5.6.3, Ucamco "PCB Fabrication Data" guide ch. 9):
/// `Drill` when the file holds only round holes, `Mixed` when it holds holes and routed slots. A slot-only file and
/// an empty file get no label – the label is optional and the spelling of the rout-only value differs between
/// the published texts, so it is not written.
pub fn drill_label(set: &DrillSet) -> Option<&'static str> {
    let (mut holes, mut slots) = (false, false);
    for (_, hits) in &set.tools {
        for h in hits {
            match h {
                Hit::Drill(_) => holes = true,
                Hit::Slot(..) => slots = true,
            }
        }
    }
    match (holes, slots) {
        (true, false) => Some("Drill"),
        (true, true) => Some("Mixed"),
        _ => None,
    }
}

/// `.FileFunction` of a drill set: [`file_function`] plus the [`drill_label`] when there is one.
pub fn labelled_file_function(set: &DrillSet, copper: u8) -> String {
    let f = file_function(set.span, copper);
    match drill_label(set) {
        Some(l) => format!("{f},{l}"),
        None => f,
    }
}

/// Layer image of one drill set.
pub fn drill_image(set: &DrillSet, copper: u8) -> LayerImage {
    let mut img = LayerImage {
        file_function: labelled_file_function(set, copper),
        negative: false,
        copper: false,
        apertures: ApertureTable::default(),
        prims: Vec::with_capacity(set.hit_count()),
        skipped: set.skipped.clone(),
        comments: Vec::new(),
        text_runs: Vec::new(),
    };
    for ((d, f), hits) in &set.tools {
        let ap = img.apertures.get(ApShape::Circle(*d), ap_func(*f));
        for h in hits {
            img.prims.push(match *h {
                Hit::Drill(at) => Prim::Flash {
                    ap,
                    at,
                    net: None,
                    pad: None,
                },
                Hit::Slot(a, b) => Prim::Line {
                    ap,
                    a,
                    b,
                    net: None,
                },
            });
        }
    }
    img
}

/// Every drill file of the board in Gerber format (PTH and NPTH always, one per blind / buried span).
pub fn gerber_drill_set(board: &Board, opts: &GerberOptions) -> Vec<OutFile> {
    let n = board.copper_count();
    drill_sets(board)
        .into_iter()
        .map(|set| {
            let mut img = drill_image(&set, n);
            OutFile {
                name: file_name(set.span),
                bytes: write_gerber(&mut img, board, opts),
                skipped: img.skipped.into_iter().collect(),
            }
        })
        .collect()
}

#[cfg(test)]
mod t {
    use super::*;

    #[test]
    fn functions_and_names() {
        assert_eq!(file_function(Span::Pth, 6), "Plated,1,6,PTH");
        assert_eq!(file_function(Span::Npth, 4), "NonPlated,1,4,NPTH");
        assert_eq!(file_function(Span::Blind(0, 1), 6), "Plated,1,2,Blind");
        assert_eq!(file_function(Span::Buried(1, 4), 6), "Plated,2,5,Buried");
        assert_eq!(file_name(Span::Pth), "drill_pth.gbr");
        assert_eq!(file_name(Span::Buried(1, 4)), "drill_l2_l5.gbr");
    }

    #[test]
    fn labels() {
        let set = |hits: Vec<Hit>| DrillSet {
            span: Span::Pth,
            tools: vec![((300_000, DrillFunc::ViaDrill), hits)],
            skipped: Default::default(),
        };
        let p = crate::geom::Pt::new(0, 0);
        let q = crate::geom::Pt::new(1_000_000, 0);
        assert_eq!(drill_label(&set(vec![])), None);
        assert_eq!(drill_label(&set(vec![Hit::Drill(p)])), Some("Drill"));
        assert_eq!(drill_label(&set(vec![Hit::Slot(p, q)])), None);
        assert_eq!(
            drill_label(&set(vec![Hit::Drill(p), Hit::Slot(p, q)])),
            Some("Mixed")
        );
        assert_eq!(
            labelled_file_function(&set(vec![Hit::Drill(p)]), 4),
            "Plated,1,4,PTH,Drill"
        );
        let img = drill_image(&set(vec![Hit::Drill(p), Hit::Slot(p, q)]), 4);
        assert_eq!(img.file_function, "Plated,1,4,PTH,Mixed");
    }
}
