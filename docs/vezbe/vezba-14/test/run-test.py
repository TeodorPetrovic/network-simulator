#!/usr/bin/env python3
"""Vežba 14: run every <pre data-dev> block of the solution fragments verbatim on the
Lab 18 docker topology (student start state), drive the real Flowdeck UI where the
fragments say <!--test:...-->, check results, write test/outputs.json and img/*.png.

  python3 run-test.py            # full run, topology removed at the end
  python3 run-test.py --keep     # leave v18_* containers/networks

The <pre class="out" data-key="K"> placeholders are filled by build.mjs from outputs.json,
so every output in the PDFs is a real captured one.
"""
from __future__ import annotations

import html
import json
import os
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
import topo14  # noqa: E402
from topo14 import CONTAINERS, FD_PORT, cleanup, exec_sh, setup  # noqa: E402

FRAGS = [ROOT / "task" / "resenje.frag.html", ROOT / "task" / "scenariji-resenje.frag.html"]
IMG = ROOT / "img"
JSON_DIR = ROOT / "json"
OUT_PATH = HERE / "outputs.json"
BASE = f"http://127.0.0.1:{FD_PORT}/api/v1"
KEEP = "--keep" in sys.argv
SW_ADDR = {"ovs-acc1": "10.10.99.251", "ovs-acc2": "10.10.99.252", "ovs-core": "10.10.99.253"}

results = []
outputs = {}
switch_ids = {}


def check(name, ok, detail=""):
    results.append((name, bool(ok), str(detail)[:300].replace("\n", " | ")))
    print(f"CHECK {'PASS' if ok else 'FAIL'}: {name} {str(detail)[:160]!r}"[:260])


def http(method, path, body=None, timeout=90):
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
    try:
        p = subprocess.run(["docker", "exec", ctr, shell, "-c", cmd],
                           stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=timeout)
        text, rc = p.stdout or "", p.returncode
    except subprocess.TimeoutExpired:
        text, rc = "TIMEOUT", 124
    print(f"[{dev}]$ {cmd[:300]}")
    if text.strip():
        print(text.rstrip()[:1500])
    print(f"(rc={rc})")
    return rc, text


# ---------- parsers for outputs -------------------------------------------------
def rx(text):
    """received counts of every 'N packets transmitted, M packets received'."""
    return [int(b) for _a, b in re.findall(r"(\d+) packets transmitted, (\d+) packets received", text)]


def mbits(text, which="receiver"):
    m = None
    for m in re.finditer(r"([\d.]+)\s+([KMG])bits/sec.*?" + which, text):
        pass
    if not m:
        return None
    return float(m.group(1)) * {"K": 0.001, "M": 1.0, "G": 1000.0}[m.group(2)]


def n_open(t):
    return t.count(" open")


def n_to(t):
    return t.count("timed out")


def band_drops(text, meter):
    m = re.search(rf"meter:{meter} .*?\n0: packet_count:(\d+)", text, re.S)
    return int(m.group(1)) if m else None


def tos(t, v):
    return t.count(f"tos {v}") == 3 and t.count("tos ") == 3


CHECKS = {
    "b0-guest": lambda t: rx(t) == [2, 2, 2],
    "b0-iot": lambda t: rx(t) == [2, 2],
    "b0-staff": lambda t: rx(t) == [2, 2],
    "core-show": lambda t: 'Manager "ptcp:6640"' in t and 'Controller "ptcp:6653"' in t and "fail_mode: standalone" in t,
    "after-main": lambda t: "WEB 10.10.50.21" in t,
    "fd-reach": lambda t: rx(t) == [2] and n_open(t) == 4,
    "s1-admin-ok": lambda t: n_open(t) == 5,
    "s1-admin-no": lambda t: n_to(t) == 2 and rx(t) == [0],
    "s1-staff-ok": lambda t: "WEB 10.10.50.21" in t and n_open(t) == 1 and "INTERNET (EXT)" in t,
    "s1-staff-no": lambda t: n_to(t) == 3 and rx(t) == [0],
    "s1-staff2": lambda t: "WEB 10.10.50.21" in t,
    "s1-fd": lambda t: rx(t) == [2] and n_open(t) == 1,
    "s1-dump": lambda t: bool(re.search(r"n_packets=[1-9]\d*,[^\n]*priority=299,ip,nw_src=10\.10\.99\.0/24 actions=drop", t))
                         and bool(re.search(r"n_packets=[1-9]\d*,[^\n]*priority=210,ip,nw_src=10\.10\.10\.0/24,nw_dst=10\.0\.0\.0/8 actions=drop", t)),
    "s1-fd-admin": lambda t: n_open(t) == 2,
    "s1-fd-staff": lambda t: "WEB 10.10.50.21" in t and n_to(t) == 2,
    "s2-guest-ok": lambda t: "INTERNET (EXT)" in t and n_open(t) == 1,
    "s2-guest-no": lambda t: n_to(t) == 3 and rx(t) == [0],
    "s2-rate-staff": lambda t: (mbits(t) or 0) > 20,
    "s2-rate-guest": lambda t: 0.5 <= (mbits(t) or 0) <= 4.6,
    "s2-meter": lambda t: "meter:3" in t and (band_drops(t, 3) or 0) > 0,
    "s2-fd-guest": lambda t: "INTERNET (EXT)" in t and n_to(t) == 1 and 0.5 <= (mbits(t) or 0) <= 4.6,
    "s3-tos-before": lambda t: tos(t, "0x0"),
    "s3-iot-ok": lambda t: n_open(t) == 1 and "NVR 10.10.50.41" in t and 0.2 <= (mbits(t) or 0) <= 0.8,
    "s3-iot-no": lambda t: n_to(t) == 3 and rx(t) == [0],
    "s3-tos-after": lambda t: tos(t, "0xb8"),
    "s3-phone-no": lambda t: n_to(t) == 1 and rx(t) == [0],
    "s3-meters": lambda t: "meter:4" in t and "meter:5" in t and "packet_in_count:0" not in t and (band_drops(t, 4) or 0) > 0,
    "s3-fd-tos": lambda t: tos(t, "0xb8"),
    "s3-fd-iot": lambda t: n_open(t) == 1 and n_to(t) == 1 and 0.2 <= (mbits(t) or 0) <= 0.8,
    "s3-ss-broken": lambda t: "HTTP 000" in t,
    "s3-ss-restored": lambda t: "WEB 10.10.50.21" in t,
}


