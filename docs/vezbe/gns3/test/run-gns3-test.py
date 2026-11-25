#!/usr/bin/env python3
"""End-to-end check of Vezba-12/14.gns3project against a REAL gns3-server (2.2 or 3.x).

Imports the portable project, starts every node (real uBridge links), pastes the blocks from
../komande/ into the telnet consoles exactly as a person would, adds the switches to Flowdeck
through the node's HTTP console and checks TCP traffic through the switches.

  gns3server --config <scratch.conf>          # needs docker and ubridge
  python3 run-gns3-test.py http://127.0.0.1:3180 [12|14] [--keep]
GNS3 3.x: export GNS3_USER / GNS3_PASSWORD (default admin/admin).
"""
import json, os, pathlib, re, socket, subprocess, sys, time, urllib.error, urllib.parse, urllib.request, uuid

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent
BASE = sys.argv[1].rstrip("/")
ONLY = [a for a in sys.argv[2:] if not a.startswith("--")] or ["12", "14"]
KEEP = "--keep" in sys.argv
results = []
TOKEN = None
API = "/v2"


def check(name, ok, detail=""):
    results.append(ok)
    print(f"  {'PASS' if ok else 'FAIL'}  {name}" + ("" if ok else f"  -> {str(detail)[-500:]!r}"), flush=True)


def call(method, url, body=None, raw=None, timeout=180, headers=None):
    data = raw if raw is not None else (json.dumps(body).encode() if body is not None else None)
    h = {"Content-Type": "application/octet-stream" if raw is not None else "application/json", **(headers or {})}
    req = urllib.request.Request(url, data=data, method=method, headers=h)
    try:
        with urllib.request.urlopen(req, timeout=timeout) as r:
            text = r.read().decode()
    except urllib.error.HTTPError as e:
        raise RuntimeError(f"{method} {url}: {e.code} {e.read().decode()[:600]}") from None
    try:
        return json.loads(text)
    except ValueError:
        return text


def gns3(method, path, body=None, raw=None):
    auth = {"Authorization": f"Bearer {TOKEN}"} if TOKEN else {}
    return call(method, BASE + API + path, body, raw, headers=auth)


def connect():
    global API, TOKEN
    try:
        v = call("GET", BASE + "/v2/version", timeout=10)
    except RuntimeError:
        API = "/v3"
        v = call("GET", BASE + "/v3/version", timeout=10)
        creds = {"username": os.environ.get("GNS3_USER", "admin"), "password": os.environ.get("GNS3_PASSWORD", "admin")}
        TOKEN = call("POST", BASE + "/v3/access/users/authenticate", creds)["access_token"]
    print(f"gns3-server {v['version']}")


def strip_telnet(data):
    out, i = bytearray(), 0
    while i < len(data):
        if data[i] != 255:
            out.append(data[i]); i += 1
        elif i + 1 < len(data) and 251 <= data[i + 1] <= 254:
            i += 3
        else:
            i += 2
    return re.sub(r"\x1b\[[0-9;?]*[A-Za-z]", "", out.decode(errors="replace"))


class Console:
    def __init__(self, node):
        self.sock = socket.create_connection(("127.0.0.1", node["console"]), timeout=20)
        self.sock.settimeout(0.3)
        self.buf = b""

    def pump(self):
        try:
            self.buf += self.sock.recv(65536)
        except (TimeoutError, socket.timeout):
            pass

    def run(self, text, timeout=90):
        """Paste text, then wait until the shell has executed everything."""
        tag = uuid.uuid4().hex[:8]
        self.buf = b""
        for line in [*text.splitlines(), f"echo DONE-$((1000+1))-{tag}"]:
            self.sock.sendall((line + "\n").encode())
            time.sleep(0.15)
            self.pump()
        end = time.time() + timeout
        while f"DONE-1001-{tag}" not in strip_telnet(self.buf):
            if time.time() > end:
                raise RuntimeError(f"console timeout; tail: {strip_telnet(self.buf)[-600:]}")
            self.pump()
        return strip_telnet(self.buf).replace("\r", "").split(f"DONE-1001-{tag}")[0]

    def expect(self, label, command, regex, timeout=60):
        end, out = time.time() + timeout, ""
        while True:
            try:
                # The marker keeps the echoed command line out of the match.
                tag = "OUT-" + uuid.uuid4().hex[:6]
                out = self.run(f"echo {tag[:4]}\"\"{tag[4:]}; {command}", timeout=timeout)
                out = out.split(f"\n{tag}\n", 1)[-1]
            except RuntimeError as e:
                out = str(e)
            if re.search(regex, out):
                check(label, True)
                return
            if time.time() > end:
                check(label, False, out)
                return
            time.sleep(2)


