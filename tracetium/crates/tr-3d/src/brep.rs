//! Direct B-rep writer: emits STEP topology/geometry entities for solids that
//! are simple enough to construct without a CAD kernel (extruded profiles with
//! straight and circular segments, plus hand-built faces with B-spline
//! geometry for test models).

use crate::geom::{v3, Transform, V3};
use crate::p21::{Param, Part, Record, StepFile};
use std::f64::consts::PI;

/// Accumulates entity instances with sequential ids.
///
/// Two modes:
/// * **store** ([`Writer::new`]): records are kept in [`Writer::file`] and may
///   be edited after insertion (synthetic models, small parts);
/// * **stream** ([`Writer::streaming`]): every record is serialised the moment
///   it is added and only the text (or nothing, with an `io::Write` sink) is
///   kept – memory stays bounded by the caller's own data on huge exports.
///   Records cannot be edited after insertion; `file.entities` stays empty.
///
/// With [`Writer::share_geometry`] on, identical CARTESIAN_POINT / DIRECTION /
/// VECTOR instances are emitted once and shared (bounded cache).
pub struct Writer {
    pub file: StepFile,
    next: u64,
    stream: Option<Stream>,
    share: Option<ShareCache>,
}

struct Stream {
    buf: String,
    out: Option<Box<dyn std::io::Write + Send>>,
    entities: u64,
    bytes: u64,
    err: Option<std::io::Error>,
}

/// Bit-exact caches of small geometry entities.
#[derive(Default)]
struct ShareCache {
    points: crate::mask::FastMap<[u64; 3], u64>,
    dirs: crate::mask::FastMap<[u64; 3], u64>,
    vecs: crate::mask::FastMap<[u64; 2], u64>,
    hits: u64,
}

/// Entries per cache before it is cleared (keeps memory bounded on huge
/// exports; sharing is an optimisation only).
const SHARE_CAP: usize = 1 << 16;
/// Stream buffer size before it is written to the sink.
const STREAM_CHUNK: usize = 1 << 20;

/// Result of a finished streaming export.
#[derive(Debug, Default)]
pub struct StreamEnd {
    /// Whole file text when no sink was given, empty otherwise.
    pub text: String,
    pub entities: u64,
    pub bytes: u64,
    /// Geometry instances saved by sharing.
    pub shared: u64,
}

impl std::fmt::Debug for Writer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Writer")
            .field("next", &self.next)
            .field("streaming", &self.stream.is_some())
            .field("entities", &self.file.entities.len())
            .finish()
    }
}

impl Default for Writer {
    fn default() -> Self {
        Self::new()
    }
}

fn r(id: u64) -> Param {
    Param::Ref(id)
}
fn s(t: &str) -> Param {
    Param::text(t)
}
fn e(t: &str) -> Param {
    Param::Enum(t.into())
}
fn b(v: bool) -> Param {
    e(if v { "T" } else { "F" })
}
fn refs(ids: &[u64]) -> Param {
    Param::List(ids.iter().map(|&i| r(i)).collect())
}
fn reals(v: &[f64]) -> Param {
    Param::List(v.iter().map(|&x| Param::Real(x)).collect())
}

fn bits3(p: [f64; 3]) -> [u64; 3] {
    // +0.0 and -0.0 are the same coordinate
    let k = |x: f64| if x == 0.0 { 0 } else { x.to_bits() };
    [k(p[0]), k(p[1]), k(p[2])]
}

