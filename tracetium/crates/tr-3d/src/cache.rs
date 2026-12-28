//! On-disk glTF mesh cache keyed by the SHA-256 of the STEP file contents
//! (plus mesher version and tolerance), so renamed/moved models hit the cache
//! and edited models miss it.

use crate::glb::{read_glb, read_glb_meta, write_glb_meta, GlbMeta};
use crate::mesh::{tessellate, Coverage, Mesh, MeshError, MeshOptions};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// Bump when tessellation output changes, to invalidate old cache entries.
/// 4: untangled / fallback faces, v-periodic generic surfaces.
/// 5: vetted models – damaged records outside the shape pruned before meshing, vet tag in the meta.
/// 6: repeated bodies meshed once and copied, at most `scene::MAX_BODIES` bodies.
/// 7: warm-started foot points on revolved / extruded faces (faces formerly given up at tight budgets now
///    meshed), polled chord pass.
/// 8: Steiner grid for collinear boundaries, watertight budget-cut ear clip.
/// 9: Steiner grid also for one long collinear run and for any boundary ≥ 20 k vertices.
/// 10: boundaries > 1024 vertices by randomised incremental insertion (hierarchy hints), no Steiner grid.
/// 11: damped multi-start B-spline foot points, simple BREP_WITH_VOIDS solids, seamless periodic bands
///     (ring faces between two closed circles) meshed as one band.
/// 12: seamless torus rings around the tube (bent wires / pins) meshed as the band in v,
///     seamless sphere / cone caps bounded by one circle meshed up to their pole / apex.
/// 13: a seamless torus band whose second coordinate is periodic too takes the half its
///     boundaries bound (a torus half between its equators was the other half).
/// 14: the chord-error refinement no longer checks boundary (constraint) edge midpoints:
///     it inserted slivers along coarse boundaries that folded over their neighbours.
/// 15: slivers whose own normal is within position rounding take the winding of their
///     parameter-space triangle (fillet run-outs were folded against their neighbours).
/// 16: a boundary point on a collapsed side of a free-form patch runs along that side;
///     triangle winding from the centroid normal when the vertex normals disagree; pole normals.
/// 17: a triangle whose winding disagrees with the majority of its face takes it from
///     the surface around its (u, v) centroid (folded triangles of narrow bent bands).
/// 18: that orientation is firm by the surface's Jacobian, not by the triangle's own
///     (u, v) shape (thin fan triangles next to a collapsed side stayed turned over).
/// 19: faces and extrusion profiles are triangulated by fixed-order incremental insertion instead
///     of spade's bulk load (its hash-set order made the triangle order differ from run to run).
/// 20: a face with its own colour style keeps it (before, a body had one colour).
/// 21: bodies that share a mesh and list its faces in another order show the colours on the right faces.
pub const MESHER_VERSION: u32 = 21;

pub struct MeshCache {
    dir: PathBuf,
    pub opts: MeshOptions,
}

#[derive(Debug)]
pub enum CacheError {
    Io(std::io::Error),
    Mesh(MeshError),
}

impl std::fmt::Display for CacheError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CacheError::Io(e) => write!(f, "io: {e}"),
            CacheError::Mesh(e) => write!(f, "mesh: {e}"),
        }
    }
}
impl std::error::Error for CacheError {}
impl From<std::io::Error> for CacheError {
    fn from(e: std::io::Error) -> Self {
        CacheError::Io(e)
    }
}

/// Result of a cache lookup.
pub struct Cached {
    pub mesh: Mesh,
    pub key: String,
    pub hit: bool,
    /// Coverage is only available when the model was (re)tessellated.
    pub coverage: Option<Coverage>,
    /// Provenance / completeness, also available on cache hits.
    pub meta: GlbMeta,
}

impl MeshCache {
    pub fn new(dir: impl Into<PathBuf>, opts: MeshOptions) -> std::io::Result<Self> {
        let dir = dir.into();
        std::fs::create_dir_all(&dir)?;
        Ok(MeshCache { dir, opts })
    }

    /// Cache key for file contents.
    pub fn key(&self, contents: &[u8]) -> String {
        let mut h = Sha256::new();
        h.update(contents);
        h.update(MESHER_VERSION.to_le_bytes());
        h.update(self.opts.rel_tolerance.to_le_bytes());
        h.update(self.opts.max_tolerance.to_le_bytes());
        h.finalize().iter().map(|b| format!("{b:02x}")).collect()
    }

