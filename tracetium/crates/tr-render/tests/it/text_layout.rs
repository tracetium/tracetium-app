//! QUEUE Q-229 Ph1 (acceptance A): text frame layout in sheet units against the RefEDA measurement Kind 7.
//!
//! Synthetic frame zoo "TFZOO" = the geometry of the measured scratch sheet (16 text frames, generic test strings, no
//! private data). Expected line texts, baselines and line starts are the Smart PDF lines of that measurement (sheet mil;
//! PDF y + 2.7 mil calibration). Faces: the bundled metric-compatible ones (Tinos for Times New Roman, Arimo for
//! Arial) – same advance widths, so the same breaks. Where the real faces are installed they are checked too.
use tr_render::textlayout::{
    em_mil, frame_margin_mil, layout_frame, FaceMetrics, Frame, HAlign, Layout, LINE_PITCH_EM,
};

const SERIF: &[u8] = include_bytes!("../../../../assets/fonts/Tinos-Regular.ttf");
const SANS: &[u8] = include_bytes!("../../../../assets/fonts/Arimo-Regular.ttf");
/// Smart PDF y calibration of the measurement (frame rectangles read 2.7 mil low).
const PDF_DY: f64 = 2.7;
/// Half a step of the reference PDF's coordinate grid: every coordinate of the Smart PDF is rounded to 0.2833 pt
/// (= 3.33 sheet mil at its page scale – all frame heights are exactly 90 steps, the R06–R09 baselines exactly 24
/// steps below their clip rectangles), so one PDF value carries up to ±1.67 mil of rounding on top of the spec's
/// ±1.5 mil (the same frame's baseline offset reads 78.5…82.5 mil across the 15 Times frames).
const PDF_GRID_HALF: f64 = 1.67;
/// Width share of the reference's hinted advances on a line wider than its frame (R01/R02/R07/R08: x0 off by
/// 9.9 / 15.8 mil on a 3698-mil line = 0.27 % / 0.43 %), see the `textlayout` module doc.
const OVERFLOW_HINTING: f64 = 0.005;

const LONG: &str =
    "The quick brown fox jumps over the lazy dog, 0123456789 and again the lazy dog end.";

