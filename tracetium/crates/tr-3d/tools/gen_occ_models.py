"""Generate synthetic STEP models with OpenCascade (cadquery-ocp wheel) for
coverage tests of the truck mesh path. Only public API calls; output is
synthetic geometry (no third-party design data).

Usage: python3 -I gen_occ_models.py <out_dir>
"""
import sys, os
from OCP.BRepPrimAPI import (BRepPrimAPI_MakeBox, BRepPrimAPI_MakeCylinder, BRepPrimAPI_MakeSphere,
                             BRepPrimAPI_MakeTorus, BRepPrimAPI_MakeCone, BRepPrimAPI_MakeRevol)
from OCP.BRepFilletAPI import BRepFilletAPI_MakeFillet, BRepFilletAPI_MakeChamfer
from OCP.BRepAlgoAPI import BRepAlgoAPI_Cut, BRepAlgoAPI_Fuse
from OCP.BRepOffsetAPI import BRepOffsetAPI_ThruSections
from OCP.BRepBuilderAPI import (BRepBuilderAPI_MakePolygon, BRepBuilderAPI_MakeFace, BRepBuilderAPI_Transform,
                                BRepBuilderAPI_MakeWire, BRepBuilderAPI_MakeEdge)
from OCP.TopExp import TopExp_Explorer
from OCP.TopAbs import TopAbs_EDGE
from OCP.TopoDS import TopoDS
from OCP.gp import gp_Pnt, gp_Ax2, gp_Dir, gp_Ax1, gp_Trsf, gp_Vec, gp_Circ
from OCP.collections import Array1_gp_Pnt as TColgp_Array1OfPnt
from OCP.GeomAPI import GeomAPI_PointsToBSpline
from OCP.BRepPrimAPI import BRepPrimAPI_MakePrism
from OCP.STEPControl import STEPControl_Writer, STEPControl_AsIs
from OCP.Interface import Interface_Static
from OCP.STEPCAFControl import STEPCAFControl_Writer
from OCP.TDocStd import TDocStd_Document
from OCP.TCollection import TCollection_ExtendedString
from OCP.XCAFDoc import XCAFDoc_DocumentTool, XCAFDoc_ColorType
from OCP.Quantity import Quantity_Color, Quantity_TOC_RGB
from OCP.TopLoc import TopLoc_Location


def write(shape, path, schema="AP214IS", unit="MM"):
    Interface_Static.SetCVal_s("write.step.schema", schema)
    Interface_Static.SetCVal_s("write.step.unit", unit)
    w = STEPControl_Writer()
    w.Transfer(shape, STEPControl_AsIs)
    w.Write(path)


def edges(shape):
    ex = TopExp_Explorer(shape, TopAbs_EDGE)
    while ex.More():
        yield TopoDS.Edge(ex.Current())
        ex.Next()


