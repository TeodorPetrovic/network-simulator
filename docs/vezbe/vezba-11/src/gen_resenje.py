#!/usr/bin/env python3
"""Pravi task/resenje.frag.html iz src/resenje.tmpl.html: {{c:kljuc}} = komanda iz commands.py (CMDS ili SH),
{{o:kljuc}} = stvarni izlaz iz test-simulator/outputs.json (html-escape)."""
import html, json, re, pathlib, sys
here = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(here))
from commands import CMDS, SH, SHOW
out = json.load(open(here.parent / "test-simulator" / "outputs.json"))
tmpl = (here / "resenje.tmpl.html").read_text()
def sub(m):
    kind, key = m.group(1), m.group(2)
    if kind == "o":
        return html.escape(out[key].strip("\n"), quote=False)
    text = CMDS[key] if key in CMDS else SH[key][1]
    return html.escape(text, quote=False)
res = re.sub(r"\{\{([co]):(\w+)\}\}", sub, tmpl)
left = re.findall(r"\{\{[^}]*\}\}", res)
if left: raise SystemExit(f"neraspoređeni placeholderi: {left}")
(here.parent / "task" / "resenje.frag.html").write_text(res)
print("OK resenje.frag.html")
