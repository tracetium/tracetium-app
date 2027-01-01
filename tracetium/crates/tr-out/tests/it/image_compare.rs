//! The document checks (`ipc2581_check.py`, `odbpp_check.py`) compare areas where a document and the Gerber file put
//! the same image into different objects (`image_compare.py`). Here the Gerber file of a passed check is damaged a little,
//! one place at a time: the check must notice each one, or an equal area would prove nothing.

use std::path::Path;
use std::process::Command;

/// Run a check script of `tests/` on `dir`: its output, `Err` when it found a difference.
pub fn run_check(script: &str, dir: &Path) -> Result<String, String> {
    let out = Command::new("python3")
        .arg("-I")
        .arg(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests")
                .join(script),
        )
        .arg(dir)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    if out.status.success() {
        Ok(stdout)
    } else {
        let stderr = String::from_utf8_lossy(&out.stderr);
        Err(format!("{stdout}\n{stderr}"))
    }
}

/// `text` with the X of the `n`-th drawing step (`D01`) after `mark` moved by 50 µm.
fn moved(text: &str, mark: &str, n: usize) -> String {
    let from = text.find(mark).unwrap_or_else(|| panic!("no {mark}"));
    let (at, line) = text[from..]
        .match_indices('\n')
        .map(|(i, _)| (from + i + 1, text[from + i + 1..].lines().next().unwrap()))
        .filter(|(_, l)| l.starts_with('X') && l.contains('Y') && l.ends_with("D01*"))
        .nth(n)
        .unwrap();
    let y = line.find('Y').unwrap();
    let x: i64 = line[1..y].parse().unwrap();
    format!("{}X{}{}", &text[..at], x + 50_000, &text[at + y..])
}

/// Damage the Gerber set in `dir`, which passed `script`, and expect the check to name the damaged file.
pub fn every_damage_is_noticed(script: &str, dir: &Path) {
    let filled = |t: &str| {
        assert!(t.contains("%LPC*%"));
        t.replacen("%LPC*%", "%LPD*%", 1)
    };
    type Damage<'a> = &'a dyn Fn(&str) -> String;
    let damages: [(&str, &str, Damage); 7] = [
        ("holes of a pour filled", "copper_l3.gbr", &filled),
        ("corner of a pour", "copper_l3.gbr", &|t| {
            moved(t, "G36*", 1)
        }),
        ("corner of a pour hole", "copper_l3.gbr", &|t| {
            moved(t, "%LPC*%", 1)
        }),
        ("last cut-out of a plane", "copper_l2.gbr", &|t| {
            moved(t, &t[t.rfind("G36*").unwrap()..], 1)
        }),
        ("stroke of a silk text", "silk_top.gbr", &|t| {
            let last_text = t.rfind("D02*").unwrap();
            moved(t, &t[last_text..], 0)
        }),
        ("20 um extra island", "copper_l3.gbr", &|t| {
            let island = "%LPD*%\nG36*\nX11000Y11000D02*\nX31000Y11000D01*\n\
                X31000Y31000D01*\nX11000Y31000D01*\nX11000Y11000D01*\nG37*\nM02*";
            assert!(t.contains("M02*"));
            t.replacen("M02*", island, 1)
        }),
        ("20 um clear hole in plane", "copper_l2.gbr", &|t| {
            let hole = "%LPC*%\nG36*\nX5011000Y5011000D02*\nX5031000Y5011000D01*\n\
                X5031000Y5031000D01*\nX5011000Y5031000D01*\nX5011000Y5011000D01*\nG37*\n";
            assert!(t.contains("%LPC*%\n"));
            t.replacen("%LPC*%\n", hole, 1)
        }),
    ];
    for (what, name, damage) in damages {
        let path = dir.join(name);
        let good = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, damage(&good)).unwrap();
        let said = run_check(script, dir).expect_err(what);
        assert!(said.contains(&format!("vs {name}")), "{what}: {said}");
        std::fs::write(&path, good).unwrap();
    }
    run_check(script, dir).expect("the undamaged set passes again");
}

