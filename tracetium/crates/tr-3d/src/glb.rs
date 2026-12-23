//! Minimal binary glTF 2.0 (.glb) writer/reader for [`Mesh`] (one mesh, one
//! primitive; positions, normals, per-vertex colours, u32 indices). Units in
//! the buffer are millimetres; the node scales to metres as glTF expects.

use crate::mesh::Mesh;

fn pad4(v: &mut Vec<u8>, b: u8) {
    while !v.len().is_multiple_of(4) {
        v.push(b);
    }
}

fn push_vec3(bin: &mut Vec<u8>, v: &[[f32; 3]]) {
    for p in v {
        for c in p {
            bin.extend_from_slice(&c.to_le_bytes());
        }
    }
}

/// Provenance and quality of a cached mesh, stored in `asset.extras`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GlbMeta {
    /// "tr-3d" for native tessellation, otherwise the external mesher's name.
    pub source: String,
    pub faces: usize,
    pub faces_failed: usize,
    pub bodies_boxed: usize,
    /// Vetting tag of the source model ([`crate::vet::VetStatus::tag`]);
    /// empty when unknown (external meshes, entries written before run 12).
    pub vet: String,
}

impl GlbMeta {
    /// Native tessellation was incomplete (failed faces or placeholder boxes):
    /// the application may offer the external-mesher fallback.
    pub fn needs_fallback(&self) -> bool {
        self.source == "tr-3d" && (self.faces_failed > 0 || self.bodies_boxed > 0)
    }
    /// The board STEP export leaves this model out (damage inside its shape).
    pub fn left_out_of_board_step(&self) -> bool {
        self.vet == "defective"
    }
}

fn clean_name(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric() || "-_. ".contains(*c))
        .take(64)
        .collect()
}

/// Encode a mesh as a self-contained .glb.
pub fn write_glb(m: &Mesh) -> Vec<u8> {
    write_glb_meta(
        m,
        &GlbMeta {
            source: "tr-3d".into(),
            ..Default::default()
        },
    )
}

