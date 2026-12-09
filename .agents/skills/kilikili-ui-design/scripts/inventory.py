#!/usr/bin/env python3
import json
import re
import sys
from pathlib import Path

root = Path(sys.argv[1] if len(sys.argv) > 1 else ".")
rows = []
for file in sorted(root.rglob("*.slint")):
    if any(part in {".git", "target", "build", "node_modules"} for part in file.parts):
        continue
    source = file.read_text(errors="replace")
    rows.append({
        "file": str(file.relative_to(root)),
        "components": re.findall(r"\bcomponent\s+([\w-]+)", source),
        "popup_hint": bool(re.search(r"PopupWindow|Dialog|Modal|Sheet|Menu", source, re.I)),
    })
print(json.dumps({
    "slint_files": rows,
    "count": len(rows),
    "note": "Heuristic inventory; inspect Rust routes and dynamic UI manually.",
}, ensure_ascii=False, indent=2))
