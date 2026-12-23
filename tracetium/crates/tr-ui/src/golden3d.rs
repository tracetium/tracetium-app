//! 3D golden views (QUEUE Q-227 phase 5d): a regression gate of the board 3D view against OUR OWN stored pictures.
//!
//! A board's 3D scene is rendered off-screen (the GPU path of [`crate::gpu3d`]) from a fixed set of cameras
//! ([`VIEWS`]). Each picture is reduced to a coarse block signature – per block of [`BLOCK`] × [`BLOCK`] pixels the mean
//! colour and the share of pixels that clearly differ from the background – and compared with a stored golden text file. Besides the
//! pictures the golden keeps the mesh numbers of the scene per draw group (triangle count, bounding box, triangles with
//! a non-finite or zero-area corner set – the mesh checks of QUEUE Q-226 on the drawn scene).
//!
//! Why blocks and tolerances: the golden is made on one adapter (the cloud has a software adapter, without MSAA) and
//! checked on others (the Windows build machine renders with 4 × MSAA on a real GPU). Anti-aliased edges move a block's
//! mean a few units; a missing, moved or recoloured body moves it far more. This is regression, not parity: the golden
//! is our own earlier picture, never a RefEDA picture (Q-227 spec §5, phase 5).
//!
//! Updating: a deliberate change of the 3D look rewrites the golden (`TR_UPDATE_GOLDEN3D=1` on the test) and the
//! commit says why; the diff of the text file shows which views and blocks changed.

use crate::view3d::{Camera, Scene3d, Tri, BOARD, BOTTOM_ART, BOTTOM_BODY, TOP_ART, TOP_BODY};

/// Picture size of every golden view (pixels).
pub const WIDTH: u32 = 384;
pub const HEIGHT: u32 = 288;
/// Block edge (pixels); the signature has (WIDTH / BLOCK) × (HEIGHT / BLOCK) blocks.
pub const BLOCK: u32 = 16;
/// Background of the golden pictures (not a colour any scene object has).
pub const BG: egui::Color32 = egui::Color32::from_rgb(10, 20, 30);
/// A pixel counts as covered when a channel differs from the background by more than this: an anti-aliased edge
/// pixel counts only when the object takes more than about a third of it, so MSAA and no MSAA give nearly the same
/// cover.
pub const COVER_STEP: u8 = 40;
/// Largest allowed difference of a block's mean colour, per channel (0–255).
pub const COLOR_TOL: u8 = 16;
/// Largest allowed difference of a block's covered share (percent).
pub const COVER_TOL: u8 = 16;
/// Allowed relative change of a group's triangle count (tessellation tweaks without a visible change).
pub const TRIS_TOL: f64 = 0.25;
/// Allowed move of a group's bounding box, as a share of the scene diagonal.
pub const BBOX_TOL: f64 = 0.005;

/// One fixed camera: angles relative to the fitted top view ([`Camera::fit`]).
#[derive(Debug, Clone, Copy)]
pub struct View {
    pub name: &'static str,
    pub yaw_deg: f32,
    pub pitch_deg: f32,
    /// Scale factor applied to the fitted scale (oblique views need room for the rotated outline + body heights).
    pub zoom: f32,
}

/// The fixed cameras. Pitch > 0 tilts the board's front (−Y) edge towards the viewer; 180° = seen from below.
pub const VIEWS: [View; 6] = [
    View {
        name: "top",
        yaw_deg: 0.0,
        pitch_deg: 0.0,
        zoom: 1.0,
    },
    View {
        name: "bottom",
        yaw_deg: 0.0,
        pitch_deg: 180.0,
        zoom: 1.0,
    },
    View {
        name: "front",
        yaw_deg: 0.0,
        pitch_deg: 70.0,
        zoom: 0.9,
    },
    View {
        name: "iso-front-left",
        yaw_deg: 35.0,
        pitch_deg: 55.0,
        zoom: 0.7,
    },
    View {
        name: "iso-back-right",
        yaw_deg: 215.0,
        pitch_deg: 55.0,
        zoom: 0.7,
    },
    View {
        name: "iso-under",
        yaw_deg: 35.0,
        pitch_deg: 125.0,
        zoom: 0.7,
    },
];

