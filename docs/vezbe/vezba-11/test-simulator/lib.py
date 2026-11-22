"""Pomoćne funkcije za izvršavanje komandi u izolovanoj laboratoriji (host.mjs gradi labs/15 i piše 'port' fajl)."""
import json, subprocess, urllib.request, pathlib, sys, os
SCR = pathlib.Path(os.environ["V11_SCR"])  # direktorijum sa fajlom "port" koji pise host.mjs
PORT, PID = (SCR / "port").read_text().split()
def api(path):
    return json.load(urllib.request.urlopen(f"http://127.0.0.1:{PORT}/v3{path}"))
NODES = {n["name"]: n for n in api(f"/projects/{PID}/nodes")}
def cid(n): return NODES[n]["container_id"]
def sh(node, cmd, timeout=180, check=False):
    r = subprocess.run(["docker", "exec", "-i", cid(node), "sh", "-c", cmd], capture_output=True, text=True, timeout=timeout)
    out = (r.stdout + r.stderr).rstrip("\n")
    if check and r.returncode: raise SystemExit(f"{node}: `{cmd}` -> {r.returncode}\n{out}")
    return out
def vtysh_script(node, text, timeout=120):
    """Komande se šalju vtysh-u kroz stdin (kao da su ukucane u konzoli)."""
    r = subprocess.run(["docker", "exec", "-i", cid(node), "vtysh"], input=text + "\n", capture_output=True, text=True, timeout=timeout)
    return (r.stdout + r.stderr).rstrip("\n")
def vt(node, cmd):
    """Jedna show komanda; vraća transkript kakav se vidi u konzoli: 'HOST# komanda' pa izlaz."""
    r = subprocess.run(["docker", "exec", "-i", cid(node), "vtysh", "-c", "terminal length 0", "-c", cmd], capture_output=True, text=True, timeout=60)
    return f"{node}# {cmd}\n" + (r.stdout + r.stderr).rstrip("\n")
def node_action(name, action):
    req = urllib.request.Request(f"http://127.0.0.1:{PORT}/v3/projects/{PID}/nodes/{NODES[name]['node_id']}/{action}", data=b"{}", headers={"content-type": "application/json"}, method="POST")
    urllib.request.urlopen(req).read()
