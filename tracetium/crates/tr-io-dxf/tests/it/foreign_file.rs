//! A drawing written by another program (ezdxf, release 2018 of the format, inches). The expected values are the ones
//! it was drawn with, not values of this reader.
use super::*;

const FILE: &[u8] = include_bytes!("../data/ezdxf_r2018.dxf");

fn at_inch(p: Point, x: f64, y: f64) -> bool {
    is_at(p, x * 25.4, y * 25.4)
}

#[test]
fn a_file_of_another_program_is_read_as_drawn() {
    let d = read(FILE).unwrap();
    assert_eq!((d.unit, d.unit_named), (Some(Unit::Inch), true));
    let layers: Vec<(&str, bool, usize, usize)> = d
        .layers
        .iter()
        .map(|l| (l.name.as_str(), l.hidden, l.lines, l.texts))
        .collect();
    assert_eq!(
        layers,
        [
            ("OUTLINE", false, 5, 0),
            ("SCRAP", true, 1, 0),
            ("MECH", false, 3, 0),
            ("NOTES", false, 0, 3)
        ]
    );
    let left: Vec<(&str, usize)> = d.left_out.iter().map(|(k, n)| (k.as_str(), *n)).collect();
    let want = [
        "blocks",
        "ellipses",
        "objects in paper space",
        "points",
        "splines",
    ];
    assert_eq!(left, want.map(|k| (k, 1)));

    let mut o = options(&d, Target::Layer(Layer::Mechanical(1)));
    o.targets[0] = Target::BoardShape;
    o.targets[1] = Target::None;
    let p = plan(&d, &o, &measure);
    assert!(p.left_out.is_empty());
    let s = p.shape.unwrap().unwrap();
    // 2 × 1 inch with a corner rounded by half an inch
    let want = 2.0 - (0.25 - std::f64::consts::PI / 16.0);
    let area = s.outline.signed_area() / (2.54e9 * 2.54e9);
    assert!((area - want).abs() < 1e-6, "{area}");
    assert_eq!(s.cutouts.len(), 1);

    // MECH: a wide line with a half circle, a closed triangle, an arc drawn from below
    assert_eq!((p.tracks.len(), p.arcs.len()), (4, 2));
    assert!(at_inch(p.tracks[0].start, 0.1, 0.1) && at_inch(p.tracks[0].end, 0.3, 0.1));
    assert!((p.tracks[0].width - mm(0.508)).abs() <= 254);
    assert!(at_inch(p.arcs[0].center, 0.3, 0.15));
    assert!(at_inch(p.tracks[3].start, 1.4, 0.2) && at_inch(p.tracks[3].end, 1.2, 0.1));
    assert!(at_inch(p.arcs[1].center, 1.5, 0.5));
    assert_eq!((p.arcs[1].start, p.arcs[1].end), (90.0, 180.0));

    let texts: Vec<&str> = p.texts.iter().map(|t| t.text.as_str()).collect();
    assert_eq!(texts, ["Ø3.2 č", "right", "First", "second"]);
    assert!(at_inch(p.texts[0].at, 0.2, 0.7) && p.texts[0].rotation == 30.0);
    // the paragraph hangs from its upper left corner
    assert!(at_inch(p.texts[2].at, 0.1, 0.85));
    assert!(at_inch(p.texts[3].at, 0.1, 0.85 - 0.05 * 5.0 / 3.0));
}
