//! Round-trip set for the PcbDoc writer's ADDED / DELETED free fills, free texts and free solid regions, ADDED polygon
//! pours, ADDED linear dimensions and a DELETED / MOVED / PASTED (copied) file dimension (board Place › Fill / String / Solid Region / Polygon
//! Pour / Dimension › Linear, UX baseline gap 8 / 8e): every
//! PcbDoc under a folder tree gets one new free fill on the top layer (2 × 1 mm, 2 mm inside the lower-left corner of
//! the board outline's bounding box, no net) and – when the board has one – its first free fill deleted and its second
//! free fill edited (corner 2 X +1 mm, rotation +30°, gap 8b slice 2) and its second free text edited (X +1 mm, height
//! +0.5 mm, rotation +90°, mirror toggled, layer → overlay, gap 8c slice 2), then is
//! written by `pcbwrite::write_pcbdoc` exactly like File › Save. The output is checked structurally:
//! `Fills6/Header` count = `Fills6/Data` records = `PrimitiveGuids` entries of the fill kind (indices 0..n−1, each once)
//! and the file reads back with the expected fills.
//!
//! Writes `<out>/<file>` + `<out>/expected.tsv` (doc, kind, x1 mil, y1 mil, x2 mil, y2 mil, layer, extra) and prints
//! one summary line per board. Local only when run on private files – the output is private data.
//!
//! Usage: `cargo run -p tr-io-refeda --example fill_set -- <root> <out dir>`
use std::fmt::Write as _;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use tr_model::units::{mm, UNITS_PER_MIL};
use tr_model::{BoardBuilder, Layer, Point};

fn mil(c: i64) -> f64 {
    c as f64 / UNITS_PER_MIL as f64
}

fn stream(path: &Path, name: &str) -> Option<Vec<u8>> {
    let mut c = cfb::open(path).ok()?;
    let mut s = c.open_stream(name).ok()?;
    let mut v = Vec::new();
    s.read_to_end(&mut v).ok()?;
    Some(v)
}

fn bin_count(d: &[u8]) -> usize {
    let (mut i, mut n) = (0, 0);
    while i + 5 <= d.len() {
        let len = u32::from_le_bytes([d[i + 1], d[i + 2], d[i + 3], d[i + 4]]) as usize;
        i += 5 + len;
        n += 1;
    }
    n
}

/// Records of a two-block stream (`Texts6`: type u8 | u32 len | geometry | u32 len | string block).
fn text_count(d: &[u8]) -> usize {
    let (mut i, mut n) = (0, 0);
    while i + 5 <= d.len() {
        let len = u32::from_le_bytes([d[i + 1], d[i + 2], d[i + 3], d[i + 4]]) as usize;
        i += 5 + len;
        if i + 4 <= d.len() {
            let l2 = u32::from_le_bytes([d[i], d[i + 1], d[i + 2], d[i + 3]]) as usize;
            i += 4 + l2;
        }
        n += 1;
    }
    n
}

/// Records of a text stream (`Polygons6`: u32 len | |K=V| text).
fn txt_count(d: &[u8]) -> usize {
    let (mut i, mut n) = (0, 0);
    while i + 4 <= d.len() {
        let len = u32::from_le_bytes([d[i], d[i + 1], d[i + 2], d[i + 3]]) as usize;
        i += 4 + len;
        n += 1;
    }
    n
}

/// Records of `Dimensions6` (u16 tag | u32 len | |K=V| text).
fn dim_count(d: &[u8]) -> usize {
    let (mut i, mut n) = (0, 0);
    while i + 6 <= d.len() {
        let len = u32::from_le_bytes([d[i + 2], d[i + 3], d[i + 4], d[i + 5]]) as usize;
        i += 6 + len;
        n += 1;
    }
    n
}

