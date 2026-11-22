import json, sys
sys.argv = ["x", "/dev/null"]
exec(open("capture.py").read().split("out = {}")[0])
out = json.load(open(sys.argv[0] if False else "/tmp/claude-1000/-home-teodor-projects-network-simulator/85283f23-a44e-42e1-8198-6ad47ce04ab9/scratchpad/outputs.json"))
cmds = {
 "bond_short": ("SRV1", "grep -E 'Bonding Mode|Number of ports|Partner Mac|Slave Interface|MII Status' /proc/net/bonding/bond0"),
 "lacp_srv_short": ("LEAF1-OVS", "ovs-appctl lacp/show eth3 | grep -E 'status|member|sys_id|may_enable'"),
 "lacp_peer_short": ("LEAF1-OVS", "ovs-appctl lacp/show peer0 | grep -E 'status|member|sys_id|may_enable'"),
 "ovs_ports": ("LEAF1-OVS", "ovs-vsctl --columns=name,tag,trunks,lacp list port peer0 eth3 eth4 eth5"),
 "ovs_cfg": ("LEAF1-OVS", "ovs-vsctl get port eth3 other_config"),
 "ip_addr_srv1": ("SRV1", "ip -br addr show bond0"),
 "ip_addr_leaf1": ("LEAF1-R", "ip -br addr show eth2; ip -br link show eth2"),
 "bgp_nbr_short": ("SPINE1", "vtysh -c 'show bgp summary' | grep -E '^LEAF|^GW'"),
}
for k, (n, c) in cmds.items():
    out[k] = sh(n, c); print("==", k); print(out[k])
json.dump(out, open("/tmp/claude-1000/-home-teodor-projects-network-simulator/85283f23-a44e-42e1-8198-6ad47ce04ab9/scratchpad/outputs.json", "w"), ensure_ascii=False, indent=1)
