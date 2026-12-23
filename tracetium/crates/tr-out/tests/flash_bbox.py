"""Test-only: print the gerbonara bounding box of every graphic object in a Gerber file.

Usage: python3 -I flash_bbox.py <file.gbr>...  -> lines: <x0_nm> <y0_nm> <x1_nm> <y1_nm>

The box is the union of the rendered graphic primitives. gerbonara 1.6.3's own `Rectangle` box (and with it the box
of a flashed RotRect / RoundRect macro) uses signed sin / cos and comes out too small for rotations in (90°, 180°) and
(270°, 360°), so rectangles are boxed here from their centre, size and rotation.
"""
import math, sys, warnings
warnings.simplefilter("ignore")
from gerbonara import GerberFile
from gerbonara.utils import MM


def prim_box(p):
    if type(p).__name__ == "Rectangle":
        c, s = abs(math.cos(p.rotation)), abs(math.sin(p.rotation))
        hx, hy = p.w / 2 * c + p.h / 2 * s, p.w / 2 * s + p.h / 2 * c
        return (p.x - hx, p.y - hy), (p.x + hx, p.y + hy)
    return p.bounding_box()


for path in sys.argv[1:]:
    for o in GerberFile.open(path).objects:
        x0 = y0 = math.inf
        x1 = y1 = -math.inf
        for p in o.to_primitives(MM):
            if not getattr(p, "polarity_dark", True):
                continue
            (a, b), (c, d) = prim_box(p)
            x0, y0, x1, y1 = min(x0, a), min(y0, b), max(x1, c), max(y1, d)
        if x0 <= x1:
            print(round(x0 * 1e6), round(y0 * 1e6), round(x1 * 1e6), round(y1 * 1e6))