/// The screen rectangle of a golden picture.
pub fn rect() -> egui::Rect {
    egui::Rect::from_min_size(
        egui::pos2(0.0, 0.0),
        egui::vec2(WIDTH as f32, HEIGHT as f32),
    )
}

/// The camera of `view` for `scene`.
pub fn camera(scene: &Scene3d, view: &View) -> Camera {
    let fit = Camera::fit(scene, rect());
    Camera {
        yaw: view.yaw_deg.to_radians(),
        pitch: view.pitch_deg.to_radians(),
        scale: fit.scale * view.zoom,
        ..fit
    }
}

/// Block signature of one picture: per block the mean colour (sRGB bytes) and the covered share (percent).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signature {
    pub cols: u32,
    pub rows: u32,
    /// Row-major, `cols × rows` entries of `[r, g, b, cover]`.
    pub blocks: Vec<[u8; 4]>,
}

/// Signature of an RGBA picture of `w × h` pixels (`img.len() == w · h · 4`); background = [`BG`], covered = see
/// [`COVER_STEP`].
pub fn signature(img: &[u8], w: u32, h: u32) -> Signature {
    let (cols, rows) = (w / BLOCK, h / BLOCK);
    let bg = [BG.r(), BG.g(), BG.b()];
    let mut blocks = Vec::with_capacity((cols * rows) as usize);
    for by in 0..rows {
        for bx in 0..cols {
            let (mut sum, mut cov) = ([0u32; 3], 0u32);
            for y in by * BLOCK..(by + 1) * BLOCK {
                for x in bx * BLOCK..(bx + 1) * BLOCK {
                    let i = ((y * w + x) * 4) as usize;
                    let p = [img[i], img[i + 1], img[i + 2]];
                    for c in 0..3 {
                        sum[c] += p[c] as u32;
                    }
                    if (0..3).any(|c| p[c].abs_diff(bg[c]) > COVER_STEP) {
                        cov += 1;
                    }
                }
            }
            let n = BLOCK * BLOCK;
            let avg = |s: u32| ((s + n / 2) / n) as u8;
            blocks.push([
                avg(sum[0]),
                avg(sum[1]),
                avg(sum[2]),
                ((cov * 100 + n / 2) / n) as u8,
            ]);
        }
    }
    Signature { cols, rows, blocks }
}

/// Mesh numbers of one draw group of a scene.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GroupStats {
    pub group: u8,
    pub tris: usize,
    /// Triangles with a non-finite corner coordinate (must be 0).
    pub non_finite: usize,
    /// Triangles whose corners span no area (must be 0: the GPU path drops them, so they are lost geometry).
    pub degenerate: usize,
    pub min: [f32; 3],
    pub max: [f32; 3],
}

/// Name of a draw group in the golden file.
pub fn group_name(g: u8) -> &'static str {
    match g {
        BOARD => "board",
        TOP_ART => "top-art",
        BOTTOM_ART => "bottom-art",
        TOP_BODY => "top-body",
        BOTTOM_BODY => "bottom-body",
        _ => "other",
    }
}

fn group_of(name: &str) -> Option<u8> {
    [BOARD, TOP_ART, BOTTOM_ART, TOP_BODY, BOTTOM_BODY]
        .into_iter()
        .find(|&g| group_name(g) == name)
}

fn degenerate(t: &Tri) -> bool {
    let [a, b, c] = t.p;
    let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let n = [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ];
    n[0] * n[0] + n[1] * n[1] + n[2] * n[2] == 0.0
}

