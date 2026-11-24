import { hostStart, interfaces } from "./lib.mjs";
import { band, symbol, SYMBOLS } from "./13-spine-leaf.mjs";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";

const here = dirname(fileURLToPath(import.meta.url));
const symbolDir = join(here, "symbols");
const HOSTS = "ns-labs/services:latest";

export const id = "18-lan-slicing-start";
export const title = "Lab 18 – Network slicing of an enterprise LAN (Flowdeck)";
export const summary = "Enterprise LAN with logical slices MGMT / STAFF / GUEST / IOT / VOICE: OVS-ACC1 + OVS-ACC2 → OVS-CORE → server area + EXT, FLOWDECK on the core. Switches start as plain NORMAL L2 (everything reaches everything).";
export const appliances = ["openvswitch.gns3a"];
export const needs = ["flowdeck:latest"];
export const builds = [{ tag: "ns-labs/services:latest", context: "labs/docker/services" }];
export const readme = `Lab 18 – network slicing of an enterprise LAN, Flowdeck as the OpenFlow controller.

Background: docs/lan-slicing.md. Exercise (Vežba 14): docs/vezbe/vezba-14/.

What is already done
- OVS-ACC1 (4 adapters), OVS-ACC2 (4) and OVS-CORE (8) from openvswitch.gns3a. FLOWDECK from flowdeck.gns3a (HTTP :3095, /data volume) at 10.10.99.2/16 on CORE eth2.
- Linux hosts ns-labs/services, all on ONE flat L2 network with a /16 mask (no VLANs, no router), one /24 per user class:
  MGMT 10.10.99.0/24 (ADMIN .10, FLOWDECK .2, switch management .251/.252/.253)
  STAFF 10.10.10.0/24 (STAFF1 .11, STAFF2 .12)   GUEST 10.10.20.0/24 (GUEST1 .11)
  IOT 10.10.30.0/24 (IOT-CAM1 .11)   VOICE 10.10.40.0/24 (PHONE1 .11)
  SERVERS 10.10.50.0/24: WEB .21 (HTTP 80, SSH 22, SNMP udp 161; port 443 = iperf3 as HTTPS stand-in; iperf3 5201), DB .31 (TCP 5432, SSH 22), NVR .41 (HTTP 80; port 554 = iperf3 as RTSP stand-in), PBX .51 (SIP udp 5060, RTP udp)
  INTERNET: EXT 203.0.113.10/24 (HTTP 80, DNS udp 53; port 443 = iperf3 as HTTPS stand-in; iperf3 5201); every LAN host has it on-link (simulated ISP segment)
- Eleven hosts, three switches, FLOWDECK, fourteen cables. The cabling is a tree (no L2 loop), so Start all is safe and no cable is suspended.

Cables
- ACC1: eth0 ↔ CORE eth0, eth1 ADMIN, eth2 STAFF1, eth3 GUEST1.
- ACC2: eth0 ↔ CORE eth1, eth1 STAFF2, eth2 IOT-CAM1, eth3 PHONE1.
- CORE: eth2 FLOWDECK, eth3 WEB, eth4 DB, eth5 NVR, eth6 PBX, eth7 EXT.

What students do (not preconfigured)
The Open vSwitch appliance puts every ethN in br0. Build a main-net bridge on each switch, move the data ports onto it, set OpenFlow 1.3, fail_mode=standalone, ptcp:6640 (OVSDB) and ptcp:6653 (OpenFlow), management IPs ACC1 10.10.99.251/16, ACC2 .252, CORE .253. Until then every switch is an ordinary L2 switch (NORMAL) and every host reaches every host (the baseline).

Connecting Flowdeck
Flowdeck always dials out. The switch must listen (ptcp); Flowdeck never accepts a switch-initiated tcp:6653.
- Passive: Settings → Automatic discovery → Scan network now on 10.10.99.0/24 (OVSDB 6640 / OpenFlow 6653).
- Explicit: Switches → Add switch → Connection = Over the network, IP 10.10.99.251 / .252 / .253, bridge main-net, then Connect.
Do not use "Docker container on this host" from the FLOWDECK node (no docker.sock).

Slices (docs/vezbe/vezba-14/json): enforce on the ACCESS switches (traffic between two ports of one access switch never reaches the core). Slice rules deny by default, so the MGMT slice carries an explicit management-plane service (FLOWDECK/ADMIN to the switch management IPs on tcp 22, 6640, 6653); without it Flowdeck locks itself out (use Safe Sync with rollback). Docker proof: python3 docs/vezbe/vezba-14/test/run-test.py.
`;