impl Writer {
    pub fn new() -> Self {
        Writer {
            file: StepFile::default(),
            next: 1,
            stream: None,
            share: None,
        }
    }
    /// Streaming writer: the Part 21 header and `DATA;` are written at once,
    /// every record follows as it is added. `out = None` collects the text
    /// (returned by [`Writer::finish_stream`]).
    pub fn streaming(header: &[Part], out: Option<Box<dyn std::io::Write + Send>>) -> Self {
        let mut buf = String::with_capacity(STREAM_CHUNK + 4096);
        buf.push_str("ISO-10303-21;\nHEADER;\n");
        for h in header {
            crate::p21::write_record(&Record::Simple(h.clone()), &mut buf);
            buf.push_str(";\n");
        }
        buf.push_str("ENDSEC;\nDATA;\n");
        Writer {
            file: StepFile::default(),
            next: 1,
            stream: Some(Stream {
                buf,
                out,
                entities: 0,
                bytes: 0,
                err: None,
            }),
            share: None,
        }
    }
    /// Turn sharing of identical points / directions / vectors on or off.
    pub fn share_geometry(&mut self, on: bool) {
        self.share = if on {
            Some(ShareCache::default())
        } else {
            None
        };
    }
    pub fn is_streaming(&self) -> bool {
        self.stream.is_some()
    }
    /// Entities emitted so far (both modes).
    pub fn entity_count(&self) -> u64 {
        match &self.stream {
            Some(st) => st.entities,
            None => self.file.entities.len() as u64,
        }
    }
    /// Close the DATA section and the exchange structure, flush the sink.
    pub fn finish_stream(mut self) -> std::io::Result<StreamEnd> {
        let shared = self.share.as_ref().map_or(0, |c| c.hits);
        let Some(mut st) = self.stream.take() else {
            return Err(std::io::Error::other("writer is not streaming"));
        };
        st.buf.push_str("ENDSEC;\nEND-ISO-10303-21;\n");
        if let Some(e) = st.err.take() {
            return Err(e);
        }
        let mut end = StreamEnd {
            text: String::new(),
            entities: st.entities,
            bytes: st.bytes + st.buf.len() as u64,
            shared,
        };
        match st.out.as_mut() {
            Some(o) => {
                o.write_all(st.buf.as_bytes())?;
                o.flush()?;
            }
            None => end.text = std::mem::take(&mut st.buf),
        }
        Ok(end)
    }
    fn emit(&mut self, id: u64, rec: Record) {
        match &mut self.stream {
            None => {
                self.file.entities.insert(id, rec);
            }
            Some(st) => {
                use std::fmt::Write as _;
                let _ = write!(st.buf, "#{id}=");
                crate::p21::write_record(&rec, &mut st.buf);
                st.buf.push_str(";\n");
                st.entities += 1;
                if st.buf.len() >= STREAM_CHUNK {
                    if let Some(o) = st.out.as_mut() {
                        if st.err.is_none() {
                            if let Err(e) = o.write_all(st.buf.as_bytes()) {
                                st.err = Some(e);
                            }
                        }
                        st.bytes += st.buf.len() as u64;
                        st.buf.clear();
                    }
                }
            }
        }
    }
    pub fn next_id(&self) -> u64 {
        self.next
    }
    /// Reserve `n` consecutive ids (used when merging foreign entity graphs).
    pub fn reserve(&mut self, n: u64) -> u64 {
        let st = self.next;
        self.next += n;
        st
    }
    pub fn insert(&mut self, id: u64, rec: Record) {
        self.emit(id, rec);
        if id >= self.next {
            self.next = id + 1;
        }
    }
    pub fn add(&mut self, rec: Record) -> u64 {
        let id = self.next;
        self.next += 1;
        self.emit(id, rec);
        id
    }
    pub fn simple(&mut self, name: &str, params: Vec<Param>) -> u64 {
        self.add(Record::simple(name, params))
    }
    /// Complex instance; leaves are sorted alphabetically as Part 21 requires.
    pub fn complex(&mut self, mut parts: Vec<(&str, Vec<Param>)>) -> u64 {
        parts.sort_by(|a, b| a.0.cmp(b.0));
        self.add(Record::Complex(
            parts
                .into_iter()
                .map(|(n, p)| Part {
                    name: n.into(),
                    params: p,
                })
                .collect(),
        ))
    }
    pub fn point(&mut self, p: V3) -> u64 {
        let key = bits3(p.arr());
        if let Some(c) = &mut self.share {
            if let Some(&id) = c.points.get(&key) {
                c.hits += 1;
                return id;
            }
        }
        let id = self.simple("CARTESIAN_POINT", vec![s(""), reals(&p.arr())]);
        self.remember(|c| &mut c.points, key, id);
        id
    }
    pub fn direction(&mut self, d: V3) -> u64 {
        let d = d.norm();
        // snap tiny noise so the output stays readable and exact for axis-aligned frames
        let c = |x: f64| if x.abs() < 1e-15 { 0.0 } else { x };
        let a = [c(d.x), c(d.y), c(d.z)];
        let key = bits3(a);
        if let Some(c) = &mut self.share {
            if let Some(&id) = c.dirs.get(&key) {
                c.hits += 1;
                return id;
            }
        }
        let id = self.simple("DIRECTION", vec![s(""), reals(&a)]);
        self.remember(|c| &mut c.dirs, key, id);
        id
    }
    /// VECTOR along `d` (normalised) with magnitude `len`.
    pub fn vector(&mut self, d: V3, len: f64) -> u64 {
        let dir = self.direction(d);
        let key = [dir, if len == 0.0 { 0 } else { len.to_bits() }];
        if let Some(c) = &mut self.share {
            if let Some(&id) = c.vecs.get(&key) {
                c.hits += 1;
                return id;
            }
        }
        let id = self.simple("VECTOR", vec![s(""), r(dir), Param::Real(len)]);
        self.remember(|c| &mut c.vecs, key, id);
        id
    }
    fn remember<K: std::hash::Hash + Eq>(
        &mut self,
        map: impl Fn(&mut ShareCache) -> &mut crate::mask::FastMap<K, u64>,
        key: K,
        id: u64,
    ) {
        if let Some(c) = &mut self.share {
            let m = map(c);
            if m.len() >= SHARE_CAP {
                m.clear();
            }
            m.insert(key, id);
        }
    }
    pub fn axis2(&mut self, origin: V3, axis: V3, ref_dir: V3) -> u64 {
        let p = self.point(origin);
        let a = self.direction(axis);
        let x = self.direction(ref_dir);
        self.simple("AXIS2_PLACEMENT_3D", vec![s(""), r(p), r(a), r(x)])
    }
    pub fn axis2_from(&mut self, t: &Transform) -> u64 {
        self.axis2(t.t, t.col(2), t.col(0))
    }

