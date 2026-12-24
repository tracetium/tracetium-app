//! Q-503: the lengths of all nets in one pass equal the lengths the tuner measures net by net.
use tr_model::units::{mm, Point};
use tr_model::{Board, Layer, PolygonId};
use tr_route::model::{routed_length, via_length};
use tr_route::net_lengths::net_lengths;

#[test]
fn one_pass_gives_the_length_the_tuner_measures_for_every_net() {
    let mut b = Board::builder(4, mm(1.6));
    // stairs of tracks through vias of every span, many nets close together
    for k in 0..12 {
        let net = Some(b.net(&format!("N{k}")));
        let mut at = Point::mm(0.0, 0.7 * k as f64);
        for step in 0..9u8 {
            let to = at + Point::mm(1.0 + 0.1 * k as f64, 0.3 * (step % 3) as f64);
            let layer = Layer::Copper(step % 4);
            b.add_track(layer, at, to, mm(0.2), net);
            let deep = (step + 1) % 4;
            let (from, to_layer) = (deep.min(step % 4), deep.max(step % 4));
            b.add_via_span(to, mm(0.5), mm(0.25), from, to_layer, net);
            at = to;
        }
        let centre = at + Point::mm(0.0, 1.0);
        b.add_arc(Layer::Copper(1), centre, mm(1.0), 270.0, 45.0, mm(0.2), net);
    }
    let b = b.build();
    let got = net_lengths(&b);
    assert_eq!(got.len(), 12);
    for (net, l) in got {
        assert_eq!(l.vias, 9);
        assert!((l.routed - routed_length(&b, net)).abs() < 1e-3);
        assert!(l.in_vias > 0.0);
        assert!((l.in_vias - via_length(&b, net)).abs() < 1e-3);
    }
}

#[test]
fn the_tracks_of_a_hatched_pour_are_no_route() {
    let mut b = Board::builder(2, mm(1.6));
    let net = b.net("GND");
    let ends = |y: f64| (Point::mm(0.0, y), Point::mm(5.0, y));
    let (from, to) = ends(0.0);
    b.add_track(Layer::Copper(0), from, to, mm(0.2), Some(net));
    let (from, to) = ends(1.0);
    let id = b.add_track(Layer::Copper(0), from, to, mm(0.2), Some(net));
    b.track_mut(id).unwrap().pour = Some(PolygonId(999));
    let got = net_lengths(&b.build())[&net];
    assert_eq!(got.routed, mm(5.0) as f64);
}
