#!/usr/bin/env python3
"""Execute every <pre data-dev> block from scenariji-resenje.frag.html.

PASS/FAIL checks are semantic (ping/curl/nc/meters/groups). Writes test/outputs.json.
"""
from __future__ import annotations

import html
import json
import pathlib
import re
import sys
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))

import json2ofctl
from topo import CONTAINERS, cleanup, exec_sh, reset_openflow, restore_l2, setup

ROOT = pathlib.Path(__file__).resolve().parent.parent
RESENJE = ROOT / "task" / "scenariji-resenje.frag.html"
JSON_DIR = ROOT / "json"
OUT_PATH = pathlib.Path(__file__).resolve().parent / "outputs.json"

results = []
outputs = {}
KEEP = "--keep" in sys.argv


def check(name, ok, detail=""):
    results.append((name, bool(ok), str(detail)[:300]))
    print(f"CHECK {'PASS' if ok else 'FAIL'}: {name} {detail}")


def ensure_iperf():
    exec_sh(
        CONTAINERS["db"],
        "killall -9 iperf3 2>/dev/null; sleep 0.4; iperf3 -s -p 5201 -D; sleep 0.2",
        check=False,
    )


def run(dev, cmd, timeout=90):
    import subprocess

    ctr = CONTAINERS[dev]
    shell = "bash" if dev.startswith("ovs") else "sh"
    if "iperf3 -c" in cmd:
        ensure_iperf()
        timeout = max(timeout, 25)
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
        if "iperf3" in cmd:
            exec_sh(ctr, "killall iperf3 2>/dev/null", check=False)
            if dev != "db":
                ensure_iperf()
    if "iperf3 -c" in cmd:
        exec_sh(ctr, "killall iperf3 2>/dev/null", check=False)
    print(f"[{dev}]$ {cmd}")
    if text.strip():
        print(text.rstrip())
    print(f"(rc={rc})")
    return rc, text


def parse_blocks(src: str):
    tokens = re.finditer(
        r"<h3>(.*?)</h3>|<pre data-dev=\"([^\"]+)\"><code>(.*?)</code></pre>",
        src,
        re.S,
    )
    sections = []
    for t in tokens:
        if t.group(1) is not None and t.group(2) is None:
            sections.append((html.unescape(t.group(1)), []))
        else:
            if not sections:
                sections.append(("preamble", []))
            sections[-1][1].append(
                (t.group(2), html.unescape(t.group(3)))
            )
    return sections


def split_cmds(code: str):
    cmds, cur = [], ""
    for line in code.split("\n"):
        cur = cur + "\n" + line if cur else line
        if not line.endswith("\\"):
            cmds.append(cur)
            cur = ""
    if cur:
        cmds.append(cur)
    return [c for c in cmds if c.strip()]


def last_out(sec_out, pred):
    hits = [o for d, c, r, o in sec_out if pred(d, c)]
    return hits[-1] if hits else ""


def ping_ok(text):
    m = re.search(r"(\d+) packets transmitted, (\d+) packets received", text)
    return bool(m and int(m.group(1)) > 0 and int(m.group(2)) == int(m.group(1)))


def ping_fail(text):
    m = re.search(r"(\d+) packets transmitted, (\d+) packets received", text)
    return bool(m and int(m.group(2)) == 0)


def iperf_rx_mbits(text):
    mb = []
    for m in re.finditer(
        r"([\d.]+)\s+([KMG])bits/sec\s+receiver", text, re.I
    ):
        val, unit = float(m.group(1)), m.group(2).upper()
        scale = {"K": 0.001, "M": 1.0, "G": 1000.0}[unit]
        mb.append(val * scale)
    return mb[-1] if mb else None


def group_buckets(text):
    b0 = re.search(r"bucket0:packet_count=(\d+)", text)
    b1 = re.search(r"bucket1:packet_count=(\d+)", text)
    if not (b0 and b1):
        return None
    return int(b0.group(1)), int(b1.group(1))


def apply_json(path, container):
    doc = json.loads(pathlib.Path(path).read_text())
    cmds = json2ofctl.bundle_to_commands(doc)
    json2ofctl.apply_commands(container, cmds)
    return cmds


def max_pre_line(src):
    bad = []
    for m in re.finditer(r"<pre[^>]*><code>(.*?)</code></pre>", src, re.S):
        for i, line in enumerate(html.unescape(m.group(1)).split("\n"), 1):
            if len(line) > 112:
                bad.append((len(line), line[:80]))
    return bad