    pub fn path_for(&self, key: &str) -> PathBuf {
        self.dir.join(format!("{key}.glb"))
    }

    /// Mesh for STEP `contents`, from the cache when possible.
    pub fn get_or_build(&self, contents: &[u8]) -> Result<Cached, CacheError> {
        let key = self.key(contents);
        let path = self.path_for(&key);
        if let Ok(data) = std::fs::read(&path) {
            if let (Some(mesh), Some(meta)) = (read_glb(&data), read_glb_meta(&data)) {
                return Ok(Cached {
                    mesh,
                    key,
                    hit: true,
                    coverage: None,
                    meta,
                });
            }
        }
        let text = String::from_utf8_lossy(contents);
        let (mesh, cov) = tessellate(&text, &self.opts).map_err(CacheError::Mesh)?;
        let meta = GlbMeta {
            source: "tr-3d".into(),
            faces: cov.faces,
            faces_failed: cov.faces_failed,
            bodies_boxed: cov.bodies_boxed,
            vet: cov.vet.tag().into(),
        };
        self.store(&key, &mesh, &meta)?;
        Ok(Cached {
            mesh,
            key,
            hit: false,
            coverage: Some(cov),
            meta,
        })
    }

    fn store(&self, key: &str, mesh: &Mesh, meta: &GlbMeta) -> std::io::Result<()> {
        // write atomically: temp file then rename
        let tmp = self.dir.join(format!("{key}.tmp{}", std::process::id()));
        std::fs::write(&tmp, write_glb_meta(mesh, meta))?;
        std::fs::rename(&tmp, self.path_for(key))
    }

    /// Replace the cache entry for STEP `contents` with a mesh produced by an
    /// external mesher (`source`, e.g. "freecad"). Later
    /// lookups of the same contents return it with `meta.source == source`.
    pub fn put_external(
        &self,
        contents: &[u8],
        mesh: &Mesh,
        source: &str,
    ) -> std::io::Result<String> {
        let key = self.key(contents);
        self.store(
            &key,
            mesh,
            &GlbMeta {
                source: source.into(),
                ..Default::default()
            },
        )?;
        Ok(key)
    }

    /// Cache key for a model known by a stable identity other than its bytes
    /// (an embedded model's stored checksum): lets the viewer skip reading and
    /// inflating the model stream on a hit. The identity is trusted – two
    /// different models under one alias get the first one's mesh.
    pub fn alias_key(&self, alias: &str) -> String {
        let mut h = Sha256::new();
        h.update(b"alias\0");
        h.update(alias.as_bytes());
        h.update(MESHER_VERSION.to_le_bytes());
        h.update(self.opts.rel_tolerance.to_le_bytes());
        h.update(self.opts.max_tolerance.to_le_bytes());
        h.finalize().iter().map(|b| format!("{b:02x}")).collect()
    }

    /// Mesh by `alias` (see [`MeshCache::alias_key`]); on a miss `load`
    /// supplies the STEP contents, which go through the content-keyed cache,
    /// and the alias entry is recorded. An empty alias always loads.
    pub fn get_or_build_aliased(
        &self,
        alias: &str,
        load: impl FnOnce() -> std::io::Result<Vec<u8>>,
    ) -> Result<Cached, CacheError> {
        if alias.is_empty() {
            return self.get_or_build(&load()?);
        }
        let akey = self.alias_key(alias);
        if let Ok(data) = std::fs::read(self.path_for(&akey)) {
            if let (Some(mesh), Some(meta)) = (read_glb(&data), read_glb_meta(&data)) {
                return Ok(Cached {
                    mesh,
                    key: akey,
                    hit: true,
                    coverage: None,
                    meta,
                });
            }
        }
        let r = self.get_or_build(&load()?)?;
        self.store(&akey, &r.mesh, &r.meta)?;
        Ok(r)
    }

    pub fn get_or_build_file(&self, step: &Path) -> Result<Cached, CacheError> {
        let data = std::fs::read(step)?;
        self.get_or_build(&data)
    }
}
