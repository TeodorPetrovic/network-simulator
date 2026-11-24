#!/usr/bin/env python3
"""Vežba 13: run every <pre data-dev> block of the solution fragments verbatim on the
Lab 17 docker topology (student start state), drive the real Flowdeck UI where the
fragments say <!--test:...-->, check results, write test/outputs.json and img/*.png.

  python3 run-test.py            # full run, topology removed at the end
  python3 run-test.py --keep     # leave v17_* containers/networks

The <pre class="out" data-key="K"> placeholders of the fragments are filled by
build.mjs from outputs.json (so every output in the PDF is a real captured one).
"""
from __future__ import annotations

import html
import json
import pathlib
import re
import subprocess
import sys
import time
import urllib.error
import urllib.request

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent
sys.path.insert(0, str(HERE))
import topo13  # noqa: E402
from topo13 import CONTAINERS, FD_PORT, cleanup, exec_sh, setup  # noqa: E402

FRAGS = [ROOT / "task" / "resenje.frag.html", ROOT / "task" / "scenariji-resenje.frag.html"]
IMG = ROOT / "img"
JSON_DIR = ROOT / "json"
OUT_PATH = HERE / "outputs.json"
BASE = f"http://127.0.0.1:{FD_PORT}/api/v1"
KEEP = "--keep" in sys.argv

results = []
outputs = {}
log = {}
switch_ids = {}


def check(name, ok, detail=""):
    results.append((name, bool(ok), str(detail)[:300].replace("\n", " | ")))
    print(f"CHECK {'PASS' if ok else 'FAIL'}: {name} {str(detail)[:160]!r}"[:260])


def http(method, path, body=None, timeout=60):
    data = None if body is None else json.dumps(body).encode()
    req = urllib.request.Request(BASE + path, data=data, method=method,
                                 headers={"Content-Type": "application/json"})
    try:
        with urllib.request.urlopen(req, timeout=timeout) as r:
            raw = r.read().decode()
            return r.status, (json.loads(raw) if raw else None)
    except urllib.error.HTTPError as e:
        raw = e.read().decode()
        try:
            return e.code, json.loads(raw)
        except json.JSONDecodeError:
            return e.code, {"raw": raw}


def run_dev(dev, cmd, timeout=120):
    ctr = CONTAINERS[dev]
    shell = "bash" if dev.startswith("ovs") else "sh"
    if "iperf3 -c" in cmd:
        for k in ("upf-embb", "upf-urllc", "upf-mmtc", "upf-urllc2"):
            exec_sh(CONTAINERS[k], "killall -9 iperf3 2>/dev/null; sleep 0.2; "
                    "iperf3 -s -D -p 5201; iperf3 -s -D -p 2152", check=False)
        timeout = max(timeout, 60)
    try:
        p = subprocess.run(["docker", "exec", ctr, shell, "-c", cmd],
                           capture_output=True, text=True, timeout=timeout)
        text, rc = (p.stdout or "") + (p.stderr or ""), p.returncode
    except subprocess.TimeoutExpired:
        text, rc = "TIMEOUT", 124
    print(f"[{dev}]$ {cmd[:300]}")
    if text.strip():
        print(text.rstrip()[:1500])
    print(f"(rc={rc})")
    return rc, text


# ---------- parsers for outputs -------------------------------------------------
def pings(text):
    """list of (tx, rx) from every 'N packets transmitted, M packets received'."""
    return [(int(a), int(b)) for a, b in
            re.findall(r"(\d+) packets transmitted, (\d+) packets received", text)]


def mbits(text, which="receiver"):
    m = None
    for m in re.finditer(r"([\d.]+)\s+([KMG])bits/sec.*?" + which, text):
        pass
    if not m:
        return None
    return float(m.group(1)) * {"K": 0.001, "M": 1.0, "G": 1000.0}[m.group(2)]


def bucket(text, n):
    m = re.search(rf"bucket{n}:packet_count=(\d+)", text)
    return int(m.group(1)) if m else None


def expect_pings(text, ok_rx):
    pr = pings(text)
    return len(pr) == len(ok_rx) and all(
        (rx > 0) if want else (rx == 0) for (tx, rx), want in zip(pr, ok_rx))


def drop_hits(text):
    return [int(x) for x in re.findall(r"n_packets=(\d+),[^\n]*actions=drop", text)]


