//! "Off-grid object" (R20261103T0108): parts, net labels and directives off the sheet's snap grid; levels from the
//! project's `[Electrical Rules Check]` table (Type1 = off-grid; 0 = not reported). Synthetic sample sheet (CI).
use tr_conn::erc::{off_grid, Levels};
use tr_model::sch::SchKind;

#[test]
fn off_grid_parts_labels_and_directives_follow_the_snap_grid() {
    let dir = std::env::temp_dir().join(format!("tr-conn-offgrid-{}", std::process::id()));
    tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut sh = tr_io_refeda::schdoc::read_schdoc(&dir.join("Child.SchDoc")).unwrap();
    assert!(sh.snap_grid > 0);
    let on = off_grid(&[("Child.SchDoc", &sh)], 1);
    assert!(on.is_empty(), "sample is on grid: {on:?}");
    let half = sh.snap_grid / 2;
    // move the part and every text frame by half a grid: only the part is reported (text frames are not checked)
    let ids: Vec<_> = sh
        .live()
        .filter(|o| o.owner.is_none() && matches!(o.kind, SchKind::Component | SchKind::TextFrame))
        .map(|o| o.id)
        .collect();
    assert!(!ids.is_empty());
    for o in sh.objects.iter_mut().filter(|o| ids.contains(&o.id)) {
        o.location.x += half;
    }
    let v = off_grid(&[("Child.SchDoc", &sh)], 1);
    let parts = sh
        .live()
        .filter(|o| o.owner.is_none() && o.kind == SchKind::Component)
        .count();
    assert_eq!(v.len(), parts, "{v:?}");
    assert!(v
        .iter()
        .all(|x| x.kind == "Off-grid object" && x.level == 1));
    assert!(
        off_grid(&[("Child.SchDoc", &sh)], 0).is_empty(),
        "level 0 = not reported"
    );
}

#[test]
fn levels_come_from_the_project_table() {
    let l = Levels::from_prjpcb("[Design]\nType1=2\n[Electrical Rules Check]\r\nType1=0\r\nType10=1\r\nType11=2\r\n[Other]\nType1=3\n");
    assert_eq!(l.of(0, 1), 0);
    assert_eq!(l.of(9, 2), 1);
    assert_eq!(l.of(10, 1), 2);
    assert_eq!(l.of(42, 1), 1, "missing = default");
}
