//! Audit F-E05: a click on a junction, a note (text frame), a No-ERC marker or a directive (record 43) selects that
//! object – the pick that starts every drag in the editor. Synthetic sample project.
use tr_model::sch::SchKind;
use tr_model::units::{mil, Point};

#[test]
fn junction_note_no_erc_directive_are_picked() {
    let dir = std::env::temp_dir().join(format!("tr_render_pick_kinds_{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let sheet =
        tr_io_refeda::schdoc::read_schdoc(&prj.parent().unwrap().join("Child.SchDoc")).unwrap();
    let tol = mil(10.0);
    let cases = [
        (SchKind::Junction, Point::mil(3005.0, 2005.0)),
        (SchKind::TextFrame, Point::mil(7000.0, 3500.0)),
        (SchKind::NoErc, Point::mil(7020.0, 2480.0)),
        // inside the directive's circle (Large, Orientation 0: stem 6500..6560, circle Ø120 around 6620, 2000; Q-228)
        (SchKind::ParameterSet, Point::mil(6620.0, 2040.0)),
    ];
    for (kind, at) in cases {
        let id = tr_render::pick::pick(&sheet, at, tol)
            .unwrap_or_else(|| panic!("{kind:?}: nothing picked"));
        assert_eq!(
            sheet.get(id).unwrap().kind,
            kind,
            "{kind:?} picked at {at:?}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}
