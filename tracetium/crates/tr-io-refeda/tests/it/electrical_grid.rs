//! QUEUE Q-016: Document Options › Snap Grid / Snap to Electrical Object Hotspots / Snap Distance are stored in the
//! sheet record (`SnapGridSize`, `HotSpotGridOn`, `HotSpotGridSize`) and survive save → reopen.
use tr_io_refeda::schdoc::{
    hotspot_grid, read_schdoc, refresh_grids, set_hotspot_grid, set_snap_grid, write_schdoc,
    DEFAULT_HOTSPOT_GRID,
};
use tr_model::units::mil;

#[test]
fn electrical_grid_and_snap_grid_round_trip() {
    let dir = std::env::temp_dir().join(format!("tr_elecgrid_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let p = dir.join("Child.SchDoc");
    let bytes = std::fs::read(&p).unwrap();
    let mut s = read_schdoc(&p).unwrap();
    // the sample sheet stores no electrical grid → off; the blank sheet's 40 mil comes in when it is switched on
    assert_eq!(hotspot_grid(&s), (false, 0));
    assert_eq!(s.snap_grid, mil(100.0));
    set_hotspot_grid(&mut s.objects[0], true, 0);
    assert_eq!(hotspot_grid(&s), (true, DEFAULT_HOTSPOT_GRID));
    assert_eq!(DEFAULT_HOTSPOT_GRID, mil(40.0));
    set_hotspot_grid(&mut s.objects[0], true, mil(50.0));
    set_snap_grid(&mut s.objects[0], mil(10.0));
    s.objects[0].touch();
    refresh_grids(&mut s);
    assert_eq!(s.snap_grid, mil(10.0));
    write_schdoc(&s, Some(&bytes), &p).unwrap();
    let back = read_schdoc(&p).unwrap();
    assert_eq!(hotspot_grid(&back), (true, mil(50.0)));
    assert_eq!(back.snap_grid, mil(10.0));
    let rec = &back.objects[0].props;
    assert_eq!(rec.get("HotSpotGridOn"), Some("T"));
    assert_eq!(rec.get("HotSpotGridSize"), Some("5"));
    assert_eq!(rec.get("SnapGridSize"), Some("1"));
    // a fractional range keeps its _Frac part; switching off removes the flag and keeps the range
    let mut s2 = back.clone();
    set_hotspot_grid(&mut s2.objects[0], false, mil(45.0));
    assert_eq!(hotspot_grid(&s2), (false, mil(45.0)));
    assert_eq!(s2.objects[0].props.get("HotSpotGridOn"), None);
    assert_eq!(s2.objects[0].props.get("HotSpotGridSize"), Some("4"));
    assert_eq!(
        s2.objects[0].props.get("HotSpotGridSize_Frac"),
        Some("50000")
    );
    let _ = std::fs::remove_dir_all(&dir);
}
