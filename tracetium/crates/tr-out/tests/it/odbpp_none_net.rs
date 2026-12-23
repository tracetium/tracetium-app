//! ODB++ `$NONE$` net and the copper / paste details found against RefEDA's own ODB++ export (oracle refout,
//! R20261107T0707): net-less free pads are `SNT VIA` subnets with all their features, keepout primitives on copper are
//! EMPTY `SNT TRC` / `SNT PLN` subnets, an unplated hole with a zero-size land writes no copper pad, and a custom pad
//! whose paste expansion comes from the rules also flashes its shape on the paste layer.
use tr_model::{
    units::mm, Board, Contour, Expansion, Hole, Layer, PadShape, Point, Rect, RegionKind, Shape,
    Side,
};

fn files(board: &Board) -> tr_out::odbpp::OdbJob {
    tr_out::odbpp::odbpp(board, &Default::default())
}

fn file(j: &tr_out::odbpp::OdbJob, pat: &str) -> String {
    let (_, f) = j
        .files
        .iter()
        .find(|(p, _)| p.contains(pat))
        .unwrap_or_else(|| panic!("{pat}"));
    String::from_utf8(f.clone()).unwrap()
}

/// `$NONE$` subnets: (kind, number of FIDs) in file order.
fn none_subnets(eda: &str) -> Vec<(String, usize)> {
    let mut out: Vec<(String, usize)> = Vec::new();
    let mut inside = false;
    for l in eda.lines() {
        if let Some(n) = l.strip_prefix("NET ") {
            inside = n.trim() == "$NONE$";
        } else if inside {
            if let Some(k) = l.strip_prefix("SNT ") {
                out.push((k.split_whitespace().next().unwrap().to_string(), 0));
            } else if l.starts_with("FID ") {
                out.last_mut().unwrap().1 += 1;
            }
        }
    }
    out
}

#[test]
fn free_pads_and_keepouts_are_none_subnets() {
    let mut b = Board::builder(2, mm(1.6));
    let c = b.add_component("U1", "X", Point::mm(20.0, 20.0), 0.0, Side::Top);
    b.add_smd_pad(
        Some(c),
        "1",
        Point::mm(20.0, 20.0),
        Layer::Copper(0),
        PadShape::round(mm(1.0)),
        None,
    );
    // a free SMD pad (fiducial-like) and a free plated through-hole pad, both without a net
    let f = b.add_smd_pad(
        None,
        "",
        Point::mm(5.0, 5.0),
        Layer::Copper(0),
        PadShape::round(mm(1.0)),
        None,
    );
    b.pad_mut(f).unwrap().paste_mask = Expansion::FromRules;
    b.add_th_pad(
        None,
        "",
        Point::mm(30.0, 5.0),
        PadShape::round(mm(2.0)),
        Hole::round(mm(1.0), true),
        None,
    );
    // a keepout track on copper
    let t = b.add_track(
        Layer::Copper(0),
        Point::mm(1.0, 30.0),
        Point::mm(10.0, 30.0),
        mm(0.2),
        None,
    );
    b.track_mut(t).unwrap().flags.keepout = true;
    let j = files(&b.build());
    let subs = none_subnets(&file(&j, "/eda/data"));
    let vias: Vec<usize> = subs.iter().filter(|s| s.0 == "VIA").map(|s| s.1).collect();
    assert_eq!(vias.len(), 2, "two free pads = two SNT VIA: {subs:?}");
    // the through-hole pad: copper top + bottom, both mask openings, the drill hit
    assert!(
        vias.contains(&5),
        "through-hole free pad with 5 FIDs: {subs:?}"
    );
    // the SMD pad: copper + paste + mask
    assert!(vias.contains(&3), "SMD free pad with 3 FIDs: {subs:?}");
    assert!(
        subs.iter().any(|s| s.0 == "TRC" && s.1 == 0),
        "keepout track = empty SNT TRC: {subs:?}"
    );
    assert!(
        !subs.iter().any(|s| s.0 == "TRC" && s.1 > 0),
        "no TRC with features: {subs:?}"
    );
}

#[test]
fn unplated_hole_with_zero_land_has_no_copper_pad() {
    let mut b = Board::builder(2, mm(1.6));
    let c = b.add_component("H1", "X", Point::mm(10.0, 10.0), 0.0, Side::Top);
    b.add_th_pad(
        Some(c),
        "1",
        Point::mm(10.0, 10.0),
        PadShape::round(0),
        Hole::round(mm(3.0), false),
        None,
    );
    let j = files(&b.build());
    for layer in ["top_layer", "bottom_layer"] {
        let f = file(&j, &format!("/layers/{layer}/features"));
        assert_eq!(
            f.lines().filter(|l| l.starts_with("P ")).count(),
            0,
            "{layer}: no r0 pad\n{f}"
        );
    }
}

#[test]
fn custom_pad_with_rule_paste_flashes_its_shape_on_paste() {
    let mut b = Board::builder(2, mm(1.6));
    let c = b.add_component("U1", "X", Point::mm(10.0, 10.0), 0.0, Side::Top);
    let p = b.add_smd_pad(
        Some(c),
        "1",
        Point::mm(10.0, 10.0),
        Layer::Copper(0),
        PadShape::round(mm(0.0254)),
        None,
    );
    let r = b.add_region(
        Layer::Copper(0),
        Shape::new(Contour::rect(Rect::new(
            Point::mm(9.0, 9.5),
            Point::mm(11.0, 10.5),
        ))),
        RegionKind::Copper,
        None,
    );
    b.region_mut(r).unwrap().pad = Some(p);
    b.pad_mut(p).unwrap().paste_mask = Expansion::FromRules;
    let j = files(&b.build());
    let f = file(&j, "/layers/top_paste/features");
    let pads: Vec<&str> = f.lines().filter(|l| l.starts_with("P ")).collect();
    assert_eq!(pads.len(), 1, "one paste pad\n{f}");
    let w: Vec<&str> = pads[0].split_whitespace().collect();
    let sym = f
        .lines()
        .find(|l| l.starts_with(&format!("${} ", w[3])))
        .expect("symbol row");
    assert!(sym.contains("tr_sym_"), "user symbol\n{f}");
}
