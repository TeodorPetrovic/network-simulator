import { sh, ovsCommand, startScript } from "./lib.mjs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";

const symbolDir = join(dirname(fileURLToPath(import.meta.url)), "symbols");

export const id = "13-spine-leaf";
export const title = "Spine-leaf fabric: eBGP Clos, emulated MLAG pair and LACP-attached servers";
export const summary = "Two spines, an MLAG-style leaf pair (FRR router + Open vSwitch each), an edge gateway with NAT and two LACP-bonded servers.";
export const appliances = ["frr-docker.gns3a", "openvswitch.gns3a"];
export const needs = [];
export const builds = [
  { tag: "ns-labs/frr-lab:latest", context: "labs/docker/frr-lab" },
  { tag: "ns-labs/services:latest", context: "labs/docker/services" },
];
export const readme = `
Ten nodes, fifteen cables. SPINE1/SPINE2 (AS 65001/65002), LEAF1-R/LEAF2-R (AS 65101/65102) and GW (AS 65200) are FRR routers running eBGP in a Clos
with ECMP (numbered /31 links, timers 3/9). Each leaf is two nodes: an FRR router (L3, anycast gateway 10.10.0.1 on MAC 00:00:5e:00:01:01) and an
Open vSwitch (L2: LACP towards the servers, a two-link LACP peer-link between the leaf switches, OpenFlow anti-spoofing). Open vSwitch has no vendor
MLAG, so the dual-homing is emulated: both leaf switches present the same LACP system-id (02:00:00:aa:00:01) and aggregation key to a server, which
therefore bundles both uplinks in one 802.3ad bond (the switch ports toward a server share the same OpenFlow port number, so the partner key matches too). SRV1/SRV2 are Linux servers (bond0 10.10.0.11 / .12). GW masquerades the fabric to EXT (the "Internet", 100.64.0.50)
and drops new connections coming in from it. Configuration lives in each node's start command; open the consoles with vtysh (routers),
ovs-vsctl / ovs-ofctl (switches) and cat /proc/net/bonding/bond0 (servers).`;

const SPINES = ["10.0.0.0/31", "10.0.0.2/31", "10.0.1.0/31"];
const b64 = (text) => Buffer.from(text).toString("base64");

/** FRR start command: write frr.conf (base64 keeps the quoting trivial), then hand over to the GNS3 console script. */
function frrStart(conf, before = "") {
  return sh(`echo ${b64(conf)} | base64 -d > /etc/frr/frr.conf; chown frr:frr /etc/frr/frr.conf; touch /etc/frr/vtysh.conf; ${before}exec /usr/lib/frr/docker-start`);
}

function bgpConf({ name, asn, rid, peers, networks, defaultOriginate = false }) {
  const lines = ["frr defaults datacenter", `hostname ${name}`, "service integrated-vtysh-config", "!", `router bgp ${asn}`, ` bgp router-id ${rid}`,
    " no bgp ebgp-requires-policy", " bgp bestpath as-path multipath-relax"];
  for (const [ip, as, desc] of peers) lines.push(` neighbor ${ip} remote-as ${as}`, ` neighbor ${ip} description ${desc}`, ` neighbor ${ip} timers 3 9`);
  lines.push(" !", " address-family ipv4 unicast");
  for (const net of networks) lines.push(`  network ${net}`);
  if (defaultOriginate) for (const [ip] of peers) lines.push(`  neighbor ${ip} default-originate`);
  lines.push("  maximum-paths 8", " exit-address-family", "!", "line vty", "!");
  return `${lines.join("\n")}\n`;
}