def main():
    src = RESENJE.read_text()
    bad_lines = max_pre_line(src)
    check("pre lines <= ~108 chars", not bad_lines, bad_lines[:3])

    print("##### topology")
    setup(wait=True)
    time.sleep(2)
    rc, out, _ = exec_sh(CONTAINERS["pc1"], "ping -c 2 -W 2 10.0.0.21", check=False)
    check("baseline PC1->WEB before scenarios", rc == 0 and ping_ok(out), out[-200:])

    sections = parse_blocks(src)
    for title, blocks in sections:
        print(f"\n##### {title}")
        sec_out = []
        for devs, code in blocks:
            for cmd in split_cmds(code):
                timeout = 90
                if "iperf3" in cmd:
                    timeout = 30
                if cmd.strip().startswith("sleep"):
                    try:
                        timeout = max(timeout, int(cmd.split()[1]) + 5)
                    except (IndexError, ValueError):
                        timeout = max(timeout, 40)
                for dev in devs.split():
                    rc, out = run(dev, cmd, timeout=timeout)
                    sec_out.append((dev, cmd, rc, out))
        outputs[title] = [
            {"dev": d, "cmd": c, "rc": r, "out": o} for d, c, r, o in sec_out
        ]

        joined = "\n".join(o for _, _, _, o in sec_out)
        if title.startswith("Scenarij 1 – provera"):
            def cmd_out(dev, pred):
                return "\n".join(o for d, c, r, o in sec_out if d == dev and pred(c))

            pc1_web = cmd_out("pc1", lambda c: "ping" in c and "10.0.0.21" in c)
            pc1_curl = cmd_out("pc1", lambda c: "curl" in c)
            pc1_nc = cmd_out("pc1", lambda c: "nc " in c)
            pc2_web = cmd_out("pc2", lambda c: "ping" in c and "10.0.0.21" in c)
            pc2_db = cmd_out("pc2", lambda c: "ping" in c and "10.0.0.31" in c)
            pc2_http = cmd_out("pc2", lambda c: "curl" in c)
            weball = cmd_out("web", lambda c: True)
            check("S1 PC1 ping WEB ok", ping_ok(pc1_web), pc1_web[-180:])
            check("S1 PC1 curl WEB web-ok", "web-ok" in pc1_curl, pc1_curl[-120:])
            check("S1 PC1 cannot open DB 5432", "timed out" in pc1_nc or "failed" in pc1_nc)
            check("S1 PC2 ping WEB ok", ping_ok(pc2_web))
            check("S1 PC2 ping DB denied", ping_fail(pc2_db), pc2_db[-180:])
            check("S1 PC2 HTTP WEB denied", "000" in pc2_http or "timed out" in pc2_http.lower())
            check("S1 WEB opens DB 5432", "succeeded" in weball)
            dumps = last_out(sec_out, lambda d, c: "dump-flows" in c)
            check("S1 drop flow present", "actions=drop" in dumps)
            check("S1 goto_table:1 present", "goto_table:1" in dumps)
            check("S1 HTTP allow counter", "tp_dst=80" in dumps and "ct(commit)" in dumps)
            traces = "\n".join(o for d, c, r, o in sec_out if "ofproto/trace" in c)
            check("S1 trace allow HTTP", "tp_dst=80" in traces and "ct(commit)" in traces)
            check("S1 trace deny PC2 ICMP DB", "Datapath actions: drop" in traces)

        if title.startswith("Scenarij 2"):
            if "iperf3" in joined or "meter" in joined.lower() or "add-meter" in str(sec_out):
                iperfs = [
                    (c, o) for d, c, r, o in sec_out if "iperf3" in c
                ]
                meters = last_out(sec_out, lambda d, c: "meter-stats" in c)
                dumps = last_out(sec_out, lambda d, c: "dump-meters" in c)
                if dumps:
                    check("S2 meter 1 1000 kbps", "rate=1000" in dumps)
                    check("S2 meter 2 configured", "rate=2000" in dumps or "rate=8000" in dumps)
                if meters:
                    check("S2 meter-stats has band counters", "packet_in_count" in meters)
                curl = last_out(sec_out, lambda d, c: "curl" in c and "big.bin" in c)
                if curl:
                    sm = re.search(r"speed=(\d+)", curl)
                    check(
                        "S2 HTTP download around 1 Mbps",
                        sm is not None and 40000 <= int(sm.group(1)) <= 400000,
                        curl[-160:],
                    )
                rates = [iperf_rx_mbits(o) for c, o in iperfs]
                rates = [x for x in rates if x is not None]
                if len(rates) >= 2:
                    check("S2 iperf before meter >= 10 Mbit", rates[0] >= 10, rates)
                    check("S2 iperf after meter 2 ~2 Mbit", 0.4 <= rates[1] <= 6.0, rates)
                if len(rates) >= 3:
                    check(
                        "S2 iperf after raise between 5 and 13 Mbit",
                        5.0 <= rates[2] <= 13.5,
                        rates,
                    )

        if title.startswith("Scenarij 3 – RSTP"):
            rstp3 = last_out(sec_out, lambda d, c: d == "ovs3" and "rstp/show" in c)
            check("S3 OVS3 eth2 Alternate/Discarding", "Discarding" in rstp3, rstp3[-250:])
            ping = last_out(sec_out, lambda d, c: d == "pc1" and c.strip().startswith("ping"))
            check("S3 select ping PC1->DB", ping_ok(ping), ping[-150:])
            gst = last_out(sec_out, lambda d, c: "dump-group-stats" in c)
            buckets = group_buckets(gst)
            check("S3 both select buckets used", buckets and buckets[0] > 0 and buckets[1] > 0, gst)

        if title.startswith("Scenarij 3 – fast-failover"):
            gst = last_out(sec_out, lambda d, c: "dump-group-stats" in c)
            buckets = group_buckets(gst)
            check(
                "S3 ff backup bucket saw packets",
                buckets and buckets[1] > 0,
                gst,
            )
            pinglog = last_out(sec_out, lambda d, c: "ping-ff.txt" in c)
            m = re.search(
                r"(\d+) packets transmitted, (\d+) packets received", pinglog
            )
            if m:
                tx, rx = int(m.group(1)), int(m.group(2))
                lost = tx - rx
                check("S3 ff ping lost at most a few", tx >= 10 and lost <= 6, pinglog[-200:])
            else:
                check("S3 ff ping log present", False, pinglog[-200:])

    print("\n##### JSON converter + apply")
    restore_l2(wait=True)
    sample = json2ofctl.bundle_to_commands(
        json.loads((JSON_DIR / "scenario-1-acl.json").read_text())
    )
    check("json2ofctl emits ct(table=0)", any("ct(table=0)" in c for c in sample))
    check("json2ofctl emits goto_table:1", any("goto_table:1" in c for c in sample))
    check("json2ofctl uses port names", any("nw_src=10.0.0.11" in c for c in sample))

    def sh_out(dev, cmd):
        rc, out, err = exec_sh(CONTAINERS[dev], cmd, check=False)
        return rc, (out or "") + (err or "")

    reset_openflow(("ovs1",))
    import subprocess as _sp

    _sp.run(
        ["docker", "exec", "-d", CONTAINERS["db"], "nc", "-l", "-k", "-p", "5432"],
        capture_output=True,
    )
    time.sleep(0.4)
    apply_json(JSON_DIR / "scenario-1-acl.json", CONTAINERS["ovs1"])
    _, pweb = sh_out("pc1", "ping -c 2 -W 2 10.0.0.21")
    _, pcurl = sh_out("pc1", "curl -sS -m 4 http://10.0.0.21/")
    _, pdeny = sh_out("pc2", "ping -c 2 -W 1 10.0.0.31")
    _, phttp = sh_out(
        "pc2",
        "curl -sS -m 3 -o /dev/null -w '%{http_code}\\n' http://10.0.0.21/",
    )
    _, p5432 = sh_out("pc1", "nc -w 2 -zv 10.0.0.31 5432")
    _, w5432 = sh_out("web", "nc -w 2 -zv 10.0.0.31 5432")
    check("JSON S1 PC1 ping WEB", ping_ok(pweb))
    check("JSON S1 PC1 curl WEB", "web-ok" in pcurl)
    check("JSON S1 PC2 ping DB denied", ping_fail(pdeny))
    check("JSON S1 PC2 HTTP denied", "000" in phttp)
    check(
        "JSON S1 PC1 5432 denied",
        "timed out" in p5432 or "failed" in p5432 or "refused" in p5432,
        p5432[-120:],
    )
    check("JSON S1 WEB 5432 allowed", "succeeded" in w5432, w5432[-120:])

    reset_openflow(("ovs1",))
    apply_json(JSON_DIR / "scenario-2-meters.json", CONTAINERS["ovs1"])
    _, mcfg, _ = exec_sh(
        CONTAINERS["ovs1"],
        "ovs-ofctl -O OpenFlow13 dump-meters main-net",
        check=False,
    )
    check("JSON S2 meters installed", "rate=1000" in mcfg and "rate=2000" in mcfg)

    print("\n===== SUMMARY")
    for n, ok, _d in results:
        print(("PASS " if ok else "FAIL ") + n)
    n_ok = sum(1 for _n, ok, _d in results if ok)
    print(f"{n_ok}/{len(results)} PASS")
    payload = {
        "pass": n_ok,
        "total": len(results),
        "checks": [{"name": n, "ok": ok, "detail": d} for n, ok, d in results],
        "sections": outputs,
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
