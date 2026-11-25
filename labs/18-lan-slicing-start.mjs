import { band } from "./13-spine-leaf.mjs";
import { FLOWDECK_IMAGE, HOST_IMAGE, flowdeckNode, labHost, textLines, verifyPaste } from "./komande.mjs";
export const id = "18-lan-slicing-start";
export const title = "Network slicing of an enterprise LAN (Flowdeck)";
export const summary = "Enterprise LAN with logical slices MGMT / STAFF / GUEST / IOT / VOICE: OVS-ACC1 + OVS-ACC2 → OVS-CORE → server area + EXT, FLOWDECK on the core. Switches start as plain NORMAL L2 (everything reaches everything).";
export const appliances = ["openvswitch.gns3a", "webterm.gns3a"];
export const needs = [FLOWDECK_IMAGE];
export const gns3File = "Vezba-14";
export const builds = [{ tag: HOST_IMAGE, context: "labs/docker/lab-host" }];
export const readme = `Lab 18 – network slicing of an enterprise LAN, Flowdeck as the OpenFlow controller.

Background: docs/lan-slicing.md. Exercise (Vežba 14): docs/vezbe/vezba-14/.

What is already done
- OVS-ACC1 (4 adapters), OVS-ACC2 (4) and OVS-CORE (9) from openvswitch.gns3a. FLOWDECK (masofino/flowdeck:0.3.0, HTTP :3095, /data volume) at 10.10.99.2/16 on CORE eth2.
- Linux hosts masofino/lab-host:1.0 (console is a shell), all on ONE flat L2 network with a /16 mask (no VLANs, no router), one /24 per user class:
  MGMT 10.10.99.0/24 (ADMIN .10, FLOWDECK .2, switch management .251/.252/.253)
  STAFF 10.10.10.0/24 (STAFF1 .11, STAFF2 .12)   GUEST 10.10.20.0/24 (GUEST1 .11)
  IOT 10.10.30.0/24 (IOT-CAM1 .11)   VOICE 10.10.40.0/24 (PHONE1 .11)
  SERVERS 10.10.50.0/24: WEB .21 (HTTP 80, SSH 22, SNMP udp 161; port 443 = iperf3 as HTTPS stand-in; iperf3 5201), DB .31 (TCP 5432, SSH 22), NVR .41 (HTTP 80; port 554 = iperf3 as RTSP stand-in), PBX .51 (SIP udp 5060, RTP udp)
  INTERNET: EXT 203.0.113.10/24 (HTTP 80, DNS udp 53; port 443 = iperf3 as HTTPS stand-in; iperf3 5201); every LAN host has it on-link (simulated ISP segment)
- WEBTERM (gns3/webterm, VNC console, 10.10.99.5/16) on CORE eth8 opens Flowdeck at http://10.10.99.2:3095.
- Eleven hosts, three switches, FLOWDECK, WEBTERM, fifteen cables. The cabling is a tree (no L2 loop), so Start all is safe and no cable is suspended.

Cables
- ACC1: eth0 ↔ CORE eth0, eth1 ADMIN, eth2 STAFF1, eth3 GUEST1.
- ACC2: eth0 ↔ CORE eth1, eth1 STAFF2, eth2 IOT-CAM1, eth3 PHONE1.
- CORE: eth2 FLOWDECK, eth3 WEB, eth4 DB, eth5 NVR, eth6 PBX, eth7 EXT, eth8 WEBTERM.

What students do (not preconfigured; paste docs/vezbe/gns3/komande/vezba-14/OVS-*.sh into each switch console)
The Open vSwitch appliance puts every ethN in br0. Build a main-net bridge on each switch, move the data ports onto it, set OpenFlow 1.3, fail_mode=standalone, ptcp:6640 (OVSDB) and ptcp:6653 (OpenFlow), management IPs ACC1 10.10.99.251/16, ACC2 .252, CORE .253. Until then every switch is an ordinary L2 switch (NORMAL) and every host reaches every host (the baseline).

Connecting Flowdeck
Flowdeck always dials out. The switch must listen (ptcp); Flowdeck never accepts a switch-initiated tcp:6653.
- Passive: Settings → Automatic discovery → Scan network now on 10.10.99.0/24 (OVSDB 6640 / OpenFlow 6653).
- Explicit: Switches → Add switch → Connection = Over the network, IP 10.10.99.251 / .252 / .253, bridge main-net, then Connect.
Do not use "Docker container on this host" from the FLOWDECK node (no docker.sock).

Slices (docs/vezbe/vezba-14/json): enforce on the ACCESS switches (traffic between two ports of one access switch never reaches the core). Slice rules deny by default, so the MGMT slice carries an explicit management-plane service (FLOWDECK/ADMIN to the switch management IPs on tcp 22, 6640, 6653); without it Flowdeck locks itself out (use Safe Sync with rollback). Docker proof: python3 docs/vezbe/vezba-14/test/run-test.py.
`;

