#!/usr/bin/env python3
"""Pravi task/resenje.frag.html iz src/resenje.tmpl.html i test-simulator/outputs.json (html-escape izlaza)."""
import html, json, re, pathlib
here = pathlib.Path(__file__).resolve().parent
out = json.load(open(here.parent / "test-simulator" / "outputs.json"))
tmpl = (here / "resenje.tmpl.html").read_text()
def sub(m):
    return html.escape(out[m.group(1)].strip("\n"), quote=False)
(here.parent / "task" / "resenje.frag.html").write_text(re.sub(r"\{\{(\w+)\}\}", sub, tmpl))
print("OK resenje.frag.html")