const routers = {
  spine1: { name: "SPINE1", asn: 65001, lo: "10.255.0.1", x: -150, y: -150, sym: "multilayer_switch",
    ifs: { eth0: "10.0.0.0/31", eth1: "10.0.0.2/31", eth2: "10.0.1.0/31" },
    peers: [["10.0.0.1", 65101, "LEAF1-R"], ["10.0.0.3", 65102, "LEAF2-R"], ["10.0.1.1", 65200, "GW"]], networks: [] },
  spine2: { name: "SPINE2", asn: 65002, lo: "10.255.0.2", x: 150, y: -150, sym: "multilayer_switch",
    ifs: { eth0: "10.0.0.4/31", eth1: "10.0.0.6/31", eth2: "10.0.1.2/31" },
    peers: [["10.0.0.5", 65101, "LEAF1-R"], ["10.0.0.7", 65102, "LEAF2-R"], ["10.0.1.3", 65200, "GW"]], networks: [] },
  leaf1r: { name: "LEAF1-R", asn: 65101, lo: "10.255.1.1", x: -330, y: 0, sym: "router", anycast: "10.10.0.2/24",
    ifs: { eth0: "10.0.0.1/31", eth1: "10.0.0.5/31" }, peers: [["10.0.0.0", 65001, "SPINE1"], ["10.0.0.4", 65002, "SPINE2"]], networks: ["10.10.0.0/24"] },
  leaf2r: { name: "LEAF2-R", asn: 65102, lo: "10.255.1.2", x: 330, y: 0, sym: "router", anycast: "10.10.0.3/24",
    ifs: { eth0: "10.0.0.3/31", eth1: "10.0.0.7/31" }, peers: [["10.0.0.2", 65001, "SPINE1"], ["10.0.0.6", 65002, "SPINE2"]], networks: ["10.10.0.0/24"] },
};
const gw = { name: "GW", asn: 65200, lo: "10.255.2.1", x: 0, y: -300,
  ifs: { eth0: "10.0.1.1/31", eth1: "10.0.1.3/31", eth2: "100.64.0.1/24" }, peers: [["10.0.1.0", 65001, "SPINE1"], ["10.0.1.2", 65002, "SPINE2"]], networks: [] };

const LACP = (sysid) => `lacp=active other_config:lacp-time=fast other_config:lacp-system-id=${sysid} other_config:lacp-system-priority=100`;

function ovsLines(n) {
  const flows = [];
  for (const [port, ip] of [["eth3", "10.10.0.11"], ["eth4", "10.10.0.12"]]) {
    flows.push(`priority=200,in_port=${port},arp,arp_spa=${ip},actions=NORMAL`, `priority=200,in_port=${port},ip,nw_src=${ip},actions=NORMAL`,
      `priority=150,in_port=${port},arp,actions=drop`, `priority=150,in_port=${port},ip,actions=drop`);
  }
  flows.push("priority=0,actions=NORMAL");
  return [
    "ovs-vsctl set bridge br0 protocols=OpenFlow10,OpenFlow13 other_config:mac-aging-time=15",
    "ovs-vsctl del-port br0 eth0 -- del-port br0 eth1 -- del-port br0 eth2",
    `ovs-vsctl add-bond br0 peer0 eth1 eth2 -- set port peer0 ${"lacp=active bond_mode=balance-tcp vlan_mode=trunk trunks=10"} other_config:lacp-time=fast other_config:lacp-system-id=02:00:00:00:00:0${n} other_config:lacp-system-priority=200`,
    `ovs-vsctl set port eth3 tag=10 ${LACP("02:00:00:aa:00:01")}`,
    `ovs-vsctl set port eth4 tag=10 ${LACP("02:00:00:aa:00:01")}`,
    "ovs-vsctl set port eth5 tag=10",
    "ovs-ofctl -O OpenFlow13 del-flows br0",
    ...flows.map((f) => `ovs-ofctl -O OpenFlow13 add-flow br0 '${f}'`),
  ];
}

const serverStart = (mac, ip) => startScript(2, [
  "ip link set lo up",
  "ip link add bond0 type bond mode 802.3ad lacp_rate fast miimon 100 xmit_hash_policy layer3+4",
  `ip link set bond0 address ${mac}`,
  "ip link set eth0 down; ip link set eth1 down",
  "ip link set eth0 master bond0; ip link set eth1 master bond0",
  "ip link set bond0 up",
  `ip addr add ${ip}/24 dev bond0`,
  "ip route add default via 10.10.0.1",
  "exec sh",
].join("; "));

const extStart = startScript(1, [
  "ip link set lo up", "ip link set eth0 up", "ip addr add 100.64.0.50/24 dev eth0",
  "ip route add 10.10.0.0/24 via 100.64.0.1", "ip route add 10.255.0.0/16 via 100.64.0.1",
  "(while true; do printf 'HTTP/1.1 200 OK\\r\\nContent-Length: 20\\r\\nConnection: close\\r\\n\\r\\nInternet (EXT) page\\n' | nc -l -p 80 >/dev/null 2>&1; done) &",
  "exec sh",
].join("; ").replace(/& ?; /g, "& "));

const NAT = "echo 1 > /proc/sys/net/ipv4/ip_forward; iptables -t nat -A POSTROUTING -o eth2 -j MASQUERADE; iptables -A FORWARD -i eth2 -m conntrack --ctstate NEW -j DROP; ";

export const SYMBOLS = ["router", "multilayer_switch", "router_firewall", "ethernet_switch", "server", "cloud"];

export async function symbol(lab, key, name) {
  await lab.configure(key, { symbol: `dc-${name}.svg` });
}