/// Encode a mesh with provenance metadata.
pub fn write_glb_meta(m: &Mesh, meta: &GlbMeta) -> Vec<u8> {
    let nv = m.positions.len();
    let has_col = m.colors.len() == nv && nv > 0;
    let mut bin: Vec<u8> = Vec::with_capacity(nv * 36 + m.indices.len() * 4);
    push_vec3(&mut bin, &m.positions);
    let n_off = bin.len();
    push_vec3(&mut bin, &m.normals);
    let c_off = bin.len();
    if has_col {
        push_vec3(&mut bin, &m.colors);
    }
    let i_off = bin.len();
    for i in &m.indices {
        bin.extend_from_slice(&i.to_le_bytes());
    }
    let total = bin.len();
    pad4(&mut bin, 0);
    let (lo, hi) = m.bbox().unwrap_or(([0.0; 3], [0.0; 3]));
    let view = |off: usize, len: usize, target: u32| {
        format!(r#"{{"buffer":0,"byteOffset":{off},"byteLength":{len},"target":{target}}}"#)
    };
    let mut views = vec![view(0, n_off, 34962), view(n_off, c_off - n_off, 34962)];
    let mut attrs = r#""POSITION":0,"NORMAL":1"#.to_string();
    let mut accessors = vec![
        format!(
            r#"{{"bufferView":0,"componentType":5126,"count":{nv},"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}}"#,
            lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]
        ),
        format!(r#"{{"bufferView":1,"componentType":5126,"count":{nv},"type":"VEC3"}}"#),
    ];
    if has_col {
        views.push(view(c_off, i_off - c_off, 34962));
        attrs += r#","COLOR_0":2"#;
        accessors.push(format!(
            r#"{{"bufferView":2,"componentType":5126,"count":{nv},"type":"VEC3"}}"#
        ));
    }
    let iv = views.len();
    views.push(view(i_off, total - i_off, 34963));
    accessors.push(format!(
        r#"{{"bufferView":{iv},"componentType":5125,"count":{},"type":"SCALAR"}}"#,
        m.indices.len()
    ));
    let json = format!(
        r#"{{"asset":{{"version":"2.0","generator":"tr-3d","extras":{{"source":"{src}","faces":{nf},"faces_failed":{ff},"bodies_boxed":{bb}{vt}}}}},"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0,"scale":[0.001,0.001,0.001]}}],"meshes":[{{"primitives":[{{"attributes":{{{attrs}}},"indices":{ia},"material":0}}]}}],"materials":[{{"pbrMetallicRoughness":{{"baseColorFactor":[1,1,1,1],"metallicFactor":0.1,"roughnessFactor":0.7}}}}],"buffers":[{{"byteLength":{bl}}}],"bufferViews":[{views}],"accessors":[{acc}]}}"#,
        ia = accessors.len() - 1,
        src = clean_name(&meta.source),
        nf = meta.faces,
        ff = meta.faces_failed,
        bb = meta.bodies_boxed,
        vt = if meta.vet.is_empty() {
            String::new()
        } else {
            format!(r#","vet":"{}""#, clean_name(&meta.vet))
        },
        bl = bin.len(),
        views = views.join(","),
        acc = accessors.join(",")
    );
    let mut js = json.into_bytes();
    pad4(&mut js, b' ');
    let mut out = Vec::with_capacity(28 + js.len() + bin.len());
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&((28 + js.len() + bin.len()) as u32).to_le_bytes());
    out.extend_from_slice(&(js.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&js);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(&bin);
    out
}

fn json_chunk(data: &[u8]) -> Option<&str> {
    if data.get(0..4)? != b"glTF" || data.get(16..20)? != b"JSON" {
        return None;
    }
    let jlen = u32::from_le_bytes(data.get(12..16)?.try_into().ok()?) as usize;
    std::str::from_utf8(data.get(20..20 + jlen)?).ok()
}

/// Metadata of a .glb written by [`write_glb_meta`] (`None` if absent).
pub fn read_glb_meta(data: &[u8]) -> Option<GlbMeta> {
    let json = json_chunk(data)?;
    let ex = &json[json.find(r#""extras":{"#)? + 10..];
    let ex = &ex[..ex.find('}')?];
    let num = |k: &str| -> Option<usize> {
        let i = ex.find(&format!("\"{k}\":"))? + k.len() + 3;
        ex[i..]
            .split(|c: char| !c.is_ascii_digit())
            .next()?
            .parse()
            .ok()
    };
    let si = ex.find(r#""source":""#)? + 10;
    let source = ex[si..].split('"').next()?.to_string();
    let vet = ex
        .find(r#""vet":""#)
        .and_then(|i| ex[i + 7..].split('"').next())
        .unwrap_or("")
        .to_string();
    Some(GlbMeta {
        source,
        faces: num("faces")?,
        faces_failed: num("faces_failed")?,
        bodies_boxed: num("bodies_boxed")?,
        vet,
    })
}

/// Read back a .glb written by [`write_glb`]. Returns `None` for anything else.
pub fn read_glb(data: &[u8]) -> Option<Mesh> {
    let u32_at = |o: usize| -> Option<u32> {
        Some(u32::from_le_bytes(data.get(o..o + 4)?.try_into().ok()?))
    };
    if data.get(0..4)? != b"glTF" || u32_at(4)? != 2 || u32_at(8)? as usize != data.len() {
        return None;
    }
    let jlen = u32_at(12)? as usize;
    if data.get(16..20)? != b"JSON" {
        return None;
    }
    let json = std::str::from_utf8(data.get(20..20 + jlen)?).ok()?;
    if !json.contains(r#""generator":"tr-3d""#) {
        return None;
    }
    let bstart = 20 + jlen;
    let blen = u32_at(bstart)? as usize;
    if data.get(bstart + 4..bstart + 8)? != b"BIN\0" {
        return None;
    }
    let bin = data.get(bstart + 8..bstart + 8 + blen)?;
    let counts: Vec<usize> = json
        .match_indices("\"count\":")
        .filter_map(|(i, _)| {
            json[i + 8..]
                .split(|c: char| !c.is_ascii_digit())
                .next()?
                .parse()
                .ok()
        })
        .collect();
    let has_col = json.contains("COLOR_0");
    if counts.len() != if has_col { 4 } else { 3 } {
        return None;
    }
    let (nv, ni) = (counts[0], *counts.last()?);
    let nvec = if has_col { 3 } else { 2 };
    // checked: counts come from the file (a damaged cache entry must not wrap)
    let need = nv.checked_mul(12 * nvec)?.checked_add(ni.checked_mul(4)?)?;
    if bin.len() < need || ni % 3 != 0 {
        return None;
    }
    let f = |o: usize| f32::from_le_bytes(bin[o..o + 4].try_into().unwrap());
    let v3 = |o: usize| [f(o), f(o + 4), f(o + 8)];
    let mut m = Mesh::default();
    for i in 0..nv {
        m.positions.push(v3(i * 12));
        m.normals.push(v3(nv * 12 + i * 12));
        if has_col {
            m.colors.push(v3(nv * 24 + i * 12));
        }
    }
    let ib = nv * 12 * nvec;
    for i in 0..ni {
        let o = ib + i * 4;
        let ix = u32::from_le_bytes(bin[o..o + 4].try_into().unwrap());
        if ix as usize >= nv {
            return None;
        }
        m.indices.push(ix);
    }
    Some(m)
}