    /// Geometric representation context in millimetres / radians.
    pub fn context_mm(&mut self, uncertainty: f64) -> u64 {
        let mm = self.complex(vec![
            ("LENGTH_UNIT", vec![]),
            ("NAMED_UNIT", vec![Param::Derived]),
            ("SI_UNIT", vec![e("MILLI"), e("METRE")]),
        ]);
        let rad = self.complex(vec![
            ("NAMED_UNIT", vec![Param::Derived]),
            ("PLANE_ANGLE_UNIT", vec![]),
            ("SI_UNIT", vec![Param::Unset, e("RADIAN")]),
        ]);
        let sr = self.complex(vec![
            ("NAMED_UNIT", vec![Param::Derived]),
            ("SI_UNIT", vec![Param::Unset, e("STERADIAN")]),
            ("SOLID_ANGLE_UNIT", vec![]),
        ]);
        let unc = self.simple(
            "UNCERTAINTY_MEASURE_WITH_UNIT",
            vec![
                Param::Typed("LENGTH_MEASURE".into(), Box::new(Param::Real(uncertainty))),
                r(mm),
                s("distance_accuracy_value"),
                s("confusion accuracy"),
            ],
        );
        self.complex(vec![
            ("GEOMETRIC_REPRESENTATION_CONTEXT", vec![Param::Int(3)]),
            ("GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT", vec![refs(&[unc])]),
            ("GLOBAL_UNIT_ASSIGNED_CONTEXT", vec![refs(&[mm, rad, sr])]),
            (
                "REPRESENTATION_CONTEXT",
                vec![s("Context #1"), s("3D Context with UNIT and UNCERTAINTY")],
            ),
        ])
    }

    /// APPLICATION_CONTEXT + protocol definition; returns the application context id.
    pub fn application_context(&mut self) -> u64 {
        let ac = self.simple(
            "APPLICATION_CONTEXT",
            vec![s("core data for automotive mechanical design processes")],
        );
        self.simple(
            "APPLICATION_PROTOCOL_DEFINITION",
            vec![
                s("international standard"),
                s("automotive_design"),
                Param::Int(2000),
                r(ac),
            ],
        );
        ac
    }

    /// PRODUCT … PRODUCT_DEFINITION chain plus shape definition for `rep`.
    /// Returns the PRODUCT_DEFINITION id.
    pub fn product(&mut self, app_ctx: u64, id: &str, name: &str, rep: u64, category: &str) -> u64 {
        let pc = self.simple("PRODUCT_CONTEXT", vec![s(""), r(app_ctx), s("mechanical")]);
        let p = self.simple("PRODUCT", vec![s(id), s(name), s(""), refs(&[pc])]);
        self.simple(
            "PRODUCT_RELATED_PRODUCT_CATEGORY",
            vec![s(category), Param::Unset, refs(&[p])],
        );
        let pdf = self.simple("PRODUCT_DEFINITION_FORMATION", vec![s(""), s(""), r(p)]);
        let pdc = self.simple(
            "PRODUCT_DEFINITION_CONTEXT",
            vec![s("part definition"), r(app_ctx), s("design")],
        );
        let pd = self.simple(
            "PRODUCT_DEFINITION",
            vec![s("design"), s(""), r(pdf), r(pdc)],
        );
        let pds = self.simple("PRODUCT_DEFINITION_SHAPE", vec![s(""), s(""), r(pd)]);
        self.simple("SHAPE_DEFINITION_REPRESENTATION", vec![r(pds), r(rep)]);
        pd
    }

