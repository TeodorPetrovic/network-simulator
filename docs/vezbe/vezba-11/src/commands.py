#!/usr/bin/env python3
"""Jedini izvor komandi Vežbe 11: isti tekst se prikazuje u PDF-u (gen_resenje.py) i izvršava u izolovanoj
laboratoriji (test-simulator/run.py). Ključevi se u resenje.tmpl.html pominju kao {{c:KLJUC}}."""

SPINES = {
    "SPINE1": dict(asn=65001, lo="10.255.0.1", ifs=[("eth0", "10.0.0.0/31"), ("eth1", "10.0.0.2/31"), ("eth2", "10.0.1.0/31")],
                   peers=[("10.0.0.1", 65101, "LEAF1-R"), ("10.0.0.3", 65102, "LEAF2-R"), ("10.0.1.1", 65200, "GW")]),
    "SPINE2": dict(asn=65002, lo="10.255.0.2", ifs=[("eth0", "10.0.0.4/31"), ("eth1", "10.0.0.6/31"), ("eth2", "10.0.1.2/31")],
                   peers=[("10.0.0.5", 65101, "LEAF1-R"), ("10.0.0.7", 65102, "LEAF2-R"), ("10.0.1.3", 65200, "GW")]),
    "LEAF1-R": dict(asn=65101, lo="10.255.1.1", ifs=[("eth0", "10.0.0.1/31"), ("eth1", "10.0.0.5/31"), ("eth2", "10.10.0.2/24")],
                    peers=[("10.0.0.0", 65001, "SPINE1"), ("10.0.0.4", 65002, "SPINE2")], nets=["10.10.0.0/24"], anycast=True),
    "LEAF2-R": dict(asn=65102, lo="10.255.1.2", ifs=[("eth0", "10.0.0.3/31"), ("eth1", "10.0.0.7/31"), ("eth2", "10.10.0.3/24")],
                    peers=[("10.0.0.2", 65001, "SPINE1"), ("10.0.0.6", 65002, "SPINE2")], nets=["10.10.0.0/24"], anycast=True),
    "GW": dict(asn=65200, lo="10.255.2.1", ifs=[("eth0", "10.0.1.1/31"), ("eth1", "10.0.1.3/31"), ("eth2", "100.64.0.1/24")],
               peers=[("10.0.1.0", 65001, "SPINE1"), ("10.0.1.2", 65002, "SPINE2")], nets=["100.64.0.0/24"], default=True),
}


def frr_block(name):
    p = SPINES[name]
    L = ["configure terminal", f"hostname {name}", "frr defaults datacenter", "interface lo", f" ip address {p['lo']}/32", "exit"]
    for ifc, ip in p["ifs"]:
        L += [f"interface {ifc}", f" ip address {ip}"]
        if p.get("anycast") and ifc == "eth2":
            L.append(" ip address 10.10.0.1/24")
        L.append("exit")
    L += [f"router bgp {p['asn']}", f" bgp router-id {p['lo']}", " no bgp ebgp-requires-policy", " bgp bestpath as-path multipath-relax"]
    for ip, asn, desc in p["peers"]:
        L += [f" neighbor {ip} remote-as {asn}", f" neighbor {ip} description {desc}", f" neighbor {ip} timers 3 9"]
    L += [" address-family ipv4 unicast", f"  network {p['lo']}/32"]
    for n in p.get("nets", []):
        L.append(f"  network {n}")
    if p.get("default"):
        for ip, _, _ in p["peers"]:
            L.append(f"  neighbor {ip} default-originate")
    L += ["  maximum-paths 8", " exit-address-family", "end", "write memory"]
    return "\n".join(L)


OVS_FLOWS = []
for port, ip in (("eth3", "10.10.0.11"), ("eth4", "10.10.0.12")):
    OVS_FLOWS += [f"priority=200,in_port={port},arp,arp_spa={ip},actions=NORMAL", f"priority=200,in_port={port},ip,nw_src={ip},actions=NORMAL",
                  f"priority=150,in_port={port},arp,actions=drop", f"priority=150,in_port={port},ip,actions=drop"]