export async function band(lab, label, sub, x, y, w, h, color) {
  const svg = `<svg width="${w}" height="${h}"><rect x="1" y="1" width="${w - 2}" height="${h - 2}" rx="16" fill="${color}" fill-opacity="0.10" stroke="${color}" stroke-opacity="0.55" stroke-width="1.5" stroke-dasharray="6 4"/><text x="16" y="28" fill="${color}" font-family="sans-serif" font-size="15" font-weight="bold">${label}</text><text x="16" y="46" fill="${color}" fill-opacity="0.85" font-family="sans-serif" font-size="11">${sub}</text></svg>`;
  await lab.api("POST", `/projects/${lab.projectId}/drawings`, { x, y, z: 0, svg });
}

export async function build(lab) {
  for (const name of SYMBOLS) await lab.symbol(`dc-${name}.svg`, join(symbolDir, `dc-${name}.svg`));
  const W = 1000; const X = -500;
  await band(lab, "EDGE", "AS 65200 · NAT 100.64.0.0/24", X, -490, W, 270, "#e8a33d");
  await band(lab, "SPINE", "AS 65001 / 65002", X, -195, W, 142, "#4f8fe8");
  await band(lab, "LEAF L3", "AS 65101 / 65102", X, -43, W, 142, "#3fb27f");
  await band(lab, "LEAF L2", "OVS · VLAN 10", X, 117, W, 142, "#9b6ee8");
  await band(lab, "SERVERS", "bond0 · LACP to both leaves", X, 277, W, 142, "#7a8794");

  for (const [key, r] of Object.entries(routers)) {
    const net = Object.fromEntries(Object.entries(r.ifs).map(([ifc, ip]) => [ifc, { ip }]));
    net.lo = { ip: `${r.lo}/32` };
    if (r.anycast) net.eth2 = { ip: r.anycast, pre: ["ip link set dev eth2 address 00:00:5e:00:01:01"], up: ["ip addr add 10.10.0.1/24 dev eth2"] };
    const conf = bgpConf({ ...r, rid: r.lo, networks: [`${r.lo}/32`, ...r.networks] });
    await lab.device(key, "frr-docker.gns3a", { name: r.name, x: r.x, y: r.y, set: { adapters: r.anycast ? 3 : 3, start_command: frrStart(conf) }, net });
    await symbol(lab, key, r.sym);
  }
  const gwNet = Object.fromEntries(Object.entries(gw.ifs).map(([ifc, ip]) => [ifc, { ip }]));
  gwNet.lo = { ip: `${gw.lo}/32` };
  await lab.imageDevice("gw", "ns-labs/frr-lab:latest", { name: gw.name, x: gw.x, y: gw.y, net: gwNet,
    set: { adapters: 3, start_command: frrStart(bgpConf({ ...gw, rid: gw.lo, networks: [`${gw.lo}/32`], defaultOriginate: true }), NAT) } });
  await symbol(lab, "gw", "router_firewall");
  await lab.imageDevice("ext", "ns-labs/services:latest", { name: "EXT", x: 0, y: -450, set: { adapters: 1, start_command: extStart } });
  await symbol(lab, "ext", "cloud");

  for (const [key, n, x] of [["ovs1", 1, -330], ["ovs2", 2, 330]]) {
    await lab.device(key, "openvswitch.gns3a", { name: `LEAF${n}-OVS`, x, y: 160, set: { adapters: 6, start_command: ovsCommand(ovsLines(n)) } });
    await symbol(lab, key, "ethernet_switch");
  }
  for (const [key, name, x, mac, ip] of [["srv1", "SRV1", -150, "02:00:00:00:00:11", "10.10.0.11"], ["srv2", "SRV2", 150, "02:00:00:00:00:12", "10.10.0.12"]]) {
    await lab.imageDevice(key, "ns-labs/services:latest", { name, x, y: 320, set: { adapters: 2, start_command: serverStart(mac, ip) } });
    await symbol(lab, key, "server");
  }

  await lab.link(["spine1", 0], ["leaf1r", 0]);
  await lab.link(["spine1", 1], ["leaf2r", 0]);
  await lab.link(["spine1", 2], ["gw", 0]);
  await lab.link(["spine2", 0], ["leaf1r", 1]);
  await lab.link(["spine2", 1], ["leaf2r", 1]);
  await lab.link(["spine2", 2], ["gw", 1]);
  await lab.link(["leaf1r", 2], ["ovs1", 5]);
  await lab.link(["leaf2r", 2], ["ovs2", 5]);
  await lab.link(["ovs1", 1], ["ovs2", 1]);
  await lab.link(["ovs1", 2], ["ovs2", 2]);
  await lab.link(["srv1", 0], ["ovs1", 3]);
  await lab.link(["srv1", 1], ["ovs2", 3]);
  await lab.link(["srv2", 0], ["ovs1", 4]);
  await lab.link(["srv2", 1], ["ovs2", 4]);
  await lab.link(["gw", 2], ["ext", 0]);
}