# ---------- Flowdeck helpers ---------------------------------------------------
def node(*args):
    env = dict(os.environ, V14_URL=f"http://127.0.0.1:{FD_PORT}", V14_IMG=str(IMG))
    p = subprocess.run(["node", str(HERE / "screenshots.mjs"), *args], capture_output=True,
                       text=True, env=env, timeout=300, cwd=HERE)
    print(p.stdout.strip()[-300:], p.stderr.strip()[-600:])
    return p.returncode == 0


def refresh_switch_ids():
    st, lst = http("GET", "/switches")
    for s in lst or []:
        for key, addr in SW_ADDR.items():
            if s.get("address") == addr:
                switch_ids[key] = s["id"]
    return lst


def name_re(sw):
    return {"ovs-acc1": "ACC1|251", "ovs-acc2": "ACC2|252", "ovs-core": "CORE|253"}[sw]


def pending(sw):
    st, p = http("GET", f"/switches/{switch_ids[sw]}/sync/pending")
    return p if st == 200 else None


def test_action(name, args):
    if name == "fd-explicit":
        check("screenshot add-switch", node("add-switch"))
        st, sw = http("POST", "/switches", {"name": "OVS-CORE", "address": "10.10.99.253", "bridge": "main-net"})
        check("explicit POST /switches 201", st == 201, sw)
        check("explicit remote tcp:10.10.99.253", (sw or {}).get("container") == "tcp:10.10.99.253", sw)
        switch_ids["ovs-core"] = (sw or {}).get("id")
        st, c = http("POST", f"/switches/{switch_ids['ovs-core']}/connect")
        check("explicit connect OVS-CORE", st == 200 and (c or {}).get("status") == "connected", c)
    elif name == "fd-scan":
        check("screenshot discovery (UI scan 10.10.99.0/24)", node("discovery"))
        lst = refresh_switch_ids()
        addrs = {s.get("address") for s in lst or []}
        check("scan added ACC1 and ACC2, OVS-CORE not duplicated",
              addrs == set(SW_ADDR.values()) and len(lst) == 3, [(s.get("name"), s.get("address")) for s in lst or []])
        for key in SW_ADDR:
            st, c = http("POST", f"/switches/{switch_ids[key]}/connect")
            check(f"connect {key}", st == 200 and (c or {}).get("status") == "connected", c)
        check("screenshot switches", node("switches"))
        check("screenshot empty Slices page", node("slices-empty"))
    elif name == "fd-import":
        sw, fname = args.split()
        shot = "-"
        check(f"UI import {fname} on {sw}", node("import", switch_ids[sw], str(JSON_DIR / fname), shot))
        time.sleep(1.5)
        st, d = http("GET", f"/switches/{switch_ids[sw]}/flows?source=desired")
        check(f"desired flows stored on {sw}", st == 200 and len(d or []) > 50, len(d or []))
    elif name == "fd-tab":
        sw, tab = args.split()
        check(f"screenshot tab {tab}", node("tab", switch_ids[sw], tab))
    elif name == "fd-status":
        for key in SW_ADDR:
            st, s = http("GET", f"/switches/{switch_ids[key]}")
            check(f"Flowdeck still connected to {key}", st == 200 and (s or {}).get("status") == "connected", s)
        rc, text = run_dev("flowdeck", "ping -c 2 -W 2 10.10.99.251 | grep transmitted")
        check("FLOWDECK reaches OVS-ACC1 .251", rx(text) == [2], text)
    elif name == "fd-owner":
        sw = args.strip()
        st, flows = http("GET", f"/switches/{switch_ids[sw]}/flows")
        owners = {f.get("owner") for f in flows or []}
        check("owners: slice:mgmt, slice:staff, manual", {"slice:mgmt", "slice:staff", "manual"} <= owners, owners)
        slice_flow = next(f for f in flows if f.get("owner") == "slice:mgmt")
        st, body = http("DELETE", f"/switches/{switch_ids[sw]}/flows/{slice_flow['id']}")
        check("slice-owned flow is locked (DELETE 409 owned_by_slice)", st == 409 and "owned_by_slice" in json.dumps(body), body)
        check("screenshot Flows tab (Owner column)", node("tab", switch_ids[sw], "Flows", "6653"))
    elif name == "fd-slices":
        sw, png = args.split()
        st, status = http("GET", f"/switches/{switch_ids[sw]}/slices/status")
        names = {s["name"] for s in status or []}
        check(f"slice status counters {sw}", st == 200 and len(names) >= 2 and any(s["packets"] > 0 for s in status), status)
        check(f"slice states in_sync {sw}", all(s["state"] == "in_sync" for s in status), status)
        check(f"screenshot {png}", node("slices", name_re(sw), png))
    elif name == "fd-matrix":
        sw, png = args.split()
        check(f"screenshot {png}", node("matrix", name_re(sw), png))
    elif name == "fd-addslice":
        check("screenshot Add slice form", node("addslice", name_re(args.strip())))
        # the same guest slice through the API must equal the imported one (preview round trip)
        st, prev = http("POST", "/slices/preview", {"slices": json.loads((JSON_DIR / "scenario-2-guest.json").read_text())["slices"]})
        check("POST /slices/preview expands guest with except", st == 200 and any(
            f.get("cookie") for f in (prev or {}).get("flows", [])), (prev or {}).get("meters"))
    elif name == "fd-safesync":
        sw = args.strip()
        check("UI import bad-staff-no-web (desired only)", node("import", switch_ids[sw], str(JSON_DIR / "bad-staff-no-web.json"), "-", "noapply"))
        check("UI Drift → Sync with auto-rollback (no Confirm)", node("safesync", switch_ids[sw]))
        p = pending(sw)
        check("rollback timer is running", bool(p) and p.get("seconds_left", 0) > 0, p)
    elif name == "fd-wait-rollback":
        sw = args.strip()
        end = time.time() + 90
        while time.time() < end and pending(sw):
            time.sleep(2)
        check("auto-rollback fired (no pending timer)", pending(sw) is None)
        st, s = http("GET", f"/switches/{switch_ids[sw]}")
        check("Flowdeck still connected after rollback", (s or {}).get("status") == "connected", s)
    elif name == "fd-lockout":
        sw = args.strip()
        check("UI import bad-mgmt-no-switches (desired only)", node("import", switch_ids[sw], str(JSON_DIR / "bad-mgmt-no-switches.json"), "-", "noapply"))
        st, body = http("POST", f"/switches/{switch_ids[sw]}/sync", {"rollback_seconds": 20})
        codes = [w["code"] for w in (body or {}).get("warnings", [])]
        check("Sync refused: 409 management_path_blocked", st == 409 and "management_path_blocked" in codes, body)
        check("UI shows the safety warning", node("lockout", switch_ids[sw]))
        st, s = http("GET", f"/switches/{switch_ids[sw]}")
        check("switch untouched, still connected", (s or {}).get("status") == "connected", s)
    else:
        raise RuntimeError("unknown test action " + name)