def main(out):
    os.makedirs(out, exist_ok=True)
    box = BRepPrimAPI_MakeBox(4.0, 3.0, 1.5).Shape()
    f = BRepFilletAPI_MakeFillet(box)
    for e in edges(box):
        f.Add(0.3, e)
    write(f.Shape(), f"{out}/occ_fillet_box.step")
    c = BRepFilletAPI_MakeChamfer(box)
    for e in edges(box):
        c.Add(0.2, e)
    write(c.Shape(), f"{out}/occ_chamfer_box.step")
    write(BRepPrimAPI_MakeSphere(1.5).Shape(), f"{out}/occ_sphere.step")
    write(BRepPrimAPI_MakeTorus(3.0, 0.8).Shape(), f"{out}/occ_torus.step")
    write(BRepPrimAPI_MakeCone(1.5, 0.5, 2.0).Shape(), f"{out}/occ_cone.step")
    # radial electrolytic-capacitor-like body: cylinder with a groove (cut torus)
    can = BRepPrimAPI_MakeCylinder(2.5, 5.0).Shape()
    tr = gp_Trsf(); tr.SetTranslation(gp_Vec(0, 0, 4.0))
    groove = BRepBuilderAPI_Transform(BRepPrimAPI_MakeTorus(2.5, 0.25).Shape(), tr).Shape()
    write(BRepAlgoAPI_Cut(can, groove).Shape(), f"{out}/occ_cap_groove.step")
    # lofted B-spline body between a square and a circle (dome-like transition)
    sq = BRepBuilderAPI_MakePolygon(gp_Pnt(-1, -1, 0), gp_Pnt(1, -1, 0), gp_Pnt(1, 1, 0), gp_Pnt(-1, 1, 0), True).Wire()
    ci = BRepBuilderAPI_MakeWire(BRepBuilderAPI_MakeEdge(gp_Circ(gp_Ax2(gp_Pnt(0, 0, 2), gp_Dir(0, 0, 1)), 0.7)).Edge()).Wire()
    loft = BRepOffsetAPI_ThruSections(True, False)
    loft.AddWire(sq); loft.AddWire(ci)
    write(loft.Shape(), f"{out}/occ_loft.step")
    # fused pin-header-like part: box + cylinders
    body = BRepPrimAPI_MakeBox(gp_Pnt(-5, -1.25, 0), 10, 2.5, 2.5).Shape()
    for i in range(4):
        pin = BRepPrimAPI_MakeCylinder(gp_Ax2(gp_Pnt(-3.81 + 2.54 * i, 0, -3), gp_Dir(0, 0, 1)), 0.32, 9.0).Shape()
        body = BRepAlgoAPI_Fuse(body, pin).Shape()
    write(body, f"{out}/occ_header.step")
    # other writers' conventions: inch units, AP203 and AP242 schemas
    write(f.Shape(), f"{out}/occ_fillet_inch.step", unit="INCH")
    write(c.Shape(), f"{out}/occ_chamfer_ap203.step", schema="AP203")
    write(body, f"{out}/occ_header_ap242.step", schema="AP242DIS")
    # surface of revolution from a B-spline profile (LED-dome / crystal-can like)
    pts = TColgp_Array1OfPnt(1, 5)
    for i, (x, z) in enumerate([(1.5, 0.0), (1.6, 0.8), (1.3, 1.6), (0.8, 2.2), (0.0, 2.4)]):
        pts.SetValue(i + 1, gp_Pnt(x, 0, z))
    prof = BRepBuilderAPI_MakeEdge(GeomAPI_PointsToBSpline(pts).Curve()).Edge()
    axis_e = BRepBuilderAPI_MakeEdge(gp_Pnt(0, 0, 2.4), gp_Pnt(0, 0, 0)).Edge()
    base_e = BRepBuilderAPI_MakeEdge(gp_Pnt(0, 0, 0), gp_Pnt(1.5, 0, 0)).Edge()
    wprof = BRepBuilderAPI_MakeWire(base_e, prof, axis_e).Wire()
    face = BRepBuilderAPI_MakeFace(wprof, True).Face()
    write(BRepPrimAPI_MakeRevol(face, gp_Ax1(gp_Pnt(0, 0, 0), gp_Dir(0, 0, 1))).Shape(), f"{out}/occ_revolved_spline.step")
    # linear extrusion of a closed B-spline outline (SURFACE_OF_LINEAR_EXTRUSION side)
    pts2 = TColgp_Array1OfPnt(1, 4)
    for i, (x, y) in enumerate([(-2.0, 0.0), (-1.0, 1.2), (1.0, 1.0), (2.0, 0.0)]):
        pts2.SetValue(i + 1, gp_Pnt(x, y, 0))
    top = BRepBuilderAPI_MakeEdge(GeomAPI_PointsToBSpline(pts2).Curve()).Edge()
    bot = BRepBuilderAPI_MakeEdge(gp_Pnt(2.0, 0, 0), gp_Pnt(-2.0, 0, 0)).Edge()
    f2 = BRepBuilderAPI_MakeFace(BRepBuilderAPI_MakeWire(top, bot).Wire(), True).Face()
    write(BRepPrimAPI_MakePrism(f2, gp_Vec(0, 0, 1.5)).Shape(), f"{out}/occ_spline_prism.step")
    # elliptic prism: ELLIPSE edges, side face on an elliptic cylinder /
    # extrusion surface (oval crystal / LED-like body)
    from OCP.gp import gp_Elips
    el = BRepBuilderAPI_MakeWire(BRepBuilderAPI_MakeEdge(gp_Elips(gp_Ax2(gp_Pnt(0, 0, 0), gp_Dir(0, 0, 1)), 2.0, 1.0)).Edge()).Wire()
    write(BRepPrimAPI_MakePrism(BRepBuilderAPI_MakeFace(el, True).Face(), gp_Vec(0, 0, 1.2)).Shape(), f"{out}/occ_ellipse_prism.step")
    # everything converted to NURBS: rational B-spline surfaces and curves
    from OCP.BRepBuilderAPI import BRepBuilderAPI_NurbsConvert
    write(BRepBuilderAPI_NurbsConvert(BRepAlgoAPI_Cut(can, groove).Shape(), True).Shape(), f"{out}/occ_nurbs_cap.step")
    write(BRepBuilderAPI_NurbsConvert(BRepPrimAPI_MakeSphere(1.5).Shape(), True).Shape(), f"{out}/occ_nurbs_sphere.step")
    # offset solid of the loft (OFFSET_SURFACE on B-spline faces when the
    # kernel keeps them as offsets)
    try:
        from OCP.BRepOffsetAPI import BRepOffsetAPI_MakeOffsetShape
        from OCP.BRepOffset import BRepOffset_Skin
        from OCP.GeomAbs import GeomAbs_Arc
        mo = BRepOffsetAPI_MakeOffsetShape()
        mo.PerformByJoin(loft.Shape(), 0.15, 1e-6, BRepOffset_Skin, False, False, GeomAbs_Arc)
        if mo.IsDone():
            write(mo.Shape(), f"{out}/occ_offset_loft.step")
    except Exception as e:  # optional model
        print("offset loft skipped:", e, file=sys.stderr)
    # self-intersecting tori (major < minor): lemon / apple bodies – one face
    # bounded by a vertex loop (OCC writes them as surfaces of revolution)
    import math
    from OCP.Geom import Geom_ToroidalSurface
    from OCP.gp import gp_Ax3
    from OCP.BRep import BRep_Builder
    from OCP.TopoDS import TopoDS_Shell
    from OCP.BRepBuilderAPI import BRepBuilderAPI_MakeSolid
    from OCP.ShapeFix import ShapeFix_Solid
    tor = Geom_ToroidalSurface(gp_Ax3(gp_Pnt(0, 0, 0), gp_Dir(0, 0, 1)), 0.5, 1.5)
    a = math.acos(-0.5 / 1.5)
    for nm, (v0, v1) in {"lemon": (a, 2 * math.pi - a), "apple": (-a, a)}.items():
        fc = BRepBuilderAPI_MakeFace(tor, 0, 2 * math.pi, v0, v1, 1e-7).Face()
        bb = BRep_Builder(); sh = TopoDS_Shell(); bb.MakeShell(sh); bb.Add(sh, fc)
        fx = ShapeFix_Solid(BRepBuilderAPI_MakeSolid(sh).Solid()); fx.Perform()
        write(fx.Solid(), f"{out}/occ_{nm}.step")
    # surfaces closed in both directions / in the second parameter (v):
    # NURBS torus, revolved closed B-spline profile (ring), pipe swept along
    # a B-spline spine
    write(BRepBuilderAPI_NurbsConvert(BRepPrimAPI_MakeTorus(3.0, 0.8).Shape(), True).Shape(), f"{out}/occ_nurbs_torus.step")
    from OCP.GeomConvert import GeomConvert
    from OCP.Geom import Geom_Circle
    circ = Geom_Circle(gp_Ax2(gp_Pnt(2.5, 0, 0), gp_Dir(0, 1, 0)), 0.6)
    bcirc = GeomConvert.CurveToBSplineCurve_s(circ)
    ring_w = BRepBuilderAPI_MakeWire(BRepBuilderAPI_MakeEdge(bcirc).Edge()).Wire()
    ring_f = BRepBuilderAPI_MakeFace(ring_w, True).Face()
    write(BRepPrimAPI_MakeRevol(ring_f, gp_Ax1(gp_Pnt(0, 0, 0), gp_Dir(0, 0, 1))).Shape(), f"{out}/occ_revolved_ring.step")
    try:
        from OCP.BRepOffsetAPI import BRepOffsetAPI_MakePipe
        sp = TColgp_Array1OfPnt(1, 4)
        for i, q in enumerate([(0, 0, 0), (1.0, 0.5, 1.5), (2.0, -0.5, 3.0), (3.0, 0.0, 4.0)]):
            sp.SetValue(i + 1, gp_Pnt(*q))
        spine = BRepBuilderAPI_MakeWire(BRepBuilderAPI_MakeEdge(GeomAPI_PointsToBSpline(sp).Curve()).Edge()).Wire()
        pc = BRepBuilderAPI_MakeWire(BRepBuilderAPI_MakeEdge(gp_Circ(gp_Ax2(gp_Pnt(0, 0, 0), gp_Dir(0.55, 0.28, 0.79)), 0.3)).Edge()).Wire()
        pf = BRepBuilderAPI_MakeFace(pc, True).Face()
        mp = BRepOffsetAPI_MakePipe(spine, pf)
        write(mp.Shape(), f"{out}/occ_pipe.step")
    except Exception as e:  # optional model
        print("pipe skipped:", e, file=sys.stderr)
    # thin features: tiny fillets on a large box (long, very narrow
    # cylinder / sphere faces) and a 0.02 mm wall left by a cut
    bigbox = BRepPrimAPI_MakeBox(20.0, 15.0, 3.0).Shape()
    tf = BRepFilletAPI_MakeFillet(bigbox)
    for e in edges(bigbox):
        tf.Add(0.02, e)
    write(tf.Shape(), f"{out}/occ_thin_fillet.step")
    pocket = BRepPrimAPI_MakeBox(gp_Pnt(1.0, 1.0, 0.5), 17.98, 13.0, 3.0).Shape()
    write(BRepAlgoAPI_Cut(bigbox, pocket).Shape(), f"{out}/occ_thin_wall.step")
    # cross-drilled pin: a hole through the side of a cylinder centred on its
    # seam (u = 0) – the inner loop crosses the parameter seam
    pinb = BRepPrimAPI_MakeCylinder(1.0, 4.0).Shape()
    drill = BRepPrimAPI_MakeCylinder(gp_Ax2(gp_Pnt(-2.0, 0, 2.0), gp_Dir(1, 0, 0)), 0.3, 4.0).Shape()
    write(BRepAlgoAPI_Cut(pinb, drill).Shape(), f"{out}/occ_cross_drilled.step")
    # XCAF assembly with colours and two instances
    doc = TDocStd_Document(TCollection_ExtendedString("XmlOcaf"))
    st = XCAFDoc_DocumentTool.ShapeTool_s(doc.Main())
    ct = XCAFDoc_DocumentTool.ColorTool_s(doc.Main())
    asm = st.NewShape()
    part = st.AddShape(f.Shape(), False)
    ct.SetColor(part, Quantity_Color(0.8, 0.1, 0.1, Quantity_TOC_RGB), XCAFDoc_ColorType.XCAFDoc_ColorSurf)
    t1 = gp_Trsf(); t1.SetTranslation(gp_Vec(10, 0, 0))
    t2 = gp_Trsf(); t2.SetRotation(gp_Ax1(gp_Pnt(0, 0, 0), gp_Dir(0, 0, 1)), 1.5707963267948966)
    st.AddComponent(asm, part, TopLoc_Location(t1))
    st.AddComponent(asm, part, TopLoc_Location(t2))
    st.UpdateAssemblies()
    w = STEPCAFControl_Writer()
    w.SetColorMode(True)
    w.Transfer(doc)
    w.Write(f"{out}/occ_assembly.step")


if __name__ == "__main__":
    main(sys.argv[1])
