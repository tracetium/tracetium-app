"""Black-box check of STEP files with FreeCAD (run by its own command-line
binary; only FreeCAD's public Python API is used, nothing is linked).

Usage:  ES3D_FILES="a.step b.step" [ES3D_STL_DIR=dir] freecadcmd tools/freecad_check.py
Per file: ImportGui-free read (Part.Shape.read → one compound, and
Import.insert into a document for the assembly tree), number of solids,
invalid solids (Shape.isValid), total volume, bounding box. With ES3D_STL_DIR
each file is also meshed with MeshPart.meshFromShape (the part-3 fallback
route) and written as binary STL there.
Prints one line per file and "FREECAD_CHECK FAIL" if any file cannot be read,
yields no faces or contains an invalid solid.
"""
import os
import FreeCAD
import Part
import Import

bad = 0
stl_dir = os.environ.get("ES3D_STL_DIR")
for path in os.environ.get("ES3D_FILES", "").split():
    try:
        shape = Part.Shape()
        shape.read(path)
        solids = shape.Solids
        invalid = sum(1 for s in solids if not s.isValid())
        vol = sum(s.Volume for s in solids)
        bb = shape.BoundBox
        doc = FreeCAD.newDocument("chk")
        Import.insert(path, doc.Name)
        objs = len(doc.Objects)
        FreeCAD.closeDocument(doc.Name)
        line = f"{path}: objects={objs} solids={len(solids)} invalid={invalid} faces={len(shape.Faces)} volume={vol:.4f} bbox=({bb.XMin:.3f},{bb.YMin:.3f},{bb.ZMin:.3f})..({bb.XMax:.3f},{bb.YMax:.3f},{bb.ZMax:.3f})"
        if stl_dir:
            import MeshPart
            m = MeshPart.meshFromShape(Shape=shape, LinearDeflection=0.01, AngularDeflection=0.2)
            out = os.path.join(stl_dir, os.path.basename(path).rsplit(".", 1)[0] + ".stl")
            m.write(out)
            line += f" stl_facets={m.CountFacets}"
        print(line, flush=True)
        if invalid or shape.isNull() or not shape.Faces:
            bad += 1
    except Exception as e:  # noqa: BLE001 – report and continue
        print(f"{path}: ERROR {e}", flush=True)
        bad += 1
print("FREECAD_CHECK FAIL" if bad else "FREECAD_CHECK OK", flush=True)
