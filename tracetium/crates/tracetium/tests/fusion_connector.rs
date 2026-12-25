//! QUEUE Q-237 step 3b: the Fusion add-in in `tools/mcad` follows the snapshots of this program – linked, a board
//! moved, another outline, a damaged file, a failed import, unlinked. Against a stand-in for the Fusion API
//! (`tools/mcad/test_fusion_live.py`); in Fusion itself it is not proven.

use std::path::Path;
use std::process::Command;

#[test]
fn the_fusion_add_in_follows_an_assembly() {
    let has_python = Command::new("python3").arg("--version").output();
    if !has_python.is_ok_and(|o| o.status.success()) {
        eprintln!("no python3 on this computer: the add-in is not tested");
        return;
    }
    let work = std::env::temp_dir().join(format!("tr-fusion-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    let test = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/mcad/test_fusion_live.py");
    let o = Command::new("python3")
        .arg(test)
        .arg(env!("CARGO_BIN_EXE_tracetium"))
        .arg(&work)
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&work);
    assert!(
        o.status.success(),
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
}