fn check(
    out: &Path,
    storage: &str,
    kind: u32,
    count: fn(&[u8]) -> usize,
) -> Result<String, String> {
    let data = stream(out, &format!("{storage}/Data")).unwrap_or_default();
    let n = count(&data);
    let hdr = stream(out, &format!("{storage}/Header"))
        .filter(|h| h.len() >= 4)
        .map(|h| u32::from_le_bytes([h[0], h[1], h[2], h[3]]) as usize);
    let g = stream(out, "/PrimitiveGuids/Data").unwrap_or_default();
    let mut ix: Vec<u32> = g
        .chunks_exact(24)
        .filter(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]) == kind)
        .map(|c| u32::from_le_bytes([c[4], c[5], c[6], c[7]]))
        .collect();
    ix.sort_unstable();
    let guids_ok = g.is_empty() || ix == (0..n as u32).collect::<Vec<_>>();
    if hdr != Some(n) || !guids_ok {
        return Err(format!(
            "{storage}: header {hdr:?}, records {n}, GUID indices {} (0..{n} expected)",
            ix.len()
        ));
    }
    Ok(format!("{storage} {n} = header = GUID entries"))
}

fn board(src: &Path, out: &Path, tsv: &mut String, doc: &str) -> Result<String, String> {
    let bytes = std::fs::read(src).map_err(|e| e.to_string())?;
    let (b, _) = tr_io_refeda::pcbdoc::read_pcbdoc_bytes(doc, &bytes).map_err(|e| e.to_string())?;
    let bb = b.outline().bbox();
    let free: Vec<_> = b
        .fills()
        .iter()
        .filter(|f| f.component.is_none() && !f.flags.polygon_fill)
        .cloned()
        .collect();
    let n0 = b.fills().len();
    let q = |v: i64| tr_model::units::from_refeda(tr_model::units::to_refeda(v));
    let c1 = Point::new(q(bb.min.x + mm(2.0)), q(bb.min.y + mm(2.0)));
    let c2 = Point::new(q(c1.x + mm(2.0)), q(c1.y + mm(1.0)));
    let mut ed = BoardBuilder::from_board(b);
    ed.add_fill(Layer::Copper(0), c1, c2, 0.0, None);
    let deleted = free.first().map(|f| {
        ed.remove(f.id);
        f.clone()
    });
    // gap 8b slice 2: the second free fill (where present) edited like Properties › Corner 2 X +1 mm, Rotation +30°
    let fill_edit = free.get(1).map(|f| {
        let mut g = f.clone();
        g.corner2 = Point::new(q(f.corner2.x + mm(1.0)), f.corner2.y);
        g.rotation = (f.rotation + 30.0).rem_euclid(360.0);
        if let Some(x) = ed.fill_mut(f.id) {
            x.corner2 = g.corner2;
            x.rotation = g.rotation;
        }
        g
    });
    // board Place › String: a free stroke text 2 mm above the fill; the first free text deleted where present
    let free_texts: Vec<_> = ed
        .clone()
        .build()
        .texts()
        .iter()
        .filter(|t| t.component.is_none())
        .cloned()
        .collect();
    let t_at = Point::new(c1.x, q(c1.y + mm(2.0)));
    let tid = ed.add_text(Layer::Copper(0), t_at, q(mm(1.524)), "ESTEST");
    if let Some(t) = ed.text_mut(tid) {
        t.stroke_width = q(mm(0.254));
    }
    let t_deleted = free_texts.first().map(|t| {
        ed.remove(t.id);
        t.clone()
    });
    let nt0 = free_texts.len();
    // gap 8c slice 2: the second free text (where present) edited like Properties › String: X +1 mm, Text Height
    // +0.5 mm, Rotation +90°, Mirror toggled, Layer → Top Overlay (Bottom Overlay when already on Top Overlay)
    let text_edit = free_texts.get(1).map(|t| {
        let mut g = t.clone();
        g.position = Point::new(q(t.position.x + mm(1.0)), t.position.y);
        g.height = q(t.height + mm(0.5));
        g.rotation = (t.rotation + 90.0).rem_euclid(360.0);
        g.mirrored = !t.mirrored;
        g.layer = if t.layer == Layer::Overlay(tr_model::Side::Top) {
            Layer::Overlay(tr_model::Side::Bottom)
        } else {
            Layer::Overlay(tr_model::Side::Top)
        };
        if let Some(x) = ed.text_mut(t.id) {
            (x.position, x.height, x.rotation, x.mirrored, x.layer) =
                (g.position, g.height, g.rotation, g.mirrored, g.layer);
        }
        g
    });
    // board Place › Solid Region: a free copper L-shape (6 corners, clockwise) 4 mm right of the fill; the first free
    // copper region (no component, no pad shape, kind Copper) deleted where present
    let free_regions: Vec<_> = ed
        .clone()
        .build()
        .regions()
        .iter()
        .filter(|r| {
            r.component.is_none() && r.pad.is_none() && r.kind == tr_model::RegionKind::Copper
        })
        .cloned()
        .collect();
    let nr_all0 = ed.clone().build().regions().len();
    let o = Point::new(q(c1.x + mm(4.0)), c1.y);
    let l_pts: Vec<Point> = [
        (0.0, 0.0),
        (0.0, 2.0),
        (1.0, 2.0),
        (1.0, 1.0),
        (2.0, 1.0),
        (2.0, 0.0),
    ]
    .iter()
    .map(|(x, y)| Point::new(q(o.x + mm(*x)), q(o.y + mm(*y))))
    .collect();
    ed.add_region(
        Layer::Copper(0),
        tr_model::Shape {
            outer: tr_model::Contour::from_points(l_pts.iter().copied()),
            holes: Vec::new(),
        },
        tr_model::RegionKind::Copper,
        None,
    );
    let r_deleted = free_regions.first().map(|r| {
        ed.remove(r.id);
        r.clone()
    });
    // board Place › Polygon Pour: a 6 × 6 mm solid pour on the top layer 8 mm right of the fill, on the board's first
    // net, with a stored fill (outline inset 0.5 mm, clockwise, one 1 × 1 mm hole counter-clockwise), poured last
    let np0 = ed.clone().build().polygons().len();
    let po = Point::new(q(c1.x + mm(8.0)), c1.y);
    let at = |x: f64, y: f64| Point::new(q(po.x + mm(x)), q(po.y + mm(y)));
    let poly_pts = vec![at(0.0, 0.0), at(6.0, 0.0), at(6.0, 6.0), at(0.0, 6.0)];
    let pnet = ed
        .clone()
        .build()
        .nets()
        .iter()
        .next()
        .map(|n| (n.id, n.name.clone()));
    let prio = ed
        .clone()
        .build()
        .polygons()
        .iter()
        .map(|p| p.settings.priority + 1)
        .max()
        .unwrap_or(0);
    let pid = ed.add_polygon(
        "ESTEST_L01_P000",
        Layer::Copper(0),
        tr_model::Contour::from_points(poly_pts.iter().copied()),
        pnet.as_ref().map(|n| n.0),
        tr_model::PourSettings {
            priority: prio,
            ..Default::default()
        },
    );
    let pfill = vec![tr_model::Shape {
        outer: tr_model::Contour::from_points([
            at(0.5, 0.5),
            at(0.5, 5.5),
            at(5.5, 5.5),
            at(5.5, 0.5),
        ]),
        holes: vec![tr_model::Contour::from_points([
            at(2.5, 2.5),
            at(3.5, 2.5),
            at(3.5, 3.5),
            at(2.5, 3.5),
        ])],
    }];
    if let Some(p) = ed.polygon_mut(pid) {
        p.fill = Some(pfill.clone());
    }
    // board Place › Dimension › Linear: on Mechanical 1, a horizontal 10 mm dimension from the fill's first corner
    // (line 3 mm below it) and a vertical 5 mm one (line 3 mm left of it), free-point references
    let nd_file = ed.clone().build().dimensions().len();
    // UX baseline gap 8e: the board's first file dimension (when it has one) is deleted – its Dimensions6 record
    // dropped, the later records' VINDEXFORSAVE + PrimitiveGuids 0x050B renumbered
    let dim_deleted = (nd_file > 0).then(|| ed.remove_dimension(0)).flatten();
    let nd0 = nd_file - usize::from(dim_deleted.is_some());
    // gap 8e slice 2: the first remaining FREE file dimension (free-point references) is moved by (+1 mm, +0.5 mm)
    // on the file grid – its record's coordinate keys are shifted in place
    let dim_moved = {
        let cur = ed.clone().build();
        (0..nd0)
            .find(|&k| !cur.dimension_is_associative(k))
            .map(|k| {
                let g = |v: f64| tr_model::units::from_refeda(tr_model::units::to_refeda(mm(v)));
                let sh = Point::new(g(1.0), g(0.5));
                ed.translate_dimension(k, sh);
                (k, sh)
            })
    };
    let dims_in = [
        (
            c1,
            Point::new(q(c1.x + mm(10.0)), c1.y),
            Point::new(q(c1.x + mm(5.0)), q(c1.y - mm(3.0))),
            0.0,
            "10.00mm",
        ),
        (
            c1,
            Point::new(c1.x, q(c1.y + mm(5.0))),
            Point::new(q(c1.x - mm(3.0)), q(c1.y + mm(2.5))),
            90.0,
            "5.00mm",
        ),
    ];
    let mut dims_made = Vec::new();
    for (r0, r1, at, ang, want) in dims_in {
        let cur = ed.clone().build();
        let (d, rec) =
            tr_io_refeda::pcbdoc::new_linear_dimension(&cur, Layer::Mechanical(1), r0, r1, at, ang)
                .ok_or("dimension not generated")?;
        let got = d.text.as_ref().map(|t| t.text.clone()).unwrap_or_default();
        if got != want {
            return Err(format!("dimension text {got} (expected {want})"));
        }
        dims_made.push((r0, r1, at, ang, d.clone()));
        ed.add_dimension(d, rec);
    }
    // gap 8e slice 3: a PASTED copy of the moved free file dimension, (+2 mm, -1 mm) from its moved place – an added
    // dimension whose record is the file's record with shifted coordinate keys (exactly what Ctrl+C / Ctrl+V builds)
    let dim_pasted = match dim_moved {
        Some((k, _)) => {
            let cur = ed.clone().build();
            let g = |v: f64| tr_model::units::from_refeda(tr_model::units::to_refeda(mm(v)));
            let off = Point::new(g(2.0), g(-1.0));
            let mut rec = cur
                .dimension_file_record(k)
                .ok_or("file dimension without its record")?
                .to_vec();
            tr_io_refeda::pcbwrite::shift_dimension_record(&mut rec, off);
            let n = ed.add_dimension(cur.dimensions()[k].clone(), rec);
            ed.translate_dimension(n, off);
            Some((k, n, off))
        }
        None => None,
    };
    let n_added = 2 + usize::from(dim_pasted.is_some());
    let edited = ed.build();
    let st =
        tr_io_refeda::pcbwrite::write_pcbdoc(&edited, &bytes, out).map_err(|e| e.to_string())?;
    let back_dims = tr_io_refeda::pcbdoc::read_pcbdoc_bytes(
        doc,
        &std::fs::read(out).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?
    .0
    .dimensions()
    .to_vec();
    if let Some(d) = &dim_deleted {
        let t = d.text.as_ref().map(|t| t.text.clone()).unwrap_or_default();
        writeln!(
            tsv,
            "{doc}\tdimension_deleted\t\t\t\t\t{}\tthe first file dimension (value text {t}) is gone; {nd0} file dimensions + {n_added} added remain, VINDEXFORSAVE 0..n-1",
            edited.stackup().layer_name(d.layer)
        )
        .unwrap();
    }
    if let Some((k, sh)) = dim_moved {
        let t = edited.dimensions()[k]
            .text
            .as_ref()
            .map(|t| {
                format!(
                    "{} at ({:.4}, {:.4}) mil",
                    t.text,
                    mil(t.position.x),
                    mil(t.position.y)
                )
            })
            .unwrap_or_default();
        writeln!(
            tsv,
            "{doc}\tdimension_moved\t{:.4}\t{:.4}\t\t\t{}\tfile dimension #{k} (after the deletion) moved by ({:.4}, {:.4}) mil – free-point references; value text {t}; every coordinate key (X1/Y1/X2/Y2, TEXTX/Y, TEXT1X/Y, LX/LY/HX/HY, REFERENCEnPOINTX/Y) shifted, all other keys unchanged",
            mil(sh.x), mil(sh.y),
            edited.stackup().layer_name(edited.dimensions()[k].layer),
            mil(sh.x), mil(sh.y)
        )
        .unwrap();
    }
    if back_dims.len() != nd0 + n_added || back_dims[..] != edited.dimensions()[..] {
        return Err(format!(
            "read back: {} dimensions (expected {}) or not equal",
            back_dims.len(),
            nd0 + n_added
        ));
    }
    if let Some((k, n, off)) = dim_pasted {
        let d = &edited.dimensions()[n];
        let t = d
            .text
            .as_ref()
            .map(|t| {
                format!(
                    "{} at ({:.4}, {:.4}) mil",
                    t.text,
                    mil(t.position.x),
                    mil(t.position.y)
                )
            })
            .unwrap_or_default();
        writeln!(
            tsv,
            "{doc}\tdimension_pasted\t{:.4}\t{:.4}\t\t\t{}\tcopy of file dimension #{k} (the moved one) pasted ({:.4}, {:.4}) mil from its MOVED place = the LAST Dimensions6 record; its record = the source record with every coordinate key shifted by move + paste offset, all other keys equal (incl. any id key – check RefEDA accepts the duplicate); value text {t}; the source dimension stays",
            mil(off.x), mil(off.y),
            edited.stackup().layer_name(d.layer),
            mil(off.x), mil(off.y)
        )
        .unwrap();
    }
    for (r0, r1, at, ang, d) in &dims_made {
        let t = d.text.as_ref().expect("text");
        writeln!(
            tsv,
            "{doc}\tdimension_added\t{:.4}\t{:.4}\t{:.4}\t{:.4}\tMechanical1\tlinear, ANGLE {ang}, line through ({:.4}, {:.4}) mil, value text {} at ({:.4}, {:.4}) mil rotation {}, {} generated lines (2 extension, 4 arrow strokes, 2 dimension line pieces); RefEDA must show the same value and the lines at these places",
            mil(r0.x), mil(r0.y), mil(r1.x), mil(r1.y), mil(at.x), mil(at.y), t.text, mil(t.position.x), mil(t.position.y), t.rotation, d.lines.len()
        )
        .unwrap();
    }
    let side_d = check(out, "/Dimensions6", 0x050B, dim_count)?;
    let side = check(out, "/Fills6", 0x1206, bin_count)?;
    let side_t = check(out, "/Texts6", 0x1105, text_count)?;
    let side_r = check(out, "/Regions6", 0x1359, bin_count)?;
    let side_sr = check(out, "/ShapeBasedRegions6", 0x1459, bin_count)?;
    let side_p = check(out, "/Polygons6", 0x040A, txt_count)?;
    let r_expect = nr_all0 + 1 - usize::from(r_deleted.is_some());
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc_bytes(
        doc,
        &std::fs::read(out).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let expect_n = n0 + 1 - usize::from(deleted.is_some());
    let added_back = back.fills().iter().any(|f| {
        f.corner1 == c1 && f.corner2 == c2 && f.layer == Layer::Copper(0) && f.net.is_none()
    });
    let back_free: Vec<_> = back
        .texts()
        .iter()
        .filter(|t| t.component.is_none())
        .collect();
    let t_expect = nt0 + 1 - usize::from(t_deleted.is_some());
    let t_back = back_free.iter().any(|t| {
        t.text == "ESTEST"
            && t.position == t_at
            && t.font == tr_model::Font::Stroke
            && t.layer == Layer::Copper(0)
    });
    let r_back = back.regions().iter().any(|r| {
        r.layer == Layer::Copper(0)
            && r.net.is_none()
            && r.kind == tr_model::RegionKind::Copper
            && r.shape.outer.len() == 6
            && l_pts
                .iter()
                .all(|p| r.shape.outer.vertices.iter().any(|v| v.p == *p))
    });
    let p_back = back.polygons().iter().any(|p| {
        p.name == "ESTEST_L01_P000"
            && p.layer == Layer::Copper(0)
            && p.net == pnet.as_ref().map(|n| n.0)
            && p.settings.priority == prio
            && p.outline.vertices.iter().map(|v| v.p).collect::<Vec<_>>() == poly_pts
            && p.fill.as_ref() == Some(&pfill)
    });
    if back.polygons().len() != np0 + 1 || !p_back {
        return Err(format!(
            "read back: {} polygons (expected {}), added pour found: {p_back}",
            back.polygons().len(),
            np0 + 1
        ));
    }
    writeln!(
        tsv,
        "{doc}\tpolygon_added\t{:.4}\t{:.4}\t{:.4}\t{:.4}\tTop\tname ESTEST_L01_P000, net {}, solid, pour index {prio}, outline 4 corners (rectangle x1 y1 x2 y2); stored fill = outline inset 0.5 mm with a 1 x 1 mm hole in the middle (copper area 24 mm²), {} fill region(s)",
        mil(poly_pts[0].x),
        mil(poly_pts[0].y),
        mil(poly_pts[2].x),
        mil(poly_pts[2].y),
        pnet.as_ref().map_or("none", |n| n.1.as_str()),
        pfill.len()
    )
    .unwrap();
    if back.regions().len() != r_expect || !r_back {
        return Err(format!(
            "read back: {} regions (expected {r_expect}), added region found: {r_back}",
            back.regions().len()
        ));
    }
    writeln!(
        tsv,
        "{doc}\tregion_added\t{:.4}\t{:.4}\t-\t-\tTop\tcopper, no net, 6 corners (mil): {}",
        mil(o.x),
        mil(o.y),
        l_pts
            .iter()
            .map(|p| format!("{:.4},{:.4}", mil(p.x), mil(p.y)))
            .collect::<Vec<_>>()
            .join(" ")
    )
    .unwrap();
    if let Some(r) = &r_deleted {
        let v0 = r.shape.outer.vertices.first().map(|v| v.p).unwrap_or(o);
        writeln!(
            tsv,
            "{doc}\tregion_deleted\t{:.4}\t{:.4}\t-\t-\t{:?}\tfree copper region with {} corners starting here must be absent",
            mil(v0.x),
            mil(v0.y),
            r.layer,
            r.shape.outer.len()
        )
        .unwrap();
    }
    if back_free.len() != t_expect || !t_back {
        return Err(format!(
            "read back: {} free texts (expected {t_expect}), added text found: {t_back}",
            back_free.len()
        ));
    }
    writeln!(
        tsv,
        "{doc}	text_added	{:.4}	{:.4}	-	-	Top	ESTEST, stroke, height 60 mil, width 10 mil, rotation 0",
        mil(t_at.x),
        mil(t_at.y)
    )
    .unwrap();
    if let Some(t) = &t_deleted {
        writeln!(
            tsv,
            "{doc}	text_deleted	{:.4}	{:.4}	-	-	{:?}	free text must be absent",
            mil(t.position.x),
            mil(t.position.y),
            t.layer
        )
        .unwrap();
    }
    let edited_back = fill_edit.as_ref().is_none_or(|g| {
        back.fills().iter().any(|f| {
            f.corner1 == g.corner1
                && f.corner2 == g.corner2
                && f.rotation == g.rotation
                && f.layer == g.layer
        })
    });
    let text_back = text_edit.as_ref().is_none_or(|g| {
        back_free.iter().any(|t| {
            t.text == g.text
                && t.position == g.position
                && t.height == g.height
                && t.stroke_width == g.stroke_width
                && t.rotation == g.rotation
                && t.mirrored == g.mirrored
                && t.layer == g.layer
        })
    });
    if !text_back {
        return Err("read back: the edited free text (Properties › String) was not found".into());
    }
    if let Some(g) = &text_edit {
        writeln!(
            tsv,
            "{doc}\ttext_edited\t{:.4}\t{:.4}\t-\t-\t{:?}\tProperties edit: X +1 mm, height +0.5 mm = {:.4} mil, rotation now {}, mirrored {}",
            mil(g.position.x),
            mil(g.position.y),
            g.layer,
            mil(g.height),
            g.rotation,
            g.mirrored
        )
        .unwrap();
    }
    if back.fills().len() != expect_n || !added_back || !edited_back {
        return Err(format!(
            "read back: {} fills (expected {expect_n}), added fill found: {added_back}, edited fill found: {edited_back}",
            back.fills().len()
        ));
    }
    if let Some(g) = &fill_edit {
        writeln!(
            tsv,
            "{doc}\tfill_edited\t{:.4}\t{:.4}\t{:.4}\t{:.4}\t{:?}\tProperties edit: corner 2 X +1 mm, rotation now {}",
            mil(g.corner1.x),
            mil(g.corner1.y),
            mil(g.corner2.x),
            mil(g.corner2.y),
            g.layer,
            g.rotation
        )
        .unwrap();
    }
    writeln!(
        tsv,
        "{doc}\tfill_added\t{:.4}\t{:.4}\t{:.4}\t{:.4}\tTop\tno net, rotation 0",
        mil(c1.x),
        mil(c1.y),
        mil(c2.x),
        mil(c2.y)
    )
    .unwrap();
    if let Some(f) = &deleted {
        writeln!(
            tsv,
            "{doc}\tfill_deleted\t{:.4}\t{:.4}\t{:.4}\t{:.4}\t{:?}\tmust be absent",
            mil(f.corner1.x),
            mil(f.corner1.y),
            mil(f.corner2.x),
            mil(f.corner2.y),
            f.layer
        )
        .unwrap();
    }
    writeln!(
        tsv,
        "{doc}\tfill_count\t{expect_n}\t-\t-\t-\t-\tfills in the saved board"
    )
    .unwrap();
    Ok(format!(
        "ok: fills {n0} → {expect_n} (added 1, deleted {}, edited {}), free texts {nt0} → {t_expect} (edited {}), regions {nr_all0} → {r_expect}, polygons {np0} → {}, {side_d}, {side}, {side_t}, {side_r}, {side_sr}, {side_p}, streams {}",
        usize::from(deleted.is_some()),
        usize::from(fill_edit.is_some()),
        usize::from(text_edit.is_some()),
        np0 + 1,
        st.streams.len()
    ))
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut v: Vec<_> = rd.flatten().map(|e| e.path()).collect();
    v.sort();
    for p in v {
        if p.is_dir() {
            walk(&p, out);
        } else if p
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("pcbdoc"))
        {
            out.push(p);
        }
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (root, out) = (Path::new(&a[1]), Path::new(&a[2]));
    std::fs::create_dir_all(out).unwrap();
    let mut files = Vec::new();
    walk(root, &mut files);
    let mut tsv = String::from("doc\tkind\tx1_mil\ty1_mil\tx2_mil\ty2_mil\tlayer\textra\n");
    let (mut ok, mut bad) = (0, 0);
    for f in &files {
        let name = f.file_name().unwrap().to_string_lossy().to_string();
        let dst = out.join(&name);
        match board(f, &dst, &mut tsv, &name) {
            Ok(m) => {
                ok += 1;
                println!("{name}: {m}");
            }
            Err(e) => {
                bad += 1;
                println!("{name}: FAIL {e}");
            }
        }
    }
    std::fs::write(out.join("expected.tsv"), tsv).unwrap();
    println!("fill_set: {ok} ok, {bad} failed");
}
