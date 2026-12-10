import json,os,subprocess,collections,random,sys
# Pixel oracle driver (macOS only). Inputs, all under $WORK (default $TMPDIR):
#   ai/index.tsv              <name>\t<path to Assets.car>      (one line per catalog)
#   mine/<name>.jsonl         `car-extract raw <car>` output
#   ex/<name>/                `car-extract extract <car> ex/<name>` output
# and the oracle binary built from oracle.m (clang -fobjc-arc -framework AppKit -o oracle oracle.m).
T=os.environ.get('WORK', os.environ['TMPDIR']); S=os.environ.get('ORACLE_DIR', os.path.dirname(os.path.abspath(__file__)))
B=os.environ.get('CAR_EXTRACT', os.path.join(S, '../../car-extract/target/release/car-extract'))
idx=[l.rstrip('\n').split('\t') for l in open(T+'/ai/index.tsv')]
random.seed(1); res=collections.Counter(); rows=[]; codecs=collections.Counter()
for n,car in idx:
    app=car.split('/Contents/')[0]
    groups=collections.defaultdict(list)
    for l in open(f'{T}/mine/{n}.jsonl'):
        m=json.loads(l)
        if m['layout'] not in (12,1003) or m['flags']&4: continue
        k=m['key']
        if any(k.get(a,0) for a in ('GlyphWeight','GlyphSize','Appearance','Localization','Direction','DisplayGamut','Dimension1','Dimension2')): continue
        if k.get('Idiom',0) not in (0,7): continue
        if k.get('Part')!=181: continue
        groups[(m['facet'],k.get('Scale',1))].append(m)
    items=[(g,v[0]) for g,v in groups.items() if len(v)==1]
    random.shuffle(items)
    for (name,sc),m in items[:8]:
        f=f"{T}/ex/{n}/macbox-assets/img/any/{name.replace('/','_')}{'@%dx'%sc if sc>1 else ''}.png"
        o=f'{T}/or.png'
        if os.path.exists(o): os.remove(o)
        r=subprocess.run([S+'/oracle',app,name,str(sc),o],capture_output=True,text=True)
        if r.returncode: res['oracle_fail']+=1; rows.append((n,name,sc,'oracle-nil',r.stderr.strip()[-80:])); continue
        pr=subprocess.run([B,'pngdiff',o,f],capture_output=True,text=True)
        if pr.returncode: res['pngdiff_err']+=1; rows.append((n,name,sc,'err',pr.stderr.strip())); continue
        d=json.loads(pr.stdout)
        if 'size_mismatch' in d: res['size_mismatch']+=1; rows.append((n,name,sc,'size',d)); continue
        ok = d['alpha_max']<=1 and d['color_max']<=2
        res['ok' if ok else 'diff']+=1
        rows.append((n,name,sc,m['pf'],d['exact_pixels']==d['pixels'],d['alpha_max'],d['color_max'],round(d['color_mean'],3)))
print(dict(res))
ex=collections.Counter(r[4] for r in rows if r[3] not in ('size','err','oracle-nil'))
print('exact-match images', ex)
for r in rows:
    if r[3] in ('size','err','oracle-nil') or not (r[5]<=1 and r[6]<=2): print(r)
json.dump(rows,open(T+'/oracle_rows.json','w'))