    /// Attach an RGB surface colour to a representation item (solid).
    pub fn color(&mut self, item: u64, rgb: [f64; 3]) -> u64 {
        let col = self.simple(
            "COLOUR_RGB",
            vec![
                s(""),
                Param::Real(rgb[0]),
                Param::Real(rgb[1]),
                Param::Real(rgb[2]),
            ],
        );
        let fasc = self.simple("FILL_AREA_STYLE_COLOUR", vec![s(""), r(col)]);
        let fas = self.simple("FILL_AREA_STYLE", vec![s(""), refs(&[fasc])]);
        let ssfa = self.simple("SURFACE_STYLE_FILL_AREA", vec![r(fas)]);
        let sss = self.simple("SURFACE_SIDE_STYLE", vec![s(""), refs(&[ssfa])]);
        let ssu = self.simple("SURFACE_STYLE_USAGE", vec![e("BOTH"), r(sss)]);
        let psa = self.simple("PRESENTATION_STYLE_ASSIGNMENT", vec![refs(&[ssu])]);
        self.simple("STYLED_ITEM", vec![s("color"), refs(&[psa]), r(item)])
    }
}

/// Curve geometry of an edge (in the builder's local frame).
#[derive(Clone, Debug)]
pub enum Curve {
    Line,
    /// Circle; edge runs counter-clockwise about `axis` from start to end vertex.
    /// `xdir` is the parametrisation origin (angle 0); keep it away from the arc
    /// (e.g. opposite its midpoint) so no parameter seam falls inside the edge.
    Circle {
        center: V3,
        axis: V3,
        xdir: V3,
        radius: f64,
    },
    /// Non-rational B-spline with clamped knot vector given as (knots, multiplicities).
    BSpline {
        degree: i64,
        ctrl: Vec<V3>,
        knots: Vec<f64>,
        mults: Vec<i64>,
    },
}

/// Surface geometry of a face (in the builder's local frame).
#[derive(Clone, Debug)]
pub enum Surface {
    Plane {
        origin: V3,
        normal: V3,
        xdir: V3,
    },
    Cylinder {
        origin: V3,
        axis: V3,
        xdir: V3,
        radius: f64,
    },
    /// Cone with `radius` at `origin`, opening along `axis` by `semi_angle` (radians).
    Cone {
        origin: V3,
        axis: V3,
        xdir: V3,
        radius: f64,
        semi_angle: f64,
    },
    /// ctrl[u][v]
    BSpline {
        du: i64,
        dv: i64,
        ctrl: Vec<Vec<V3>>,
        uknots: Vec<f64>,
        umults: Vec<i64>,
        vknots: Vec<f64>,
        vmults: Vec<i64>,
    },
}

/// Builds one closed shell / manifold solid, emitting entities as it goes.
pub struct SolidBuilder<'w> {
    pub w: &'w mut Writer,
    pub frame: Transform,
    pts: Vec<V3>,
    vids: Vec<u64>,
    edges: Vec<u64>,
    faces: Vec<u64>,
}