/// Mesh numbers per draw group, groups that have triangles only, in group order.
pub fn group_stats(scene: &Scene3d) -> Vec<GroupStats> {
    let mut out: Vec<GroupStats> = vec![];
    for g in [BOARD, TOP_ART, BOTTOM_ART, TOP_BODY, BOTTOM_BODY] {
        let mut s = GroupStats {
            group: g,
            tris: 0,
            non_finite: 0,
            degenerate: 0,
            min: [f32::INFINITY; 3],
            max: [f32::NEG_INFINITY; 3],
        };
        for t in scene.tris.iter().filter(|t| t.group == g) {
            s.tris += 1;
            if t.p.iter().flatten().any(|v| !v.is_finite()) {
                s.non_finite += 1;
                continue;
            }
            if degenerate(t) {
                s.degenerate += 1;
            }
            for p in t.p {
                for (k, v) in p.into_iter().enumerate() {
                    s.min[k] = s.min[k].min(v);
                    s.max[k] = s.max[k].max(v);
                }
            }
        }
        if s.tris > 0 {
            out.push(s);
        }
    }
    out
}

/// A golden file: the scene's group numbers + one signature per view.
#[derive(Debug, Clone, PartialEq)]
pub struct Golden {
    pub groups: Vec<GroupStats>,
    pub views: Vec<(String, Signature)>,
}

const HEADER: &str =
    "# tracetium 3D golden views v1 (QUEUE Q-227 phase 5d) – rewrite with TR_UPDATE_GOLDEN3D=1";

impl Golden {
    /// Text form: header, one `group` line per draw group, then per view a `view` line and one line of
    /// `rrggbbcc` tokens per block row (cc = covered percent, hex).
    pub fn to_text(&self) -> String {
        let mut s = format!("{HEADER}\nsize {WIDTH} {HEIGHT} block {BLOCK}\n");
        for g in &self.groups {
            s.push_str(&format!(
                "group {} tris {} non-finite {} degenerate {} min {:.4} {:.4} {:.4} max {:.4} {:.4} {:.4}\n",
                group_name(g.group),
                g.tris,
                g.non_finite,
                g.degenerate,
                g.min[0],
                g.min[1],
                g.min[2],
                g.max[0],
                g.max[1],
                g.max[2]
            ));
        }
        for (name, sig) in &self.views {
            s.push_str(&format!("view {name} {} {}\n", sig.cols, sig.rows));
            for row in sig.blocks.chunks(sig.cols as usize) {
                let line: Vec<String> = row
                    .iter()
                    .map(|b| format!("{:02x}{:02x}{:02x}{:02x}", b[0], b[1], b[2], b[3]))
                    .collect();
                s.push_str(&line.join(" "));
                s.push('\n');
            }
        }
        s
    }

