#!/usr/bin/env python3
"""Hvata stvarne izlaze iz pokrenute laboratorije 13 (izolovana instanca: `LAB_FAILOVER=0 bun scripts/labs.mjs verify 13 --keep`).
Upotreba: python3 capture.py outputs.json. Svaka komanda se izvršava doslovno u kontejneru čvora (docker exec)."""
import json, subprocess, sys, re, time, urllib.request

def find_port():
    out = subprocess.run(["ss", "-ltnp"], capture_output=True, text=True).stdout
    for line in out.splitlines():
        m = re.search(r"127\.0\.0\.1:(\d+) .*network-simulat", line)
        if m and m.group(1) != "3080":
            return m.group(1)
    raise SystemExit("izolovana instanca nije pronađena")

PORT = find_port()
def api(path):
    return json.load(urllib.request.urlopen(f"http://127.0.0.1:{PORT}/v3{path}"))
PID = api("/projects")[0]["project_id"]
NODES = {n["name"]: n for n in api(f"/projects/{PID}/nodes")}

def sh(node, cmd, timeout=120):
    r = subprocess.run(["docker", "exec", NODES[node]["container_id"], "sh", "-c", cmd], capture_output=True, text=True, timeout=timeout)
    return (r.stdout + r.stderr).rstrip("\n")

def vt(node, *cmds):
    return sh(node, "vtysh " + " ".join(f"-c '{c}'" for c in cmds))

def node_action(name, action):
    req = urllib.request.Request(f"http://127.0.0.1:{PORT}/v3/projects/{PID}/nodes/{NODES[name]['node_id']}/{action}", data=b"{}", headers={"content-type": "application/json"}, method="POST")
    urllib.request.urlopen(req).read()

out = {}
def put(key, text):
    out[key] = text
    print(f"== {key}\n{text}\n")

# 1. BGP
put("bgp_spine1", vt("SPINE1", "show bgp summary"))
put("bgp_leaf1", vt("LEAF1-R", "show bgp summary"))
put("bgp_gw", vt("GW", "show bgp summary"))
# 2. ECMP
put("route_spine1", vt("SPINE1", "show ip route 10.10.0.0/24"))
put("route_leaf1_default", vt("LEAF1-R", "show ip route 0.0.0.0/0"))
put("route_gw", vt("GW", "show ip route 10.10.0.0/24"))
put("bgp_conf_leaf1", sh("LEAF1-R", "vtysh -c 'show running-config' | sed -n '/^router bgp/,/^exit-address-family/p'"))
# 3. LACP
put("bond_srv1", sh("SRV1", "cat /proc/net/bonding/bond0"))
put("ovs_lacp_srv", sh("LEAF1-OVS", "ovs-appctl lacp/show eth3"))
put("ovs_lacp_peer", sh("LEAF1-OVS", "ovs-appctl lacp/show peer0"))
put("ovs_show", sh("LEAF1-OVS", "ovs-vsctl show"))
# 4. ping i TTL
put("ping_gw", sh("SRV1", "ping -c 3 10.10.0.1"))
put("ping_srv2", sh("SRV1", "ping -c 3 10.10.0.12"))
put("ping_ext", sh("SRV1", "ping -c 3 100.64.0.50"))
put("traceroute", sh("SRV1", "traceroute -n -w 2 100.64.0.50"))
put("nat_gw", sh("GW", "iptables -t nat -L POSTROUTING -n -v"))
# 5. EXT -> LAN
put("ext_ping", sh("EXT", "ping -c 3 -W 2 10.10.0.11"))
put("fw_gw", sh("GW", "iptables -L FORWARD -n -v"))
# 6. OpenFlow
put("fdb", sh("LEAF1-OVS", "ovs-appctl fdb/show br0"))
put("flows_before", sh("LEAF1-OVS", "ovs-ofctl -O OpenFlow13 dump-flows br0"))
for ovs in ("LEAF1-OVS", "LEAF2-OVS"):
    sh(ovs, "ovs-ofctl -O OpenFlow13 add-flow br0 'priority=300,icmp,nw_src=10.10.0.11,nw_dst=10.10.0.12,actions=drop'")
    sh(ovs, "ovs-ofctl -O OpenFlow13 add-flow br0 'priority=300,icmp,nw_src=10.10.0.12,nw_dst=10.10.0.11,actions=drop'")
