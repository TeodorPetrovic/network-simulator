#!/usr/bin/env python3
"""PART 1 of Vežba 12: OVS setup commands from resenje.frag.html, Flowdeck
passive scan + explicit add, JSON import/export, Sync/Drift, screenshots.

Run three times from a clean slate. Writes test/part1-outputs.json.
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
RESENJE = ROOT / "task" / "resenje.frag.html"
JSON_DIR = ROOT / "json"
IMG_DIR = ROOT / "img"
OUT_PATH = HERE / "part1-outputs.json"
SCREEN_JS = HERE / "screenshots.mjs"

PREFIX = "v12p1"
HOST_IMAGE = "v12-host:local"
OVS_IMAGE = "gns3/openvswitch:latest"
FD_IMAGE = "flowdeck:latest"
FD_PORT = int(os.environ.get("V12P1_PORT", "3095"))
BASE = f"http://127.0.0.1:{FD_PORT}"

NETS = {
    "pc1": f"{PREFIX}_pc1",
    "pc2": f"{PREFIX}_pc2",
    "o12": f"{PREFIX}_o12",
    "o13": f"{PREFIX}_o13",
    "fd": f"{PREFIX}_fd",
    "web": f"{PREFIX}_web",
    "o23": f"{PREFIX}_o23",
    "db": f"{PREFIX}_db",
    "pub": f"{PREFIX}_pub",
}
CONTAINERS = {
    "ovs1": f"{PREFIX}_ovs1",
    "ovs2": f"{PREFIX}_ovs2",
    "ovs3": f"{PREFIX}_ovs3",
    "pc1": f"{PREFIX}_pc1",
    "pc2": f"{PREFIX}_pc2",
    "web": f"{PREFIX}_web",
    "db": f"{PREFIX}_db",
    "flowdeck": f"{PREFIX}_flowdeck",
}
OVS_PORTS = {
    "ovs1": ["eth0", "eth1", "eth2", "eth3", "eth4"],
    "ovs2": ["eth0", "eth1", "eth2"],
    "ovs3": ["eth0", "eth1", "eth2"],
}
HOSTS = {
    "pc1": ("10.0.0.11", "eth0"),
    "pc2": ("10.0.0.12", "eth0"),
    "web": ("10.0.0.21", "eth0"),
    "db": ("10.0.0.31", "eth0"),
}

KEEP = "--keep" in sys.argv
results = []
outputs = {}
api_log = {}


def check(name, ok, detail=""):
    results.append((name, bool(ok), str(detail)[:800]))
    print(f"CHECK {'PASS' if ok else 'FAIL'}: {name} {detail}"[:500])


def sh(cmd, check_rc=True, timeout=120):
    p = subprocess.run(
        cmd,
        shell=isinstance(cmd, str),
        capture_output=True,
        text=True,
        timeout=timeout,
    )
    if check_rc and p.returncode != 0:
        raise RuntimeError(
            f"cmd failed ({p.returncode}): {cmd}\n{p.stdout}\n{p.stderr}"
        )
    return p.returncode, p.stdout, p.stderr


def docker(*args, check_rc=True, timeout=120):
    return sh(["docker", *args], check_rc=check_rc, timeout=timeout)


def exec_sh(ctr, cmd, check_rc=True, timeout=120):
    return docker("exec", ctr, "sh", "-c", cmd, check_rc=check_rc, timeout=timeout)


def exec_bash(ctr, cmd, timeout=120):
    p = subprocess.run(
        ["docker", "exec", ctr, "bash", "-c", cmd],
        capture_output=True,
        text=True,
        timeout=timeout,
    )
    return p.returncode, (p.stdout or "") + (p.stderr or "")


def cleanup():
    for c in CONTAINERS.values():
        docker("rm", "-f", c, check_rc=False)
    for n in NETS.values():
        docker("network", "rm", n, check_rc=False)


def ensure_host_image():
    rc, _, _ = docker("image", "inspect", HOST_IMAGE, check_rc=False)
    if rc == 0:
        return
    docker(
        "build", "-t", HOST_IMAGE, "-f", str(HERE / "Dockerfile.host"), str(HERE),
        timeout=180,
    )


def create_nets():
    for i, name in enumerate(NETS.values(), start=1):
        extra = [] if name.endswith("_pub") else ["--internal"]
        docker(
            "network", "create", *extra, "--subnet", f"172.31.{140 + i}.0/24", name
        )


def start_ovs(name, first_net):
    docker(
        "run", "-d", "--name", CONTAINERS[name], "--hostname", name.upper(),
        "--privileged", "--network", first_net,
        "--sysctl", "net.ipv6.conf.all.disable_ipv6=1",
        "--entrypoint", "sleep", OVS_IMAGE, "infinity",
    )


def start_host(name, first_net):
    docker(
        "run", "-d", "--name", CONTAINERS[name], "--hostname", name.upper(),
        "--privileged", "--network", first_net,
        "--sysctl", "net.ipv6.conf.all.disable_ipv6=1",
        HOST_IMAGE, "sleep", "infinity",
    )


def init_ovs(key):
    ctr = CONTAINERS[key]
    exec_sh(ctr, "/etc/openvswitch/init.sh >/dev/null 2>&1 || true", check_rc=False)
    time.sleep(0.5)
    for p in OVS_PORTS[key]:
        exec_sh(ctr, f"ip addr flush dev {p} 2>/dev/null; ip link set {p} up", check_rc=False)


def configure_host(key):
    ctr = CONTAINERS[key]
    ip, iface = HOSTS[key]
    exec_sh(
        ctr,
        f"ip addr flush dev {iface}; ip addr add {ip}/24 dev {iface}; "
        f"ip link set {iface} up",
    )
    if key == "web":
        exec_sh(
            ctr,
            "mkdir -p /www && echo web-ok > /www/index.html && "
            "dd if=/dev/zero of=/www/big.bin bs=1M count=2 status=none && "
            "httpd -p 80 -h /www",
        )
    if key == "db":
        exec_sh(ctr, "iperf3 -s -p 5201 -D")
        exec_sh(ctr, "nohup nc -l -k -p 5432 >/tmp/nc5432.log 2>&1 &")


def setup_topo():
    cleanup()
    ensure_host_image()
    create_nets()
    start_ovs("ovs1", NETS["pc1"])
    docker("network", "connect", NETS["pc2"], CONTAINERS["ovs1"])
    docker("network", "connect", NETS["o12"], CONTAINERS["ovs1"])
    docker("network", "connect", NETS["o13"], CONTAINERS["ovs1"])
    docker("network", "connect", NETS["fd"], CONTAINERS["ovs1"])
    start_ovs("ovs2", NETS["web"])
    docker("network", "connect", NETS["o12"], CONTAINERS["ovs2"])
    start_ovs("ovs3", NETS["db"])
    docker("network", "connect", NETS["o13"], CONTAINERS["ovs3"])
    start_host("pc1", NETS["pc1"])
    start_host("pc2", NETS["pc2"])
    start_host("web", NETS["web"])
    start_host("db", NETS["db"])
    docker(
        "run", "-d", "--name", CONTAINERS["flowdeck"], "--hostname", "FLOWDECK",
        "--network", NETS["pub"],
        "--cap-add", "NET_ADMIN",
        "--cap-add", "NET_RAW",
        "-p", f"127.0.0.1:{FD_PORT}:3095",
        "--sysctl", "net.ipv6.conf.all.disable_ipv6=1",
        FD_IMAGE,
    )
    docker("network", "connect", NETS["fd"], CONTAINERS["flowdeck"])
    for key in ("ovs1", "ovs2", "ovs3"):
        init_ovs(key)
    for key in HOSTS:
        configure_host(key)
    # Cable OVS2–OVS3 exists (eth2 present) but is down, like a suspended link.
    docker("network", "connect", NETS["o23"], CONTAINERS["ovs2"])
    docker("network", "connect", NETS["o23"], CONTAINERS["ovs3"])
    for ctr in (CONTAINERS["ovs2"], CONTAINERS["ovs3"]):
        exec_sh(
            ctr,
            "ip addr flush dev eth2 2>/dev/null; ip link set eth2 down",
            check_rc=False,
        )
    _, nets, _ = docker(
        "inspect",
        "-f",
        "{{range $k,$v := .NetworkSettings.Networks}}{{$k}} {{$v.IPAddress}}\n{{end}}",
        CONTAINERS["flowdeck"],
    )
    fd_ip = ""
    for line in nets.splitlines():
        parts = line.split()
        if len(parts) == 2 and parts[0] == NETS["fd"]:
            fd_ip = parts[1]
    _, addr, _ = exec_sh(
        CONTAINERS["flowdeck"], "ip -o -4 addr show", check_rc=False
    )
    lab_if = None
    for line in addr.splitlines():
        cols = line.split()
        if len(cols) >= 4 and (fd_ip and fd_ip in cols[3]):
            lab_if = cols[1].rstrip(":")
            break
    if lab_if is None:
        _, names, _ = exec_sh(
            CONTAINERS["flowdeck"],
            "ip -o link show | awk -F': ' '{print $2}'",
            check_rc=False,
        )
        ifaces = [n.split("@")[0] for n in names.splitlines() if n and n != "lo"]
        lab_if = ifaces[-1] if ifaces else "eth1"
    rc, out, err = exec_sh(
        CONTAINERS["flowdeck"],
        f"ip addr add 10.0.0.2/24 dev {lab_if} || true; ip link set {lab_if} up; "
        f"ip -o -4 addr show dev {lab_if}",
        check_rc=False,
    )
    if "10.0.0.2" not in (out or ""):
        raise RuntimeError(f"could not set 10.0.0.2 on {lab_if}: {out} {err}")
    return lab_if


def resume_o23():
    for ctr in (CONTAINERS["ovs2"], CONTAINERS["ovs3"]):
        exec_sh(
            ctr,
            "ovs-vsctl --if-exists del-port br0 eth2 || true; "
            "ovs-vsctl --may-exist add-port main-net eth2; "
            "ip addr flush dev eth2 2>/dev/null; ip link set eth2 up",
            check_rc=False,
        )


def split_cmds(code: str):
    cmds, cur, heredoc = [], "", None
    for line in code.split("\n"):
        if heredoc:
            cur = cur + "\n" + line
            if line.strip() == heredoc:
                cmds.append(cur)
                cur, heredoc = "", None
            continue
        m = re.search(r"<<\s*['\"]?(\w+)['\"]?\s*$", line)
        cur = cur + "\n" + line if cur else line
        if m and not line.endswith("\\"):
            heredoc = m.group(1)
            continue
        if not line.endswith("\\"):
            cmds.append(cur)
            cur = ""
    if cur:
        cmds.append(cur)
    return [c for c in cmds if c.strip()]


def parse_blocks(src: str):
    tokens = re.finditer(
        r"<h3[^>]*>(.*?)</h3>|<pre data-dev=\"([^\"]+)\"><code>(.*?)</code></pre>",
        src,
        re.S,
    )
    sections = []
    for t in tokens:
        if t.group(1) is not None and t.group(2) is None:
            sections.append((html.unescape(re.sub("<[^>]+>", "", t.group(1))), []))
        else:
            if not sections:
                sections.append(("preamble", []))
            sections[-1][1].append((t.group(2), html.unescape(t.group(3))))
    return sections


def ping_ok(text):
    m = re.search(r"(\d+) packets transmitted, (\d+) packets received", text)
    return bool(m and int(m.group(1)) > 0 and int(m.group(2)) == int(m.group(1)))


def http_json(method, path, body=None, timeout=60):
    data = None if body is None else json.dumps(body).encode()
    req = urllib.request.Request(
        BASE + path,
        data=data,
        method=method,
        headers={"Content-Type": "application/json"},
    )
    try:
        with urllib.request.urlopen(req, timeout=timeout) as r:
            raw = r.read()
            parsed = json.loads(raw) if raw else None
            return r.status, parsed, raw.decode()
    except urllib.error.HTTPError as e:
        raw = e.read().decode()
        try:
            parsed = json.loads(raw)
        except json.JSONDecodeError:
            parsed = {"raw": raw}
        return e.code, parsed, raw


def wait_flowdeck(timeout=40):
    deadline = time.time() + timeout
    last = ""
    while time.time() < deadline:
        try:
            st, parsed, raw = http_json("GET", "/api/v1/switches")
            if st == 200:
                return
            last = raw
        except Exception as exc:
            last = str(exc)
        time.sleep(0.5)
    raise RuntimeError(f"Flowdeck UI not ready: {last}")


def run_resenje():
    src = RESENJE.read_text()
    sections = parse_blocks(src)
    for title, blocks in sections:
        print(f"\n##### {title}")
        if "Resume" in title:
            resume_o23()
            outputs[title] = [{"dev": "sim", "cmd": "resume OVS2-OVS3", "rc": 0, "out": "connected"}]
            continue
        sec_out = []
        for devs, code in blocks:
            for cmd in split_cmds(code):
                timeout = 90
                if cmd.strip().startswith("sleep"):
                    try:
                        timeout = max(timeout, int(cmd.split()[1]) + 5)
                    except (IndexError, ValueError):
                        timeout = max(timeout, 40)
                for dev in devs.split():
                    ctr = CONTAINERS[dev]
                    if dev.startswith("ovs"):
                        rc, text = exec_bash(ctr, cmd, timeout=timeout)
                    else:
                        rc, out, err = exec_sh(ctr, cmd, check_rc=False, timeout=timeout)
                        text = (out or "") + (err or "")
                    print(f"[{dev}]$ {cmd[:200]}")
                    if text.strip():
                        print(text.rstrip()[:1500])
                    print(f"(rc={rc})")
                    sec_out.append((dev, cmd, rc, text))
                    if rc != 0 and "|| true" not in cmd and "2>/dev/null" not in cmd:
                        # persist cat and add-remote || true are fine; others should work
                        if not cmd.strip().startswith("cat >>"):
                            check(f"cmd rc=0 {dev}: {cmd.splitlines()[0][:60]}", rc == 0, text[-200:])
        outputs[title] = [
            {"dev": d, "cmd": c, "rc": r, "out": o} for d, c, r, o in sec_out
        ]


def starter_bundle():
    return json.loads((JSON_DIR / "scenario-1-acl-starter.json").read_text())


def hello_bundle():
    return json.loads((JSON_DIR / "hello.json").read_text())


def bad_bundle():
    return {
        "format": "flowdeck/v1",
        "flows": [{"priority": 70000, "actions": [{"type": "drop"}]}],
    }


def flowdeck_api():
    wait_flowdeck()
    _, mgr, _ = exec_sh(
        CONTAINERS["ovs1"],
        "ovs-vsctl get-manager; echo ---; "
        "ovs-appctl -t ovsdb-server ovsdb-server/list-remotes; echo ---; "
        "grep 19F0 /proc/net/tcp /proc/net/tcp6 2>/dev/null || true",
        check_rc=False,
    )
    api_log["ovs1_manager"] = mgr
    print("OVS1 manager\n", mgr)
    _, fdnet, _ = exec_sh(
        CONTAINERS["flowdeck"],
        "ip -o -4 addr; echo ---; "
        "ping -c 2 -W 2 10.0.0.251; echo ---; "
        "ping -c 1 -W 2 10.0.0.252; echo ---; "
        "(nc -z -w 2 10.0.0.251 6640 && echo nc6640_ok) || echo nc6640_fail; "
        "(nc -z -w 2 10.0.0.251 6653 && echo nc6653_ok) || echo nc6653_fail",
        check_rc=False,
    )
    api_log["flowdeck_reach"] = fdnet
    print("FLOWDECK reach\n", fdnet)
    check("Flowdeck ping OVS1 .251", ping_ok(fdnet), fdnet[-300:])
    st, ovs2, raw = http_json(
        "POST",
        "/api/v1/switches",
        {"name": "OVS2", "address": "10.0.0.252", "bridge": "main-net"},
    )
    api_log["create_ovs2"] = {"status": st, "body": ovs2}
    check("explicit POST /switches 201", st == 201, raw[:300])
    check("explicit address 10.0.0.252", (ovs2 or {}).get("address") == "10.0.0.252", ovs2)
    check("explicit access remote", (ovs2 or {}).get("access") == "remote", ovs2)
    check("explicit container tcp:10.0.0.252", (ovs2 or {}).get("container") == "tcp:10.0.0.252", ovs2)
    ovs2_id = (ovs2 or {}).get("id")

    st, scan, raw = http_json(
        "POST",
        "/api/v1/discovery/network-scan",
        {"cidrs": ["10.0.0.0/24"], "auto_add": True},
        timeout=90,
    )
    api_log["scan"] = {"status": st, "body": scan}
    check("scan HTTP 200", st == 200, raw[:400])
    found = {s.get("ip"): s for s in (scan or {}).get("switches", [])}
    check("scan found 10.0.0.251", "10.0.0.251" in found, list(found))
    check("scan OVS1 ovsdb", found.get("10.0.0.251", {}).get("ovsdb") is True, found.get("10.0.0.251"))
    check(
        "scan added OVS1 or exists",
        found.get("10.0.0.251", {}).get("added") or found.get("10.0.0.251", {}).get("exists"),
        found.get("10.0.0.251"),
    )
    if "10.0.0.252" in found:
        check(
            "scan OVS2 already added",
            found["10.0.0.252"].get("exists") or not found["10.0.0.252"].get("added"),
            found["10.0.0.252"],
        )

    st, switches, raw = http_json("GET", "/api/v1/switches")
    api_log["list"] = switches
    check("list has >=2 switches", isinstance(switches, list) and len(switches) >= 2, raw[:400])
    by_addr = {s.get("address"): s for s in switches or []}
    ovs1 = by_addr.get("10.0.0.251") or next(
        (s for s in switches or [] if "10.0.0.251" in str(s.get("container"))), None
    )
    check("OVS1 present after scan", ovs1 is not None, switches)
    ovs1_id = (ovs1 or {}).get("id")
    ovs3 = by_addr.get("10.0.0.253")
    if ovs3 is None:
        st, ovs3, raw = http_json(
            "POST",
            "/api/v1/switches",
            {"name": "OVS3", "address": "10.0.0.253", "bridge": "main-net"},
        )
        api_log["create_ovs3"] = ovs3
        ovs3_id = (ovs3 or {}).get("id")
    else:
        ovs3_id = ovs3.get("id")

    for sid, label in ((ovs1_id, "OVS1"), (ovs2_id, "OVS2"), (ovs3_id, "OVS3")):
        if not sid:
            check(f"connect {label} has id", False, "")
            continue
        st, conn, raw = http_json("POST", f"/api/v1/switches/{sid}/connect")
        api_log[f"connect_{label}"] = conn
        check(f"connect {label} connected", st == 200 and (conn or {}).get("status") == "connected", raw[:300])

    if ovs1_id:
        st, learned, raw = http_json("POST", f"/api/v1/switches/{ovs1_id}/learn")
        api_log["learn"] = learned
        check("learn HTTP 200 or warning", st in (200, 502), raw[:400])
    st, hosts, raw = http_json("GET", "/api/v1/hosts")
    api_log["hosts"] = hosts
    check("hosts endpoint reachable", st == 200, raw[:200])
    st, topo, raw = http_json("GET", "/api/v1/topology")
    api_log["topology"] = topo
    check("topology endpoint reachable", st == 200, raw[:200])

    bundle = starter_bundle()
    st, merged, raw = http_json(
        "POST",
        f"/api/v1/switches/{ovs1_id}/import",
        {"bundle": bundle, "mode": "merge", "apply": False},
    )
    api_log["merge"] = merged
    check("merge import 200", st == 200, raw[:300])
    check("merge added flows", (merged or {}).get("flows_added", 0) >= 1, merged)

    st, replaced, raw = http_json(
        "POST",
        f"/api/v1/switches/{ovs1_id}/import",
        {"bundle": hello_bundle(), "mode": "replace", "apply": True},
    )
    api_log["replace"] = replaced
    check("replace+apply 200", st == 200, raw[:400])

    st, exported, raw = http_json("GET", f"/api/v1/switches/{ovs1_id}/export")
    api_log["export"] = exported
    check("export format flowdeck/v1", (exported or {}).get("format") == "flowdeck/v1", raw[:200])

    drift = None
    raw = ""
    st = 0
    for attempt in range(8):
        time.sleep(1)
        st, drift, raw = http_json("GET", f"/api/v1/switches/{ovs1_id}/drift")
        api_log[f"drift_try_{attempt}"] = {"status": st, "body": drift}
        empty_try = (
            st == 200
            and not (drift or {}).get("missing")
            and not (drift or {}).get("extra")
            and not (drift or {}).get("differing")
        )
        if empty_try:
            break
    api_log["drift"] = drift
    empty = (
        st == 200
        and not (drift or {}).get("missing")
        and not (drift or {}).get("extra")
        and not (drift or {}).get("differing")
    )
    check("drift empty after sync", empty, raw[:500])

    st, err, raw = http_json(
        "POST",
        f"/api/v1/switches/{ovs1_id}/import",
        {"bundle": bad_bundle(), "mode": "replace", "apply": False},
    )
    api_log["bad"] = {"status": st, "body": err}
    check("wrong bundle HTTP 400", st == 400, raw[:300])
    msg = str((err or {}).get("error", err))
    check("wrong bundle path flows[0].priority", "flows[0].priority" in msg, msg)

    rc, dump, _ = exec_sh(
        CONTAINERS["ovs1"],
        "ovs-ofctl -O OpenFlow13 dump-flows main-net",
        check_rc=False,
    )
    api_log["dump_flows"] = dump
    check("dump-flows has starter or NORMAL", "goto_table" in dump or "NORMAL" in dump or "drop" in dump, dump[-400:])
    return {"ovs1_id": ovs1_id, "ovs2_id": ovs2_id, "ovs3_id": ovs3_id}


def screenshots(ids):
    IMG_DIR.mkdir(parents=True, exist_ok=True)
    env = os.environ.copy()
    env["V12P1_URL"] = BASE
    env["V12P1_OVS1"] = ids.get("ovs1_id") or ""
    env["V12P1_IMG"] = str(IMG_DIR)
    p = subprocess.run(
        ["node", str(SCREEN_JS)],
        capture_output=True,
        text=True,
        env=env,
        timeout=120,
    )
    print(p.stdout)
    if p.stderr:
        print(p.stderr[-2000:])
    check("screenshots script rc=0", p.returncode == 0, p.stderr[-300:])
    for name in ("switches.png", "add-switch.png", "discovery.png", "import-json.png"):
        path = IMG_DIR / name
        ok = path.is_file() and 1000 < path.stat().st_size < 300_000
        check(f"screenshot {name} <300KB", ok, f"size={path.stat().st_size if path.exists() else 0}")


def main():
    print("##### topology (unconfigured OVS)")
    lab_if = setup_topo()
    print("flowdeck lab iface", lab_if)
    run_resenje()

    ping_bits = []
    for title, rows in outputs.items():
        if "povezanost" in title.lower() or title.startswith("Korak 1e"):
            ping_bits.extend(rows)
    joined = "\n".join(r["out"] for r in ping_bits)
    if joined:
        check("PC1 ping WEB/DB/FLOWDECK after RSTP", ping_ok(joined), joined[-400:])
    else:
        rc, out, _ = exec_sh(CONTAINERS["pc1"], "ping -c 2 -W 2 10.0.0.21", check_rc=False)
        check("PC1 ping WEB fallback", rc == 0 and ping_ok(out), out[-200:])

    ids = flowdeck_api()
    screenshots(ids)

    payload = {
        "pass": sum(1 for _n, ok, _d in results if ok),
        "total": len(results),
        "checks": [{"name": n, "ok": ok, "detail": d} for n, ok, d in results],
        "sections": outputs,
        "api": api_log,
    }
    OUT_PATH.write_text(json.dumps(payload, indent=2)[:2_000_000])
    print("wrote", OUT_PATH)
    print("\n===== SUMMARY")
    for n, ok, _d in results:
        print(("PASS " if ok else "FAIL ") + n)
    print(f"{payload['pass']}/{payload['total']} PASS")
    if not KEEP:
        cleanup()
        print("cleaned")
    sys.exit(0 if payload["pass"] == payload["total"] else 1)


if __name__ == "__main__":
    try:
        main()
    except Exception as exc:
        print("RUN-PART1 FAILED", exc)
        if not KEEP:
            cleanup()
        raise
