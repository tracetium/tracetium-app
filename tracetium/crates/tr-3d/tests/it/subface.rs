//! SUBFACE / CONNECTED_FACE_SUB_SET topology is lowered and meshes like the
//! original faces.
use tr_3d::mesh::{tessellate, MeshOptions};
use tr_3d::synth;

#[test]
fn subfaces_mesh_like_their_faces() {
    for (name, src) in [
        ("box", synth::box_part(3.0, 2.0, 1.0)),
        ("cylinder", synth::cylinder_part(1.0, 2.0)),
        ("soic8", synth::soic(8)),
    ] {
        let sub = synth::with_subfaces(&src);
        let st = sub.to_string();
        assert!(st.contains("SUBFACE(") && st.contains("ORIENTED_FACE("));
        let syn = tr_3d::check::check_syntax(&st);
        assert!(syn.ok(), "{name}: {:?}", syn.errors);
        for own_only in [false, true] {
            let o = MeshOptions {
                own_only,
                ..MeshOptions::with_tolerance(0.001, 0.01)
            };
            let (m0, c0) = tessellate(&src.to_string(), &o).unwrap();
            let (m1, c1) = tessellate(&st, &o).unwrap();
            assert_eq!(c1.subfaces[1], 0, "{name}");
            assert!(c1.subfaces[0] > 0);
            assert_eq!(
                (c1.faces, c1.faces_failed, c1.bodies_boxed),
                (c0.faces, 0, 0),
                "{name} own {own_only}: {}",
                c1.report()
            );
            assert_eq!(m1.open_edges(), 0, "{name}");
            let (v0, v1) = (m0.volume(), m1.volume());
            assert!(
                (v0 - v1).abs() <= 1e-9 * v0.abs() && v1 > 0.0,
                "{name} own {own_only}: volume {v0} vs {v1}"
            );
            assert!(c1.unsupported().is_empty(), "{:?}", c1.unsupported());
        }
    }
}