CHECKS = {
    "netem": lambda t: t.count("netem") == 3 and "delay 20ms" in t and "delay 2ms" in t and "delay 40ms" in t,
    "base-embb": lambda t: expect_pings(t, [1]),
    "base-urllc": lambda t: expect_pings(t, [1]),
    "base-mmtc": lambda t: expect_pings(t, [1]),
    "core-show": lambda t: 'Manager "ptcp:6640"' in t and 'Controller "ptcp:6653"' in t and "fail_mode: standalone" in t,
    "after-mainnet": lambda t: expect_pings(t, [1]),
    "fd-reach": lambda t: expect_pings(t, [1]) and t.count("open") == 4,
    "s1-embb": lambda t: expect_pings(t, [1, 0, 0, 0]),
    "s1-urllc": lambda t: expect_pings(t, [1, 0]),
    "s1-mmtc": lambda t: expect_pings(t, [1, 0]),
    "s1-udp": lambda t: (mbits(t) or 0) > 1.5,
    "s1-dump": lambda t: "nw_tos=40" in t and "nw_tos=184" in t and bool(drop_hits(t)) and max(drop_hits(t)) > 0,
    "s1-fd-dump": lambda t: "nw_tos=40" in t and "nw_tos=184" in t and "actions=drop" in t and "priority=35000" in t,
    "s1-fd-ping": lambda t: expect_pings(t, [1, 0]),
    "s2-base": lambda t: (mbits(t) or 0) > 70,
    "s2-meters": lambda t: "rate=50000" in t and "rate=2000" in t,
    "s2-embb": lambda t: 35 <= (mbits(t) or 0) <= 65,
    "s2-mmtc": lambda t: 1 <= (mbits(t) or 0) <= 4,
    "s2-urllc": lambda t: (mbits(t) or 0) > 70,
    "s2-stats": lambda t: "packet_in_count" in t and "meter:1" in t and "meter:2" in t,
    "s2-fd-meters": lambda t: "rate=50000" in t and "rate=2000" in t,
    "s2-fd-embb": lambda t: 35 <= (mbits(t) or 0) <= 65,
    "sl-embb": lambda t: 35 <= (mbits(t) or 0) <= 65,
    "sl-mmtc": lambda t: 0.5 <= (mbits(t) or 0) <= 4,
    "sl-urllc": lambda t: (mbits(t) or 0) > 70,
    "sl-cross": lambda t: "receiver" not in t and "error" in t,
    "sl-dump": lambda t: bool(re.search(r"n_packets=[1-9]\d*,[^\n]*priority=200[^\n]*nw_dst=10\.17\.0\.22[^\n]*actions=drop", t)),
    "s3-groups": lambda t: "group_id=2,type=ff" in t and "group_id=3,type=ff" in t,
    "s3-ping1": lambda t: expect_pings(t, [1]),
    "s3-ping2": lambda t: pings(t) and pings(t)[0][1] >= 6,
    "s3-gstats": lambda t: (bucket(t, 1) or 0) > 0,
    "s3-ping3": lambda t: pings(t) and pings(t)[0][1] >= 2,
    "s3-select": lambda t: (bucket(t, 0) or 0) > 0 and (bucket(t, 1) or 0) > 0,
    "s3-fd-groups": lambda t: t.count("type=ff") == 2,
    "s3-fd-ping": lambda t: pings(t) and pings(t)[0][1] >= 6,
    "s3-fd-gstats": lambda t: (bucket(t, 1) or 0) > 0,
}


# ---------- Flowdeck helpers ---------------------------------------------------
def node(*args):
    import os
    env = dict(os.environ, V13_URL=f"http://127.0.0.1:{FD_PORT}", V13_IMG=str(IMG))
    p = subprocess.run(["node", str(HERE / "screenshots.mjs"), *args], capture_output=True,
                       text=True, env=env, timeout=240, cwd=HERE)
    print(p.stdout.strip()[-300:], p.stderr.strip()[-600:])
    return p.returncode == 0


def refresh_switch_ids():
    st, lst = http("GET", "/switches")
    for s in lst or []:
        if s.get("address") == "10.17.0.252":
            switch_ids["ovs-core"] = s["id"]
        if s.get("address") == "10.17.0.251":
            switch_ids["ovs-agg"] = s["id"]
    return lst


