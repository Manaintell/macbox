#!/usr/bin/env python3
"""intrinsic.py MAC.json - same-engine (CoreText on the Mac) width error of each open candidate
against the real Apple font, from measure_mac.m output with a candidate-font directory."""
import json,sys,statistics
d=json.load(open(sys.argv[1]))
A,C=d['apple'],d['candidates']
pairs={'SF Pro':['Inter-Regular','InterDisplay-Regular','LiberationSans','NunitoSans-Regular'],'SF Pro (17pt)':['Inter-Regular','LiberationSans'],
 'SF Pro Rounded':['Nunito-Regular','Inter-Regular'],'SF Mono':['JetBrainsMono-Regular','LiberationMono'],'Menlo':['JetBrainsMono-Regular','LiberationMono'],
 'Monaco':['JetBrainsMono-Regular','LiberationMono'],'New York':['Gelasio-Regular','LiberationSerif'],'Times New Roman':['LiberationSerif','Gelasio-Regular'],
 'Times':['LiberationSerif'],'Georgia':['Gelasio-Regular','LiberationSerif'],'Helvetica':['LiberationSans','Inter-Regular'],'Helvetica Neue':['LiberationSans','Inter-Regular','NunitoSans-Regular'],
 'Arial':['LiberationSans'],'Courier New':['LiberationMono'],'Courier':['LiberationMono'],'Avenir':['NunitoSans-Regular','Inter-Regular'],'Avenir Next':['NunitoSans-Regular','Inter-Regular'],
 'Lucida Grande':['LiberationSans','Inter-Regular'],'PingFang SC':['NotoSansCJKsc-Regular'],'Hiragino Sans':['NotoSansCJKjp-Regular','NotoSansCJKsc-Regular']}
def lh(m): return m['ascent']+m['descent']+m['leading']
for a,cs in pairs.items():
    am=A[a]; sc=1.0
    for c in cs:
        cm=C[c]; k=am['size']/cm['size']
        idx=[0,1,2,3] if 'CJK' not in c else [4,5]
        errs=[(cm['line_width'][i]*k-am['line_width'][i])/am['line_width'][i]*100 for i in idx]
        lerr=(lh(cm)*k-lh(am))/lh(am)*100
        print(f"{a:16s} -> {c:24s} width err mean {statistics.mean(errs):+6.1f}%  max|{max(abs(e) for e in errs):5.1f}|%  lineheight {lerr:+6.1f}%")