/// Mutate a copper fill aperture in `copper_l1.gbr` into an obround and into a holed rectangle, and expect
/// `ipc2581_check.py` to reject both and name `copper_l1.gbr`.
pub fn fill_aperture_damage_is_noticed(dir: &Path) {
    let path = dir.join("copper_l1.gbr");
    let good = std::fs::read_to_string(&path).unwrap();
    let code = r#"import re, sys
t = open(sys.argv[1]).read()
m = re.search(r"%TA\.AperFunction,(?:Conductor|NonConductor)\*%\n(%ADD(\d+)R,([\d.]+)X([\d.]+)\*%)", t)
assert m, "no copper fill aperture found"
print(m.group(1), m.group(2), m.group(3), m.group(4))
"#;
    let out = Command::new("python3")
        .args(["-I", "-c", code])
        .arg(&path)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let line = String::from_utf8(out.stdout).unwrap();
    let mut parts = line.split_whitespace();
    let (whole, dcode, w, h) = (
        parts.next().unwrap(),
        parts.next().unwrap(),
        parts.next().unwrap(),
        parts.next().unwrap(),
    );
    let mutations = [
        ("obround fill aperture", format!("%ADD{dcode}O,{w}X{h}*%")),
        (
            "holed rectangle fill aperture",
            format!("%ADD{dcode}R,{w}X{h}X1.0*%"),
        ),
    ];
    for (what, repl) in mutations {
        std::fs::write(&path, good.replacen(whole, &repl, 1)).unwrap();
        let said = run_check("ipc2581_check.py", dir).expect_err(what);
        assert!(said.contains("vs copper_l1.gbr"), "{what}: {said}");
        std::fs::write(&path, &good).unwrap();
    }
    run_check("ipc2581_check.py", dir).expect("the undamaged set passes again");
}

#[test]
fn small_island_and_filled_hole_between_grid_lines_are_rejected() {
    let tests_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let code = r#"import sys
sys.path.insert(0, sys.argv[1])
import image_compare as ic

def box(x0, y0, x1, y1, dark=True):
    return ("R", [[(x0, y0), (x1, y0), (x1, y1), (x0, y1)]], dark)

assert ic.compare([box(11000, 11000, 31000, 31000)], [], "R")[0] is not None
assert ic.compare([box(11000, 11000, 12000, 12000)], [], "R")[0] is not None
assert ic.compare(
    [box(0, 0, 1000000, 1000000), box(11000, 11000, 31000, 31000, False)],
    [box(0, 0, 1000000, 1000000)],
    "R",
)[0] is not None
assert ic.compare(
    [box(0, 0, 1000000, 1000000), box(11000, 11000, 16000, 16000, False), box(2000000, 13500, 2010000, 23500)],
    [box(0, 0, 1000000, 1000000), box(2000000, 13500, 2010000, 23500)],
    "R",
)[0] is not None
assert ic.compare(
    [("R", [[(11000, 11000), (31000, 11000), (11000, 31000), (31000, 31000)]], True)],
    [("R", [[(11000, 11000), (11000, 31000), (31000, 11000), (31000, 31000)]], True)],
    "R",
)[0] is not None
assert ic.compare(
    [box(0, 0, 1000000, 1000000), box(11000, 11000, 31000, 31000, False)],
    [box(0, 0, 1000000, 1000000), box(11000, 11000, 31000, 31000, False)],
    "R",
)[0] is None
"#;
    let out = Command::new("python3")
        .args(["-I", "-c", code])
        .arg(&tests_dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn fill_normalization_requires_unholed_rectangle_aperture() {
    let tests_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let code = r#"import sys
sys.path.insert(0, sys.argv[1])
import image_compare as ic

class RectangleAperture:
    def __init__(self, w, h, hole_dia=None):
        self.w = w
        self.h = h
        self.hole_dia = hole_dia

class ObroundAperture:
    def __init__(self, w, h, hole_dia=None):
        self.w = w
        self.h = h
        self.hole_dia = hole_dia

class CircleAperture:
    def __init__(self, d):
        self.d = d

class ApertureMacroInstance:
    pass

class Flash:
    def __init__(self, aperture):
        self.aperture = aperture

class Line:
    def __init__(self, aperture):
        self.aperture = aperture

assert ic.is_solid_rect_flash(Flash(RectangleAperture(7.0, 3.5)))
assert ic.is_solid_rect_flash(Flash(RectangleAperture(7.0, 3.5, 0.0)))
assert not ic.is_solid_rect_flash(Flash(RectangleAperture(7.0, 3.5, 1.0)))
assert not ic.is_solid_rect_flash(Flash(RectangleAperture(0.0, 3.5)))
assert not ic.is_solid_rect_flash(Flash(ObroundAperture(7.0, 3.5)))
assert not ic.is_solid_rect_flash(Flash(CircleAperture(3.5)))
assert not ic.is_solid_rect_flash(Flash(ApertureMacroInstance()))
assert not ic.is_solid_rect_flash(Line(RectangleAperture(7.0, 3.5)))
"#;
    let out = Command::new("python3")
        .args(["-I", "-c", code])
        .arg(&tests_dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}