impl<'w> SolidBuilder<'w> {
    pub fn new(w: &'w mut Writer, frame: Transform) -> Self {
        SolidBuilder {
            w,
            frame,
            pts: vec![],
            vids: vec![],
            edges: vec![],
            faces: vec![],
        }
    }
    pub fn vertex(&mut self, p: V3) -> usize {
        let pp = self.w.point(self.frame.apply(p));
        let v = self.w.simple("VERTEX_POINT", vec![s(""), r(pp)]);
        self.pts.push(p);
        self.vids.push(v);
        self.vids.len() - 1
    }
    pub fn edge(&mut self, a: usize, bb: usize, c: &Curve) -> usize {
        let (pa, pb) = (self.pts[a], self.pts[bb]);
        let f = self.frame;
        let geom = match c {
            Curve::Line => {
                let d = pb - pa;
                let p = self.w.point(f.apply(pa));
                let vec = self.w.vector(f.apply_vec(d), d.len());
                self.w.simple("LINE", vec![s(""), r(p), r(vec)])
            }
            Curve::Circle {
                center,
                axis,
                xdir,
                radius,
            } => {
                let ax = self
                    .w
                    .axis2(f.apply(*center), f.apply_vec(*axis), f.apply_vec(*xdir));
                self.w
                    .simple("CIRCLE", vec![s(""), r(ax), Param::Real(*radius)])
            }
            Curve::BSpline {
                degree,
                ctrl,
                knots,
                mults,
            } => {
                let ps: Vec<u64> = ctrl.iter().map(|p| self.w.point(f.apply(*p))).collect();
                self.w.simple(
                    "B_SPLINE_CURVE_WITH_KNOTS",
                    vec![
                        s(""),
                        Param::Int(*degree),
                        refs(&ps),
                        e("UNSPECIFIED"),
                        b(false),
                        b(false),
                        Param::List(mults.iter().map(|&m| Param::Int(m)).collect()),
                        reals(knots),
                        e("UNSPECIFIED"),
                    ],
                )
            }
        };
        let ec = self.w.simple(
            "EDGE_CURVE",
            vec![s(""), r(self.vids[a]), r(self.vids[bb]), r(geom), b(true)],
        );
        self.edges.push(ec);
        self.edges.len() - 1
    }
    /// Add a face. `loops[0]` is the outer bound; each loop lists (edge, forward?).
    pub fn face(&mut self, surf: &Surface, same_sense: bool, loops: &[Vec<(usize, bool)>]) {
        let f = self.frame;
        let sid = match surf {
            Surface::Plane {
                origin,
                normal,
                xdir,
            } => {
                let ax = self
                    .w
                    .axis2(f.apply(*origin), f.apply_vec(*normal), f.apply_vec(*xdir));
                self.w.simple("PLANE", vec![s(""), r(ax)])
            }
            Surface::Cylinder {
                origin,
                axis,
                xdir,
                radius,
            } => {
                let ax = self
                    .w
                    .axis2(f.apply(*origin), f.apply_vec(*axis), f.apply_vec(*xdir));
                self.w.simple(
                    "CYLINDRICAL_SURFACE",
                    vec![s(""), r(ax), Param::Real(*radius)],
                )
            }
            Surface::Cone {
                origin,
                axis,
                xdir,
                radius,
                semi_angle,
            } => {
                let ax = self
                    .w
                    .axis2(f.apply(*origin), f.apply_vec(*axis), f.apply_vec(*xdir));
                self.w.simple(
                    "CONICAL_SURFACE",
                    vec![s(""), r(ax), Param::Real(*radius), Param::Real(*semi_angle)],
                )
            }
            Surface::BSpline {
                du,
                dv,
                ctrl,
                uknots,
                umults,
                vknots,
                vmults,
            } => {
                let rows: Vec<Param> = ctrl
                    .iter()
                    .map(|row| {
                        refs(
                            &row.iter()
                                .map(|p| self.w.point(f.apply(*p)))
                                .collect::<Vec<_>>(),
                        )
                    })
                    .collect();
                let ints = |v: &[i64]| Param::List(v.iter().map(|&m| Param::Int(m)).collect());
                self.w.simple(
                    "B_SPLINE_SURFACE_WITH_KNOTS",
                    vec![
                        s(""),
                        Param::Int(*du),
                        Param::Int(*dv),
                        Param::List(rows),
                        e("UNSPECIFIED"),
                        b(false),
                        b(false),
                        b(false),
                        ints(umults),
                        ints(vmults),
                        reals(uknots),
                        reals(vknots),
                        e("UNSPECIFIED"),
                    ],
                )
            }
        };
        let mut bounds = vec![];
        for (i, lp) in loops.iter().enumerate() {
            let oes: Vec<u64> = lp
                .iter()
                .map(|&(ei, fwd)| {
                    self.w.simple(
                        "ORIENTED_EDGE",
                        vec![
                            s(""),
                            Param::Derived,
                            Param::Derived,
                            r(self.edges[ei]),
                            b(fwd),
                        ],
                    )
                })
                .collect();
            let el = self.w.simple("EDGE_LOOP", vec![s(""), refs(&oes)]);
            let kind = if i == 0 {
                "FACE_OUTER_BOUND"
            } else {
                "FACE_BOUND"
            };
            bounds.push(self.w.simple(kind, vec![s(""), r(el), b(true)]));
        }
        let fid = self.w.simple(
            "ADVANCED_FACE",
            vec![s(""), refs(&bounds), r(sid), b(same_sense)],
        );
        self.faces.push(fid);
    }
    /// Close the shell and return the MANIFOLD_SOLID_BREP id.
    pub fn finish(self, name: &str) -> u64 {
        let sh = self
            .w
            .simple("CLOSED_SHELL", vec![s(""), refs(&self.faces)]);
        self.w.simple("MANIFOLD_SOLID_BREP", vec![s(name), r(sh)])
    }
}