async function importFlowdeck(lab) {
  const res = await fetch(`${lab.cli.base}/v3/marketplace/gns3/import/flowdeck.gns3a`, {
    method: "POST",
    headers: {
      "content-type": "application/octet-stream",
      ...(lab.cli.token ? { authorization: `Bearer ${lab.cli.token}` } : {}),
    },
    body: readFileSync(join(here, "appliances/flowdeck.gns3a")),
  });
  if (!res.ok) throw new Error(`import flowdeck.gns3a: ${res.status} ${await res.text()}`);
  const pull = await lab.api("POST", "/docker/images/pull", { image: "flowdeck:latest" });
  if (pull.status !== 200) throw new Error(`pull flowdeck:latest: ${JSON.stringify(pull)}`);
}

async function flowdeckNode(lab, key, { x, y, name, net }) {
  await importFlowdeck(lab);
  const templates = (await lab.api("GET", "/templates")).json;
  const tpl = Array.isArray(templates)
    ? templates.find((t) => t.name === "Flowdeck" || t.image === "flowdeck:latest")
    : undefined;
  if (!tpl) throw new Error("Flowdeck template missing after importing flowdeck.gns3a");
  await lab.fromTemplate(key, tpl, { x, y, name });
  if (net) await lab.putFile(key, "etc/network/interfaces", interfaces(net));
}

/** Fake TCP service: answers with a banner and closes (busybox nc, one listener loop per port). */
const tcp = (port, banner) => `(while true; do printf '${banner}\\r\\n' | nc -l -p ${port} >/dev/null 2>&1; done) &`;
const udp = (port) => `(while true; do nc -u -l -p ${port} >/dev/null 2>&1; done) &`;
const http = (port, body) => {
  const page = `<html><body>${body}</body></html>`;
  return `(while true; do printf 'HTTP/1.1 200 OK\\r\\nContent-Type: text/html\\r\\nContent-Length: ${page.length}\\r\\nConnection: close\\r\\n\\r\\n${page}' | nc -l -p ${port} >/dev/null 2>&1; done) &`;
};
const ISP = "ip route add 203.0.113.0/24 dev eth0";

const HOST_DEFS = [
  // key, name, ip, x, y, symbol, extra start lines
  ["admin", "ADMIN", "10.10.99.10/16", -330, -170, "server", [ISP]],
  ["staff1", "STAFF1", "10.10.10.11/16", -330, -40, "server", [ISP]],
  ["guest1", "GUEST1", "10.10.20.11/16", -330, 90, "server", [ISP]],
  ["staff2", "STAFF2", "10.10.10.12/16", -330, 260, "server", [ISP]],
  ["iot-cam1", "IOT-CAM1", "10.10.30.11/16", -330, 390, "server", [ISP]],
  ["phone1", "PHONE1", "10.10.40.11/16", -330, 520, "server", [ISP]],
  ["web", "WEB", "10.10.50.21/16", 330, -170, "server", [ISP, http(80, "WEB 10.10.50.21"), tcp(22, "SSH-2.0-OpenSSH WEB"), udp(161), "iperf3 -s -D -p 443", "iperf3 -s -D -p 5201"]],
  ["db", "DB", "10.10.50.31/16", 330, -40, "server", [ISP, tcp(5432, "PG DB"), tcp(22, "SSH-2.0-OpenSSH DB"), "iperf3 -s -D -p 5201"]],
  ["nvr", "NVR", "10.10.50.41/16", 330, 90, "server", [ISP, http(80, "NVR 10.10.50.41"), "iperf3 -s -D -p 554", "iperf3 -s -D -p 5201"]],
  ["pbx", "PBX", "10.10.50.51/16", 330, 220, "server", [ISP, udp(5060), udp(10000), "iperf3 -s -D -p 5201"]],
];

