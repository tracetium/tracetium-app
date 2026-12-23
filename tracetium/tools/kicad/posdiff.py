#!/usr/bin/env python3
"""posdiff.py <orig pos.csv> <saved pos.csv> <mode> : the tool's own position files before / after our save"""
import sys,csv
def load(p):
    return sorted((r['Ref'],r['Val'],r['Package'],float(r['PosX']),float(r['PosY']),float(r['Rot'])%360,r['Side']) for r in csv.DictReader(open(p,encoding='utf-8')))
a,b=load(sys.argv[1]),load(sys.argv[2]); m=sys.argv[3]
def exp(r):
    ref,val,pk,x,y,rot,s=r
    if m=='move': x+=1.0; y+=0.5
    if m=='turn': rot=(rot+90)%360
    return (ref,val,pk,x,y,rot,s)
a=sorted(exp(r) for r in a)
if m=='flip':
    # the footprints our save moved to the other side: same place, the angle is 180 - angle (what the tool prints for
    # a footprint mirrored left <-> right); every other row as it was. argv[4] = how many footprints the save
    # flipped (the position file leaves out the footprints marked so: not more rows than that may change side).
    key=lambda r:(r[0],round(r[3],3),round(r[4],3))
    a,b=sorted(a,key=key),sorted(b,key=key)
    n=0; ok=len(a)==len(b)
    for x,y in zip(a,b):
        same=x[:3]==y[:3] and abs(x[3]-y[3])<1e-5 and abs(x[4]-y[4])<1e-5
        if x[6]==y[6]:
            ok=ok and same and min((x[5]-y[5])%360,(y[5]-x[5])%360)<1e-3
        else:
            n+=1
            ok=ok and same and min((x[5]+y[5]-180)%360,(180-x[5]-y[5])%360)<1e-3
    if len(sys.argv)>4: ok=ok and n<=int(sys.argv[4]) and (n>0 or int(sys.argv[4])==0 or len(a)==0)
    print('EXPECTED' if ok else 'UNEXPECTED', len(a), len(b), 'flipped', n)
    sys.exit(0 if ok else 1)
if m=='footprints':
    # every footprint once more (Q-120 part 4c): the original's rows are all there, and every other row is a copy -
    # reference ZZ<n>, with the value, package, angle and side of an original, argv[4] mm to its right
    dx=float(sys.argv[4])
    def same(want,got):
        # the same rows up to 2 um (the editor's paste leaves a copy a nanometre off its grid point)
        left=list(got)
        for w in want:
            hit=next((g for g in left if g[1]==w[1] and g[2]==w[2] and g[6]==w[6] and abs(g[3]-w[3])<2e-3 and abs(g[4]-w[4])<2e-3 and min((g[5]-w[5])%360,(w[5]-g[5])%360)<1e-2),None)
            if hit is None: return False
            left.remove(hit)
        return not left
    orig=[r for r in b if not r[0].startswith('ZZ')]; cp=[r for r in b if r[0].startswith('ZZ')]
    ok=same(a,orig) and same(a,[(r[0],r[1],r[2],r[3]-dx,r[4],r[5],r[6]) for r in cp])
    if len(sys.argv)>5 and sys.argv[5]=='library':
        # copies made from library files (Q-120 part 5): only the footprints whose library file was found have one –
        # every copy must stand beside an original of its value, package, angle and side
        # A footprint the ORIGINAL board marks "exclude from position files" is not in the tool's position file,
        # its library file is not marked so (MEASURED: demo boards of 9.0 / 10.0), so its copy is a row without an
        # original row: argv[6] = the original board – such a copy must stand beside a footprint of the board's
        # own text that carries the mark, has its value, package and side (place as the file spells it: y down).
        import re
        hidden=[]
        if len(sys.argv)>6:
            t=open(sys.argv[6],encoding='utf-8').read().replace('\r\n','\n')
            for f in re.split(r'\n[ \t]*\(footprint ',t)[1:]:
                at=re.search(r'\n[ \t]*\(at ([-0-9.]+) ([-0-9.]+)',f); val=re.search(r'\((?:property "Value"|fp_text value) "((?:[^"\\]|\\.)*)"',f)
                attr=re.search(r'\n[ \t]*\(attr ([^)]*)\)',f); lay=re.search(r'\n?[ \t]*\(layer "([^"]+)"',f); name=re.match(r'"((?:[^"\\]|\\.)*)"',f)
                if at and val and lay and name and attr and 'exclude_from_pos_files' in attr.group(1).split():
                    hidden.append((val.group(1),name.group(1).split(':')[-1],float(at.group(1)),-float(at.group(2)),'top' if lay.group(1)=='F.Cu' else 'bottom'))
        def beside(w):
            if any(g[1]==w[1] and g[2]==w[2] and g[6]==w[6] and abs(g[3]-(w[3]-dx))<2e-3 and abs(g[4]-w[4])<2e-3 and min((g[5]-w[5])%360,(w[5]-g[5])%360)<1e-2 for g in a): return True
            return any(h[0]==w[1] and h[1]==w[2] and h[4]==w[6] and abs(h[2]-(w[3]-dx))<2e-3 and abs(h[3]-w[4])<2e-3 for h in hidden)
        ok=same(a,orig) and all(beside(w) for w in cp)
    print('EXPECTED' if ok else 'UNEXPECTED', len(a), len(b), 'copies', len(cp))
    sys.exit(0 if ok else 1)
if m=='add':
    # exactly one value became EDITED
    d=[(x,y) for x,y in zip(sorted(a,key=lambda r:(r[0],r[3],r[4])),sorted(b,key=lambda r:(r[0],r[3],r[4]))) if x[1]!=y[1]]
    ok=len(a)==len(b) and len(d)<=1 and all(y[1]=='EDITED' for x,y in d)
else:
    ok=len(a)==len(b) and all(x[0]==y[0] and x[1]==y[1] and x[2]==y[2] and abs(x[3]-y[3])<1e-5 and abs(x[4]-y[4])<1e-5 and min((x[5]-y[5])%360,(y[5]-x[5])%360)<1e-3 and x[6]==y[6] for x,y in zip(sorted(a,key=lambda r:(r[0],round(r[3],3),round(r[4],3))),sorted(b,key=lambda r:(r[0],round(r[3],3),round(r[4],3)))))
print('EXPECTED' if ok else 'UNEXPECTED', len(a), len(b))
sys.exit(0 if ok else 1)
