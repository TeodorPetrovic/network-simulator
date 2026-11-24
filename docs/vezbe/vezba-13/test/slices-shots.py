#!/usr/bin/env python3
"""Screenshots of the Flowdeck Slices page (5G slices) for Vežba 13: empty page and the
three slices of json/slices-lab.json on OVS-CORE with live status. Removes the topology after."""
import json, os, pathlib, subprocess, sys, time, urllib.request
HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import topo13
from topo13 import CONTAINERS, FD_PORT, exec_sh, t17
BASE = f"http://127.0.0.1:{FD_PORT}/api/v1"
IMG = HERE.parent / "img"
SHOTS = HERE.parents[1] / "vezba-14" / "test" / "screenshots.mjs"

def http(m, p, b=None):
    r = urllib.request.Request(BASE + p, data=None if b is None else json.dumps(b).encode(), method=m, headers={"Content-Type": "application/json"})
    return json.loads(urllib.request.urlopen(r, timeout=90).read() or b"null")

def shot(*a):
    env = dict(os.environ, V14_URL=f"http://127.0.0.1:{FD_PORT}", V14_IMG=str(IMG))
    p = subprocess.run(["node", str(SHOTS), *a], env=env, capture_output=True, text=True, cwd=SHOTS.parent)
    print(p.stdout.strip(), p.stderr.strip()[-300:]); assert p.returncode == 0

try:
    topo13.setup(real_flowdeck=True)
    time.sleep(4)
    t17.configure_ovs("ovs-agg"); t17.configure_ovs("ovs-core"); time.sleep(3)
    print(exec_sh(CONTAINERS["flowdeck"], "ping -c 2 -W 2 10.17.0.252", check=False)[1][-120:])
    for _ in range(40):
        try: http("GET", "/switches"); break
        except Exception: time.sleep(1)
    sw = http("POST", "/switches", {"name": "OVS-CORE", "address": "10.17.0.252", "bridge": "main-net"})
    http("POST", f"/switches/{sw['id']}/connect")
    shot("slices-empty"); os.replace(IMG / "slices-empty.png", IMG / "slices-empty.png")
    bundle = json.loads((HERE.parent / "json" / "slices-lab.json").read_text())
    r = http("POST", f"/switches/{sw['id']}/import", {"bundle": bundle, "mode": "replace", "apply": True})
    print(r)
    for ue, ip in (("ue-embb", "10.17.0.21"), ("ue-urllc", "10.17.0.22"), ("ue-mmtc", "10.17.0.24")):
        exec_sh(CONTAINERS[ue], f"timeout 6 iperf3 -c {ip} -u -b 20M -p 2152 -t 3 >/dev/null 2>&1; ping -c 3 -W 1 {ip} >/dev/null", check=False)
    time.sleep(3)
    shot("slices", "CORE|252", "slices-5g.png")
finally:
    topo13.cleanup()