// Addresses and services of every host live in docs/vezbe/gns3/komande/vezba-14/<NAME>.sh.
const HOST_DEFS = [
  // key, name, ip, x, y, symbol
  ["admin", "ADMIN", "10.10.99.10/16", -330, -170, "computer"],
  ["staff1", "STAFF1", "10.10.10.11/16", -330, -40, "computer"],
  ["guest1", "GUEST1", "10.10.20.11/16", -330, 90, "computer"],
  ["staff2", "STAFF2", "10.10.10.12/16", -330, 260, "computer"],
  ["iot-cam1", "IOT-CAM1", "10.10.30.11/16", -330, 390, "computer"],
  ["phone1", "PHONE1", "10.10.40.11/16", -330, 520, "computer"],
  ["web", "WEB", "10.10.50.21/16", 330, -170, "server"],
  ["db", "DB", "10.10.50.31/16", 330, -40, "server"],
  ["nvr", "NVR", "10.10.50.41/16", 330, 90, "server"],
  ["pbx", "PBX", "10.10.50.51/16", 330, 220, "server"],
  ["ext", "EXT", "203.0.113.10/24", 330, 290, "cloud"],
];

/** GNS3 built-in icons, so the exported project looks the same in real GNS3. */
const symbol = (lab, key, name) => lab.configure(key, { symbol: `:/symbols/${name}.svg` });

