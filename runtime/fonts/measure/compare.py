#!/usr/bin/env python3
"""compare.py MAC.json DARLING-STOCK.json DARLING-AFTER.json OUT.json - width/line-height error of
what a Darling app gets vs the real Apple fonts (from measure_mac.m / measure_darling.m)."""
import json,sys,statistics
def L(p):
    t=open(p).read(); import re; return json.loads(re.sub(r"\bnan\b","NaN",t[t.index("{"):t.rindex("}")+1]))
mac=L(sys.argv[1]); stock=L(sys.argv[2]); after=L(sys.argv[3])
A=mac['apple']
def lh(m): return (m['ascent'] or 0)+(m['descent'] or 0)+(m['leading'] or 0)
rows=[]
order=['SF Pro (17pt)','SF Pro','SF Pro Rounded','SF Mono','New York','Helvetica','Helvetica Neue','Arial','Times New Roman','Times','Georgia','Courier New','Courier','Menlo','Monaco','Avenir','Avenir Next','Lucida Grande','PingFang SC','Hiragino Sans','Apple Color Emoji']
dk={'SF Pro':'SF Pro (system 40pt)'}
print(f"{'Apple font':18s} | {'stock: file':32s} {'width%':>7s} {'line%':>6s} | {'after: file':34s} {'width%':>7s} {'max':>5s} {'line%':>6s}")
out=[]
for a in order:
    m=A[a]
    for tag,d in (('stock',stock),('after',after)):
        k=dk.get(a,a)
        if a=='SF Pro (17pt)': k='SF Pro (17pt)'
        e=d['apple'].get(k)
        if not e: continue
        sc=m['size']/e['size']
        idx=[0,1,2,3]
        if a in ('PingFang SC','Hiragino Sans'): idx=[4,5]
        if a=='Apple Color Emoji': idx=[6]
        errs=[(e['line_width'][i]*sc-m['line_width'][i])/m['line_width'][i]*100 for i in idx]
        lerr=(lh(e)*sc-lh(m))/lh(m)*100
        e['_w']=statistics.mean(errs); e['_max']=max(abs(x) for x in errs); e['_l']=lerr
    s=stock['apple'].get(dk.get(a,a)); f=after['apple'].get(dk.get(a,a))
    sf=(s['file'] or '-').split('/')[-1] if s else '-'; ff=(f['file'] or '-').split('/')[-1]
    print(f"{a:18s} | {sf:32s} {s['_w']:+7.1f} {s['_l']:+6.1f} | {ff:34s} {f['_w']:+7.1f} {f['_max']:5.1f} {f['_l']:+6.1f}")
    out.append({'apple':a,'stock_file':sf,'stock_width_err_pct':round(s['_w'],1),'stock_line_err_pct':round(s['_l'],1),'after_file':ff,'after_width_err_pct':round(f['_w'],1),'after_width_maxabs_pct':round(f['_max'],1),'after_line_err_pct':round(f['_l'],1)})
json.dump(out,open(sys.argv[4],'w'),indent=1)
