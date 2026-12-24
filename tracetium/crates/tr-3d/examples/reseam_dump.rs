//! Write the seam-adjusted copy of a STEP file (debug aid for the mesh path).
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let f = tr_3d::p21::parse(&std::fs::read_to_string(&a[1]).unwrap()).unwrap();
    let (g, n) = tr_3d::reseam::reseam(&f);
    std::fs::write(&a[2], g.to_string()).unwrap();
    eprintln!("{n} faces reseamed");
}
