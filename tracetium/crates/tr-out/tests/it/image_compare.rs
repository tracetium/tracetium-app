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

/// Replace `copper_l3.gbr` (and the matching IPC-2581 layer) with a solid square plus a redundant square,
/// then verify `ipc2581_check.py` accepts the matching solid Gerber and rejects a missing 20 um diamond hole
/// whether written as four overlapping dark contours or as an explicit clear contour.
pub fn intersecting_contour_hole_is_noticed(dir: &Path) {
    let xml_path = dir.join("ipc2581.xml");
    let gbr_path = dir.join("copper_l3.gbr");
    let orig_xml = std::fs::read(&xml_path).unwrap();
    let orig_gbr = std::fs::read(&gbr_path).unwrap();

    let code = r#"from pathlib import Path
import sys
import xml.etree.ElementTree as ET

d = Path(sys.argv[1])
NS = "http://webstds.ipc.org/2581"
T = lambda tag: f"{{{NS}}}{tag}"
ET.register_namespace("", NS)

square = [(0, 0), (1000000, 0), (1000000, 1000000), (0, 1000000)]
extra = [(200000, 200000), (250000, 200000), (250000, 250000), (200000, 250000)]
pieces = [
    [(0, 0), (1000000, 0), (1000000, 14000), (14000, 1000000), (0, 1000000)],
    [(1000000, 34000), (1000000, 1000000), (34000, 1000000)],
    [(752000, 1000000), (0, 1000000), (0, 248000)],
    [(0, 0), (1000000, 0), (1000000, 1000000), (772000, 1000000), (0, 228000)],
]
cx, cy, r = 393000, 631000, 10000
diamond = [(cx - r, cy), (cx, cy - r), (cx + r, cy), (cx, cy + r)]

tree = ET.parse(d / "ipc2581.xml")
cad = tree.getroot().find(T("Ecad")).find(T("CadData"))
copper = [l.get("name") for l in cad.findall(T("Layer")) if l.get("layerFunction") in ("SIGNAL", "PLANE")]
step = cad.find(T("Step"))
lf = next(l for l in step.findall(T("LayerFeature")) if l.get("layerRef") == copper[2])
lf.clear()
lf.set("layerRef", copper[2])
for ring in (square, extra):
    st = ET.SubElement(lf, T("Set"), {"polarity": "POSITIVE"})
    features = ET.SubElement(st, T("Features"))
    contour = ET.SubElement(features, T("Contour"))
    poly = ET.SubElement(contour, T("Polygon"))
    for i, (x, y) in enumerate(ring + ring[:1]):
        ET.SubElement(poly, T("PolyBegin" if i == 0 else "PolyStepSegment"), {"x": f"{x / 1e6:.6f}", "y": f"{y / 1e6:.6f}"})
tree.write(d / "ipc2581.xml", encoding="utf-8", xml_declaration=True)

def gerber(objs):
    lines = ["%FSLAX66Y66*%", "%MOMM*%", "%ADD10C,0.1*%", "D10*", "G01*"]
    for ring, dark in objs:
        lines += ["%LPD*%" if dark else "%LPC*%", "G36*"]
        lines.append(f"X{ring[0][0]}Y{ring[0][1]}D02*")
        for x, y in ring[1:] + ring[:1]:
            lines.append(f"X{x}Y{y}D01*")
        lines.append("G37*")
    return "\n".join(lines + ["M02*", ""])

solid = [(square, True), (extra, True)]
(d / "solid.gbr").write_text(gerber(solid))
(d / "intersection-hole.gbr").write_text(gerber([(p, True) for p in pieces + [extra]]))
(d / "explicit-hole.gbr").write_text(gerber(solid + [(diamond, False)]))
"#;
    let out = Command::new("python3")
        .args(["-I", "-c", code])
        .arg(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );

    let solid_gbr = std::fs::read(dir.join("solid.gbr")).unwrap();
    let inter_gbr = std::fs::read(dir.join("intersection-hole.gbr")).unwrap();
    let explicit_gbr = std::fs::read(dir.join("explicit-hole.gbr")).unwrap();
    let _ = std::fs::remove_file(dir.join("solid.gbr"));
    let _ = std::fs::remove_file(dir.join("intersection-hole.gbr"));
    let _ = std::fs::remove_file(dir.join("explicit-hole.gbr"));

    let mut result = Ok(());
    std::fs::write(&gbr_path, &solid_gbr).unwrap();
    if let Err(said) = run_check("ipc2581_check.py", dir) {
        result = Err(format!("solid intersecting-contour fixture failed: {said}"));
    }
    for (what, bytes) in [
        (
            "missing 20 um diamond hole between dark contours",
            &inter_gbr,
        ),
        ("explicit clear 20 um diamond hole", &explicit_gbr),
    ] {
        if result.is_err() {
            break;
        }
        std::fs::write(&gbr_path, bytes).unwrap();
        match run_check("ipc2581_check.py", dir) {
            Ok(out) => result = Err(format!("{what} was accepted: {out}")),
            Err(said) if !said.contains("vs copper_l3.gbr") => {
                result = Err(format!("{what}: {said}"));
            }
            Err(_) => {}
        }
    }

    std::fs::write(&xml_path, orig_xml).unwrap();
    std::fs::write(&gbr_path, orig_gbr).unwrap();
    result.unwrap();
    run_check("ipc2581_check.py", dir).expect("the undamaged set passes again");
}