put("flows_blocked_srv", sh("SRV1", "ping -c 3 -W 1 10.10.0.12"))
put("flows_blocked_gw", sh("SRV1", "ping -c 3 -W 1 10.10.0.1"))
put("flows_drop_counter", sh("LEAF1-OVS", "ovs-ofctl -O OpenFlow13 dump-flows br0 | grep 'priority=300'") + "\n" + sh("LEAF2-OVS", "ovs-ofctl -O OpenFlow13 dump-flows br0 | grep 'priority=300'"))
for ovs in ("LEAF1-OVS", "LEAF2-OVS"):
    sh(ovs, "ovs-ofctl -O OpenFlow13 del-flows br0 'icmp,nw_src=10.10.0.11,nw_dst=10.10.0.12'")
    sh(ovs, "ovs-ofctl -O OpenFlow13 del-flows br0 'icmp,nw_src=10.10.0.12,nw_dst=10.10.0.11'")
put("flows_restored", sh("SRV1", "ping -c 3 10.10.0.12"))
# 7. BGP filter na LEAF1-R
put("lo_before", vt("LEAF1-R", "show ip route bgp"))
put("filter_apply", sh("LEAF1-R", """vtysh <<'EOF'
configure terminal
ip prefix-list NO-LOOPBACKS seq 10 deny 10.255.0.0/16 le 32
ip prefix-list NO-LOOPBACKS seq 20 permit any
router bgp 65101
 address-family ipv4 unicast
  neighbor 10.0.0.0 prefix-list NO-LOOPBACKS in
  neighbor 10.0.0.4 prefix-list NO-LOOPBACKS in
 exit-address-family
end
clear bgp ipv4 unicast * soft in
exit
EOF"""))
time.sleep(5)
put("lo_after", vt("LEAF1-R", "show ip route bgp"))
put("filter_ping", sh("SRV1", "ping -c 3 100.64.0.50"))
sh("LEAF1-R", """vtysh <<'EOF'
configure terminal
router bgp 65101
 address-family ipv4 unicast
  no neighbor 10.0.0.0 prefix-list NO-LOOPBACKS in
  no neighbor 10.0.0.4 prefix-list NO-LOOPBACKS in
 exit-address-family
no ip prefix-list NO-LOOPBACKS
end
clear bgp ipv4 unicast * soft in
exit
EOF""")
time.sleep(4)
# 8. otkazi
def outage(label, action_start, action_end, wait):
    sh("SRV1", "rm -f /tmp/p.txt; (ping -c 60 -W 1 100.64.0.50 > /tmp/p.txt 2>&1 &)")
    time.sleep(6)
    action_start()
    time.sleep(wait)
    action_end()
    time.sleep(60 - 6 - wait + 8)
    res = sh("SRV1", "tail -4 /tmp/p.txt")
    put(label, res)
outage("fail_member", lambda: sh("SRV1", "ip link set eth0 down"), lambda: sh("SRV1", "ip link set eth0 up"), 10)
# varijanta: ping sa SRV2
outage("fail_leafr", lambda: sh("LEAF1-R", "ip link set eth0 down; ip link set eth1 down; ip link set eth2 down"), lambda: sh("LEAF1-R", "ip link set eth0 up; ip link set eth1 up; ip link set eth2 up"), 20)
outage("fail_spine", lambda: sh("SPINE1", "ip link set eth0 down; ip link set eth1 down; ip link set eth2 down"), lambda: sh("SPINE1", "ip link set eth0 up; ip link set eth1 up; ip link set eth2 up"), 20)
json.dump(out, open(sys.argv[1], "w"), ensure_ascii=False, indent=1)
