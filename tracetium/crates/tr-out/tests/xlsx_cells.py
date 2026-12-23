"""Dump the first sheet of an .xlsx as tab-separated text (Python standard library only). Test-only.
Numbers that are integral are printed without a decimal point; empty cells as empty fields."""
import sys, zipfile, re
import xml.etree.ElementTree as ET
# The same bytes on every platform: a text-mode stdout turns "\n" into "\r\n" on Windows and encodes with the
# console code page; the Rust test compares this output with LF lines of UTF-8 text.
sys.stdout.reconfigure(encoding="utf-8", newline="\n")
NS = {"m": "http://schemas.openxmlformats.org/spreadsheetml/2006/main"}
z = zipfile.ZipFile(sys.argv[1])
shared = []
if "xl/sharedStrings.xml" in z.namelist():
    for si in ET.fromstring(z.read("xl/sharedStrings.xml")).findall("m:si", NS):
        shared.append("".join(t.text or "" for t in si.iter("{%s}t" % NS["m"])))
sheet = ET.fromstring(z.read("xl/worksheets/sheet1.xml"))
def col(ref):
    n = 0
    for ch in re.match(r"[A-Z]+", ref).group(0):
        n = n * 26 + ord(ch) - 64
    return n - 1
rows = []
for row in sheet.find("m:sheetData", NS).findall("m:row", NS):
    cells = {}
    for c in row.findall("m:c", NS):
        v = c.find("m:v", NS)
        t = c.get("t")
        if t == "s":
            val = shared[int(v.text)]
        elif t == "inlineStr":
            val = "".join(x.text or "" for x in c.iter("{%s}t" % NS["m"]))
        else:
            f = float(v.text)
            val = str(int(f)) if f == int(f) else str(f)
        cells[col(c.get("r"))] = val
    width = max(cells) + 1 if cells else 0
    rows.append([cells.get(i, "") for i in range(width)])
w = max(len(r) for r in rows)
for r in rows:
    print("\t".join(r + [""] * (w - len(r))))
