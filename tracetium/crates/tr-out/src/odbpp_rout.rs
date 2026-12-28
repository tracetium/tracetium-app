//! The `rout` layer of an ODB++ job: the board outline and every cut-out as the lines of a milling tool.
//!
//! Measured in RefEDA 26: a board without a cut-out has no such layer. With one, it is the last row of the matrix, from
//! the top to the bottom copper layer; the contours are clockwise lines of a 10 mil tool on the edge itself (not moved
//! by its radius) and all have `.rout_chain` = 1. RefEDA breaks arcs into segments, here an arc stays one record. Its
//! further attributes (`.comp`, `.rout_flag`, `.feed`, `.speed`) are the same numbers on every line and are left out:
//! the feed of a job nobody set must not reach a machine.

use crate::fmt::push_mm;
use crate::geom::{Nm, Pt};
use crate::gerber::RVert;
use crate::odbpp::{reverse_rverts, signed_area2};
use crate::regions::Profile;

/// Name of the layer, in the matrix too (the other layers are in capitals there).
pub(crate) const NAME: &str = "rout";
/// 10 mil, the tool of RefEDA's layer.
const TOOL: Nm = 254_000;

/// The `features` file; `o` is the board origin, subtracted from every point.
pub(crate) fn features(profile: &Profile, o: Pt) -> Vec<u8> {
    let mut out = format!(
        "UNITS=MM\n#\n#Feature symbol names\n#\n$0 r{}\n#\n#Feature attribute names\n#\n@0 .rout_chain\n#\n\
         #Layer features\n#\n",
        TOOL / 1000
    )
    .into_bytes();
    contour(&mut out, &profile.outer, o);
    for c in &profile.cutouts {
        contour(&mut out, c, o);
    }
    out
}

/// The `tools` file: one tool, unplated.
pub(crate) fn tools() -> Vec<u8> {
    let um = TOOL / 1000;
    format!(
        "UNITS=MM\nTHICKNESS=0\nUSER_PARAMS=\nTOOLS {{\n    NUM=1\n    TYPE=NON_PLATED\n    MIN_TOL=0\n    MAX_TOL=0\n    \
         BIT=\n    FINISH_SIZE={um}\n    DRILL_SIZE={um}\n}}\n"
    )
    .into_bytes()
}

fn contour(out: &mut Vec<u8>, v: &[RVert], o: Pt) {
    let turned;
    let v = if signed_area2(v) > 0.0 {
        turned = reverse_rverts(v);
        &turned
    } else {
        v
    };
    for (i, a) in v.iter().enumerate() {
        let end = v[(i + 1) % v.len()].p;
        let mut points = vec![a.p, end];
        points.extend(a.arc.map(|(centre, _)| centre));
        out.push(if a.arc.is_some() { b'A' } else { b'L' });
        for p in points {
            for x in [p.x - o.x, p.y - o.y] {
                out.push(b' ');
                push_mm(out, x);
            }
        }
        out.extend_from_slice(b" 0 P 0");
        if let Some((_, ccw)) = a.arc {
            out.extend_from_slice(if ccw { b" N" } else { b" Y" });
        }
        out.extend_from_slice(b";0=1\n");
    }
}
