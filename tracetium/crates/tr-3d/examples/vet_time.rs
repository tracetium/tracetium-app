//! Time the parts of the vetting on a large clean board file.
use std::collections::BTreeMap;
use std::time::Instant;
use tr_3d::assembly::{export_assembly, BoardSpec};
use tr_3d::{brep, p21};
fn main() {
    let n = 45;
    let h: Vec<(f64, f64, f64)> = (0..2000)
        .map(|i| {
            (
                5.0 + 190.0 * (i % n) as f64 / n as f64,
                5.0 + 140.0 * (i / n) as f64 / n as f64,
                0.3,
            )
        })
        .collect();
    let b = BoardSpec {
        name: "B".into(),
        outline: brep::rounded_rect(0.0, 0.0, 200.0, 150.0, 5.0),
        cutouts: vec![],
        holes: h,
        slots: vec![],
        thickness: 1.6,
        color: None,
    };
    let (text, _) = export_assembly(&b, &BTreeMap::new(), &[], "b", "t").unwrap();
    let f = p21::parse(&text).unwrap();
    for _ in 0..3 {
        let t = Instant::now();
        let d = tr_3d::vet::model_defect(&f);
        let t2 = Instant::now();
        let c = tr_3d::vet::cycle(&f);
        println!("cycle {:.1} ms ({c:?})", t2.elapsed().as_secs_f64() * 1e3);
        println!(
            "model_defect {:.1} ms ({d:?})",
            t.elapsed().as_secs_f64() * 1e3
        );
    }
}
