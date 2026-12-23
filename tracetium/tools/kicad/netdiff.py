#!/usr/bin/env python3
"""netdiff.py <orig.net> <edited.net> <mode>: both written by kicad-cli (kicadsexpr). Exit 0 when the edited netlist is
the expected one for the mode (none/move/delete/add: equal; fields: every value + _E; refs: every reference + X;
paste: every component once more with the reference + P, the copies on no net of the original; place / placelib
<n>: the original plus n new components <prefix>9nnn, the original's nets untouched once the new components' pins
are taken out (a hidden power pin of a new symbol joins its net by name); placefirst <n>: the design holds the n new
components and nothing else)."""
import sys,re
def parse(t):
    tok=re.findall(r'\(|\)|"(?:\\.|[^"\\])*"|[^\s()]+',t); st=[[]]
    for x in tok:
        if x=='(': st.append([])
        elif x==')':
            l=st.pop(); st[-1].append(l)
        else:
            st[-1].append(x[1:-1].replace('\\"','"').replace('\\\\','\\') if x.startswith('"') else x)
    return st[0][0]
def get(l,k):
    for c in l[1:]:
        if isinstance(c,list) and c and c[0]==k: return c
def val(l,k):
    c=get(l,k); return c[1] if c and len(c)>1 else ''
def load(p):
    r=parse(open(p,encoding='utf-8').read())
    comps=set(); nets=set()
    for c in (get(r,'components') or [])[1:]:
        if isinstance(c,list) and not val(c,'ref').startswith('#'): comps.add((val(c,'ref'),val(c,'value'),val(c,'footprint')))
    for n in (get(r,'nets') or [])[1:]:
        if not isinstance(n,list): continue
        pins=frozenset(val(x,'ref')+'.'+val(x,'pin') for x in n[1:] if isinstance(x,list) and x[0]=='node' and not val(x,'ref').startswith('#'))
        if pins: nets.add(pins)
    return comps,nets
(c0,n0),(c1,n1)=load(sys.argv[1]),load(sys.argv[2]); m=sys.argv[3]
if m=='fields': c0={(r,v+'_E',f) for r,v,f in c0}
if m=='refs':
    c0={(r+'X',v,f) for r,v,f in c0}
    n0={frozenset(p.split('.',1)[0]+'X.'+p.split('.',1)[1] for p in s) for s in n0}
copies=0
if m=='paste':
    had={r for r,_,_ in c0}
    new={r for r,_,_ in c1 if r not in had}
    copies=len(new)
    want={(r+'P',v,f) for r,v,f in c0}
    # every copy is the copy of a component (a sheet without symbols has none); nothing else is new
    extra_ok={(r,v,f) for r,v,f in c1 if r in new}<=want and (len({r for r,_,_ in want})==copies or copies==0)
    c1={(r,v,f) for r,v,f in c1 if r not in new} if extra_ok else c1
    n1={frozenset(p for p in s if p.split('.',1)[0] not in new) for s in n1}; n1.discard(frozenset())
    n0={s for s in n0}
if m in ('place','placelib','placefirst'):
    want_n=int(sys.argv[4]) if len(sys.argv)>4 else -1
    if m=='placefirst': c0=set(); n0=set()
    had={r for r,_,_ in c0}
    new={r for r,_,_ in c1 if r not in had}
    copies=len([r for r in new if re.search(r'9\d{3,}$',r)])
    count_ok=want_n<0 or copies==want_n
    c1={(r,v,f) for r,v,f in c1 if r not in new} if count_ok else c1
    if m=='placefirst': n1=set()
    n1={frozenset(p for p in s if p.split('.',1)[0] not in new) for s in n1}; n1.discard(frozenset())
ok=c0==c1 and n0==n1
print(f"{'EQUAL' if ok else 'DIFFERENT'} copies {copies} comps {len(c1)}/{len(c0)} nets {len(n1)}/{len(n0)}" + ('' if ok else f" comps_only_expected={sorted(c0-c1)[:3]} only_edited={sorted(c1-c0)[:3]} nets_missing={len(n0-n1)} nets_extra={len(n1-n0)}"))
sys.exit(0 if ok else 1)
