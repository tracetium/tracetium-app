//! Diagnostic (local only, prints geometry statistics, no text content): regions / fills / texts on one layer of a
//! PcbDoc – `probe_layer_regions <file.PcbDoc> <layer debug name, e.g. "Overlay(Top)"> [x0 y0 x1 y1 mm, origin-relative]`.
use tr_model::units::UNITS_PER_MM;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (b, _) = tr_io_refeda::pcbdoc::read_pcbdoc(std::path::Path::new(&a[1])).expect("read");
    let want = &a[2];
    let o = b.origin();
    let mm = |c: i64| c as f64 / UNITS_PER_MM as f64;
    let win: Option<[f64; 4]> = (a.len() >= 7).then(|| {
        [
            a[3].parse().unwrap(),
            a[4].parse().unwrap(),
            a[5].parse().unwrap(),
            a[6].parse().unwrap(),
        ]
    });
    let (mut n, mut holes, mut comp, mut small) = (0, 0, 0, 0);
    for r in b.regions() {
        if format!("{:?}", r.layer) != *want {
            continue;
        }
        n += 1;
        holes += (!r.shape.holes.is_empty()) as usize;
        comp += r.component.is_some() as usize;
        let bb = r.shape.bbox();
        let (x0, y0, x1, y1) = (
            mm(bb.min.x - o.x),
            mm(bb.min.y - o.y),
            mm(bb.max.x - o.x),
            mm(bb.max.y - o.y),
        );
        small += ((x1 - x0).max(y1 - y0) < 0.2) as usize;
        if let Some(w) = win {
            if x1 >= w[0] && x0 <= w[2] && y1 >= w[1] && y0 <= w[3] {
                println!(
                    "REGION {:.3} {:.3} {:.3} {:.3} verts={} holes={} comp={} kind={:?}",
                    x0,
                    y0,
                    x1,
                    y1,
                    r.shape.outer.vertices.len(),
                    r.shape.holes.len(),
                    r.component.is_some(),
                    r.kind
                );
            }
        }
    }
    println!("regions={n} with_holes={holes} in_component={comp} smaller_than_0.2mm={small}");
    let fills = b
        .fills()
        .iter()
        .filter(|f| format!("{:?}", f.layer) == *want)
        .count();
    let texts: Vec<_> = b
        .texts()
        .iter()
        .filter(|t| format!("{:?}", t.layer) == *want)
        .collect();
    println!(
        "fills={fills} texts={} hidden={}",
        texts.len(),
        texts.iter().filter(|t| t.hidden).count()
    );
    if let Some(w) = win {
        for t in texts {
            let (x, y) = (mm(t.position.x - o.x), mm(t.position.y - o.y));
            if x >= w[0] - 5.0 && x <= w[2] + 5.0 && y >= w[1] - 5.0 && y <= w[3] + 5.0 {
                println!(
                    "TEXT {x:.3} {y:.3} h={:.3} font={:?} rot={:?} hidden={} chars={}",
                    mm(t.height),
                    t.font,
                    t.rotation,
                    t.hidden,
                    t.text.chars().count()
                );
            }
        }
    }
}
