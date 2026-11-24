#!/usr/bin/env python3
"""Lab 17 slicing scenarios on the docker topology.

Reuses docs/vezbe/vezba-12/test/json2ofctl.py. Writes outputs.json.
"""
from __future__ import annotations

import json
import pathlib
import re
import subprocess
import sys
import time

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent
JSON_DIR = ROOT / "json"
OFCTL_DIR = ROOT / "ofctl"
OUT_PATH = HERE / "outputs.json"
V12 = ROOT.parent / "vezbe" / "vezba-12" / "test"
sys.path.insert(0, str(V12))
sys.path.insert(0, str(HERE))

import json2ofctl  # noqa: E402
from topo import CONTAINERS, cleanup, exec_sh, reset_openflow, setup  # noqa: E402

results = []
outputs = {}
KEEP = "--keep" in sys.argv


def check(name, ok, detail=""):
    results.append((name, bool(ok), str(detail)[:400]))
    print(f"CHECK {'PASS' if ok else 'FAIL'}: {name} {detail}")


def run(dev, cmd, timeout=90):
    ctr = CONTAINERS[dev]
    shell = "bash" if dev.startswith("ovs") else "sh"
    try:
        p = subprocess.run(
            ["docker", "exec", ctr, shell, "-c", cmd],
            capture_output=True,
            text=True,
            timeout=timeout,
        )
        text = (p.stdout or "") + (p.stderr or "")
        rc = p.returncode
    except subprocess.TimeoutExpired as exc:
        text = ((exc.stdout or b"") + (exc.stderr or b"")).decode("utf8", "replace")
        text += "\nTIMEOUT"
        rc = 124
    print(f"[{dev}]$ {cmd}")
    if text.strip():
        print(text.rstrip())
    print(f"(rc={rc})")
    return rc, text


def ping_ok(text, min_rx=1):
    m = re.search(r"(\d+) packets transmitted, (\d+) packets received", text)
    return bool(m and int(m.group(2)) >= min_rx)


def ping_rtt_avg(text):
    m = re.search(r"min/avg/max = [\d.]+/([\d.]+)/", text)
    return float(m.group(1)) if m else None


def ping_fail(text):
    m = re.search(r"(\d+) packets transmitted, (\d+) packets received", text)
    return bool(m and int(m.group(2)) == 0)


def ping_rx(text):
    m = re.search(r"(\d+) packets transmitted, (\d+) packets received", text)
    if not m:
        return 0, 0
    return int(m.group(1)), int(m.group(2))


def iperf_rx_mbits(text):
    mb = []
    for m in re.finditer(r"([\d.]+)\s+([KMG])bits/sec\s+receiver", text, re.I):
        val, unit = float(m.group(1)), m.group(2).upper()
        scale = {"K": 0.001, "M": 1.0, "G": 1000.0}[unit]
        mb.append(val * scale)
    return mb[-1] if mb else None


def apply_json(path, container):
    doc = json.loads(pathlib.Path(path).read_text())
    cmds = json2ofctl.bundle_to_commands(doc)
    json2ofctl.apply_commands(container, cmds)
    return cmds


def write_ofctl():
    OFCTL_DIR.mkdir(parents=True, exist_ok=True)
    for name in (
        "scenario-1-isolation",
        "scenario-2-qos",
        "scenario-3-ff",
        "scenario-3-select",
    ):
        doc = json.loads((JSON_DIR / f"{name}.json").read_text())
        lines = json2ofctl.bundle_to_commands(doc)
        (OFCTL_DIR / f"{name}.sh").write_text("\n".join(lines) + "\n")


def restart_iperf(key):
    exec_sh(
        CONTAINERS[key],
        "killall -9 iperf3 2>/dev/null; sleep 0.2; iperf3 -s -D -p 5201; iperf3 -s -D -p 2152",
        check=False,
    )


