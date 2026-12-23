"""Black-box check of STEP files with OpenCascade (cadquery-ocp wheel).

Only the public reader API is used (no kernel source is read or copied):
reads each file through the XDE reader, reports the transfer status, the
assembly tree (labels, locations), solid validity (BRepCheck_Analyzer) and
volumes. Usage: python3 occ_check.py file.step [...]
Exit code 1 if any file fails to load or contains an invalid solid.
"""
import sys
from OCP.STEPCAFControl import STEPCAFControl_Reader
from OCP.TDocStd import TDocStd_Document
from OCP.TCollection import TCollection_ExtendedString
from OCP.XCAFDoc import XCAFDoc_DocumentTool
from OCP.collections import Sequence_TDF_Label as TDF_LabelSequence
from OCP.IFSelect import IFSelect_RetDone
from OCP.BRepCheck import BRepCheck_Analyzer
from OCP.GProp import GProp_GProps
from OCP.BRepGProp import BRepGProp
from OCP.TopExp import TopExp_Explorer
from OCP.TopAbs import TopAbs_SOLID
from OCP.Bnd import Bnd_Box
from OCP.BRepBndLib import BRepBndLib


def check(path):
    doc = TDocStd_Document(TCollection_ExtendedString("XmlOcaf"))
    r = STEPCAFControl_Reader()
    r.SetColorMode(True)
    r.SetNameMode(True)
    if r.ReadFile(path) != IFSelect_RetDone:
        print(f"{path}: READ FAILED")
        return False
    if not r.Transfer(doc):
        print(f"{path}: TRANSFER FAILED")
        return False
    st = XCAFDoc_DocumentTool.ShapeTool_s(doc.Main())
    roots = TDF_LabelSequence()
    st.GetFreeShapes(roots)
    ok = True
    total_v = 0.0
    nsol = 0
    bad = 0
    box = Bnd_Box()
    for i in range(1, roots.Length() + 1):
        shp = st.GetShape_s(roots.Value(i))
        BRepBndLib.Add_s(shp, box)
        ex = TopExp_Explorer(shp, TopAbs_SOLID)
        while ex.More():
            s = ex.Current()
            nsol += 1
            if not BRepCheck_Analyzer(s).IsValid():
                bad += 1
            g = GProp_GProps()
            BRepGProp.VolumeProperties_s(s, g)
            total_v += g.Mass()
            ex.Next()
    comps = TDF_LabelSequence()
    st.GetShapes(comps)
    lo, hi = box.CornerMin(), box.CornerMax()
    xmin, ymin, zmin, xmax, ymax, zmax = lo.X(), lo.Y(), lo.Z(), hi.X(), hi.Y(), hi.Z()
    print(f"{path}: roots={roots.Length()} labels={comps.Length()} solids={nsol} invalid={bad} volume={total_v:.4f} "
          f"bbox=({xmin:.3f},{ymin:.3f},{zmin:.3f})..({xmax:.3f},{ymax:.3f},{zmax:.3f})")
    if bad or nsol == 0:
        ok = False
    return ok


if __name__ == "__main__":
    res = [check(p) for p in sys.argv[1:]]
    sys.exit(0 if all(res) else 1)
