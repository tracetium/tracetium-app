//! Colour styles on single faces of a solid.

use tr_3d::mesh::{tessellate, MeshOptions};
use tr_3d::synth;

/// Add a colour style to a representation item of a STEP text.
fn styled(text: &str, item: u64, rgb: [f32; 3], first_id: u64) -> String {
    let n = |k: u64| first_id + k;
    let [r, g, b] = rgb;
    let add = format!(
        "#{}=COLOUR_RGB('',{r:?},{g:?},{b:?});#{}=FILL_AREA_STYLE_COLOUR('',#{});#{}=FILL_AREA_STYLE('',(#{}));\
#{}=SURFACE_STYLE_FILL_AREA(#{});#{}=SURFACE_SIDE_STYLE('',(#{}));#{}=SURFACE_STYLE_USAGE(.BOTH.,#{});\
#{}=PRESENTATION_STYLE_ASSIGNMENT((#{}));#{}=STYLED_ITEM('color',(#{}),#{item});\n",
        n(0), n(1), n(0), n(2), n(1), n(3), n(2), n(4), n(3), n(5), n(4), n(6), n(5), n(7), n(6)
    );
    let end = text.rfind("ENDSEC;").unwrap();
    format!("{}{add}{}", &text[..end], &text[end..])
}

/// Part libraries often hold one fused solid whose faces carry the colours
/// (black body, tin leads): every face shows its own, the rest the body's.
#[test]
fn styled_faces_keep_their_own_colour() {
    let plain = synth::box_part(4.0, 3.0, 2.0);
    let ids = |name: &str| -> Vec<u64> {
        let of_kind = plain.entities.iter().filter(|(_, r)| r.is(name));
        of_kind.map(|(id, _)| *id).collect()
    };
    let (solids, faces) = (ids("MANIFOLD_SOLID_BREP"), ids("ADVANCED_FACE"));
    assert_eq!((solids.len(), faces.len()), (1, 6));
    let body = tr_3d::style::item_colours(&plain)[&solids[0]];
    let mut text = plain.to_string();
    // the last face stays without a style of its own
    let own = |k: usize| [0.0, 0.0, (k + 1) as f32 / 8.0];
    for (k, &face) in faces[..5].iter().enumerate() {
        text = styled(&text, face, own(k), 910_000 + 100 * k as u64);
    }
    for own_only in [false, true] {
        let opts = MeshOptions {
            own_only,
            ..MeshOptions::default()
        };
        let (m, cov) = tessellate(&text, &opts).unwrap();
        assert_eq!(cov.faces_failed, 0, "{}", cov.report());
        assert_eq!(m.colors.len(), m.positions.len());
        for (k, &face) in faces.iter().enumerate() {
            let want = if k < 5 { own(k) } else { body };
            let (lo, hi) = tr_3d::mesh::points_bbox(&plain, face).unwrap();
            let at: Vec<[f32; 3]> = (0..m.positions.len())
                .filter(|&i| m.colors[i] == want)
                .map(|i| m.positions[i])
                .collect();
            assert!(at.len() >= 4, "face {k}: {} vertices", at.len());
            for a in 0..3 {
                let min = at.iter().map(|p| p[a]).fold(f32::MAX, f32::min);
                let max = at.iter().map(|p| p[a]).fold(f32::MIN, f32::max);
                assert!((f64::from(min) - lo[a]).abs() < 1e-5, "face {k} axis {a}");
                assert!((f64::from(max) - hi[a]).abs() < 1e-5, "face {k} axis {a}");
            }
        }
    }
}

#[test]
fn styled_faces_of_a_faceted_solid() {
    let text = "ISO-10303-21;HEADER;FILE_DESCRIPTION((''),'2;1');FILE_NAME('','',(''),(''),'','','');FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));ENDSEC;DATA;\
#1=CARTESIAN_POINT('',(0.,0.,0.));#2=CARTESIAN_POINT('',(1.,0.,0.));#3=CARTESIAN_POINT('',(0.,1.,0.));#4=CARTESIAN_POINT('',(0.,0.,1.));\
#5=POLY_LOOP('',(#1,#3,#2));#6=POLY_LOOP('',(#1,#2,#4));#7=POLY_LOOP('',(#2,#3,#4));#8=POLY_LOOP('',(#3,#1,#4));\
#9=FACE_OUTER_BOUND('',#5,.T.);#10=FACE_OUTER_BOUND('',#6,.T.);#11=FACE_OUTER_BOUND('',#7,.T.);#12=FACE_OUTER_BOUND('',#8,.T.);\
#13=FACE('',(#9));#14=FACE('',(#10));#15=FACE('',(#11));#16=FACE('',(#12));#17=CLOSED_SHELL('',(#13,#14,#15,#16));#18=FACETED_BREP('',#17);\
ENDSEC;END-ISO-10303-21;";
    let red = [1.0, 0.0, 0.0];
    let (m, _) = tessellate(&styled(text, 13, red, 100), &MeshOptions::default()).unwrap();
    let coloured: Vec<_> = (0..m.positions.len())
        .filter(|&i| m.colors[i] == red)
        .map(|i| m.positions[i])
        .collect();
    assert_eq!(coloured.len(), 3);
    assert!(coloured.iter().all(|p| p[2] == 0.0), "{coloured:?}");
}

/// Two solids over the same faces share one mesh even when their shells list
/// the faces in a different order: every face still shows its own colour.
#[test]
fn shared_mesh_with_the_faces_in_another_order() {
    let text = "ISO-10303-21;HEADER;FILE_DESCRIPTION((''),'2;1');FILE_NAME('','',(''),(''),'','','');FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));ENDSEC;DATA;\
#1=CARTESIAN_POINT('',(0.,0.,0.));#2=CARTESIAN_POINT('',(1.,0.,0.));#3=CARTESIAN_POINT('',(0.,1.,0.));#4=CARTESIAN_POINT('',(0.,0.,1.));\
#5=POLY_LOOP('',(#1,#3,#2));#6=POLY_LOOP('',(#1,#2,#4));#7=POLY_LOOP('',(#2,#3,#4));#8=POLY_LOOP('',(#3,#1,#4));\
#9=FACE_OUTER_BOUND('',#5,.T.);#10=FACE_OUTER_BOUND('',#6,.T.);#11=FACE_OUTER_BOUND('',#7,.T.);#12=FACE_OUTER_BOUND('',#8,.T.);\
#13=FACE('',(#9));#14=FACE('',(#10));#15=FACE('',(#11));#16=FACE('',(#12));\
#17=CLOSED_SHELL('',(#13,#14,#15,#16));#18=FACETED_BREP('',#17);#19=CLOSED_SHELL('',(#16,#15,#14,#13));#20=FACETED_BREP('',#19);\
ENDSEC;END-ISO-10303-21;";
    let red = [1.0, 0.0, 0.0];
    let (m, cov) = tessellate(&styled(text, 13, red, 100), &MeshOptions::default()).unwrap();
    assert_eq!(cov.bodies, 2);
    let coloured: Vec<_> = (0..m.positions.len())
        .filter(|&i| m.colors[i] == red)
        .map(|i| m.positions[i])
        .collect();
    assert_eq!(coloured.len(), 6);
    assert!(coloured.iter().all(|p| p[2] == 0.0), "{coloured:?}");
}
