//! RefEDA treats the last listed polygon vertex as the closing one (oracle R20261105T0308, LGEO probe P1 files
//! P1b_* / P1c_*: a 50 × 50 mm square written with 4 vertices and no repeat poured as the triangle of its first three
//! vertices, area 1250 mm²; with the repeated first vertex it poured the full square, area 2500 mm²).
use tr_io_refeda::{pcbdoc::read_pcbdoc, sample::write_probe_p1};

fn vertices(closed: bool) -> Vec<(i64, i64)> {
    let dir = std::env::temp_dir().join(format!("tr_p1_{}_{closed}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("P1.PcbDoc");
    write_probe_p1(&f, true, closed).unwrap();
    let (b, _) = read_pcbdoc(&f).unwrap();
    let p = b.polygons().iter().next().expect("one polygon");
    assert!(p.settings.min_neck > 0, "Remove necks read");
    p.outline.vertices.iter().map(|v| (v.p.x, v.p.y)).collect()
}

#[test]
fn closed_square_reads_as_four_vertices() {
    assert_eq!(vertices(true).len(), 4);
}

#[test]
fn unclosed_list_loses_its_last_vertex_like_refeda() {
    let open = vertices(false);
    let closed = vertices(true);
    assert_eq!(
        open.len(),
        3,
        "RefEDA pours the triangle of the first three vertices"
    );
    assert_eq!(open[..], closed[..3]);
}

#[test]
fn sample_polygon_is_a_closed_rectangle() {
    let dir = std::env::temp_dir().join(format!("tr_p1_sample_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("Demo.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&f).unwrap();
    let (b, _) = read_pcbdoc(&f).unwrap();
    let p = b.polygons().iter().next().expect("sample polygon");
    assert_eq!(
        p.outline.vertices.len(),
        4,
        "the sample GND polygon must be a rectangle in RefEDA too"
    );
}