V12 = dict(
    file="Vezba-12", dir="vezba-12", mgmt={"OVS1": "10.0.0.251", "OVS2": "10.0.0.252", "OVS3": "10.0.0.253"},
    cidr="10.0.0.0/24", nodes=9, links=8, hosts=["PC1", "PC2", "WEB", "DB"],
    ring=[("OVS2", 2), ("OVS3", 2)], relays=["10.0.0.251"],
    checks=[
        ("RSTP blocks one port of the triangle", "OVS3", "ovs-appctl rstp/show main-net", r"Alternate|Discarding"),
        ("PC1 pings PC2, WEB, DB, FLOWDECK", "PC1", "for h in 12 21 31 2; do ping -c 2 -W 2 10.0.0.$h >/dev/null || echo BAD$h; done; echo END", r"(?m)^END"),
        ("PC1 HTTP to WEB", "PC1", "curl -s -m 5 http://10.0.0.21/", r"web-ok"),
        ("PC2 downloads 2 MB from WEB", "PC2", "curl -s -m 20 -o /dev/null -w 'bytes=%{size_download}\\n' http://10.0.0.21/big.bin", r"(?m)^bytes=2097152"),
        ("PC1 opens DB tcp/5432", "PC1", "nc -zv -w 3 10.0.0.31 5432", r"\) open"),
        ("PC1 iperf3 to DB", "PC1", "iperf3 -c 10.0.0.31 -p 5201 -t 3 -f m | tail -4", r"[1-9][\d.]* Mbits/sec.*receiver"),
    ])
V14 = dict(
    file="Vezba-14", dir="vezba-14",
    mgmt={"OVS-ACC1": "10.10.99.251", "OVS-ACC2": "10.10.99.252", "OVS-CORE": "10.10.99.253"},
    cidr="10.10.99.0/24", nodes=16, links=15,
    hosts=["ADMIN", "STAFF1", "GUEST1", "STAFF2", "IOT-CAM1", "PHONE1", "WEB", "DB", "NVR", "PBX", "EXT"],
    checks=[
        ("ADMIN pings every host and FLOWDECK", "ADMIN", "for h in 10.10.10.11 10.10.20.11 10.10.10.12 10.10.30.11 10.10.40.11 10.10.50.21 10.10.50.31 10.10.50.41 10.10.50.51 203.0.113.10 10.10.99.2; do ping -c 2 -W 2 $h >/dev/null || echo BAD$h; done; echo END", r"(?m)^END"),
        ("STAFF2 HTTP to WEB, NVR, EXT", "STAFF2", "for h in 10.10.50.21 10.10.50.41 203.0.113.10; do curl -s -m 5 http://$h/; done", r"WEB 10\.10\.50\.21\s+NVR 10\.10\.50\.41\s+INTERNET \(EXT\)"),
        ("ADMIN TCP ports open (servers and switches)", "ADMIN", "for t in 10.10.50.21:22 10.10.50.21:80 10.10.50.21:443 10.10.50.31:22 10.10.50.31:5432 10.10.50.41:554 10.10.99.251:6640 10.10.99.253:6653; do nc -zv -w 3 ${t%:*} ${t#*:}; done 2>&1 | grep -c ') open'", r"(?m)^8$"),
        ("STAFF1 iperf3 to NVR tcp/554", "STAFF1", "iperf3 -c 10.10.50.41 -p 554 -t 3 -f m | tail -4", r"[1-9][\d.]* Mbits/sec.*receiver"),
        ("GUEST1 iperf3 to EXT tcp/443", "GUEST1", "iperf3 -c 203.0.113.10 -p 443 -t 3 -f m | tail -4", r"[1-9][\d.]* Mbits/sec.*receiver"),
        ("IOT-CAM1 iperf3 to WEB tcp/5201", "IOT-CAM1", "iperf3 -c 10.10.50.21 -p 5201 -t 3 -f m | tail -4", r"[1-9][\d.]* Mbits/sec.*receiver"),
    ])