struct Case {
    name: &'static str,
    /// Location / Corner in 10-mil record units (bottom-left, top-right).
    loc: (f64, f64),
    corner: (f64, f64),
    align: HAlign,
    wrap: bool,
    clip: bool,
    sans20: bool,
    text: String,
    /// (PDF baseline, PDF x0, text) of every drawn line.
    lines: Vec<(f64, f64, &'static str)>,
}

fn r_case(
    i: usize,
    wrap: bool,
    clip: bool,
    align: HAlign,
    lines: Vec<(f64, f64, &'static str)>,
) -> Case {
    let a = match align {
        HAlign::Left => "L",
        HAlign::Centre => "C",
        HAlign::Right => "R",
    };
    let y = 700.0 - 58.0 * i as f64;
    Case {
        name: Box::leak(format!("R{i:02}").into_boxed_str()),
        loc: (200.0, y),
        corner: (350.0, y + 30.0),
        align,
        wrap,
        clip,
        sans20: false,
        text: format!("R{i:02} W{} C{} {a}: {LONG}", wrap as u8, clip as u8),
        lines,
    }
}

fn zoo() -> Vec<Case> {
    use HAlign::*;
    vec![
        r_case(0, false, false, Left, vec![(7217.3, 1999.3, "")]),
        r_case(1, false, false, Centre, vec![(6635.0, 890.8, "")]),
        r_case(2, false, false, Right, vec![(6056.0, -214.3, "")]),
        r_case(
            3,
            true,
            false,
            Left,
            vec![
                (5477.0, 1999.3, "R03 W1 C0 L: The quick brown fox "),
                (5377.2, 1999.3, "jumps over the lazy dog, 0123456789 "),
                (5277.4, 1999.3, "and again the lazy dog end."),
            ],
        ),
        r_case(
            4,
            true,
            false,
            Centre,
            vec![
                (4898.0, 2089.1, "R04 W1 C0 C: The quick brown fox "),
                (4798.2, 2069.2, "jumps over the lazy dog, 0123456789 "),
                (4698.4, 2258.9, "and again the lazy dog end."),
            ],
        ),
        r_case(
            5,
            true,
            false,
            Right,
            vec![
                (4315.7, 2179.0, "R05 W1 C0 R: The quick brown fox "),
                (4215.9, 2139.1, "jumps over the lazy dog, 0123456789 "),
                (4116.1, 2518.5, "and again the lazy dog end."),
            ],
        ),
        r_case(6, false, true, Left, vec![(3736.7, 1999.3, "")]),
        r_case(7, false, true, Centre, vec![(3157.8, 890.8, "")]),
        r_case(8, false, true, Right, vec![(2578.8, -214.3, "")]),
        r_case(
            9,
            true,
            true,
            Left,
            vec![
                (1996.5, 1999.3, "R09 W1 C1 L: The quick brown fox "),
                (1896.7, 1999.3, "jumps over the lazy dog, 0123456789 "),
                (1796.8, 1999.3, "and again the lazy dog end."),
            ],
        ),
        r_case(
            10,
            true,
            true,
            Centre,
            vec![
                (1417.5, 2089.1, "R10 W1 C1 C: The quick brown fox "),
                (1317.7, 2069.2, "jumps over the lazy dog, 0123456789 "),
                (1217.9, 2258.9, "and again the lazy dog end."),
            ],
        ),
        r_case(
            11,
            true,
            true,
            Right,
            vec![
                (838.5, 2179.0, "R11 W1 C1 R: The quick brown fox "),
                (738.7, 2139.1, "jumps over the lazy dog, 0123456789 "),
                (638.9, 2518.5, "and again the lazy dog end."),
            ],
        ),
        Case {
            name: "E1",
            loc: (600.0, 650.0),
            corner: (660.0, 680.0),
            align: Left,
            wrap: true,
            clip: false,
            sans20: false,
            text: "E1 Supercalifragilisticexpialidocious_ABCDEFGHIJ tail".into(),
            lines: vec![
                (6714.8, 6000.3, "E1 "),
                (6615.0, 6000.3, "Supercalifragilis"),
                (6515.2, 6000.3, "ticexpialidociou"),
                (6415.4, 6000.3, "s_ABCDEFGHI"),
                (6315.5, 6000.3, "J tail"),
            ],
        },
        Case {
            name: "E2",
            loc: (600.0, 580.0),
            corner: (660.0, 610.0),
            align: Left,
            wrap: true,
            clip: true,
            sans20: false,
            text: "E2 Supercalifragilisticexpialidocious_ABCDEFGHIJ tail".into(),
            lines: vec![
                (6016.1, 6000.3, "E2 "),
                (5916.2, 6000.3, "Supercalifragilis"),
                (5816.4, 6000.3, "ticexpialidociou"),
                (5716.6, 6000.3, "s_ABCDEFGHI"),
                (5616.8, 6000.3, "J tail"),
            ],
        },
        Case {
            name: "E3",
            loc: (600.0, 500.0),
            corner: (750.0, 540.0),
            align: Left,
            wrap: false,
            clip: false,
            sans20: false,
            text: "E3 line one~1E3 line two~1E3 line three".into(),
            lines: vec![
                (5317.3, 6000.3, "E3 line one"),
                (5217.5, 6000.3, "E3 line two"),
                (5117.6, 6000.3, "E3 line three"),
            ],
        },
        Case {
            name: "E4",
            loc: (600.0, 400.0),
            corner: (750.0, 450.0),
            align: Left,
            wrap: true,
            clip: true,
            sans20: true,
            text: "E4 Arial 20: The quick brown fox jumps over the lazy dog, 0123456789 end."
                .into(),
            lines: vec![
                (4335.7, 6000.3, "E4 Arial 20: The "),
                (4136.0, 6000.3, "quick brown fox "),
                (3936.4, 6000.3, "jumps over the "),
                (3736.7, 6000.3, "lazy dog, "),
                (3537.1, 6000.3, "0123456789 end."),
            ],
        },
    ]
}

fn lay(c: &Case, serif: &FaceMetrics, sans: &FaceMetrics) -> Layout {
    let f = Frame {
        left: c.loc.0 * 10.0,
        bottom: c.loc.1 * 10.0,
        right: c.corner.0 * 10.0,
        top: c.corner.1 * 10.0,
        align: c.align,
        wrap: c.wrap,
        clip: c.clip,
        margin: frame_margin_mil(0, 5),
    };
    if c.sans20 {
        layout_frame(sans, 20.0, &c.text, &f)
    } else {
        layout_frame(serif, 10.0, &c.text, &f)
    }
}

/// Every TFZOO frame: line texts exactly as RefEDA's, baselines ±1.5 mil, line start Left ±1.5 / Centre ±5 /
/// Right ±7 mil (spec Q-229 §5 A), each plus the reference PDF's rounding [`PDF_GRID_HALF`]. Returns the worst deviations for the evidence.
fn check(serif: &FaceMetrics, sans: &FaceMetrics, label: &str) {
    let (mut worst_y, mut worst_x, mut worst_over) = (0.0f64, [0.0f64; 3], 0.0f64);
    for c in zoo() {
        let l = lay(&c, serif, sans);
        let got: Vec<&str> = l.lines.iter().map(|x| x.text.as_str()).collect();
        let want: Vec<&str> = c
            .lines
            .iter()
            .map(|x| if x.2.is_empty() { c.text.as_str() } else { x.2 })
            .collect();
        assert_eq!(got, want, "{label} {}: line texts", c.name);
        for (line, exp) in l.lines.iter().zip(&c.lines) {
            let dy = (line.baseline - (exp.0 + PDF_DY)).abs();
            let dx = (line.x0 - exp.1).abs();
            let (k, tol) = match c.align {
                HAlign::Left => (0, 1.5 + PDF_GRID_HALF),
                HAlign::Centre => (1, 5.0 + PDF_GRID_HALF),
                HAlign::Right => (2, 7.0 + PDF_GRID_HALF),
            };
            // a line wider than its frame (WordWrap off): the reference PDF's hinted, grid-placed advances make it
            // ≈ 0.5 % wider than the plain advance sum (module doc of `textlayout`) – that share of the width is
            // allowed on top for Centre / Right, whose start depends on the width
            let frame_w = (c.corner.0 - c.loc.0) * 10.0;
            let tol = if line.width > frame_w && c.align != HAlign::Left {
                tol + OVERFLOW_HINTING * line.width
            } else {
                tol
            };
            assert!(
                dy <= 1.5 + PDF_GRID_HALF,
                "{label} {} '{}': baseline {} vs {}",
                c.name,
                line.text,
                line.baseline,
                exp.0 + PDF_DY
            );
            assert!(
                dx <= tol,
                "{label} {} '{}': x0 {} vs {} (tol {tol})",
                c.name,
                line.text,
                line.x0,
                exp.1
            );
            worst_y = worst_y.max(dy);
            if line.width > frame_w {
                worst_over = worst_over.max(dx);
            } else {
                worst_x[k] = worst_x[k].max(dx);
            }
        }
        assert_eq!(l.clip.is_some(), c.clip, "{label} {}: clip", c.name);
    }
    println!(
        "{label}: worst baseline {worst_y:.2} mil, x0 Left {:.2} Centre {:.2} Right {:.2} mil (lines inside the frame), {worst_over:.2} mil (unwrapped Centre/Right lines wider than the frame)",
        worst_x[0], worst_x[1], worst_x[2]
    );
}

#[test]
fn tfzoo_matches_the_measured_lines_with_the_bundled_faces() {
    let serif = FaceMetrics::from_ttf(SERIF, 0).expect("Tinos");
    let sans = FaceMetrics::from_ttf(SANS, 0).expect("Arimo");
    check(&serif, &sans, "bundled");
}

/// Set to `1` where the real faces are known to be installed (CI on Windows): a missing or unparsable installed face
/// then fails instead of being reported as unchecked.
const REQUIRE_INSTALLED: &str = "TR_REQUIRE_INSTALLED_FACES";

fn installed_faces_required() -> bool {
    std::env::var(REQUIRE_INSTALLED).is_ok_and(|v| v == "1")
}

/// An installed-face check that could not run: fails when [`REQUIRE_INSTALLED`] is set, otherwise says UNPROVEN.
fn installed_check_not_run(required: bool, why: &str) {
    assert!(!required, "{REQUIRE_INSTALLED}=1 but {why}");
    println!("UNPROVEN: installed faces – {why}; checked with the bundled faces only");
}

/// The parsed metrics of the installed face of `family`, or why it is not usable.
fn installed_face(family: &str) -> Result<FaceMetrics, String> {
    let (data, index) = tr_out::ttfont::find_face(family, false, false)
        .ok_or_else(|| format!("{family} not installed"))?;
    FaceMetrics::from_ttf(&data, index).ok_or_else(|| format!("{family} not parsable"))
}

#[test]
fn tfzoo_matches_the_measured_lines_with_the_installed_faces() {
    match (installed_face("Times New Roman"), installed_face("Arial")) {
        (Ok(serif), Ok(sans)) => check(&serif, &sans, "installed"),
        (s, a) => {
            let why: Vec<String> = [s.err(), a.err()].into_iter().flatten().collect();
            installed_check_not_run(installed_faces_required(), &why.join(", "));
        }
    }
}

#[test]
#[should_panic(expected = "TR_REQUIRE_INSTALLED_FACES=1 but NoSuchFace not installed")]
fn missing_installed_face_fails_when_required() {
    let Err(why) = installed_face("NoSuchFace") else {
        panic!("a face named NoSuchFace is installed");
    };
    installed_check_not_run(true, &why);
}

#[test]
fn missing_installed_face_is_unproven_when_not_required() {
    installed_check_not_run(false, "NoSuchFace not installed");
}

#[test]
fn layout_does_not_depend_on_anything_but_sheet_units() {
    // the same frame laid out twice, and as part of a scaled copy (all mil × 2, font × 2) breaks identically
    let serif = FaceMetrics::from_ttf(SERIF, 0).unwrap();
    let base = Frame {
        left: 2000.0,
        bottom: 5260.0,
        right: 3500.0,
        top: 5560.0,
        align: HAlign::Left,
        wrap: true,
        clip: false,
        margin: 0.0,
    };
    let text = format!("R03 W1 C0 L: {LONG}");
    let a = layout_frame(&serif, 10.0, &text, &base);
    assert_eq!(a, layout_frame(&serif, 10.0, &text, &base));
    let big = Frame {
        left: 4000.0,
        bottom: 10520.0,
        right: 7000.0,
        top: 11120.0,
        ..base
    };
    let b = layout_frame(&serif, 20.0, &text, &big);
    let ta: Vec<_> = a.lines.iter().map(|l| &l.text).collect();
    let tb: Vec<_> = b.lines.iter().map(|l| &l.text).collect();
    assert_eq!(ta, tb);
    // pitch and em as measured
    assert!((em_mil(10.0) - 89.8).abs() < 0.05 && (em_mil(20.0) - 179.6).abs() < 0.15);
    assert!((a.lines[0].baseline - a.lines[1].baseline - LINE_PITCH_EM * 89.8).abs() < 0.01);
}

#[test]
fn margin_of_the_default_frame_is_zero_and_has_no_floor() {
    assert_eq!(frame_margin_mil(0, 5), 0.0);
    assert_eq!(frame_margin_mil(0, 0), 0.0);
    assert!((frame_margin_mil(2, 0) - 20.0).abs() < 1e-9);
}

#[test]
fn hard_breaks_and_empty_text() {
    let serif = FaceMetrics::from_ttf(SERIF, 0).unwrap();
    let f = Frame {
        left: 0.0,
        bottom: 0.0,
        right: 600.0,
        top: 300.0,
        align: HAlign::Left,
        wrap: true,
        clip: true,
        margin: 0.0,
    };
    let l = layout_frame(&serif, 10.0, "a~1b\r\nc\nd", &f);
    let t: Vec<_> = l.lines.iter().map(|x| x.text.as_str()).collect();
    assert_eq!(t, ["a", "b", "c", "d"]);
    let l = layout_frame(&serif, 10.0, "", &f);
    assert_eq!(l.lines.len(), 1);
    assert_eq!(l.lines[0].text, "");
    // a frame narrower than one character still makes progress (one character per line)
    let thin = Frame { right: 1.0, ..f };
    let l = layout_frame(&serif, 10.0, "WWW", &thin);
    let t: Vec<_> = l.lines.iter().map(|x| x.text.as_str()).collect();
    assert_eq!(t, ["W", "W", "W"]);
}

#[test]
fn descent_metric_is_the_hhea_descender() {
    // RefEDA label (justification 0): baseline = Location.y + 19.4 mil for Times 10 (Kind 8) = the face's descent;
    // the hhea descender of the Times-compatible face gives 0.216 em = 19.4 mil (used by the label anchor, Ph4)
    let serif = FaceMetrics::from_ttf(SERIF, 0).unwrap();
    let d = serif.descender_em() * em_mil(10.0);
    assert!((d - 19.4).abs() <= 1.0, "descent {d} mil");
    match installed_face("Times New Roman") {
        Ok(m) => {
            let d = m.descender_em() * em_mil(10.0);
            assert!((d - 19.4).abs() <= 1.0, "installed descent {d} mil");
        }
        Err(why) => installed_check_not_run(installed_faces_required(), &why),
    }
}
