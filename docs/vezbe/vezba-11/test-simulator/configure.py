#!/usr/bin/env python3
"""Primenjuje komande podešavanja iz src/commands.py redom, kao u rešenju (OVS, FRR, serveri, EXT)."""
import sys, os, time, pathlib
SKIP = os.environ.get('SKIP', '').split(',')  # cvorovi koji su podeseni kroz pravu konzolu (conblock.mjs)
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent)); sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent.parent / "src"))
from lib import *; from commands import CMDS
for n, num in (("LEAF1-OVS", 1), ("LEAF2-OVS", 2)):
    if n in SKIP: continue
    print(f"== {n}"); print(sh(n, CMDS["ovs"].replace("N=1 ", f"N={num} "), check=True))
for key, n in (("frr_spine1", "SPINE1"), ("frr_spine2", "SPINE2"), ("frr_leaf1r", "LEAF1-R"), ("frr_leaf2r", "LEAF2-R"), ("frr_gw", "GW")):
    if n in SKIP: continue
    print(f"== {n}"); print(vtysh_script(n, CMDS[key]))
    if n.startswith("LEAF"): print(sh(n, CMDS["anycast_mac"], check=True))
for n, k in (("SRV1", "srv1_cfg"), ("SRV2", "srv2_cfg"), ("EXT", "ext_cfg")):
    if n in SKIP: continue
    print(f"== {n}"); print(sh(n, CMDS[k], check=True))