/// A 2D profile segment: starts at `start`, ends at the next segment's start.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Seg {
    Line {
        start: [f64; 2],
    },
    /// Circular arc around `center`, counter-clockwise if `ccw`.
    Arc {
        start: [f64; 2],
        center: [f64; 2],
        ccw: bool,
    },
}

impl Seg {
    pub fn start(&self) -> [f64; 2] {
        match *self {
            Seg::Line { start } | Seg::Arc { start, .. } => start,
        }
    }
}

/// Closed loop of segments.
pub type Profile = Vec<Seg>;

pub(crate) fn arc_sweep(st: [f64; 2], en: [f64; 2], c: [f64; 2], ccw: bool) -> (f64, f64) {
    let a0 = (st[1] - c[1]).atan2(st[0] - c[0]);
    let a1 = (en[1] - c[1]).atan2(en[0] - c[0]);
    let mut d = a1 - a0;
    if ccw {
        while d <= 1e-12 {
            d += 2.0 * PI;
        }
    } else {
        while d >= -1e-12 {
            d -= 2.0 * PI;
        }
    }
    (a0, d)
}

/// Direction opposite the arc midpoint: used as angle 0 of circles and
/// cylinders so the parametrisation seam never falls inside an arc edge/face.
fn seam_dir(st: [f64; 2], en: [f64; 2], c: [f64; 2], ccw: bool) -> V3 {
    let (a0, d) = arc_sweep(st, en, c, ccw);
    let am = a0 + d * 0.5;
    v3(-am.cos(), -am.sin(), 0.0)
}

/// Polygonal approximation (for area / orientation / tests).
pub fn polygonize(p: &Profile, per_arc: usize) -> Vec<[f64; 2]> {
    let mut out = vec![];
    for (i, sg) in p.iter().enumerate() {
        let en = p[(i + 1) % p.len()].start();
        match *sg {
            Seg::Line { start } => out.push(start),
            Seg::Arc { start, center, ccw } => {
                let (a0, d) = arc_sweep(start, en, center, ccw);
                let rad = ((start[0] - center[0]).powi(2) + (start[1] - center[1]).powi(2)).sqrt();
                for k in 0..per_arc {
                    let a = a0 + d * k as f64 / per_arc as f64;
                    out.push([center[0] + rad * a.cos(), center[1] + rad * a.sin()]);
                }
            }
        }
    }
    out
}

/// Signed area (positive = counter-clockwise).
/// Exact for circular arcs: shoelace over the segment end points plus the
/// circular segment between each arc and its chord (`r²/2 · (d − sin d)` for a
/// signed sweep `d`).
pub fn signed_area(p: &Profile) -> f64 {
    let n = p.len();
    let mut a = 0.0;
    for (i, sg) in p.iter().enumerate() {
        let st = sg.start();
        let en = p[(i + 1) % n].start();
        a += st[0] * en[1] - en[0] * st[1];
        if let Seg::Arc { center, ccw, .. } = *sg {
            let r2 = (st[0] - center[0]).powi(2) + (st[1] - center[1]).powi(2);
            let (_, d) = arc_sweep(st, en, center, ccw);
            a += r2 * (d - d.sin());
        }
    }
    a * 0.5
}

/// Reverse traversal direction of a profile.
pub fn reverse(p: &Profile) -> Profile {
    let n = p.len();
    (0..n)
        .rev()
        .map(|i| {
            let en = p[(i + 1) % n].start();
            match p[i] {
                Seg::Line { .. } => Seg::Line { start: en },
                Seg::Arc { center, ccw, .. } => Seg::Arc {
                    start: en,
                    center,
                    ccw: !ccw,
                },
            }
        })
        .collect()
}

/// Drop zero-length segments (e.g. the straight sides of a stadium built
/// with [`rounded_rect`] whose radius is half the height).
pub fn dedup(p: &Profile) -> Profile {
    let n = p.len();
    let mut out: Profile = (0..n)
        .filter(|&i| {
            let (a, b) = (p[i].start(), p[(i + 1) % n].start());
            (a[0] - b[0]).hypot(a[1] - b[1]) > 1e-9
        })
        .map(|i| p[i])
        .collect();
    if out.is_empty() {
        out = p.clone();
    }
    out
}

