//! PcbDoc writer: the board form of extruded 3D bodies (RefEDA session Item 6i) – an older-form library body placed
//! on a board (Q-154 part 1) and the outline keys of a placed body whose component turned or flipped (Q-319).
//! A child module of `pcbwrite` (G23 split); it uses the writer's record helpers.

use super::*;

/// The board form of a library 3D body in the older record form ([`crate::pcblib::old_form_body`]; RefEDA session
/// Item 6i, Q-154 part 1): same head and vertex ring, the text in the order a board stores it – `V7_LAYER` of the
/// head's layer, the library's keys up to `BODYOPACITY3D`, `CAVITYHEIGHT=0mil`, the texture keys and the extruded
/// model (`MODELTYPE=0`, `EXTRUDED.MINZ` / `MAXZ` = standoff / overall height); the `MAINCONTOURVERTEXCOUNT` /
/// `KIND<n>` / `VX<n>` … keys are dropped (the outline lives in the ring). A standoff above the overall height is
/// stored the other way round (measured: 472.441 / 0 → 0 / 472.441). Straight outline → `ISSHAPEBASED=FALSE`.
/// `MODEL.2D.X` / `.Y`, `MODELID` and `MODEL.CHECKSUM` come from the outline ([`finish_extruded_body`]).
/// An outline with arc vertices (Q-321) → `ISSHAPEBASED=TRUE` and, second, its `ShapeBasedComponentBodies6` twin:
/// the same text, the ring as `(n + 1)` 37-byte vertices with the arcs from the `KIND<n>` … keys (measured: line
/// vertices carry zeros after x / y; the closing vertex repeats vertex 0 in full); the plain ring stays as the
/// library polygonized it.
pub(super) fn old_form_to_board(r: &[u8]) -> crate::Result<(Vec<u8>, Option<Vec<u8>>)> {
    let pl = u32_at(r, 5 + 18)?;
    let ps = 5 + 22;
    let p = crate::records::parse_props(
        r.get(ps..ps + pl)
            .ok_or_else(|| err("props run past the record"))?,
    );
    let layer = v7_name(r[5]).ok_or_else(|| err("3D body on a layer without a V7 name"))?;
    let n = p.get_i64("MAINCONTOURVERTEXCOUNT").unwrap_or(0).max(0) as usize;
    let arcs = (0..n).any(|k| p.get(&format!("KIND{k}")).map(str::trim) == Some("1"));
    let ring: Vec<[u8; 37]> = (0..n)
        .map(|k| {
            let g = |key: &str| p.get(&format!("{key}{k}")).unwrap_or("0");
            let mut v = [0u8; 37];
            let i = |c: Coord| (tr_model::units::to_refeda(c) as i32).to_le_bytes();
            v[1..5].copy_from_slice(&i(len_of(g("VX"))));
            v[5..9].copy_from_slice(&i(len_of(g("VY"))));
            if g("KIND").trim() == "1" {
                v[0] = 1;
                v[9..13].copy_from_slice(&i(len_of(g("CX"))));
                v[13..17].copy_from_slice(&i(len_of(g("CY"))));
                v[17..21].copy_from_slice(&i(len_of(g("R"))));
                v[21..29].copy_from_slice(&num_of(g("SA")).to_le_bytes());
                v[29..37].copy_from_slice(&num_of(g("EA")).to_le_bytes());
            }
            v
        })
        .collect();
    let h = |k: &str| len_of(p.get(k).unwrap_or("0mil"));
    let (lo, hi) = {
        let (s, o) = (h("STANDOFFHEIGHT"), h("OVERALLHEIGHT"));
        if s > o {
            (o, s)
        } else {
            (s, o)
        }
    };
    let mut kv: Vec<String> = vec![format!("V7_LAYER={layer}")];
    let mut copy = |k: &str| {
        if let Some(v) = p.get(k) {
            kv.push(format!("{k}={v}"));
        }
    };
    for k in [
        "NAME",
        "KIND",
        "SUBPOLYINDEX",
        "UNIONINDEX",
        "ARCRESOLUTION",
    ] {
        copy(k);
    }
    kv.push(format!(
        "ISSHAPEBASED={}",
        if arcs { "TRUE" } else { "FALSE" }
    ));
    kv.push("CAVITYHEIGHT=0mil".into());
    kv.push(format!("STANDOFFHEIGHT={}", mil_text(lo)));
    kv.push(format!("OVERALLHEIGHT={}", mil_text(hi)));
    kv.push("BODYPROJECTION=0".into());
    let mut copy = |k: &str| {
        if let Some(v) = p.get(k) {
            kv.push(format!("{k}={v}"));
        }
    };
    for k in ["ARCRESOLUTION", "BODYCOLOR3D", "BODYOPACITY3D"] {
        copy(k);
    }
    for s in [
        "IDENTIFIER=",
        "TEXTURE=",
        "TEXTURECENTERX=0mil",
        "TEXTURECENTERY=0mil",
        "TEXTURESIZEX=0.0001mil",
        "TEXTURESIZEY=0.0001mil",
        "TEXTUREROTATION= 0.00000000000000E+0000",
        "MODELID=",
        "MODEL.CHECKSUM=0",
        "MODEL.EMBED=FALSE",
        "MODEL.NAME=",
        "MODEL.2D.X=0mil",
        "MODEL.2D.Y=0mil",
        "MODEL.2D.ROTATION=0.000",
        "MODEL.3D.ROTX=0.000",
        "MODEL.3D.ROTY=0.000",
        "MODEL.3D.ROTZ=0.000",
        "MODEL.3D.DZ=0mil",
        "MODEL.MODELTYPE=0",
    ] {
        kv.push(s.into());
    }
    kv.push(format!("MODEL.EXTRUDED.MINZ={}", mil_text(lo)));
    kv.push(format!("MODEL.EXTRUDED.MAXZ={}", mil_text(hi)));
    let mut t = kv.join("|").into_bytes();
    t.push(0);
    let mut out = r[..ps].to_vec();
    out[5 + 18..ps].copy_from_slice(&(t.len() as u32).to_le_bytes());
    out.extend(t);
    out.extend_from_slice(&r[ps + pl..]);
    refresh_len(&mut out, Framing::Bin);
    finish_extruded_body(&mut out, false, false, true)?;
    debug_assert!(!crate::pcblib::old_form_body(&out));
    let twin = arcs.then(|| {
        let pl = u32_at(&out, 5 + 18).unwrap_or(0);
        let mut sb = out[..ps + pl].to_vec();
        sb.extend((ring.len() as u32).to_le_bytes());
        for v in ring.iter().chain(ring.first()) {
            sb.extend_from_slice(v);
        }
        refresh_len(&mut sb, Framing::Bin);
        sb
    });
    Ok((out, twin))
}

