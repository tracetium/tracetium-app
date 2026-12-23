//! Writes an SVG of a few meander cases to the path given as first argument (visual check).
use tr_model::mm;
use tr_route::geom::Pt;
use tr_route::item::{ConstClearance, Item, NetId, Shape};
use tr_route::tune::{tune_path, MeanderSettings, MeanderStyle};
use tr_route::world::World;

fn main() {
    let out = std::env::args().nth(1).expect("output path");
    let w0 = mm(0.2);
    let cl = mm(0.15);
    let cases: Vec<(Vec<Pt>, MeanderStyle, f64)> = vec![
        (
            vec![Pt::new(0, 0), Pt::new(mm(20.0), 0)],
            MeanderStyle::Accordion,
            30.0,
        ),
        (
            vec![Pt::new(0, mm(-6.0)), Pt::new(mm(20.0), mm(-6.0))],
            MeanderStyle::Trombone,
            30.0,
        ),
        (
            vec![
                Pt::new(mm(25.0), 0),
                Pt::new(mm(35.0), 0),
                Pt::new(mm(35.0), mm(10.0)),
            ],
            MeanderStyle::Accordion,
            28.0,
        ),
        (
            vec![
                Pt::new(0, mm(-14.0)),
                Pt::new(mm(12.0), mm(-2.0) - mm(12.0)),
            ],
            MeanderStyle::Accordion,
            25.0,
        ),
    ];
    let mut svg = String::from("<svg xmlns='http://www.w3.org/2000/svg' viewBox='-2 -18 42 32' width='1200'><g transform='scale(1,-1)'>");
    for (path, style, target) in cases {
        let mut w = World::new(mm(1.0));
        for s in path.windows(2) {
            w.insert(Item {
                id: 0,
                net: NetId(1),
                shape: Shape::Track {
                    a: s[0],
                    b: s[1],
                    width: w0,
                    layer: 0,
                },
                locked: false,
            });
        }
        let s = MeanderSettings {
            style,
            ..MeanderSettings::for_track(w0, cl)
        };
        let r = tune_path(
            &w,
            &ConstClearance(cl),
            &path,
            w0,
            NetId(1),
            0,
            mm(target) as f64,
            &s,
        );
        let pts: Vec<String> = r
            .path
            .iter()
            .map(|p| format!("{},{}", p.x as f64 / 1e8, p.y as f64 / 1e8))
            .collect();
        svg += &format!("<polyline fill='none' stroke='#c60' stroke-width='0.2' stroke-linejoin='round' points='{}'/>", pts.join(" "));
        eprintln!(
            "{style:?} target {target} → {:?} len {:.4} bumps {}",
            r.status,
            r.length / 1e8,
            r.bumps
        );
    }
    svg += "</g></svg>";
    std::fs::write(out, svg).unwrap();
}
