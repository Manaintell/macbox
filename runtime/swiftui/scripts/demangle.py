# usage: python3 demangle.py freq.txt out.json <artifact path for rea evidence identity>
import json, subprocess, sys, os
inp, out, art = sys.argv[1], sys.argv[2], sys.argv[3]
syms = [l.split()[-1] for l in open(inp) if l.strip()]
env = dict(os.environ)  # set npm_config_cache in the environment if needed
res = {}
for i in range(0, len(syms), 250):
    chunk = syms[i:i+250]
    p = subprocess.run(["npx","-y","rea-agents","demangle-swift",art,*chunk,"--format","json"],capture_output=True,text=True,env=env)
    j = json.loads(p.stdout[p.stdout.index('{'):])
    for s in j["normalized_result"]["symbols"]:
        res[s["input"]] = s["output"]
    print(i, len(res), file=sys.stderr)
json.dump(res, open(out,"w"), indent=0)
