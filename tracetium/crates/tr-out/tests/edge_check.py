"""Independent readers for the hostile-board package (tests/edge_cases.rs).

Every Gerber is read by gerbonara (Apache-2.0) and every drill file too; IPC-2581 must be well-formed XML, ODB++ a
readable gzip tar with the matrix file, XLSX a zip with readable XML parts. Prints one line per problem; exit 1 if any.
"""
import re
import sys
import tarfile
import warnings
import zipfile
import xml.etree.ElementTree as ET
from pathlib import Path

from gerbonara import ExcellonFile, GerberFile

warnings.simplefilter("ignore")
# a number no board coordinate can need (13+ digits, i.e. > 1e12 nm / > 1 km in mm with 6 decimals) or a non-finite one
ABSURD = re.compile(rb"(?<![0-9A-Za-z])(-?[0-9]{13,}|NaN|nan|-?inf|-?Infinity)(?![0-9A-Za-z])")


def absurd(name, data):
    m = ABSURD.search(data)
    if m:
        bad.append(f"{name}: absurd number {m.group(0)[:40]!r}")


d = Path(sys.argv[1])
bad = []
for p in sorted(d.iterdir()):
    try:
        if p.suffix in (".gbr", ".drl"):
            absurd(p.name, p.read_bytes())
        if p.suffix == ".gbr":
            g = GerberFile.open(p)
            list(g.objects)
        elif p.suffix == ".drl":
            ExcellonFile.open(p)
        elif p.suffix == ".xml":
            ET.parse(p)
            absurd(p.name, p.read_bytes())
        elif p.name.endswith(".tgz"):
            with tarfile.open(p, "r:gz") as t:
                names = t.getnames()
                if not any(n.endswith("matrix/matrix") for n in names):
                    bad.append(f"{p.name}: no matrix/matrix")
                for m in t.getmembers():
                    if m.isfile():
                        data = t.extractfile(m).read()
                        if m.name.endswith(".z") or m.name.endswith(".Z"):
                            continue
                        absurd(f"{p.name}/{m.name}", data)
        elif p.suffix in (".ipc", ".csv", ".net", ".gbrjob", ".txt"):
            absurd(p.name, p.read_bytes())
        elif p.suffix == ".xlsx":
            with zipfile.ZipFile(p) as z:
                for n in z.namelist():
                    if n.endswith(".xml") or n.endswith(".rels"):
                        ET.fromstring(z.read(n))
    except Exception as e:  # noqa: BLE001 - report every reader failure
        bad.append(f"{p.name}: {type(e).__name__}: {e}")
for b in bad:
    print(b)
sys.exit(1 if bad else 0)