    /// Parses [`Golden::to_text`]; the error names the line.
    pub fn parse(text: &str) -> Result<Golden, String> {
        let mut groups = vec![];
        let mut views: Vec<(String, Signature)> = vec![];
        let mut lines = text.lines().enumerate().peekable();
        let bad = |n: usize, why: &str| format!("golden line {}: {why}", n + 1);
        while let Some((n, line)) = lines.next() {
            let line = line.trim_end();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let w: Vec<&str> = line.split_whitespace().collect();
            match w[0] {
                "size" => {
                    let want = format!("size {WIDTH} {HEIGHT} block {BLOCK}");
                    if line != want {
                        return Err(bad(n, &format!("expected `{want}`")));
                    }
                }
                "group" => {
                    if w.len() != 16 {
                        return Err(bad(n, "group line needs 16 words"));
                    }
                    let num = |i: usize| -> Result<f32, String> {
                        w[i].parse::<f32>().map_err(|_| bad(n, "number"))
                    };
                    let int = |i: usize| -> Result<usize, String> {
                        w[i].parse::<usize>().map_err(|_| bad(n, "count"))
                    };
                    groups.push(GroupStats {
                        group: group_of(w[1]).ok_or_else(|| bad(n, "unknown group"))?,
                        tris: int(3)?,
                        non_finite: int(5)?,
                        degenerate: int(7)?,
                        min: [num(9)?, num(10)?, num(11)?],
                        max: [num(13)?, num(14)?, num(15)?],
                    });
                }
                "view" => {
                    if w.len() != 4 {
                        return Err(bad(n, "view line needs 4 words"));
                    }
                    let cols: u32 = w[2].parse().map_err(|_| bad(n, "cols"))?;
                    let rows: u32 = w[3].parse().map_err(|_| bad(n, "rows"))?;
                    let mut blocks = Vec::with_capacity((cols * rows) as usize);
                    for _ in 0..rows {
                        let (m, row) = lines.next().ok_or_else(|| bad(n, "view rows missing"))?;
                        let toks: Vec<&str> = row.split_whitespace().collect();
                        if toks.len() != cols as usize {
                            return Err(bad(m, "block count of the row"));
                        }
                        for t in toks {
                            let v = u32::from_str_radix(t, 16)
                                .ok()
                                .filter(|_| t.len() == 8)
                                .ok_or_else(|| bad(m, "block token"))?;
                            blocks.push(v.to_be_bytes());
                        }
                    }
                    views.push((w[1].to_string(), Signature { cols, rows, blocks }));
                }
                _ => return Err(bad(n, "unknown line")),
            }
        }
        Ok(Golden { groups, views })
    }
}

/// Differences of `actual` against `golden`, one sentence each; empty = the gate passes.
/// At most `max_blocks` block differences are listed per view (the count of all of them is always said).
pub fn compare(golden: &Golden, actual: &Golden, max_blocks: usize) -> Vec<String> {
    let mut out = vec![];
    let diag = {
        let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        for g in &golden.groups {
            for k in 0..3 {
                lo[k] = lo[k].min(g.min[k]);
                hi[k] = hi[k].max(g.max[k]);
            }
        }
        let d: f32 = (0..3).map(|k| (hi[k] - lo[k]).powi(2)).sum::<f32>().sqrt();
        d.max(1.0) as f64
    };
    for a in &actual.groups {
        if a.non_finite > 0 || a.degenerate > 0 {
            out.push(format!(
                "group {}: {} triangles with non-finite corners, {} without area",
                group_name(a.group),
                a.non_finite,
                a.degenerate
            ));
        }
    }
    for g in &golden.groups {
        let Some(a) = actual.groups.iter().find(|a| a.group == g.group) else {
            out.push(format!(
                "group {}: missing (golden {} triangles)",
                group_name(g.group),
                g.tris
            ));
            continue;
        };
        let rel = (a.tris as f64 - g.tris as f64).abs() / (g.tris as f64).max(1.0);
        if rel > TRIS_TOL {
            out.push(format!(
                "group {}: {} triangles, golden {} ({:+.0} %)",
                group_name(g.group),
                a.tris,
                g.tris,
                (a.tris as f64 / (g.tris as f64).max(1.0) - 1.0) * 100.0
            ));
        }
        let moved = (0..3)
            .map(|k| ((a.min[k] - g.min[k]).abs().max((a.max[k] - g.max[k]).abs())) as f64)
            .fold(0.0, f64::max);
        if moved > BBOX_TOL * diag {
            out.push(format!(
                "group {}: bounding box moved by {moved:.3} mm (allowed {:.3})",
                group_name(g.group),
                BBOX_TOL * diag
            ));
        }
    }
    for a in &actual.groups {
        if !golden.groups.iter().any(|g| g.group == a.group) {
            out.push(format!(
                "group {}: new ({} triangles, not in the golden)",
                group_name(a.group),
                a.tris
            ));
        }
    }
    for (name, gs) in &golden.views {
        let Some((_, asig)) = actual.views.iter().find(|(n, _)| n == name) else {
            out.push(format!("view {name}: missing"));
            continue;
        };
        if (asig.cols, asig.rows) != (gs.cols, gs.rows) {
            out.push(format!("view {name}: block grid differs"));
            continue;
        }
        let mut bad = vec![];
        for (i, (g, a)) in gs.blocks.iter().zip(&asig.blocks).enumerate() {
            let dc = (0..3).map(|c| g[c].abs_diff(a[c])).max().unwrap_or(0);
            let dv = g[3].abs_diff(a[3]);
            if dc > COLOR_TOL || dv > COVER_TOL {
                bad.push((i as u32, dc, dv, *g, *a));
            }
        }
        if !bad.is_empty() {
            out.push(format!(
                "view {name}: {} of {} blocks differ (colour > {COLOR_TOL} or cover > {COVER_TOL} %)",
                bad.len(),
                gs.blocks.len()
            ));
            bad.sort_by_key(|b| std::cmp::Reverse(b.1.max(b.2)));
            for (i, dc, dv, g, a) in bad.into_iter().take(max_blocks) {
                out.push(format!(
                    "  block ({}, {}) at px ({}, {}): colour Δ{dc} cover Δ{dv} – golden {:02x}{:02x}{:02x} {}%, now {:02x}{:02x}{:02x} {}%",
                    i % gs.cols,
                    i / gs.cols,
                    (i % gs.cols) * BLOCK,
                    (i / gs.cols) * BLOCK,
                    g[0], g[1], g[2], g[3], a[0], a[1], a[2], a[3]
                ));
            }
        }
    }
    for (name, _) in &actual.views {
        if !golden.views.iter().any(|(n, _)| n == name) {
            out.push(format!("view {name}: new (not in the golden)"));
        }
    }
    out
}