# ---------- main ---------------------------------------------------------------
TOKEN = re.compile(
    r'<pre data-dev="([^"]+)"(?: data-rc="([^"]*)")?><code>(.*?)</code></pre>'
    r'|<pre class="out" data-key="([^"]+)"></pre>'
    r'|<!--test:([\w-]+)(?: (.*?))?-->'
    r'|<h3[^>]*>(.*?)</h3>', re.S)


def main():
    IMG.mkdir(exist_ok=True)
    print("##### topology (student start state, real flowdeck)")
    setup()
    time.sleep(3)
    # warm-up: ARP and MAC learning across the three switches before the first timed check
    for dev in ("admin", "staff1", "guest1", "staff2", "iot-cam1", "phone1"):
        for ip in ("10.10.50.21", "10.10.50.31", "10.10.50.41", "10.10.50.51", "203.0.113.10"):
            run_dev(dev, f"ping -c 1 -W 2 {ip} >/dev/null")
    _, show = run_dev("ovs-core", "ovs-vsctl list-ports br0 | tr '\\n' ' '")
    check("start state: OVS-CORE ports in br0", show.split() == [f"eth{i}" for i in range(8)], show)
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
            dev, rcmode, code, key, act, aargs, h3 = m.groups()
            if h3 is not None:
                print("\n#####", html.unescape(re.sub("<[^>]+>", "", h3)))
            elif dev:
                text_code = html.unescape(code)
                rc, text = run_dev(dev, text_code)
                last = (dev, rc, text)
                if rcmode is None:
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