export async function build(lab) {
  await band(lab, "ACCESS · ACC1", "MGMT .99.10 · STAFF .10.11 · GUEST .20.11", -420, -230, 230, 440, "#e8a33d");
  await band(lab, "ACCESS · ACC2", "STAFF .10.12 · IOT .30.11 · VOICE .40.11", -420, 215, 230, 440, "#e8a33d");
  await band(lab, "CORE", "OVS-CORE .253 · FLOWDECK .99.2", -140, -230, 380, 440, "#4f8fe8");
  await band(lab, "SERVERS 10.10.50.0/24", "WEB .21 · DB .31 · NVR .41 · PBX .51", 270, -230, 200, 440, "#3fb27f");
  await band(lab, "INTERNET", "EXT 203.0.113.10", 270, 215, 200, 150, "#7a8794");

  await lab.device("ovs-acc1", "openvswitch.gns3a", { name: "OVS-ACC1", x: -150, y: -20, set: { adapters: 4 } });
  await lab.device("ovs-acc2", "openvswitch.gns3a", { name: "OVS-ACC2", x: -150, y: 390, set: { adapters: 4 } });
  await lab.device("ovs-core", "openvswitch.gns3a", { name: "OVS-CORE", x: 60, y: 100, set: { adapters: 9 } });
  for (const key of ["ovs-acc1", "ovs-acc2", "ovs-core"]) await symbol(lab, key, "multilayer_switch");

  await flowdeckNode(lab, "flowdeck", { name: "FLOWDECK", x: -80, y: 250, ip: "10.10.99.2/16" });
  await symbol(lab, "flowdeck", "server");
  // The Flowdeck web UI is opened from inside the lab, in this node's browser (VNC console).
  await lab.device("webterm", "webterm.gns3a", { name: "WEBTERM", x: 90, y: 250, set: { adapters: 1 }, net: { eth0: { ip: "10.10.99.5/16", up: ["ip link set dev eth0 mtu 1500"] } } });

  for (const [key, name, ip, x, y, sym] of HOST_DEFS) {
    await labHost(lab, key, { exercise: "vezba-14", name, ip, x, y });
    await symbol(lab, key, sym);
  }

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
  await lab.link(["webterm", 0], ["ovs-core", 8]);

  await textLines(lab, [
    "Lab 18 – LAN slicing (start: NORMAL, no OpenFlow policy, flat L2 /16)",
    "MGMT 10.10.99.0/24 · STAFF .10 · GUEST .20 · IOT .30 · VOICE .40 · SERVERS .50 · INTERNET 203.0.113.10",
    "Switches: paste komande/vezba-14/OVS-*.sh (ACC1 .251 · ACC2 .252 · CORE .253) · FLOWDECK 10.10.99.2",
    "Open Flowdeck from WEBTERM: http://10.10.99.2:3095, then Add switch Over the network (main-net)",
  ], -420, -300);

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
    ["ovs-acc1", "ovs-core"], ["ovs-acc2", "ovs-core"], ["admin", "ovs-acc1"], ["staff1", "ovs-acc1"],
    ["guest1", "ovs-acc1"], ["staff2", "ovs-acc2"], ["iot-cam1", "ovs-acc2"], ["phone1", "ovs-acc2"],
    ["flowdeck", "ovs-core"], ["web", "ovs-core"], ["db", "ovs-core"], ["nvr", "ovs-core"],
    ["pbx", "ovs-core"], ["ext", "ovs-core"], ["webterm", "ovs-core"],
  ];
  check("expected cables present", pairs.every(([a, b]) => cableBetween(links, lab.node(a), lab.node(b))));
  check("no suspended link (no L2 loop)", links.every((l) => !l.suspend));
  await lab.startAll();
  await lab.refresh();
  const started = [...lab.nodes.keys()];
  check(
    "every node started",
    started.length === 16 && started.every((key) => lab.node(key).status === "started"),
  );
  const ping = (...ips) => `for h in ${ips.join(" ")}; do ping -c 2 -W 2 $h >/dev/null || exit 1; done; echo allok`;
  const open = (pairs) => `for t in ${pairs.join(" ")}; do nc -zv -w 3 \${t%:*} \${t#*:} 2>&1; done`;
  const iperf = (ip, port) => `iperf3 -c ${ip} -p ${port} -t 3 -f m | tail -4`;
  const mbits = /[1-9][\d.]* Mbits\/sec.*receiver/;
  try {
    await lab.expectExec("webterm", "curl -s -m 5 http://10.10.99.2:3095/api/v1/health && echo up", /up/, { timeout: 90000 });
    check("WEBTERM opens Flowdeck before any switch is configured", true);
  } catch (error) { console.log(`    ${String(error.message).slice(-300)}`); check("WEBTERM opens Flowdeck before any switch is configured", false); }
  await verifyPaste(lab, check, {
    exercise: "vezba-14",
    switches: [
      { key: "ovs-acc1", name: "OVS-ACC1", ip: "10.10.99.251" },
      { key: "ovs-acc2", name: "OVS-ACC2", ip: "10.10.99.252" },
      { key: "ovs-core", name: "OVS-CORE", ip: "10.10.99.253" },
    ],
    checks: [
      ["WEBTERM still opens Flowdeck", "webterm", "curl -s -m 5 http://10.10.99.2:3095/ | grep -ci flowdeck", /[1-9]/],
      ["ADMIN pings every host and FLOWDECK", "admin", ping("10.10.10.11", "10.10.20.11", "10.10.10.12", "10.10.30.11", "10.10.40.11", "10.10.50.21", "10.10.50.31", "10.10.50.41", "10.10.50.51", "203.0.113.10", "10.10.99.2"), /allok/],
      ["STAFF2 HTTP to WEB, NVR and EXT", "staff2", "for h in 10.10.50.21 10.10.50.41 203.0.113.10; do curl -s -m 5 http://$h/; done", /WEB 10\.10\.50\.21[\s\S]*NVR 10\.10\.50\.41[\s\S]*INTERNET \(EXT\)/],
      ["ADMIN TCP ports open on WEB, DB, NVR and switches", "admin", open(["10.10.50.21:22", "10.10.50.21:80", "10.10.50.21:443", "10.10.50.31:22", "10.10.50.31:5432", "10.10.50.41:554", "10.10.99.251:6640", "10.10.99.253:6653"]), /^(?:[^\n]*open\n){8}$/],
      ["STAFF1 iperf3 to NVR tcp/554", "staff1", iperf("10.10.50.41", 554), mbits],
      ["GUEST1 iperf3 to EXT tcp/443", "guest1", iperf("203.0.113.10", 443), mbits],
      ["IOT-CAM1 iperf3 to WEB tcp/5201", "iot-cam1", iperf("10.10.50.21", 5201), mbits],
    ],
  });
}