/// The outline keys of an extruded 3D body (`MODEL.MODELTYPE=0`, RefEDA session Item 6i): `MODEL.2D.X` / `.Y` =
/// centre of the outline's bounding box; `flipped` toggles `BODYPROJECTION` (top → bottom measured 0 → 1); `new_id`:
/// `MODELID` / `MODEL.CHECKSUM` derived from the outline relative to its box and the heights (identical shapes share
/// one id, as measured). Used for the library body at the component origin and, without `new_id`, for a placed body
/// whose component turned or flipped ([`xf_record_with_props`], Q-319; tr-model `ComponentBody::extruded_origin`).
pub(super) fn finish_extruded_body(
    r: &mut Vec<u8>,
    shape_based: bool,
    flipped: bool,
    new_id: bool,
) -> crate::Result<()> {
    let pl = u32_at(r, 5 + 18)?;
    let ps = 5 + 22;
    let ring = ps + pl;
    let n = u32_at(r, ring)?;
    let mut pts: Vec<(i64, i64)> = Vec::with_capacity(n);
    let mut arc_pts: Vec<(f64, f64)> = Vec::new();
    for k in 0..n {
        pts.push(if shape_based {
            let v = ring + 4 + k * 37;
            let i = |o: usize| -> crate::Result<i64> {
                let b = r
                    .get(o..o + 4)
                    .ok_or_else(|| err("body ring runs past its record"))?;
                Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as i64)
            };
            if r.get(v) == Some(&1) {
                // an arc: its polygon in the plain twin decides the box, as both streams keep one text (Item 6i)
                let (c, rad) = ((i(v + 9)? as f64, i(v + 13)? as f64), i(v + 17)? as f64);
                let (sa, ea) = (get_f64(r, v + 21)?, get_f64(r, v + 29)?);
                let text = String::from_utf8_lossy(&r[ps..ring]).to_string();
                let res = text
                    .split('|')
                    .find_map(|kv| kv.strip_prefix("ARCRESOLUTION="))
                    .map(len_of)
                    .map(tr_model::units::to_refeda)
                    .unwrap_or(5_000) as f64;
                let a = ea.to_radians();
                arc_pts.extend(crate::pcblib::arc_ring_points(c, rad, sa, ea, res));
                arc_pts.push((c.0 + rad * a.cos(), c.1 + rad * a.sin()));
            }
            (i(v + 1)?, i(v + 5)?)
        } else {
            let v = ring + 4 + k * 16;
            (
                get_f64(r, v)?.round() as i64,
                get_f64(r, v + 8)?.round() as i64,
            )
        });
    }
    if pts.is_empty() {
        return Err(err("3D body without an outline"));
    }
    pts.extend(
        arc_pts
            .iter()
            .map(|(x, y)| (x.round() as i64, y.round() as i64)),
    );
    let (x0, x1) = (
        pts.iter().map(|p| p.0).min().unwrap_or(0),
        pts.iter().map(|p| p.0).max().unwrap_or(0),
    );
    let (y0, y1) = (
        pts.iter().map(|p| p.1).min().unwrap_or(0),
        pts.iter().map(|p| p.1).max().unwrap_or(0),
    );
    let mut props = r[ps..ring].to_vec();
    let from = tr_model::units::from_refeda;
    set_key(&mut props, "MODEL.2D.X", |_| mil_text(from((x0 + x1) / 2)))?;
    set_key(&mut props, "MODEL.2D.Y", |_| mil_text(from((y0 + y1) / 2)))?;
    if flipped {
        swap_projection(&mut props)?;
    }
    if new_id {
        let text = String::from_utf8_lossy(&props).to_string();
        let grab = |k: &str| {
            text.split('|')
                .find_map(|kv| kv.strip_prefix(&format!("{k}=")).map(str::to_string))
                .unwrap_or_default()
        };
        let mut shape: Vec<u8> = pts
            .iter()
            .flat_map(|(x, y)| [(x - x0).to_le_bytes(), (y - y0).to_le_bytes()])
            .flatten()
            .collect();
        shape.extend(grab("STANDOFFHEIGHT").into_bytes());
        shape.extend(grab("OVERALLHEIGHT").into_bytes());
        let (guid, sum) = crate::pcblib::shape_id(&shape);
        set_key(&mut props, "MODELID", |_| guid.clone())?;
        set_key(&mut props, "MODEL.CHECKSUM", |_| sum.to_string())?;
    }
    r[5 + 18..ps].copy_from_slice(&(props.len() as u32).to_le_bytes());
    r.splice(ps..ring, props);
    refresh_len(r, Framing::Bin);
    Ok(())
}

/// `BODYPROJECTION` of a body whose part goes to the other side (measured: 0 on the top side, 1 on the bottom side,
/// for extruded bodies and for STEP models).
pub(super) fn swap_projection(props: &mut Vec<u8>) -> crate::Result<()> {
    set_key(props, "BODYPROJECTION", |v| {
        if v.trim() == "0" { "1" } else { "0" }.into()
    })
}

/// A body whose angle stands in `MODEL.3D.ROTZ` (a STEP model, or a body without an outline) turned with its part. A
/// flipped STEP model is projected to the other side as well; for the bodies without an outline that is UNVERIFIED and
/// the value stays. A record without `BODYPROJECTION` is left without it.
pub(super) fn turn_model(props: &mut Vec<u8>, xf: &Xf, step: bool) -> crate::Result<()> {
    let turned = |v: &str| angles::rotz_text(xf.a_body(num_of(v)));
    set_key(props, "MODEL.3D.ROTZ", turned)?;
    let said = String::from_utf8_lossy(props).contains("|BODYPROJECTION=");
    if step && xf.mirror.is_some() && said {
        swap_projection(props)?;
    }
    Ok(())
}
