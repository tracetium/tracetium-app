//! "Nets with possible connection problems" (R20261103T0407): the project's connection matrix decides; synthetic
//! sample project (CI). Corpus equality with the reference ERC: a local reference test (32/32 and 20/20 objects).
use tr_conn::erc::{check_project, connection_problems, ConnectionMatrix};
use tr_conn::{compile, Options, SheetIn};

fn prj(cell: char, level: u8) -> String {
    let mut t = String::from("[Design]\nAllowPortNetNames=0\n[Electrical Rules Check]\n");
    t += &format!("Type12={level}\n[ERC Connection Matrix]\n");
    for k in 1..=17 {
        t += &format!("L{k}={}\n", cell.to_string().repeat(17));
    }
    t
}

#[test]
fn matrix_cells_decide_and_levels_apply() {
    let dir = std::env::temp_dir().join(format!("tr-conn-matrix-{}", std::process::id()));
    tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let names = ["Top.SchDoc", "Child.SchDoc"];
    let sheets: Vec<_> = names
        .iter()
        .map(|n| tr_io_refeda::schdoc::read_schdoc(&dir.join(n)).unwrap())
        .collect();
    let ins: Vec<SheetIn> = names
        .iter()
        .zip(&sheets)
        .map(|(d, s)| SheetIn { doc: d, sheet: s })
        .collect();
    let nl = compile(&ins, &Options::default());
    let sh: Vec<(&str, &tr_model::sch::Sheet)> =
        names.iter().zip(&sheets).map(|(d, s)| (*d, s)).collect();
    let all_w = connection_problems(&nl, &sh, &prj('W', 1));
    assert!(
        !all_w.is_empty(),
        "every connected pair reported with an all-W matrix"
    );
    assert!(all_w
        .iter()
        .all(|v| v.kind == "Nets with possible connection problems" && v.level == 1));
    assert!(
        connection_problems(&nl, &sh, &prj('N', 1)).is_empty(),
        "all-N reports nothing"
    );
    assert!(
        check_project(&nl, &sh, &prj('W', 0))
            .iter()
            .all(|v| v.kind != "Nets with possible connection problems"),
        "Type12=0 = not reported"
    );
    // the matrix cell gives the level (W 1, E 2, F 3), not Type12
    assert!(check_project(&nl, &sh, &prj('W', 2))
        .iter()
        .filter(|v| v.kind == "Nets with possible connection problems")
        .all(|v| v.level == 1));
    assert!(check_project(&nl, &sh, &prj('E', 1))
        .iter()
        .filter(|v| v.kind == "Nets with possible connection problems")
        .all(|v| v.level == 2));
    assert!(
        connection_problems(&nl, &sh, "[Design]\n").is_empty(),
        "no matrix in the project = no check"
    );
}

#[test]
fn matrix_parses_only_complete_tables() {
    let m = ConnectionMatrix::from_prjpcb(&prj('E', 1)).unwrap();
    assert_eq!(m.0.len(), 17);
    assert!(ConnectionMatrix::from_prjpcb("[ERC Connection Matrix]\nL1=NNNN\n").is_none());
}
