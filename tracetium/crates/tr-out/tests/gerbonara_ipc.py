"""Independent black-box reader for tr-out IPC-D-356A output (gerbonara, Apache-2.0). Test-only.

Usage: python3 -I gerbonara_ipc.py <file>  -> one line per test record:
  net|refdes|pin|x_um|y_um|hole_um|plated|access|w_um|h_um|rot_deg|mask
"""
import sys, math, pathlib, warnings
warnings.simplefilter("ignore")
from gerbonara.ipc356 import Netlist

# gerbonara knows no record 307 (blind or buried via, the same columns as 317) and no line 027 (its size)
lines = pathlib.Path(sys.argv[1]).read_text().splitlines()
lines = ["317" + l[3:74] if l.startswith("307") else l for l in lines if not l.startswith("027")]
n = Netlist.from_string("\n".join(lines), "netlist.ipc")
assert all(r.unit.shorthand == "mm" for r in n.test_records)
u = lambda v: "" if v is None else str(int(round(v * 1000)))
for r in n.test_records:
    ref = "VIA" if r.is_via else (r.ref_des or "")
    print("|".join([
        r.net_name or "N/C", ref, getattr(r, "pin", None) or "", u(r.x), u(r.y), u(r.hole_dia),
        {True: "P", False: "U", None: "-"}[r.is_plated], str(r.access_layer), u(r.w), u(r.h),
        str(int(round(math.degrees(r.rotation)))), str(r.solder_mask.value if r.solder_mask else "-"),
    ]))