def run(spec):
    print(f"== {spec['file']}.gns3project")
    pid = str(uuid.uuid4())
    archive = (ROOT / f"{spec['file']}.gns3project").read_bytes()
    name = f"test-{spec['file']}-{pid[:6]}"
    gns3("POST", f"/projects/{pid}/import?name={urllib.parse.quote(name)}", raw=archive)
    try:
        gns3("POST", f"/projects/{pid}/open", {})
        nodes = {n["name"]: n for n in gns3("GET", f"/projects/{pid}/nodes")}
        links = gns3("GET", f"/projects/{pid}/links")
        check(f"imported {spec['nodes']} nodes and {spec['links']} links", len(nodes) == spec["nodes"] and len(links) == spec["links"], (len(nodes), len(links)))
        for n in nodes.values():
            gns3("POST", f"/projects/{pid}/nodes/{n['node_id']}/start", {})
        time.sleep(8)
        nodes = {n["name"]: n for n in gns3("GET", f"/projects/{pid}/nodes")}
        bad = [n["name"] for n in nodes.values() if n["status"] != "started"]
        check("every node started", not bad, bad)
        cons = {name: Console(n) for name, n in nodes.items() if name not in ("FLOWDECK", "WEBTERM")}
        for c in cons.values():
            c.run("true")
        # The unconfigured start state: no main-net on the switches.
        for sw in spec["mgmt"]:
            cons[sw].expect(f"{sw} starts unconfigured", "ovs-vsctl br-exists main-net; echo rc=$?", r"(?m)^rc=2")
        for sw in spec["mgmt"]:
            block = (ROOT / "komande" / spec["dir"] / f"{sw}.sh").read_text()
            cons[sw].run(block)
        for sw in spec["mgmt"]:  # a second paste is harmless
            out = cons[sw].run((ROOT / "komande" / spec["dir"] / f"{sw}.sh").read_text())
            check(f"{sw}: block pastes cleanly twice", not re.search(r"ovs-vsctl: |ovs-ofctl: |syntax error|not found|File exists", out), out)
        if spec.get("ring"):  # the ninth cable, added once every switch runs RSTP
            ends = [{"node_id": nodes[sw]["node_id"], "adapter_number": port, "port_number": 0} for sw, port in spec["ring"]]
            gns3("POST", f"/projects/{pid}/links", {"nodes": ends})
        time.sleep(15)
        # Flowdeck through the GNS3 HTTP console, like the browser.
        fd = f"http://127.0.0.1:{nodes['FLOWDECK']['console']}/api/v1"
        check("Flowdeck UI answers on the HTTP console", "<html" in str(call("GET", fd[:-len('/api/v1')] + "/", timeout=20)).lower())
        for attempt in (1, 2, 3):  # the Scan button; a switch can be missed while RSTP converges
            scan = call("POST", fd + "/discovery/network-scan", {"cidrs": [spec["cidr"]], "auto_add": True})
            switches = call("GET", fd + "/switches")
            found = {s["address"] for s in switches}
            if set(spec["mgmt"].values()) <= found:
                break
            print(f"  scan {attempt} missed {sorted(set(spec['mgmt'].values()) - found)}: {scan}")
            time.sleep(10)
        check(f"Scan {spec['cidr']} adds the three switches (attempt {attempt})", set(spec["mgmt"].values()) <= found, scan)
        for s in switches:
            state = call("POST", f"{fd}/switches/{s['id']}/connect")
            check(f"Flowdeck connects to {s['address']}", state.get("status") == "connected", state)
            flows = call("GET", f"{fd}/switches/{s['id']}/flows?source=live")
            check(f"live flows from {s['address']}", '"type": "normal"' in json.dumps(flows), flows)
            if s["address"] in spec.get("relays", []):
                trace = call("POST", f"{fd}/switches/{s['id']}/trace", {"in_port": "eth0"})
                check(f"trace on {s['address']} (relay 6641)", bool(trace.get("raw")), trace)
        for label, node, command, regex in spec["checks"]:
            cons[node].expect(label, command, regex)
        # Host blocks re-pasted over the running services must leave them working.
        for host in spec["hosts"]:
            cons[host].run((ROOT / "komande" / spec["dir"] / f"{host}.sh").read_text())
        print("  (re-pasted every host block)")
        for label, node, command, regex in spec["checks"]:
            cons[node].expect(label + " [after host re-paste]", command, regex)
        for sw in spec["mgmt"]:
            cons[sw].expect(f"{sw} datapath is netdev", "ovs-vsctl get bridge main-net datapath_type", r"(?m)^netdev")
    finally:
        if not KEEP:
            gns3("POST", f"/projects/{pid}/close", {})
            gns3("DELETE", f"/projects/{pid}")
        else:
            print(f"  kept project {pid}")


connect()
for key in ONLY:
    run({"12": V12, "14": V14}[key])
print(f"{sum(results)}/{len(results)} checks passed")
sys.exit(0 if all(results) else 1)
