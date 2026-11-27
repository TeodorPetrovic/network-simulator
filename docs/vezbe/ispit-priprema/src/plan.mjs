// Single source of the exam: topology, addressing and the reference solution.
// Used by labs/19-ispit-priprema-start.mjs (build + verify) and by build.mjs (document + SDN/ files).

export const MYSQL_IMAGE = "mysql:8.4";
export const MYSQL_ENV = { MYSQL_ROOT_PASSWORD: "ispit", MYSQL_DATABASE: "ispit" };
// The data directory is kept outside the image volume so exported projects stay small.
export const MYSQL_COMMAND = "mysqld --datadir=/tmp/mysql-data --performance-schema=OFF";

/** End devices: address, gateway and VLAN. */
export const HOSTS = [
  { name: "ALinux-1", ip: "172.16.24.10", gw: "172.16.24.1", vlan: 24 },
  { name: "ALinux-2", ip: "172.16.118.20", gw: "172.16.118.1", vlan: 118 },
  { name: "PC1", ip: "172.16.24.11", gw: "172.16.24.1", vlan: 24, vpcs: true },
  { name: "MySQL", ip: "172.16.213.99", gw: "172.16.213.1", vlan: 213 },
  { name: "ALinux-3", ip: "11.10.1.50", gw: "11.10.1.1" },
];

/** [node, port, node, port]. Ports are interface numbers (ethN). */
export const CABLES = [
  ["FRR-1", 0, "OVS-1", 0],
  ["FRR-1", 1, "FRR-2", 0],
  ["FRR-2", 1, "ALinux-3", 0],
  ["OVS-1", 1, "OVS-2", 0],
  ["OVS-1", 2, "OVS-3", 0],
  ["OVS-2", 1, "ALinux-1", 0],
  ["OVS-2", 2, "ALinux-2", 0],
  ["OVS-3", 1, "PC1", 0],
  ["OVS-3", 2, "MySQL", 0],
];

export const hostInterfaces = (host) => [
  "auto eth0",
  "iface eth0 inet static",
  `\taddress ${host.ip}`,
  "\tnetmask 255.255.255.0",
  `\tgateway ${host.gw}`,
  "\tup ip link set dev eth0 mtu 1500",
  "",
].join("\n");

export const vpcsScript = (host) => `set pcname ${host.name}\nip ${host.ip} ${host.gw} 24\n`;

/** Standard VLAN configuration (OVS-1, OVS-2). */
export const OVS_VLAN = {
  "OVS-1": [
    "ovs-vsctl set port eth0 trunks=24,118,213",
    "ovs-vsctl set port eth1 trunks=24,118",
    "ovs-vsctl set port eth2 trunks=24,213",
  ],
  "OVS-2": [
    "ovs-vsctl set port eth0 trunks=24,118",
    "ovs-vsctl set port eth1 tag=24",
    "ovs-vsctl set port eth2 tag=118",
  ],
};

// OpenFlow 1.3 writes the VLAN ID with the "tag present" bit (0x1000 = 4096) set.
const push = (port, vlan) => `ovs-ofctl -O OpenFlow13 add-flow br0 "priority=100,in_port=eth${port},actions=push_vlan:0x8100,set_field:${4096 + vlan}->vlan_vid,output:eth0"`;
const pop = (port, vlan) => `ovs-ofctl -O OpenFlow13 add-flow br0 "priority=100,in_port=eth0,dl_vlan=${vlan},actions=pop_vlan,output:eth${port}"`;
/** OVS-3 access ports: [port, VLAN]. */
export const OF_PORTS = [[1, 24], [2, 213]];

/** OVS-3: VLANs by OpenFlow rules only. */
export const OVS_OPENFLOW = [
  "ovs-vsctl set bridge br0 protocols=OpenFlow13",
  "ovs-ofctl -O OpenFlow13 del-flows br0",
  ...OF_PORTS.map(([port, vlan]) => push(port, vlan)),
  ...OF_PORTS.map(([port, vlan]) => pop(port, vlan)),
];

/** OVS-1: access from the outside network to MySQL. Traffic enters on the trunk from FRR-1 (eth0). */
const MYSQL_MATCH = "priority=200,in_port=eth0,dl_vlan=213,tcp,nw_src=11.10.1.0/24,nw_dst=172.16.213.99,tp_dst=3306";
export const OVS_PROTOCOL = "ovs-vsctl set bridge br0 protocols=OpenFlow13";
export const MYSQL_BLOCK = `ovs-ofctl -O OpenFlow13 add-flow br0 "${MYSQL_MATCH},actions=drop"`;
export const MYSQL_ALLOW = `ovs-ofctl -O OpenFlow13 --strict del-flows br0 "${MYSQL_MATCH}"`;
export const OVS_SHOW_FLOWS = "ovs-ofctl -O OpenFlow13 dump-flows br0";

/** FRR-1 /etc/network/interfaces: one VLAN sub-interface per VLAN on the trunk eth0. */
export const ROUTER_VLANS = [24, 118, 213];
export const FRR1_INTERFACES = [
  "auto eth0",
  "iface eth0 inet manual",
  "\tup ip link set dev eth0 up",
  ...ROUTER_VLANS.flatMap((vlan) => [
    "",
    `auto eth0.${vlan}`,
    `iface eth0.${vlan} inet static`,
    `\tpre-up ip link add link eth0 name eth0.${vlan} type vlan id ${vlan}`,
    `\taddress 172.16.${vlan}.1`,
    "\tnetmask 255.255.255.0",
  ]),
  "",
].join("\n");

const router = ({ as, id, interfaces, peer, peerAs }) => [
  "configure terminal",
  ...interfaces.flatMap(([name, address]) => [`interface ${name}`, ` ip address ${address}`, "exit"]),
  `router bgp ${as}`,
  ` bgp router-id ${id}`,
  " no bgp ebgp-requires-policy",
  ` neighbor ${peer} remote-as ${peerAs}`,
  " address-family ipv4 unicast",
  "  redistribute connected",
  " exit-address-family",
  "end",
  "write memory",
];

/** Typed in vtysh. */
export const FRR = {
  "FRR-1": router({ as: 65001, id: "1.1.1.1", interfaces: [["eth1", "200.10.10.1/30"]], peer: "200.10.10.2", peerAs: 65002 }),
  "FRR-2": router({ as: 65002, id: "2.2.2.2", interfaces: [["eth0", "200.10.10.2/30"], ["eth1", "11.10.1.1/24"]], peer: "200.10.10.1", peerAs: 65001 }),
};
