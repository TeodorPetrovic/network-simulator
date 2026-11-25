#!/usr/bin/env python3
"""Builds the student zips: vezba-N-zadatak.zip (starter JSON files + paste blocks from
../gns3/komande) and vezba-N-resenja.zip (solution JSON files). Run after changing either."""
import pathlib, zipfile

HERE = pathlib.Path(__file__).resolve().parent
for n in (12, 14):
    ex = f"vezba-{n}"
    task = [(f, f.name) for f in sorted((HERE / ex / "zadatak").glob("*.json"))]
    task += [(f, f"komande/{f.name}") for f in sorted((HERE.parent / "gns3" / "komande" / ex).glob("*.sh"))]
    solutions = [(f, f.name) for f in sorted((HERE / ex / "resenja").glob("*.json"))]
    for kind, files in (("zadatak", task), ("resenja", solutions)):
        with zipfile.ZipFile(HERE / f"{ex}-{kind}.zip", "w", zipfile.ZIP_DEFLATED) as z:
            for src, name in files:
                info = zipfile.ZipInfo(name, date_time=(2026, 11, 25, 0, 0, 0))
                info.compress_type = zipfile.ZIP_DEFLATED
                info.external_attr = 0o644 << 16
                z.writestr(info, src.read_bytes())
        print(f"{ex}-{kind}.zip:", ", ".join(name for _, name in files))
