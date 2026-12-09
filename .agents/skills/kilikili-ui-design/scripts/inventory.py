#!/usr/bin/env python3
import json, re, sys
from pathlib import Path
root=Path(sys.argv[1] if len(sys.argv)>1 else ".")
rows=[]
for f in sorted(root.rglob("*.slint")):
    if any(p in {".git","target","build","node_modules"} for p in f.parts): continue
    s=f.read_text(errors="replace")
    rows.append({"file":str(f.relative_to(root)),"components":re.findall(r"\\bcomponent\\s+([\\w-]+)",s),"popup_hint":bool(re.search(r"PopupWindow|Dialog|Modal|Sheet|Menu",s,re.I))})
print(json.dumps({"slint_files":rows,"count":len(rows),"note":"Heuristic inventory; inspect Rust routes and dynamic UI manually."},ensure_ascii=False,indent=2))
