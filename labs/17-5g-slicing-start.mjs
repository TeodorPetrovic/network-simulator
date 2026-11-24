import { hostStart, httpServer, interfaces, startScript } from "./lib.mjs";
import { band, symbol, SYMBOLS } from "./13-spine-leaf.mjs";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";

const here = dirname(fileURLToPath(import.meta.url));
const symbolDir = join(here, "symbols");
const HOSTS = "ns-labs/services:latest";

export const id = "17-5g-slicing-start";
export const title = "Lab 17 – 5G network slicing transport (Flowdeck)";
export const summary = "Emulated 5G slices (eMBB/URLLC/mMTC): UEs → GNB (tc netem + DSCP + UDP/2152) → OVS-AGG → OVS-CORE → UPF-per-slice → DN, FLOWDECK on AGG. Switches start as plain NORMAL L2.";
export const appliances = ["openvswitch.gns3a"];
export const needs = ["flowdeck:latest"];
export const builds = [{ tag: "ns-labs/services:latest", context: "labs/docker/services" }];
export const readme = `Lab 17 – emulated 5G network-slicing transport, Flowdeck as the OpenFlow controller.

Background: docs/5g-slicing.md. Scenarios (isolation, QoS, URLLC failover): docs/5g-slicing/.

What is already done
- OVS-AGG (3 adapters) and OVS-CORE (5) from openvswitch.gns3a. FLOWDECK from flowdeck.gns3a (HTTP :3095, /data volume) at 10.17.0.2/24 on AGG eth2.
- Linux hosts ns-labs/services: three UEs, GNB, four UPFs, DN. GNB forwards, marks DSCP (eMBB 10, URLLC 46, mMTC 8), netem on the radio legs, policy-routes each slice to its UPF. UPFs listen on iperf3 :5201 and :2152 (GTP-U-like) plus HTTP :80, and NAT toward DN 10.17.30.10.
- Fifteen cables, no switch-switch loop. N6 is an ethernet hub. Start all is safe.

Addressing
- Radio: UE-eMBB 10.17.11.11/24, UE-URLLC 10.17.12.12/24, UE-mMTC 10.17.13.13/24, GNB .1 on each.
- N3 fabric 10.17.0.0/24: GNB .10, FLOWDECK .2, UPF-eMBB .21, UPF-URLLC .22, UPF-URLLC-2 .23, UPF-mMTC .24. Students: OVS-AGG .251, OVS-CORE .252 on main-net.
- N6 10.17.30.0/24: DN .10, each UPF .21/.22/.23/.24.

What students do (not preconfigured)
The Open vSwitch appliance puts every ethN in br0. Build a main-net bridge, move data ports onto it, OpenFlow 1.3, fail_mode=standalone, ptcp:6640 (OVSDB) and ptcp:6653 (OpenFlow), management IPs .251/.252. Until then both switches are ordinary L2 (NORMAL). There is no triangle, so RSTP is optional.

Connecting Flowdeck
Flowdeck always dials out. The switch must listen (ptcp), Flowdeck never accepts a switch-initiated tcp:6653.
- Passive: Settings → Automatic discovery → Scan network now on 10.17.0.0/24 (OVSDB 6640 / OpenFlow 6653).
- Explicit: Switches → Add switch → Connection = Over the network, IP 10.17.0.251 or .252, bridge main-net, then Connect.
Do not use "Docker container on this host" from the FLOWDECK node (no docker.sock). Keep a table-miss NORMAL (or an in-band allow) before Sync: Sync replace-flows the whole table.

Slicing scenarios (docs/5g-slicing/json, import in Flowdeck or ovs-ofctl): (a) isolation per UPF, (b) eMBB 50 Mbit / mMTC 2 Mbit meters, URLLC unmetered, (c) URLLC fast-failover to UPF-URLLC-2. Docker proof: python3 docs/5g-slicing/test/run-test.py.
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

const upfSvc = (n3ip, n6ip, mac, name) => startScript(2, [
  "ip link set lo up",
  "ip link set eth0 down",
  `ip link set eth0 address ${mac}`,
  "ip link set eth0 up",
  "ip link set eth1 up",
  `ip addr add ${n3ip}/24 dev eth0 2>/dev/null || true`,
  `ip addr add ${n6ip}/24 dev eth1 2>/dev/null || true`,
  "sysctl -w net.ipv4.ip_forward=1",
  "ip route add 10.17.11.0/24 via 10.17.0.10 2>/dev/null || true",
  "ip route add 10.17.12.0/24 via 10.17.0.10 2>/dev/null || true",
  "ip route add 10.17.13.0/24 via 10.17.0.10 2>/dev/null || true",
  "iptables -t nat -A POSTROUTING -o eth1 -j MASQUERADE",
  "iperf3 -s -D -p 5201",
  "iperf3 -s -D -p 2152",
  httpServer(`${name} ${n3ip}`),
  "exec sleep infinity",
].join("; ").replace(/&; /g, "& "));

const gnbStart = startScript(4, [
  "ip link set lo up",
  "ip link set eth0 up",
  "ip link set eth1 up",
  "ip link set eth2 up",
  "ip link set eth3 down",
  "ip link set eth3 address 02:17:00:00:00:10",
  "ip link set eth3 up",
  "ip addr add 10.17.11.1/24 dev eth0 2>/dev/null || true",
  "ip addr add 10.17.12.1/24 dev eth1 2>/dev/null || true",
  "ip addr add 10.17.13.1/24 dev eth2 2>/dev/null || true",
  "ip addr add 10.17.0.10/24 dev eth3 2>/dev/null || true",
  "sysctl -w net.ipv4.ip_forward=1",
  "tc qdisc replace dev eth0 root netem delay 20ms 5ms loss 0.1%",
  "tc qdisc replace dev eth1 root netem delay 2ms 1ms",
  "tc qdisc replace dev eth2 root netem delay 40ms 10ms loss 1%",
  "iptables -t mangle -A FORWARD -s 10.17.11.0/24 -j DSCP --set-dscp 10",
  "iptables -t mangle -A FORWARD -s 10.17.12.0/24 -j DSCP --set-dscp 46",
  "iptables -t mangle -A FORWARD -s 10.17.13.0/24 -j DSCP --set-dscp 8",
  "ip rule add from 10.17.11.0/24 table 11",
  "ip route add 10.17.0.0/24 dev eth3 table 11",
  "ip route add default via 10.17.0.21 table 11",
  "ip rule add from 10.17.12.0/24 table 12",
  "ip route add 10.17.0.0/24 dev eth3 table 12",
  "ip route add default via 10.17.0.22 table 12",
  "ip rule add from 10.17.13.0/24 table 13",
  "ip route add 10.17.0.0/24 dev eth3 table 13",
  "ip route add default via 10.17.0.24 table 13",
  "exec sleep infinity",
].join("; "));

export async function build(lab) {
  for (const name of SYMBOLS) await lab.symbol(`dc-${name}.svg`, join(symbolDir, `dc-${name}.svg`));
  await band(lab, "RAN", "UE-eMBB .11.11 · UE-URLLC .12.12 · UE-mMTC .13.13 · GNB netem+DSCP", -520, -280, 420, 520, "#e8a33d");
  await band(lab, "TRANSPORT", "N3 10.17.0.0/24 · FLOWDECK .2 · OVS-AGG .251 · OVS-CORE .252 (task)", -90, -280, 420, 520, "#4f8fe8");
  await band(lab, "UPF / DN", "UPF-eMBB .21 · URLLC .22/.23 · mMTC .24 · DN 10.17.30.10", 340, -280, 520, 520, "#3fb27f");

  await lab.device("ovs-agg", "openvswitch.gns3a", { name: "OVS-AGG", x: 40, y: 0, set: { adapters: 3 } });
  await lab.device("ovs-core", "openvswitch.gns3a", { name: "OVS-CORE", x: 280, y: 0, set: { adapters: 5 } });
  await symbol(lab, "ovs-agg", "ethernet_switch");
  await symbol(lab, "ovs-core", "ethernet_switch");

  await flowdeckNode(lab, "flowdeck", { name: "FLOWDECK", x: 40, y: 200, net: { eth0: { ip: "10.17.0.2/24" } } });

  const ue = (key, name, ip, gw, x, y, netem) => lab.imageDevice(key, HOSTS, {
    name, x, y,
    set: { adapters: 1, start_command: hostStart({ ip, gw, extra: `tc qdisc replace dev eth0 root netem ${netem}` }) },
    net: { eth0: { ip, gw } },
  });
  await ue("ue-embb", "UE-eMBB", "10.17.11.11/24", "10.17.11.1", -380, -180, "delay 20ms 5ms loss 0.1%");
  await ue("ue-urllc", "UE-URLLC", "10.17.12.12/24", "10.17.12.1", -380, 0, "delay 2ms 1ms");
  await ue("ue-mmtc", "UE-mMTC", "10.17.13.13/24", "10.17.13.1", -380, 180, "delay 40ms 10ms loss 1%");
  await symbol(lab, "ue-embb", "server");
  await symbol(lab, "ue-urllc", "server");
  await symbol(lab, "ue-mmtc", "server");

  await lab.imageDevice("gnb", HOSTS, {
    name: "GNB", x: -150, y: 0,
    set: { adapters: 4, start_command: gnbStart },
    net: {
      eth0: { ip: "10.17.11.1/24" },
      eth1: { ip: "10.17.12.1/24" },
      eth2: { ip: "10.17.13.1/24" },
      eth3: { ip: "10.17.0.10/24" },
    },
  });
  await symbol(lab, "gnb", "router");

  const upf = (key, name, n3, n6, mac, x, y) => lab.imageDevice(key, HOSTS, {
    name, x, y,
    set: { adapters: 2, start_command: upfSvc(n3, n6, mac, name) },
    net: { eth0: { ip: `${n3}/24` }, eth1: { ip: `${n6}/24` } },
  });
  await upf("upf-embb", "UPF-eMBB", "10.17.0.21", "10.17.30.21", "02:17:00:00:00:21", 520, -200);
  await upf("upf-urllc", "UPF-URLLC", "10.17.0.22", "10.17.30.22", "02:17:00:00:00:22", 520, -70);
  await upf("upf-urllc2", "UPF-URLLC-2", "10.17.0.23", "10.17.30.23", "02:17:00:00:00:23", 520, 70);
  await upf("upf-mmtc", "UPF-mMTC", "10.17.0.24", "10.17.30.24", "02:17:00:00:00:24", 520, 200);
  await symbol(lab, "upf-embb", "router");
  await symbol(lab, "upf-urllc", "router");
  await symbol(lab, "upf-urllc2", "router");
  await symbol(lab, "upf-mmtc", "router");

  await lab.hub("n6", { name: "N6", x: 700, y: 0 });
  await lab.imageDevice("dn", HOSTS, {
    name: "DN", x: 860, y: 0,
    set: { adapters: 1, start_command: hostStart({ ip: "10.17.30.10/24", extra: `${httpServer("DN 10.17.30.10")} iperf3 -s -D -p 5201` }) },
    net: { eth0: { ip: "10.17.30.10/24" } },
  });
  await symbol(lab, "dn", "cloud");

  await lab.link(["ue-embb", 0], ["gnb", 0]);
  await lab.link(["ue-urllc", 0], ["gnb", 1]);
  await lab.link(["ue-mmtc", 0], ["gnb", 2]);
  await lab.link(["gnb", 3], ["ovs-agg", 0]);
  await lab.link(["ovs-agg", 1], ["ovs-core", 0]);
  await lab.link(["flowdeck", 0], ["ovs-agg", 2]);
  await lab.link(["ovs-core", 1], ["upf-embb", 0]);
  await lab.link(["ovs-core", 2], ["upf-urllc", 0]);
  await lab.link(["ovs-core", 3], ["upf-mmtc", 0]);
  await lab.link(["ovs-core", 4], ["upf-urllc2", 0]);
  await lab.link(["upf-embb", 1], ["n6", 0]);
  await lab.link(["upf-urllc", 1], ["n6", 1]);
  await lab.link(["upf-urllc2", 1], ["n6", 2]);
  await lab.link(["upf-mmtc", 1], ["n6", 3]);
  await lab.link(["dn", 0], ["n6", 4]);

  const lines = [
    "Lab 17 – 5G slicing transport (start: NORMAL, no OpenFlow policy)",
    "N3 10.17.0.0/24  FLOWDECK .2  GNB .10  UPF .21/.22/.23/.24  AGG/CORE .251/.252 (task)",
    "DSCP eMBB 10 · URLLC 46 · mMTC 8   GTP-U-like UDP/2152   no L2 loop, Start all is safe",
    "Flowdeck: switch listens ptcp:6640/6653; Add switch Over the network, or Scan 10.17.0.0/24",
  ];
  const tspans = lines.map((line, i) => `<tspan x="4" dy="${i ? 16 : 0}">${line.replace(/&/g, "&amp;").replace(/</g, "&lt;")}</tspan>`).join("");
  await lab.api("POST", `/projects/${lab.projectId}/drawings`, {
    x: -500, y: -320, z: 1,
    svg: `<svg height="80" width="920"><text fill="#444" font-family="monospace" font-size="12" x="4" y="16">${tspans}</text></svg>`,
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
  check("15 cables", links.length === 15);
  const pairs = [
    ["ue-embb", "gnb"], ["ue-urllc", "gnb"], ["ue-mmtc", "gnb"],
    ["gnb", "ovs-agg"], ["ovs-agg", "ovs-core"], ["flowdeck", "ovs-agg"],
    ["ovs-core", "upf-embb"], ["ovs-core", "upf-urllc"], ["ovs-core", "upf-mmtc"], ["ovs-core", "upf-urllc2"],
    ["upf-embb", "n6"], ["upf-urllc", "n6"], ["upf-urllc2", "n6"], ["upf-mmtc", "n6"], ["dn", "n6"],
  ];
  check("expected cables present", pairs.every(([a, b]) => cableBetween(links, lab.node(a), lab.node(b))));
  check("no suspended link (no L2 loop)", links.every((l) => !l.suspend));
  await lab.startAll();
  await lab.refresh();
  const started = [...lab.nodes.keys()].filter((key) => lab.node(key).node_type !== "ethernet_hub");
  check(
    "every forwarding node started",
    started.length === 12 && started.every((key) => lab.node(key).status === "started"),
  );
}