def test_action(name, args):
    if name == "fd-explicit":
        check("screenshot add-switch", node("add-switch"))
        st, sw = http("POST", "/switches", {"name": "OVS-CORE", "address": "10.17.0.252", "bridge": "main-net"})
        check("explicit POST /switches 201", st == 201, sw)
        check("explicit remote tcp:10.17.0.252", (sw or {}).get("container") == "tcp:10.17.0.252", sw)
        switch_ids["ovs-core"] = (sw or {}).get("id")
        st, c = http("POST", f"/switches/{switch_ids['ovs-core']}/connect")
        check("explicit connect OVS-CORE", st == 200 and (c or {}).get("status") == "connected", c)
    elif name == "fd-scan":
        check("screenshot discovery (UI scan 10.17.0.0/24)", node("discovery"))
        lst = refresh_switch_ids()
        addrs = {s.get("address") for s in lst or []}
        check("scan added OVS-AGG, OVS-CORE not duplicated",
              addrs == {"10.17.0.251", "10.17.0.252"} and len(lst) == 2, [s.get("name") for s in lst or []])
        for key in ("ovs-agg", "ovs-core"):
            st, c = http("POST", f"/switches/{switch_ids[key]}/connect")
            check(f"connect {key}", st == 200 and (c or {}).get("status") == "connected", c)
        check("screenshot switches", node("switches"))
    elif name == "fd-import":
        sw, fname = args.split()
        shot = ["import-s1.png"] if fname.startswith("scenario-1") else []
        check(f"UI import {fname} on {sw}",
              node("import", switch_ids[sw], str(JSON_DIR / fname), *shot))
        time.sleep(1.5)
    elif name == "fd-tab":
        sw, tab = args.split()
        check(f"screenshot tab {tab}", node("tab", switch_ids[sw], tab))
    elif name == "fd-status":
        for key in ("ovs-agg", "ovs-core"):
            st, s = http("GET", f"/switches/{switch_ids[key]}")
            check(f"Flowdeck still connected to {key}", st == 200 and (s or {}).get("status") == "connected", s)
        rc, text = run_dev("flowdeck", "ping -c 2 -W 2 10.17.0.252 | grep transmitted")
        check("FLOWDECK reaches OVS-CORE .252", expect_pings(text, [1]), text)
    else:
        raise RuntimeError("unknown test action " + name)


# ---------- main ---------------------------------------------------------------
TOKEN = re.compile(
    r'<pre data-dev="([^"]+)"><code>(.*?)</code></pre>'
    r'|<pre class="out" data-key="([^"]+)"></pre>'
    r'|<!--test:([\w-]+)(?: (.*?))?-->'
    r'|<h3[^>]*>(.*?)</h3>', re.S)


def main():
    IMG.mkdir(exist_ok=True)
    # bundles in this exercise are copies of the lab bundles
    for f in (ROOT.parents[1] / "5g-slicing" / "json").glob("scenario-*.json"):
        check(f"json/{f.name} equals docs/5g-slicing/json", (JSON_DIR / f.name).read_text() == f.read_text())
    print("##### topology (student start state, real flowdeck)")
    setup(real_flowdeck=True)
    time.sleep(3)
    # start state: every ethN in br0, no main-net
    _, show = run_dev("ovs-core", "ovs-vsctl list-ports br0 | tr '\\n' ' '")
    check("start state: OVS-CORE ports in br0", show.split() == ["eth0", "eth1", "eth2", "eth3", "eth4"], show)
    for _ in range(40):
        try:
            if http("GET", "/switches")[0] == 200:
                break
        except Exception:
            pass
        time.sleep(1)
    last = None
    for frag in FRAGS:
        src = frag.read_text()
        for m in TOKEN.finditer(src):
            dev, code, key, act, aargs, h3 = m.groups()
            if h3 is not None:
                print("\n#####", html.unescape(re.sub("<[^>]+>", "", h3)))
            elif dev:
                text_code = html.unescape(code)
                rc, text = run_dev(dev, text_code)
                last = (dev, rc, text)
                check(f"rc=0 [{dev}] {text_code.splitlines()[0][:60]}", rc == 0, text[-200:])
            elif key:
                dev, rc, text = last
                outputs[key] = text.rstrip()
                fn = CHECKS.get(key)
                check(f"output {key}", bool(fn and fn(text)), text[-250:])
            elif act:
                test_action(act, aargs)
    missing = [k for k in CHECKS if k not in outputs]
    check("every CHECKS key was produced", not missing, missing)

    print("\n===== SUMMARY")
    n_ok = sum(1 for _n, ok, _d in results if ok)
    for n, ok, d in results:
        if not ok:
            print("FAIL", n, d)
    print(f"{n_ok}/{len(results)} PASS")
    OUT_PATH.write_text(json.dumps({
        "pass": n_ok, "total": len(results),
        "checks": [{"name": n, "ok": ok, "detail": d} for n, ok, d in results],
        "outputs": outputs,
    }, indent=2, ensure_ascii=False))
    print("wrote", OUT_PATH)
    if not KEEP:
        cleanup()
        print("cleaned")
    sys.exit(0 if n_ok == len(results) else 1)


if __name__ == "__main__":
    try:
        main()
    except Exception as exc:
        print("RUN-TEST FAILED", exc)
        if not KEEP:
            cleanup()
        raise
