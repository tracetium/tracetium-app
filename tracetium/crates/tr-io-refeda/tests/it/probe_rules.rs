//! Rules6 records in RefEDA's simple form (keys without the THPAD. / SMDPAD. / VIA. prefix) – the form RefEDA itself
//! wrote for the default PolygonConnect rule of a fresh synthetic board (R20261105T2309). The reader used to take
//! only the prefixed keys and read such a rule as Relief with conductor width 0 and air gap 0.
use tr_io_refeda::{
    pcbdoc::read_pcbdoc,
    sample::{polygon_connect_rule, write_probe_p1_rules},
};
use tr_model::{pcb::ConnectStyle, units::mil, RuleKind};

fn read_connect(conductor: f64, angle: u16) -> (ConnectStyle, ConnectStyle, f64) {
    let dir = std::env::temp_dir().join(format!(
        "tr_probe_rules_{}_{conductor}_{angle}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("L3b.PcbDoc");
    let rule = polygon_connect_rule("Relief", conductor, 4, angle, 10.0);
    write_probe_p1_rules(&f, false, true, &[(0x14, rule)]).unwrap();
    let (b, _) = read_pcbdoc(&f).unwrap();
    let full = b
        .rules()
        .iter()
        .find_map(|r| match &r.kind {
            RuleKind::PolygonConnectFull {
                th_pad,
                smd_pad,
                relief_angle,
                ..
            } => Some((*th_pad, *smd_pad, *relief_angle)),
            _ => None,
        })
        .expect("PolygonConnectFull read");
    full
}

#[test]
fn simple_form_polygon_connect_reads_its_values() {
    let (th, smd, angle) = read_connect(10.0, 90);
    let want = ConnectStyle::Relief {
        conductor_width: mil(10.0),
        entries: 4,
        air_gap: mil(10.0),
    };
    assert_eq!(th, want);
    assert_eq!(smd, want);
    assert_eq!(angle, 90.0);
}

#[test]
fn zero_width_relief_and_45_degrees() {
    let (_, smd, angle) = read_connect(0.0, 45);
    assert_eq!(
        smd,
        ConnectStyle::Relief {
            conductor_width: 0,
            entries: 4,
            air_gap: mil(10.0)
        }
    );
    assert_eq!(angle, 45.0);
}