pub fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Profile {
    polygon(&[[x0, y0], [x1, y0], [x1, y1], [x0, y1]])
}
pub fn polygon(pts: &[[f64; 2]]) -> Profile {
    pts.iter().map(|&p| Seg::Line { start: p }).collect()
}
/// Full circle as two half arcs (counter-clockwise).
pub fn circle(c: [f64; 2], radius: f64) -> Profile {
    vec![
        Seg::Arc {
            start: [c[0] + radius, c[1]],
            center: c,
            ccw: true,
        },
        Seg::Arc {
            start: [c[0] - radius, c[1]],
            center: c,
            ccw: true,
        },
    ]
}
/// Oblong slot (stadium) from centre `a` to centre `b` with the given width.
pub fn slot(a: [f64; 2], b: [f64; 2], width: f64) -> Profile {
    let r = width * 0.5;
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l = dx.hypot(dy);
    if l < 1e-9 {
        return circle(a, r);
    }
    let (nx, ny) = (-dy / l * r, dx / l * r); // left normal × r
    vec![
        Seg::Line {
            start: [a[0] - nx, a[1] - ny],
        },
        Seg::Arc {
            start: [b[0] - nx, b[1] - ny],
            center: b,
            ccw: true,
        },
        Seg::Line {
            start: [b[0] + nx, b[1] + ny],
        },
        Seg::Arc {
            start: [a[0] + nx, a[1] + ny],
            center: a,
            ccw: true,
        },
    ]
}

/// Rectangle with corner fillets of radius `rad` (counter-clockwise).
pub fn rounded_rect(x0: f64, y0: f64, x1: f64, y1: f64, rad: f64) -> Profile {
    if rad <= 0.0 {
        return rect(x0, y0, x1, y1);
    }
    vec![
        Seg::Line {
            start: [x0 + rad, y0],
        },
        Seg::Arc {
            start: [x1 - rad, y0],
            center: [x1 - rad, y0 + rad],
            ccw: true,
        },
        Seg::Line {
            start: [x1, y0 + rad],
        },
        Seg::Arc {
            start: [x1, y1 - rad],
            center: [x1 - rad, y1 - rad],
            ccw: true,
        },
        Seg::Line {
            start: [x1 - rad, y1],
        },
        Seg::Arc {
            start: [x0 + rad, y1],
            center: [x0 + rad, y1 - rad],
            ccw: true,
        },
        Seg::Line {
            start: [x0, y1 - rad],
        },
        Seg::Arc {
            start: [x0, y0 + rad],
            center: [x0 + rad, y0 + rad],
            ccw: true,
        },
    ]
}
/// Rectangle with 45° corner chamfers of size `c`.
pub fn chamfered_rect(x0: f64, y0: f64, x1: f64, y1: f64, c: f64) -> Profile {
    polygon(&[
        [x0 + c, y0],
        [x1 - c, y0],
        [x1, y0 + c],
        [x1, y1 - c],
        [x1 - c, y1],
        [x0 + c, y1],
        [x0, y1 - c],
        [x0, y0 + c],
    ])
}

