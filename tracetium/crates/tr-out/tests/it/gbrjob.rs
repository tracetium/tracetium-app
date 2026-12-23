//! Gerber job file: parsed with Python's json module; every listed file exists in the set and its FileFunction /
//! FilePolarity equal what gerbonara reads from that file; Size equals the profile extent gerbonara reads (±1 µm).
//! Skipped when python3 + gerbonara are missing, unless TR_OUT_REQUIRE_GERBONARA=1.

use std::process::Command;

use tr_out::{fabrication_set, gbrjob::gerber_job, synth::synth_board};

const CHECK: &str = r#"
import sys, json, pathlib, warnings
warnings.simplefilter("ignore")
from gerbonara import GerberFile
from gerbonara.utils import MM
d = pathlib.Path(sys.argv[1]); j = json.load(open(d / "fabrication.gbrjob"))
errs = []
files = {p.name for p in d.iterdir() if p.suffix in (".gbr", ".drl")}
listed = [f["Path"] for f in j["FilesAttributes"]]
if sorted(listed) != sorted(files): errs.append(f"listed {sorted(listed)} vs {sorted(files)}")
for f in j["FilesAttributes"]:
    if f["Path"].endswith(".gbr"):
        g = GerberFile.open(d / f["Path"])
        ff = ",".join(g.file_attrs[".FileFunction"]) if hasattr(g, "file_attrs") else None
        pol = ",".join(g.file_attrs.get(".FilePolarity", ("Positive",)))
        if ff != f["FileFunction"] or pol != f["FilePolarity"]: errs.append(f"{f['Path']}: {ff}/{pol} vs {f}")
(x0, y0), (x1, y1) = GerberFile.open(d / "profile.gbr").bounding_box(MM)
w = 0.1  # profile stroke width
sx, sy = x1 - x0 - w, y1 - y0 - w
if abs(sx - j["GeneralSpecs"]["Size"]["X"]) > 0.001 or abs(sy - j["GeneralSpecs"]["Size"]["Y"]) > 0.001:
    errs.append(f"size {sx},{sy} vs {j['GeneralSpecs']['Size']}")
cu = [m for m in j["MaterialStackup"] if m["Type"] == "Copper"]
if len(cu) != j["GeneralSpecs"]["LayerNumber"]: errs.append("copper count")
th = sum(m.get("Thickness", 0) for m in j["MaterialStackup"])
if abs(th - j["GeneralSpecs"]["BoardThickness"]) > 1e-6: errs.append(f"thickness {th}")
print("\n".join(errs) if errs else f"OK files={len(listed)}"); sys.exit(1 if errs else 0)
"#;

#[test]
fn gbrjob_matches_files() {
    let ok = Command::new("python3")
        .args(["-I", "-c", "import gerbonara"])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if !ok {
        assert!(std::env::var("TR_OUT_REQUIRE_GERBONARA").is_err());
        eprintln!("SKIP: gerbonara missing");
        return;
    }
    let board = synth_board(5, 6, 1500);
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("gbrjob");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let files = fabrication_set(&board, &Default::default());
    for f in &files {
        std::fs::write(dir.join(&f.name), &f.bytes).unwrap();
    }
    let job = gerber_job(&board, &files, &Default::default());
    std::fs::write(dir.join(&job.name), &job.bytes).unwrap();
    let out = Command::new("python3")
        .args(["-I", "-c", CHECK])
        .arg(&dir)
        .output()
        .unwrap();
    let so = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{so}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(so.starts_with("OK files="), "{so}");
}