OVS_FLOWS.append("priority=0,actions=NORMAL")

OVS_CFG = """N=1    # na LEAF2-OVS: N=2
ovs-vsctl set bridge br0 protocols=OpenFlow10,OpenFlow13 other_config:mac-aging-time=15
ovs-vsctl del-port br0 eth1 -- del-port br0 eth2
ovs-vsctl add-bond br0 peer0 eth1 eth2 -- set port peer0 lacp=active bond_mode=balance-tcp \\
  vlan_mode=trunk trunks=10 other_config:lacp-time=fast \\
  other_config:lacp-system-id=02:00:00:00:00:0$N other_config:lacp-system-priority=200
ovs-vsctl set port eth3 tag=10 lacp=active other_config:lacp-time=fast \\
  other_config:lacp-system-id=02:00:00:aa:00:01 other_config:lacp-system-priority=100
ovs-vsctl set port eth4 tag=10 lacp=active other_config:lacp-time=fast \\
  other_config:lacp-system-id=02:00:00:aa:00:01 other_config:lacp-system-priority=100
ovs-vsctl set port eth5 tag=10
ovs-ofctl -O OpenFlow13 del-flows br0
""" + "\n".join(f'ovs-ofctl -O OpenFlow13 add-flow br0 \\\n  "{f}"' for f in OVS_FLOWS)


def srv_cfg(mac, ip):
    return f"""ip link add bond0 type bond mode 802.3ad lacp_rate fast miimon 100 xmit_hash_policy layer3+4
ip link set bond0 address {mac}
ip link set eth0 down; ip link set eth1 down
ip link set eth0 master bond0; ip link set eth1 master bond0
ip link set bond0 up
ip addr add {ip}/24 dev bond0
ip route add default via 10.10.0.1"""


ANYCAST_MAC = "ip link set dev eth2 address 00:00:5e:00:01:01"
EXT_CFG = "ip addr add 100.64.0.50/24 dev eth0\nip route add default via 100.64.0.1"

CMDS = {
    "ovs": OVS_CFG,
    "srv1_cfg": srv_cfg("02:00:00:00:00:11", "10.10.0.11"),
    "srv2_cfg": srv_cfg("02:00:00:00:00:12", "10.10.0.12"),
    "ext_cfg": EXT_CFG,
    "anycast_mac": ANYCAST_MAC,
}
for n in SPINES:
    CMDS["frr_" + n.lower().replace("-", "")] = frr_block(n)