const established = (json) => Object.values(JSON.parse(json).ipv4Unicast?.peers ?? {}).filter((p) => p.state === "Established").length;

export async function verify(lab, check) {
  await lab.startAll();
  for (const [key, count] of [["spine1", 3], ["spine2", 3], ["leaf1r", 2], ["leaf2r", 2], ["gw", 2]]) {
    let n = 0;
    const end = Date.now() + 150000;
    while (Date.now() < end) {
      try { n = established(lab.exec(key, "vtysh -c 'show bgp summary json'")); } catch { n = 0; }
      if (n === count) break;
      await new Promise((r) => setTimeout(r, 3000));
    }
    check(`${key}: ${count} eBGP sessions Established`, n === count);
  }
  const spineRoute = await lab.expectExec("spine1", "vtysh -c 'show ip route 10.10.0.0/24'", /10\.0\.0\.1[\s\S]*10\.0\.0\.3/, { timeout: 60000, interval: 3000 }).catch(() => "");
  check("SPINE1 ECMP to 10.10.0.0/24 via both leaves", /10\.0\.0\.1[\s\S]*10\.0\.0\.3/.test(spineRoute));
  const leafDefault = await lab.expectExec("leaf1r", "vtysh -c 'show ip route 0.0.0.0/0'", /10\.0\.0\.0[\s\S]*10\.0\.0\.4/, { timeout: 60000, interval: 3000 }).catch(() => "");
  check("LEAF1-R default route ECMP via both spines", /10\.0\.0\.0[\s\S]*10\.0\.0\.4/.test(leafDefault));
  const bond = await lab.expectExec("srv1", "cat /proc/net/bonding/bond0", /Number of ports: 2[\s\S]*Partner Mac Address: 02:00:00:aa:00:01/, { timeout: 90000, interval: 3000 }).catch(() => "");
  check("SRV1 bond0: both members negotiate with shared system-id 02:00:00:aa:00:01", /Number of ports: 2/.test(bond) && /Partner Mac Address: 02:00:00:aa:00:01/.test(bond));
  const ping = async (key, target, tries = 15) => {
    try { await lab.expectExec(key, `ping -c 2 -W 2 ${target}`, /, 0% packet loss/, { timeout: tries * 4000, interval: 2000 }); return true; } catch { return false; }
  };
  check("SRV1 -> anycast gateway 10.10.0.1", await ping("srv1", "10.10.0.1"));
  check("SRV1 -> SRV2 across the MLAG pair", await ping("srv1", "10.10.0.12"));
  check("SRV2 -> SRV1", await ping("srv2", "10.10.0.11"));
  check("SRV1 -> EXT through spine, GW and NAT (TTL 60)", await ping("srv1", "100.64.0.50", 20));
  const wget = await lab.expectExec("srv2", "wget -qO- -T 3 http://100.64.0.50/", /Internet/, { timeout: 30000, interval: 3000 }).catch(() => "");
  check("SRV2 fetches the EXT web page via NAT", /Internet/.test(wget));
  const back = lab.exec("ext", "ping -c 2 -W 2 10.10.0.11 || true");
  check("EXT -> LAN is blocked by GW", /100% packet loss/.test(back));
  if (process.env.LAB_FAILOVER === "0") return;

  lab.exec("srv2", "ip link set eth0 down");
  check("one bond member down: SRV2 still reaches EXT", await ping("srv2", "100.64.0.50", 12));
  lab.exec("srv2", "ip link set eth0 up");
  const leaf = lab.node("leaf1r");
  await lab.api("POST", `/projects/${lab.projectId}/nodes/${leaf.node_id}/stop`, {});
  check("LEAF1-R down: SRV1 still reaches EXT", await ping("srv1", "100.64.0.50", 25));
  await lab.api("POST", `/projects/${lab.projectId}/nodes/${leaf.node_id}/start`, {});
  const spine = lab.node("spine1");
  await lab.api("POST", `/projects/${lab.projectId}/nodes/${spine.node_id}/stop`, {});
  check("SPINE1 down: SRV2 still reaches EXT via SPINE2", await ping("srv2", "100.64.0.50", 25));
}
