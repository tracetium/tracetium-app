"""Test-only: print the gerbonara-rendered bounding box of every distinct aperture flashed in a Gerber file.

Usage: python3 -I gerbonara_apbbox.py <file.gbr>  -> lines: D<code> <width_nm> <height_nm>
"""
import sys, warnings
warnings.simplefilter("ignore")
from gerbonara import GerberFile

seen = {}
for o in GerberFile.open(sys.argv[1]).objects:
    if type(o).__name__ == "Flash" and o.aperture.original_number not in seen:
        (x0, y0), (x1, y1) = o.bounding_box()
        seen[o.aperture.original_number] = (round((x1 - x0) * 1e6), round((y1 - y0) * 1e6))
for d, (w, h) in sorted(seen.items()):
    print(f"D{d}", w, h)
