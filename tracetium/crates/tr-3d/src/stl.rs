//! STL reader (binary and ASCII) for the external-mesher fallback: the
//! application may convert a STEP model with an external tool (see DESIGN.md,
//! part 3) and hands the STL bytes back here; the result is cached like a
//! native tessellation ([`crate::cache::MeshCache::put_external`]).

use crate::mesh::Mesh;

#[derive(Debug, Clone, PartialEq)]
pub enum StlError {
    TooShort,
    Truncated { expected: usize, got: usize },
    Ascii(String),
    Empty,
}

impl std::fmt::Display for StlError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StlError::TooShort => write!(f, "file too short for STL"),
            StlError::Truncated { expected, got } => write!(
                f,
                "binary STL truncated: {expected} bytes expected, {got} present"
            ),
            StlError::Ascii(m) => write!(f, "ASCII STL: {m}"),
            StlError::Empty => write!(f, "STL contains no triangles"),
        }
    }
}
impl std::error::Error for StlError {}

fn tri_normal(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> [f32; 3] {
    let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let n = [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ];
    let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if l > 0.0 {
        n.map(|x| x / l)
    } else {
        [0.0, 0.0, 1.0]
    }
}

fn push_tri(m: &mut Mesh, t: [[f32; 3]; 3]) {
    // Facet normals in STL files are often zero or stale: recompute from the
    // vertex order (right-hand rule), which is what readers rely on anyway.
    let n = tri_normal(t[0], t[1], t[2]);
    let base = m.positions.len() as u32;
    for p in t {
        m.positions.push(p);
        m.normals.push(n);
    }
    m.indices.extend_from_slice(&[base, base + 1, base + 2]);
}

/// Parse STL bytes (binary or ASCII; units are taken as millimetres). Vertices
/// are not welded (flat shading). Non-finite coordinates are rejected per
/// triangle (skipped), not for the whole file.
pub fn read_stl(data: &[u8]) -> Result<Mesh, StlError> {
    if data.len() < 15 {
        return Err(StlError::TooShort);
    }
    // ASCII files start with "solid"; some binary files do too, so the size
    // equation decides when it matches exactly.
    let binary_size_ok = data.len() >= 84 && {
        let n = u32::from_le_bytes(data[80..84].try_into().unwrap()) as usize;
        84 + n * 50 == data.len()
    };
    let looks_ascii = data[..5].eq_ignore_ascii_case(b"solid") && !binary_size_ok;
    let m = if looks_ascii {
        read_ascii(data)?
    } else {
        read_binary(data)?
    };
    if m.indices.is_empty() {
        return Err(StlError::Empty);
    }
    Ok(m)
}

fn read_binary(data: &[u8]) -> Result<Mesh, StlError> {
    if data.len() < 84 {
        return Err(StlError::TooShort);
    }
    let n = u32::from_le_bytes(data[80..84].try_into().unwrap()) as usize;
    let expected = 84usize.saturating_add(n.saturating_mul(50));
    if data.len() < expected {
        return Err(StlError::Truncated {
            expected,
            got: data.len(),
        });
    }
    let mut m = Mesh::default();
    m.positions.reserve(n * 3);
    let f = |o: usize| f32::from_le_bytes(data[o..o + 4].try_into().unwrap());
    for i in 0..n {
        let o = 84 + i * 50 + 12;
        let t = [
            [f(o), f(o + 4), f(o + 8)],
            [f(o + 12), f(o + 16), f(o + 20)],
            [f(o + 24), f(o + 28), f(o + 32)],
        ];
        if t.iter().flatten().all(|x| x.is_finite()) {
            push_tri(&mut m, t);
        }
    }
    Ok(m)
}

fn read_ascii(data: &[u8]) -> Result<Mesh, StlError> {
    let text = std::str::from_utf8(data).map_err(|e| StlError::Ascii(format!("not UTF-8: {e}")))?;
    let mut m = Mesh::default();
    let mut cur: Vec<[f32; 3]> = vec![];
    for (ln, line) in text.lines().enumerate() {
        let mut it = line.split_whitespace();
        match it.next().map(|s| s.to_ascii_lowercase()) {
            Some(k) if k == "vertex" => {
                let mut p = [0f32; 3];
                for c in &mut p {
                    *c = it
                        .next()
                        .and_then(|s| s.parse().ok())
                        .ok_or_else(|| StlError::Ascii(format!("line {}: bad vertex", ln + 1)))?;
                }
                cur.push(p);
            }
            Some(k) if k == "outer" => cur.clear(),
            Some(k) if k == "endloop" => {
                // polygons with more than three vertices: fan
                if cur.len() >= 3 && cur.iter().flatten().all(|x| x.is_finite()) {
                    for i in 1..cur.len() - 1 {
                        push_tri(&mut m, [cur[0], cur[i], cur[i + 1]]);
                    }
                }
                cur.clear();
            }
            _ => {}
        }
    }
    Ok(m)
}

/// Binary STL writer (tests, debugging; normals recomputed per facet).
pub fn write_stl(m: &Mesh) -> Vec<u8> {
    let nt = m.triangles();
    let mut out = Vec::with_capacity(84 + nt * 50);
    let mut hdr = [0u8; 80];
    hdr[..10].copy_from_slice(b"tr-3d mesh");
    out.extend_from_slice(&hdr);
    out.extend_from_slice(&(nt as u32).to_le_bytes());
    for t in m.indices.chunks(3) {
        let p = |i: u32| m.positions[i as usize];
        let (a, b, c) = (p(t[0]), p(t[1]), p(t[2]));
        for v in [tri_normal(a, b, c), a, b, c] {
            for x in v {
                out.extend_from_slice(&x.to_le_bytes());
            }
        }
        out.extend_from_slice(&[0, 0]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASCII_TET: &str = "solid t\n facet normal 0 0 0\n  outer loop\n   vertex 0 0 0\n   vertex 0 1 0\n   vertex 1 0 0\n  endloop\n endfacet\n facet normal 0 0 0\n  outer loop\n   vertex 0 0 0\n   vertex 1 0 0\n   vertex 0 0 1\n  endloop\n endfacet\n facet normal 0 0 0\n  outer loop\n   vertex 0 0 0\n   vertex 0 0 1\n   vertex 0 1 0\n  endloop\n endfacet\n facet normal 0 0 0\n  outer loop\n   vertex 1 0 0\n   vertex 0 1 0\n   vertex 0 0 1\n  endloop\n endfacet\nendsolid t\n";

    #[test]
    fn ascii_and_binary_agree() {
        let a = read_stl(ASCII_TET.as_bytes()).unwrap();
        assert_eq!(a.triangles(), 4);
        assert!((a.volume() - 1.0 / 6.0).abs() < 1e-6);
        let mut bin = write_stl(&a);
        // a binary file whose header starts with "solid" must still be read as binary
        bin[..5].copy_from_slice(b"solid");
        let b = read_stl(&bin).unwrap();
        assert_eq!(a.positions, b.positions);
        assert_eq!(a.indices, b.indices);
    }

    #[test]
    fn errors() {
        assert_eq!(read_stl(b"short"), Err(StlError::TooShort));
        let mut bin = vec![0u8; 84];
        bin[80] = 3;
        assert!(matches!(read_stl(&bin), Err(StlError::Truncated { .. })));
        assert_eq!(
            read_stl(b"solid empty\nendsolid empty\n"),
            Err(StlError::Empty)
        );
        assert!(matches!(
            read_stl(b"solid x\nouter loop\nvertex 1 2\nendloop\n"),
            Err(StlError::Ascii(_))
        ));
    }
}