export async function build(lab) {
  for (const name of SYMBOLS) await lab.symbol(`dc-${name}.svg`, join(symbolDir, `dc-${name}.svg`));
  await band(lab, "ACCESS · ACC1", "MGMT .99.10 · STAFF .10.11 · GUEST .20.11", -420, -230, 230, 440, "#e8a33d");
  await band(lab, "ACCESS · ACC2", "STAFF .10.12 · IOT .30.11 · VOICE .40.11", -420, 215, 230, 440, "#e8a33d");
  await band(lab, "CORE", "OVS-CORE .253 · FLOWDECK .99.2", -140, -230, 380, 440, "#4f8fe8");
  await band(lab, "SERVERS 10.10.50.0/24", "WEB .21 · DB .31 · NVR .41 · PBX .51", 270, -230, 200, 440, "#3fb27f");
  await band(lab, "INTERNET", "EXT 203.0.113.10", 270, 215, 200, 150, "#7a8794");

  await lab.device("ovs-acc1", "openvswitch.gns3a", { name: "OVS-ACC1", x: -150, y: -20, set: { adapters: 4 } });
  await lab.device("ovs-acc2", "openvswitch.gns3a", { name: "OVS-ACC2", x: -150, y: 390, set: { adapters: 4 } });
  await lab.device("ovs-core", "openvswitch.gns3a", { name: "OVS-CORE", x: 60, y: 100, set: { adapters: 8 } });
  for (const key of ["ovs-acc1", "ovs-acc2", "ovs-core"]) await symbol(lab, key, "ethernet_switch");

  await flowdeckNode(lab, "flowdeck", { name: "FLOWDECK", x: -80, y: 250, net: { eth0: { ip: "10.10.99.2/16" } } });

  for (const [key, name, ip, x, y, sym, extra] of HOST_DEFS) {
    await lab.imageDevice(key, HOSTS, {
      name, x, y,
      set: { adapters: 1, start_command: hostStart({ ip, extra: extra.join("; ") }) },
      net: { eth0: { ip } },
    });
    await symbol(lab, key, sym);
  }
  const extStart = hostStart({
    ip: "203.0.113.10/24",
    extra: ["ip route add 10.10.0.0/16 dev eth0", http(80, "INTERNET (EXT)"), "iperf3 -s -D -p 443", udp(53), "iperf3 -s -D -p 5201"].join("; "),
  });
  await lab.imageDevice("ext", HOSTS, { name: "EXT", x: 330, y: 290, set: { adapters: 1, start_command: extStart }, net: { eth0: { ip: "203.0.113.10/24" } } });
  await symbol(lab, "ext", "cloud");

  await lab.link(["ovs-acc1", 0], ["ovs-core", 0]);
  await lab.link(["ovs-acc2", 0], ["ovs-core", 1]);
  await lab.link(["admin", 0], ["ovs-acc1", 1]);
  await lab.link(["staff1", 0], ["ovs-acc1", 2]);
  await lab.link(["guest1", 0], ["ovs-acc1", 3]);
  await lab.link(["staff2", 0], ["ovs-acc2", 1]);
  await lab.link(["iot-cam1", 0], ["ovs-acc2", 2]);
  await lab.link(["phone1", 0], ["ovs-acc2", 3]);
  await lab.link(["flowdeck", 0], ["ovs-core", 2]);
  await lab.link(["web", 0], ["ovs-core", 3]);
  await lab.link(["db", 0], ["ovs-core", 4]);
  await lab.link(["nvr", 0], ["ovs-core", 5]);
  await lab.link(["pbx", 0], ["ovs-core", 6]);
  await lab.link(["ext", 0], ["ovs-core", 7]);

  const lines = [
    "Lab 18 – LAN slicing (start: NORMAL, no OpenFlow policy, flat L2 /16)",
    "MGMT 10.10.99.0/24 · STAFF .10 · GUEST .20 · IOT .30 · VOICE .40 · SERVERS .50 · INTERNET 203.0.113.10",
    "Switch management (task): ACC1 10.10.99.251 · ACC2 .252 · CORE .253 · FLOWDECK 10.10.99.2",
    "Flowdeck: switch listens ptcp:6640/6653; Add switch Over the network, or Scan 10.10.99.0/24",
  ];
  const tspans = lines.map((line, i) => `<tspan x="4" dy="${i ? 16 : 0}">${line.replace(/&/g, "&amp;").replace(/</g, "&lt;")}</tspan>`).join("");
  await lab.api("POST", `/projects/${lab.projectId}/drawings`, {
    x: -420, y: -290, z: 1,
    svg: `<svg height="80" width="900"><text fill="#444" font-family="monospace" font-size="12" x="4" y="16">${tspans}</text></svg>`,
  });

  const file = await fetch(`${lab.cli.base}/v3/projects/${lab.projectId}/files/README.md`, {
    method: "POST",
    headers: {
      "content-type": "application/octet-stream",
      ...(lab.cli.token ? { authorization: `Bearer ${lab.cli.token}` } : {}),
    },
    body: `${readme.trim()}\n`,
  });
  if (!file.ok) throw new Error(`write README.md: ${file.status}`);
}

function cableBetween(links, a, b) {
  const ids = [a.node_id, b.node_id];
  return links.find((l) => ids.every((id) => l.nodes.some((n) => n.node_id === id)));
}

export async function verify(lab, check) {
  const links = (await lab.api("GET", `/projects/${lab.projectId}/links`)).json;
  check("14 cables", links.length === 14);
  const pairs = [
    ["ovs-acc1", "ovs-core"], ["ovs-acc2", "ovs-core"], ["admin", "ovs-acc1"], ["staff1", "ovs-acc1"],
    ["guest1", "ovs-acc1"], ["staff2", "ovs-acc2"], ["iot-cam1", "ovs-acc2"], ["phone1", "ovs-acc2"],
    ["flowdeck", "ovs-core"], ["web", "ovs-core"], ["db", "ovs-core"], ["nvr", "ovs-core"],
    ["pbx", "ovs-core"], ["ext", "ovs-core"],
  ];
  check("expected cables present", pairs.every(([a, b]) => cableBetween(links, lab.node(a), lab.node(b))));
  check("no suspended link (no L2 loop)", links.every((l) => !l.suspend));
  await lab.startAll();
  await lab.refresh();
  const started = [...lab.nodes.keys()];
  check(
    "every node started",
    started.length === 15 && started.every((key) => lab.node(key).status === "started"),
  );
}
