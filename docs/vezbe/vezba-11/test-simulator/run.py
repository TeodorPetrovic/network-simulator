#!/usr/bin/env python3
"""Hvata stvarne izlaze Vežbe 11 iz izolovane laboratorije (host.mjs + configure.py): python3 run.py [outputs.json].
Svaka komanda je tekst iz src/commands.py, izvršen doslovno (ljuska: docker exec sh -c; FRR: vtysh)."""
import sys, time, json, pathlib
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent)); sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent.parent / "src"))
from lib import *; from commands import CMDS, SH, SHOW
out = {}; fails = []
def check(name, ok, detail=""):
    print(("PASS " if ok else "FAIL ") + name + (f"  [{detail}]" if not ok else ""))
    if not ok: fails.append(name)
def show(k): out[k] = vt(*SHOW[k]); print(f"== {k}\n{out[k]}\n")
def run(k):
    n, c = SH[k]; out[k] = sh(n, c); print(f"== {k}\n{out[k]}\n")
def wait_for(fn, timeout=90):
    end = time.time() + timeout
    while time.time() < end:
        if fn(): return True
        time.sleep(2)
    return False

check("BGP: 12 sesija Established", wait_for(lambda: all(vt(n, "show ip bgp summary").count("00:") >= c for n, c in (("SPINE1", 3), ("SPINE2", 3), ("LEAF1-R", 2), ("LEAF2-R", 2), ("GW", 2)))))
check("bond SRV1/SRV2 sa 2 porta", wait_for(lambda: all("Number of ports: 2" in sh(s, "cat /proc/net/bonding/bond0") for s in ("SRV1", "SRV2"))))
check("SRV1 -> EXT", wait_for(lambda: "0% packet loss" in sh("SRV1", "ping -c 2 -W 2 100.64.0.50")))
check("EXT -> SRV1", wait_for(lambda: "0% packet loss" in sh("EXT", "ping -c 2 -W 2 10.10.0.11")))
# 4 BGP, 5 ECMP
for k in ("bgp_spine1", "bgp_leaf1", "bgp_gw", "route_spine1", "route_leaf1_default", "route_gw", "bgp_conf_leaf1"): show(k)
check("SPINE1 ECMP ka 10.10.0.0/24", "10.0.0.1" in out["route_spine1"] and "10.0.0.3" in out["route_spine1"])
check("LEAF1-R default ECMP", "10.0.0.0" in out["route_leaf1_default"] and "10.0.0.4" in out["route_leaf1_default"])
check("GW ECMP ka 10.10.0.0/24", "10.0.1.0" in out["route_gw"] and "10.0.1.2" in out["route_gw"])
# 6 LACP
for k in ("bond_short", "lacp_srv_short", "lacp_peer_short", "ovs_ports", "ovs_cfg"): run(k)
check("bond: partner 02:00:00:aa:00:01, 2 porta", "Number of ports: 2" in out["bond_short"] and "02:00:00:aa:00:01" in out["bond_short"])
# 7 dostupnost
for k in ("ping_gw", "ping_srv2", "ping_ext", "traceroute"): run(k)
check("ping GW/SRV2/EXT bez gubitka", all("0% packet loss" in out[k] for k in ("ping_gw", "ping_srv2", "ping_ext")))
check("TTL EXT 61, SRV2 64", "ttl=61" in out["ping_ext"] and "ttl=64" in out["ping_srv2"])
# 8 podrazumevana ruta, EXT
show("gw_adv"); show("leaf_100"); run("ext_route"); run("ext_ping")
check("EXT pinguje SRV1 (TTL 61)", "0% packet loss" in out["ext_ping"] and "ttl=61" in out["ext_ping"])
# 9 OpenFlow
run("fdb"); run("flows_before")
for ovs in ("LEAF1-OVS", "LEAF2-OVS"): sh(ovs, CMDS["flows_add"], check=True)
run("flows_blocked_srv"); run("flows_blocked_gw")
check("ICMP SRV1-SRV2 blokiran, ka GW prolazi", "100% packet loss" in out["flows_blocked_srv"] and "0% packet loss" in out["flows_blocked_gw"])
run("flows_drop"); out["flows_drop_l2"] = sh("LEAF2-OVS", SH["flows_drop"][1]); print(out["flows_drop_l2"])
for ovs in ("LEAF1-OVS", "LEAF2-OVS"): sh(ovs, CMDS["flows_del"], check=True)
run("flows_restored")
check("ping SRV1-SRV2 ponovo radi", "0% packet loss" in out["flows_restored"])
# 10 BGP filter
show("lo_before")
out["filter_apply"] = vtysh_script("LEAF1-R", CMDS["filter_apply"]); print(out["filter_apply"])
time.sleep(8); show("lo_after"); run("filter_ping")
check("posle filtera nema loopback ruta", "10.255.0.2" not in out["lo_after"] and "10.255.1.2" not in out["lo_after"] and "0.0.0.0/0" in out["lo_after"])
check("posle filtera SRV1 stiže do EXT", "0% packet loss" in out["filter_ping"])
out["filter_remove"] = vtysh_script("LEAF1-R", CMDS["filter_remove"]); print(out["filter_remove"])
time.sleep(8)
check("filter uklonjen: loopback rute nazad", "10.255.0.2" in vt("LEAF1-R", "show ip route bgp"))
# 11 otkazi
def outage(key, node):
    sh("SRV1", SH["ping_bg"][1]); time.sleep(6)
    sh(node, CMDS[key])  # blokira 10 ili 20 s (sleep u bloku)
    wait_for(lambda: "packet loss" in sh("SRV1", "cat /tmp/p.txt"), 90)
    out[key + "_res"] = sh("SRV1", SH["ping_tail"][1]); print(f"== {key}\n{out[key + '_res']}\n")
    m = [l for l in out[key + "_res"].splitlines() if "packet loss" in l]; return m[0] if m else ""
for key, node in (("fail_member", "SRV1"), ("fail_leafr", "LEAF1-R"), ("fail_spine", "SPINE1")):
    print(key, outage(key, node)); time.sleep(25)
check("ping ka EXT posle otkaza", "0% packet loss" in sh("SRV1", "ping -c 3 -W 2 100.64.0.50"))
json.dump(out, open(sys.argv[1] if len(sys.argv) > 1 else "outputs.json", "w"), ensure_ascii=False, indent=1)
print("FAILED:" if fails else "ALL PASSED", fails)