/// Extrude a profile with holes along local +Z from `z0` to `z1` and emit a
/// MANIFOLD_SOLID_BREP. `loops[0]` is the outer boundary; further loops are
/// through-cutouts. Orientation of the input loops does not matter.
pub fn extrude(
    w: &mut Writer,
    frame: Transform,
    loops: &[Profile],
    z0: f64,
    z1: f64,
    name: &str,
) -> u64 {
    assert!(z1 > z0, "extrusion height must be positive");
    let mut sb = SolidBuilder::new(w, frame);
    // normalise orientation: outer CCW, inner CW (material always on the left)
    let loops: Vec<Profile> = loops
        .iter()
        .map(dedup)
        .enumerate()
        .map(|(i, l)| {
            let ccw = signed_area(&l) > 0.0;
            if (i == 0) == ccw {
                l
            } else {
                reverse(&l)
            }
        })
        .collect();
    let mut top_loops = vec![];
    let mut bot_loops = vec![];
    struct Side {
        seg: Seg,
        en: [f64; 2],
        eb: usize,
        et: usize,
        ev0: usize,
        ev1: usize,
    }
    let mut sides = vec![];
    for l in &loops {
        let n = l.len();
        let vb: Vec<usize> = l
            .iter()
            .map(|sg| sb.vertex(v3(sg.start()[0], sg.start()[1], z0)))
            .collect();
        let vt: Vec<usize> = l
            .iter()
            .map(|sg| sb.vertex(v3(sg.start()[0], sg.start()[1], z1)))
            .collect();
        let ev: Vec<usize> = (0..n)
            .map(|i| sb.edge(vb[i], vt[i], &Curve::Line))
            .collect();
        let mut eb = vec![];
        let mut et = vec![];
        for i in 0..n {
            let j = (i + 1) % n;
            let (cb, ct) = match l[i] {
                Seg::Line { .. } => (Curve::Line, Curve::Line),
                Seg::Arc { start, center, ccw } => {
                    let rad =
                        ((start[0] - center[0]).powi(2) + (start[1] - center[1]).powi(2)).sqrt();
                    let ax = if ccw { V3::Z } else { -V3::Z };
                    let xd = seam_dir(start, l[j].start(), center, ccw);
                    (
                        Curve::Circle {
                            center: v3(center[0], center[1], z0),
                            axis: ax,
                            xdir: xd,
                            radius: rad,
                        },
                        Curve::Circle {
                            center: v3(center[0], center[1], z1),
                            axis: ax,
                            xdir: xd,
                            radius: rad,
                        },
                    )
                }
            };
            eb.push(sb.edge(vb[i], vb[j], &cb));
            et.push(sb.edge(vt[i], vt[j], &ct));
        }
        top_loops.push(et.iter().map(|&e| (e, true)).collect::<Vec<_>>());
        bot_loops.push(eb.iter().rev().map(|&e| (e, false)).collect::<Vec<_>>());
        for i in 0..n {
            sides.push(Side {
                seg: l[i],
                en: l[(i + 1) % n].start(),
                eb: eb[i],
                et: et[i],
                ev0: ev[i],
                ev1: ev[(i + 1) % n],
            });
        }
    }
    sb.face(
        &Surface::Plane {
            origin: v3(0.0, 0.0, z1),
            normal: V3::Z,
            xdir: V3::X,
        },
        true,
        &top_loops,
    );
    sb.face(
        &Surface::Plane {
            origin: v3(0.0, 0.0, z0),
            normal: -V3::Z,
            xdir: V3::X,
        },
        true,
        &bot_loops,
    );
    for sd in sides {
        let lp = vec![
            (sd.eb, true),
            (sd.ev1, true),
            (sd.et, false),
            (sd.ev0, false),
        ];
        match sd.seg {
            Seg::Line { start } => {
                let d = v3(sd.en[0] - start[0], sd.en[1] - start[1], 0.0).norm();
                let nrm = d.cross(V3::Z);
                sb.face(
                    &Surface::Plane {
                        origin: v3(start[0], start[1], z0),
                        normal: nrm,
                        xdir: d,
                    },
                    true,
                    &[lp],
                );
            }
            Seg::Arc { start, center, ccw } => {
                let rad = ((start[0] - center[0]).powi(2) + (start[1] - center[1]).powi(2)).sqrt();
                let xd = seam_dir(start, sd.en, center, ccw);
                sb.face(
                    &Surface::Cylinder {
                        origin: v3(center[0], center[1], z0),
                        axis: V3::Z,
                        xdir: xd,
                        radius: rad,
                    },
                    ccw,
                    &[lp],
                );
            }
        }
    }
    sb.finish(name)
}

/// Exact enclosed volume of an extrusion (for tests): area × height.
pub fn extrusion_volume(loops: &[Profile], h: f64) -> f64 {
    let mut a = signed_area(&loops[0]).abs();
    for l in &loops[1..] {
        a -= signed_area(l).abs();
    }
    a * h
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn slot_area() {
        let s = slot([0.0, 0.0], [3.0, 4.0], 1.0);
        assert!((signed_area(&s) - (5.0 + PI * 0.25)).abs() < 1e-3);
    }

    #[test]
    fn orientation_helpers() {
        let c = circle([0.0, 0.0], 1.0);
        assert!((signed_area(&c) - PI).abs() < 0.01);
        assert!((signed_area(&reverse(&c)) + PI).abs() < 0.01);
        let rr = rounded_rect(0.0, 0.0, 4.0, 2.0, 0.5);
        let exact = 8.0 - (4.0 - PI) * 0.25;
        assert!((signed_area(&rr) - exact).abs() < 1e-3);
        assert!((signed_area(&reverse(&rr)) + exact).abs() < 1e-3);
    }
}