#[test]
fn missing_hole_between_intersecting_contours_is_rejected() {
    let tests_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let code = r#"import math, sys
sys.path.insert(0, sys.argv[1])
import image_compare as ic

square = [(0, 0), (1000000, 0), (1000000, 1000000), (0, 1000000)]
extra = [(200000, 200000), (250000, 200000), (250000, 250000), (200000, 250000)]
a = [("R", [square], True), ("R", [extra], True)]

def diamond_pieces(cx, cy, r):
    s1, s2 = cx + cy - r, cx + cy + r
    d1, d2 = cy - cx + r, cy - cx - r
    return [
        [(0, 0), (1000000, 0), (1000000, s1 - 1000000), (s1 - 1000000, 1000000), (0, 1000000)],
        [(1000000, s2 - 1000000), (1000000, 1000000), (s2 - 1000000, 1000000)],
        [(1000000 - d1, 1000000), (0, 1000000), (0, d1)],
        [(0, 0), (1000000, 0), (1000000, 1000000), (1000000 - d2, 1000000), (0, d2)],
    ]

cx, cy, r = 393000, 631000, 10000
diamond = [(cx - r, cy), (cx, cy - r), (cx + r, cy), (cx, cy + r)]
b = [("R", [p], True) for p in diamond_pieces(cx, cy, r) + [extra]]
c = a + [("R", [diamond], False)]

# 1. 20 um diamond hole formed by four overlapping dark contours (both directions).
assert ic.compare(a, b, "R")[0] is not None
assert ic.compare(b, a, "R")[0] is not None
# 2. Same 20 um diamond hole as an explicit clear contour (both directions).
assert ic.compare(a, c, "R")[0] is not None
assert ic.compare(c, a, "R")[0] is not None
# 3. Smaller 10 um diamond hole (inradius 3.54 um > 2 um tolerance) formed by overlapping contours.
small = [("R", [p], True) for p in diamond_pieces(cx, cy, 5000) + [extra]]
assert ic.compare(a, small, "R")[0] is not None
# 4. Overlapping four-region cover with 1 um overlap across center (no hole) is accepted.
covered = [("R", [p], True) for p in diamond_pieces(cx, cy, -1000) + [extra]]
assert ic.compare(a, covered, "R")[0] is None
# 5. Curved gap formed by three circular endcaps of round-capped lines vs patched region.
rad_cap = 500000
disks = []
for ang in (0, 120, 240):
    rad = math.radians(ang)
    lx = int(round(500000 + 520000 * math.cos(rad)))
    ly = int(round(500000 + 520000 * math.sin(rad)))
    disks.append(("L", lx, ly, lx, ly, 2 * rad_cap, True))
patch = [("R", [[(480000, 480000), (520000, 480000), (520000, 520000), (480000, 520000)]], True)]
assert ic.compare(disks + patch, disks, "LR")[0] is not None
assert ic.compare(disks, disks, "LR")[0] is None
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
fn missing_triangular_hole_is_rejected() {
    let tests_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let code = r#"import math, sys
sys.path.insert(0, sys.argv[1])
import image_compare as ic

square = [(0, 0), (1000000, 0), (1000000, 1000000), (0, 1000000)]
extra = [(200000, 200000), (250000, 200000), (250000, 250000), (200000, 250000)]
a = [("R", [square], True), ("R", [extra], True)]

def check_triangle(tri, label):
    b = a + [("R", [tri], False)]
    assert ic.compare(a, b, "R")[0] is not None, f"{label}: solid vs hole accepted"
    assert ic.compare(b, a, "R")[0] is not None, f"{label}: hole vs solid accepted"
    assert ic.compare(b, b, "R")[0] is None, f"{label}: identical holed image rejected"

# 1. Reported 10 um right isosceles triangle (inradius 2.93 um > 2 um tolerance).
x, y, side = 393000, 631000, 10000
check_triangle([(x, y), (x + side, y), (x, y + side)], "reported")

# 2. All four axis-aligned reflections of the 10 um right isosceles triangle.
for fx, fy in ((1, 1), (-1, 1), (1, -1), (-1, -1)):
    ox, oy = 400000, 635000
    check_triangle([(ox, oy), (ox + fx * side, oy), (ox, oy + fy * side)], f"flip({fx},{fy})")

# 3. 45-degree rotated 10 um right isosceles triangles (hypotenuse at bottom and at top).
for deg in (45, 225):
    rad = math.radians(deg)
    c, s = math.cos(rad), math.sin(rad)
    ox, oy = 400000, 635000
    pts = [
        (int(round(ox + px * c - py * s)), int(round(oy + px * s + py * c)))
        for px, py in ((0, 0), (side, 0), (0, side))
    ]
    check_triangle(pts, f"rot({deg})")

# 4. Positive control: solid square equals two complementary triangles covering it.
two_tris = [
    ("R", [[(0, 0), (1000000, 0), (1000000, 1000000)]], True),
    ("R", [[(0, 0), (1000000, 1000000), (0, 1000000)]], True),
    ("R", [extra], True),
]
assert ic.compare(a, two_tris, "R")[0] is None
assert ic.compare(two_tris, a, "R")[0] is None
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
