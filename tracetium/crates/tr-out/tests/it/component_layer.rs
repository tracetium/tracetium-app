//! Gerber X2 component layers checked by gerbonara against the PnP CSV and the CSV pin list
//! (`tests/component_layer_check.py`). Skipped when python3 + gerbonara are missing, unless
//! TR_OUT_REQUIRE_GERBONARA=1.

use std::process::Command;

#[test]
fn component_layers_match_pnp_and_pins() {
    let ok = Command::new("python3")
        .args(["-I", "-c", "import gerbonara"])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if !ok {
        assert!(
            std::env::var("TR_OUT_REQUIRE_GERBONARA").is_err(),
            "gerbonara required"
        );
        return;
    }
    let (b, v) = tr_out::synth::synth_board_variant(8, 6, 3000);
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("component_layer");
    std::fs::create_dir_all(&dir).unwrap();
    for f in tr_out::output_package(&b, &v, &Default::default()) {
        std::fs::write(dir.join(&f.name), &f.bytes).unwrap();
    }
    let o = b.origin();
    let out = Command::new("python3")
        .arg("-I")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/component_layer_check.py"
        ))
        .arg(&dir)
        .arg(format!("{}", tr_model::units::to_mm(o.x)))
        .arg(format!("{}", tr_model::units::to_mm(o.y)))
        .output()
        .unwrap();
    let msg =
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{msg}");
    println!("{msg}");
}