BS = "\\\n"  # nastavak reda
SED = "sed -e 's/cookie=0x0, //' " + BS + "  -e 's/duration=[0-9.]*s, //'"
GREP_LACP = "grep -E 'status|member|sys_id|may_enable'"
# vtysh show komande: kljuc -> (cvor, komanda); u PDF-u se prikazuju kao transkript "CVOR# komanda" + izlaz
SHOW = {
    "bgp_spine1": ("SPINE1", "show ip bgp summary"), "bgp_leaf1": ("LEAF1-R", "show ip bgp summary"), "bgp_gw": ("GW", "show ip bgp summary"),
    "route_spine1": ("SPINE1", "show ip route 10.10.0.0/24"), "route_leaf1_default": ("LEAF1-R", "show ip route 0.0.0.0/0"),
    "route_gw": ("GW", "show ip route 10.10.0.0/24"), "bgp_conf_leaf1": ("LEAF1-R", "show running-config bgpd"),
    "gw_adv": ("GW", "show ip bgp neighbors 10.0.1.0 advertised-routes"), "leaf_100": ("LEAF1-R", "show ip bgp 100.64.0.0/24"),
    "lo_before": ("LEAF1-R", "show ip route bgp"), "lo_after": ("LEAF1-R", "show ip route bgp"),
}
# shell: kljuc -> (cvor, komanda); isti tekst se prikazuje i izvršava
SH = {
    "bond_short": ("SRV1", "grep -E 'Bonding Mode|Number of ports|Partner Mac|Slave Interface|MII Status' " + BS + "  /proc/net/bonding/bond0"),
    "lacp_srv_short": ("LEAF1-OVS", f"ovs-appctl lacp/show eth3 | {GREP_LACP}"),
    "lacp_peer_short": ("LEAF1-OVS", f"ovs-appctl lacp/show peer0 | {GREP_LACP}"),
    "ovs_ports": ("LEAF1-OVS", "ovs-vsctl --columns=name,tag,trunks,lacp list port peer0 eth3 eth4 eth5"),
    "ovs_cfg": ("LEAF1-OVS", "ovs-vsctl get port eth3 other_config"),
    "ping_gw": ("SRV1", "ping -c 3 10.10.0.1"), "ping_srv2": ("SRV1", "ping -c 3 10.10.0.12"), "ping_ext": ("SRV1", "ping -c 3 100.64.0.50"),
    "traceroute": ("SRV1", "traceroute -n -q 1 -w 2 100.64.0.50"),
    "ext_route": ("EXT", "ip route"), "ext_ping": ("EXT", "ping -c 3 10.10.0.11"),
    "fdb": ("LEAF1-OVS", "ovs-appctl fdb/show br0"),
    "flows_before": ("LEAF1-OVS", f"ovs-ofctl -O OpenFlow13 dump-flows br0 | {SED}"),
    "flows_blocked_srv": ("SRV1", "ping -c 3 -W 1 10.10.0.12"), "flows_blocked_gw": ("SRV1", "ping -c 3 -W 1 10.10.0.1"),
    "flows_drop": ("LEAF1-OVS", f"ovs-ofctl -O OpenFlow13 dump-flows br0 | {SED} | grep 'priority=300'"),
    "flows_restored": ("SRV1", "ping -c 3 10.10.0.12"), "filter_ping": ("SRV1", "ping -c 3 100.64.0.50"),
    "ping_bg": ("SRV1", "ping -c 60 -W 1 100.64.0.50 > /tmp/p.txt &"), "ping_tail": ("SRV1", "tail -4 /tmp/p.txt"),
}
CMDS["flows_add"] = (
    'ovs-ofctl -O OpenFlow13 add-flow br0 ' + BS + '  "priority=300,icmp,nw_src=10.10.0.11,nw_dst=10.10.0.12,actions=drop"\n'
    'ovs-ofctl -O OpenFlow13 add-flow br0 ' + BS + '  "priority=300,icmp,nw_src=10.10.0.12,nw_dst=10.10.0.11,actions=drop"')
CMDS["flows_del"] = (
    'ovs-ofctl -O OpenFlow13 del-flows br0 "icmp,nw_src=10.10.0.11,nw_dst=10.10.0.12"\n'
    'ovs-ofctl -O OpenFlow13 del-flows br0 "icmp,nw_src=10.10.0.12,nw_dst=10.10.0.11"')
CMDS["filter_apply"] = """configure terminal
ip prefix-list NO-LOOPBACKS seq 10 deny 10.255.0.0/16 le 32
ip prefix-list NO-LOOPBACKS seq 20 permit any
router bgp 65101
 address-family ipv4 unicast
  neighbor 10.0.0.0 prefix-list NO-LOOPBACKS in
  neighbor 10.0.0.4 prefix-list NO-LOOPBACKS in
 exit-address-family
end
clear bgp ipv4 unicast * soft in"""
CMDS["filter_remove"] = """configure terminal
router bgp 65101
 address-family ipv4 unicast
  no neighbor 10.0.0.0 prefix-list NO-LOOPBACKS in
  no neighbor 10.0.0.4 prefix-list NO-LOOPBACKS in
 exit-address-family
no ip prefix-list NO-LOOPBACKS
end
clear bgp ipv4 unicast * soft in"""
CMDS["fail_member"] = "ip link set eth0 down\nsleep 10; ip link set eth0 up"
CMDS["fail_leafr"] = CMDS["fail_spine"] = ("ip link set eth0 down; ip link set eth1 down; ip link set eth2 down\nsleep 20\n"
                                            "ip link set eth0 up; ip link set eth1 up; ip link set eth2 up")

if __name__ == "__main__":
    for k, v in CMDS.items():
        print("##", k); print(v)