/// Largest block differences (colour per channel, cover percent) of `actual` against `golden` over the views both
/// have – the margin left to [`COLOR_TOL`] / [`COVER_TOL`], printed by the gate's test.
pub fn worst(golden: &Golden, actual: &Golden) -> (u8, u8) {
    let mut w = (0u8, 0u8);
    for (name, g) in &golden.views {
        let Some((_, a)) = actual.views.iter().find(|(n, _)| n == name) else {
            continue;
        };
        for (g, a) in g.blocks.iter().zip(&a.blocks) {
            let dc = (0..3).map(|c| g[c].abs_diff(a[c])).max().unwrap_or(0);
            w = (w.0.max(dc), w.1.max(g[3].abs_diff(a[3])));
        }
    }
    w
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pic(fill: impl Fn(u32, u32) -> [u8; 3]) -> Vec<u8> {
        let mut v = Vec::with_capacity((WIDTH * HEIGHT * 4) as usize);
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                let c = fill(x, y);
                v.extend([c[0], c[1], c[2], 255]);
            }
        }
        v
    }

    fn bg() -> [u8; 3] {
        [BG.r(), BG.g(), BG.b()]
    }

    #[test]
    fn signature_averages_blocks_and_counts_cover() {
        // left half of block (0, 0) red, everything else background
        let img = pic(|x, y| {
            if x < BLOCK / 2 && y < BLOCK {
                [200, 0, 0]
            } else {
                bg()
            }
        });
        let s = signature(&img, WIDTH, HEIGHT);
        assert_eq!((s.cols, s.rows), (WIDTH / BLOCK, HEIGHT / BLOCK));
        assert_eq!(s.blocks[0], [105, 10, 15, 50]);
        assert_eq!(s.blocks[1], [10, 20, 30, 0]);
    }

    fn golden_of(img: &[u8]) -> Golden {
        Golden {
            groups: vec![GroupStats {
                group: TOP_BODY,
                tris: 100,
                non_finite: 0,
                degenerate: 0,
                min: [0.0, 0.0, 0.0],
                max: [50.0, 40.0, 3.0],
            }],
            views: vec![("top".into(), signature(img, WIDTH, HEIGHT))],
        }
    }

    #[test]
    fn text_form_round_trips() {
        let img = pic(|x, y| [(x % 256) as u8, (y % 256) as u8, 77]);
        let g = golden_of(&img);
        let back = Golden::parse(&g.to_text()).unwrap();
        assert_eq!(back, g);
        assert!(Golden::parse("view top 2 1\n00000000\n").is_err());
        assert!(Golden::parse("size 1 2 block 3\n").is_err());
    }

    #[test]
    fn anti_aliased_edges_pass_and_a_moved_or_recoloured_part_fails() {
        let square = |x0: u32, c: [u8; 3]| {
            move |x: u32, y: u32| {
                if (x0..x0 + 64).contains(&x) && (64..128).contains(&y) {
                    c
                } else {
                    [BG.r(), BG.g(), BG.b()]
                }
            }
        };
        let g = golden_of(&pic(square(64, [180, 180, 60])));
        // one blended column on each edge (what MSAA adds) stays inside the tolerance
        let aa = pic(|x, y| {
            if (x == 63 || x == 128) && (64..128).contains(&y) {
                [95, 100, 45]
            } else {
                square(64, [180, 180, 60])(x, y)
            }
        });
        assert!(compare(&g, &golden_of(&aa), 5).is_empty());
        // moved by 8 px: the edge blocks change cover by 50 %
        let moved = compare(&g, &golden_of(&pic(square(72, [180, 180, 60]))), 3);
        assert!(moved[0].starts_with("view top: "), "{moved:?}");
        assert_eq!(moved.len(), 4, "{moved:?}");
        // recoloured: every block of the square differs in colour
        let rec = compare(&g, &golden_of(&pic(square(64, [60, 180, 180]))), 0);
        assert_eq!(
            rec,
            vec!["view top: 16 of 432 blocks differ (colour > 16 or cover > 16 %)"]
        );
    }

    #[test]
    fn mesh_numbers_are_checked() {
        let img = pic(|_, _| bg());
        let g = golden_of(&img);
        let mut a = g.clone();
        a.groups[0].tris = 140;
        a.groups[0].degenerate = 2;
        a.groups[0].max[0] = 51.0;
        a.views.push(("side".into(), a.views[0].1.clone()));
        let d = compare(&g, &a, 0);
        assert_eq!(
            d,
            vec![
                "group top-body: 0 triangles with non-finite corners, 2 without area",
                "group top-body: 140 triangles, golden 100 (+40 %)",
                "group top-body: bounding box moved by 1.000 mm (allowed 0.321)",
                "view side: new (not in the golden)",
            ]
        );
        let mut gone = g.clone();
        gone.groups.clear();
        assert_eq!(
            compare(&g, &gone, 0),
            vec!["group top-body: missing (golden 100 triangles)"]
        );
    }

    #[test]
    fn group_stats_count_bad_triangles() {
        let mut s = Scene3d::default();
        let t = |p: [[f32; 3]; 3], group| Tri {
            p,
            color: [0.5; 3],
            group,
            n: crate::view3d::FLAT,
        };
        s.tris
            .push(t([[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]], TOP_BODY));
        s.tris
            .push(t([[0.0; 3], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]], TOP_BODY));
        s.tris
            .push(t([[f32::NAN, 0.0, 0.0], [1.0; 3], [2.0; 3]], TOP_BODY));
        s.tris
            .push(t([[0.0; 3], [5.0, 0.0, -1.6], [0.0, 5.0, 0.0]], BOARD));
        let st = group_stats(&s);
        assert_eq!(st.len(), 2);
        assert_eq!((st[0].group, st[0].tris), (BOARD, 1));
        assert_eq!(st[0].min, [0.0, 0.0, -1.6]);
        assert_eq!((st[1].tris, st[1].non_finite, st[1].degenerate), (3, 1, 1));
        assert_eq!(st[1].max, [2.0, 1.0, 0.0]);
    }
}