def main():
    write_ofctl()
    print("##### topology")
    setup()
    time.sleep(2)

    _, out_e = run("ue-embb", "ping -c 3 -W 2 10.17.0.21")
    check("baseline UE-eMBB -> UPF-eMBB", ping_ok(out_e), out_e[-180:])
    _, out_u = run("ue-urllc", "ping -c 3 -W 2 10.17.0.22")
    check("baseline UE-URLLC -> UPF-URLLC", ping_ok(out_u), out_u[-180:])
    _, out_m = run("ue-mmtc", "ping -c 3 -W 2 10.17.0.24")
    check("baseline UE-mMTC -> UPF-mMTC", ping_ok(out_m), out_m[-180:])
    rtt_e, rtt_u, rtt_m = ping_rtt_avg(out_e), ping_rtt_avg(out_u), ping_rtt_avg(out_m)
    check(
        "radio netem: URLLC RTT < eMBB < mMTC",
        rtt_e and rtt_u and rtt_m and rtt_u < rtt_e < rtt_m,
        f"urllc={rtt_u} embb={rtt_e} mmtc={rtt_m}",
    )
    _, out = run("ue-embb", "ping -c 2 -W 2 10.17.0.22")
    check("baseline cross-slice eMBB -> UPF-URLLC (NORMAL allows)", ping_ok(out), out[-180:])
    _, out = run("flowdeck", "ping -c 2 -W 2 10.17.0.251")
    check("baseline FLOWDECK -> OVS-AGG mgmt", ping_ok(out), out[-180:])

    restart_iperf("upf-embb")
    _, base_embb = run("ue-embb", "iperf3 -c 10.17.0.21 -p 5201 -t 4 -f m", timeout=20)
    base_rate = iperf_rx_mbits(base_embb)
    check("baseline eMBB iperf ran", base_rate is not None, base_embb[-200:])
    outputs["baseline"] = {
        "embb_iperf": base_embb,
        "embb_mbits": base_rate,
        "rtt_ms": {"embb": rtt_e, "urllc": rtt_u, "mmtc": rtt_m},
    }

    print("\n##### scenario 1 isolation")
    reset_openflow()
    cmds = apply_json(JSON_DIR / "scenario-1-isolation.json", CONTAINERS["ovs-core"])
    check("S1 json2ofctl has ip_dscp=10", any("ip_dscp=10" in c for c in cmds))
    check("S1 json2ofctl has drop miss", any("actions=drop" in c for c in cmds))

    pairs_ok = [
        ("ue-embb", "10.17.0.21", "eMBB -> own UPF"),
        ("ue-urllc", "10.17.0.22", "URLLC -> own UPF"),
        ("ue-mmtc", "10.17.0.24", "mMTC -> own UPF"),
    ]
    for dev, ip, label in pairs_ok:
        _, out = run(dev, f"ping -c 5 -W 2 {ip}")
        check(f"S1 allow {label}", ping_ok(out, min_rx=3), out[-160:])

    pairs_deny = [
        ("ue-embb", "10.17.0.22", "eMBB -> UPF-URLLC"),
        ("ue-embb", "10.17.0.24", "eMBB -> UPF-mMTC"),
        ("ue-urllc", "10.17.0.21", "URLLC -> UPF-eMBB"),
        ("ue-mmtc", "10.17.0.21", "mMTC -> UPF-eMBB"),
        ("ue-embb", "10.17.0.23", "eMBB -> UPF-URLLC-2"),
    ]
    for dev, ip, label in pairs_deny:
        _, out = run(dev, f"ping -c 3 -W 1 {ip}")
        check(f"S1 deny {label}", ping_fail(out), out[-160:])

    restart_iperf("upf-embb")
    _, out = run("ue-embb", "iperf3 -c 10.17.0.21 -u -p 2152 -t 2 -b 2M -f m", timeout=15)
    udp_ok = "receiver" in out.lower() or iperf_rx_mbits(out) is not None or "iperf Done" in out
    check("S1 GTP-U-like UDP/2152 eMBB -> own UPF", udp_ok, out[-200:])
    _, dump = run("ovs-core", "ovs-ofctl -O OpenFlow13 dump-flows main-net")
    check("S1 live drop flow", "actions=drop" in dump)
    check(
        "S1 live dscp=10 to UPF-eMBB (ip_dscp or nw_tos=40)",
        ("ip_dscp=10" in dump or "nw_tos=40" in dump) and "output:" in dump,
        dump[:400],
    )
    outputs["scenario-1"] = {"dump": dump[-3000:]}

    print("\n##### scenario 2 QoS meters")
    reset_openflow()
    apply_json(JSON_DIR / "scenario-2-qos.json", CONTAINERS["ovs-agg"])
    _, meters = run("ovs-agg", "ovs-ofctl -O OpenFlow13 dump-meters main-net")
    check("S2 meter 50 Mbit (50000 kbps)", "rate=50000" in meters, meters[-300:])
    check("S2 meter 2 Mbit (2000 kbps)", "rate=2000" in meters, meters[-300:])

    restart_iperf("upf-embb")
    restart_iperf("upf-urllc")
    restart_iperf("upf-mmtc")
    _, e_out = run("ue-embb", "iperf3 -c 10.17.0.21 -p 5201 -t 6 -f m", timeout=25)
    _, u_out = run("ue-urllc", "iperf3 -c 10.17.0.22 -p 5201 -t 6 -f m", timeout=25)
    _, m_out = run("ue-mmtc", "iperf3 -c 10.17.0.24 -p 5201 -t 6 -f m", timeout=25)
    e_rate = iperf_rx_mbits(e_out)
    u_rate = iperf_rx_mbits(u_out)
    m_rate = iperf_rx_mbits(m_out)
    check("S2 eMBB iperf present", e_rate is not None, e_out[-180:])
    check("S2 URLLC iperf present", u_rate is not None, u_out[-180:])
    check("S2 mMTC iperf present", m_rate is not None, m_out[-180:])
    if e_rate is not None:
        check("S2 eMBB around 50 Mbit (15-70)", 15.0 <= e_rate <= 70.0, e_rate)
    if m_rate is not None:
        check("S2 mMTC around 2 Mbit (0.3-8)", 0.3 <= m_rate <= 8.0, m_rate)
    if u_rate is not None and e_rate is not None:
        check("S2 URLLC faster than metered eMBB", u_rate > e_rate * 0.9, (u_rate, e_rate))
    if u_rate is not None and m_rate is not None:
        check("S2 URLLC much faster than mMTC", u_rate > m_rate * 3, (u_rate, m_rate))
    _, mstats = run("ovs-agg", "ovs-ofctl -O OpenFlow13 meter-stats main-net")
    check("S2 meter-stats counters", "packet_in_count" in mstats, mstats[-300:])
    outputs["scenario-2"] = {
        "embb_mbits": e_rate,
        "urllc_mbits": u_rate,
        "mmtc_mbits": m_rate,
        "baseline_mbits": base_rate,
        "embb": e_out[-1500:],
        "urllc": u_out[-1500:],
        "mmtc": m_out[-1500:],
        "meters": meters,
        "meter_stats": mstats,
    }

    print("\n##### scenario 3 URLLC fast-failover")
    reset_openflow()
    apply_json(JSON_DIR / "scenario-3-ff.json", CONTAINERS["ovs-core"])
    _, out = run("ue-urllc", "ping -c 3 -W 2 10.17.30.10")
    check("S3 URLLC -> DN via primary UPF", ping_ok(out), out[-180:])
    _, out = run("ue-urllc", "ping -c 2 -W 2 10.17.0.22")
    check("S3 URLLC -> UPF-URLLC .22", ping_ok(out), out[-180:])

    run("ovs-core", "ip link set eth2 down")
    time.sleep(1)
    _, out = run("ue-urllc", "ping -c 8 -W 1 10.17.30.10")
    tx, rx = ping_rx(out)
    check("S3 after eth2 down, DN still reachable", rx >= 4, out[-220:])
    _, gst = run("ovs-core", "ovs-ofctl -O OpenFlow13 dump-group-stats main-net")
    b1 = re.search(r"bucket1:packet_count=(\d+)", gst)
    check(
        "S3 ff backup bucket saw packets",
        b1 is not None and int(b1.group(1)) > 0,
        gst[-400:],
    )
    run("ovs-core", "ip link set eth2 up")
    time.sleep(1)
    _, out = run("ue-urllc", "ping -c 3 -W 2 10.17.30.10")
    check("S3 DN reachable after eth2 up", ping_ok(out) or ping_rx(out)[1] > 0, out[-180:])
    outputs["scenario-3-ff"] = {"group_stats": gst, "down_ping": out}

    print("\n##### scenario 3 select (install + hash split)")
    reset_openflow()
    apply_json(JSON_DIR / "scenario-3-select.json", CONTAINERS["ovs-core"])
    _, groups = run("ovs-core", "ovs-ofctl -O OpenFlow13 dump-groups main-net")
    check("S3 select group type=select", "type=select" in groups or "SELECT" in groups.upper(), groups[-300:])
    # Several UDP 5-tuples toward .22; backup bucket rewrites to .23.
    for port in (40001, 40002, 40003, 40004, 40005, 5201):
        run(
            "ue-urllc",
            f"timeout 2 iperf3 -c 10.17.0.22 -u -p 2152 -t 1 -b 200K --cport {port} || true",
            timeout=6,
        )
    time.sleep(0.5)
    _, gst = run("ovs-core", "ovs-ofctl -O OpenFlow13 dump-group-stats main-net")
    b0 = re.search(r"bucket0:packet_count=(\d+)", gst)
    b1 = re.search(r"bucket1:packet_count=(\d+)", gst)
    used = b0 is not None and b1 is not None and int(b0.group(1)) + int(b1.group(1)) > 0
    check("S3 select group forwarded packets", used, gst[-400:])
    split = b0 is not None and b1 is not None and int(b0.group(1)) > 0 and int(b1.group(1)) > 0
    check("S3 select both buckets used (hash)", split, gst[-400:])
    outputs["scenario-3-select"] = {"groups": groups, "stats": gst}

    print("\n===== SUMMARY")
    for n, ok, _d in results:
        print(("PASS " if ok else "FAIL ") + n)
    n_ok = sum(1 for _n, ok, _d in results if ok)
    print(f"{n_ok}/{len(results)} PASS")
    payload = {
        "pass": n_ok,
        "total": len(results),
        "checks": [{"name": n, "ok": ok, "detail": d} for n, ok, d in results],
        "outputs": outputs,
    }
    OUT_PATH.write_text(json.dumps(payload, indent=2)[:1_500_000])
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
