import { hostStart, httpServer, interfaces } from "./lib.mjs";
import { band, symbol, SYMBOLS } from "./13-spine-leaf.mjs";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";

const here = dirname(fileURLToPath(import.meta.url));
const symbolDir = join(here, "symbols");
const HOSTS = "ns-labs/services:latest";

export const id = "16-vezba-12-start";
export const title = "Vežba 12 – Flowdeck (početni projekat)";
export const summary = "Topologija Vežbe 12 (trougao OVS + FLOWDECK + PC1/PC2/WEB/DB), hostovi sa adresama i servisima, prekidači bez OpenFlow/RSTP podešavanja.";
export const appliances = ["openvswitch.gns3a"];
export const needs = ["flowdeck:latest"];
export const builds = [{ tag: "ns-labs/services:latest", context: "labs/docker/services" }];
export const readme = `Početni projekat Vežbe 12, ista kablovska šema kao Flowdeck demo (10.0.0.0/24).

Šta je već urađeno
- OVS1 (5 adaptera), OVS2 i OVS3 (po 3) iz appliance openvswitch.gns3a, FLOWDECK iz flowdeck.gns3a (1 adapter, HTTP konzola :3095, trajni volumen /data).
- Hostovi ns-labs/services: PC1 10.0.0.11, PC2 10.0.0.12, WEB 10.0.0.21 (HTTP :80), DB 10.0.0.31 (TCP :5432 i iperf3 :5201). FLOWDECK 10.0.0.2/24.
- Osam kablova: PC1–OVS1 eth0, PC2–OVS1 eth1, OVS1 eth2–OVS2 eth1, OVS1 eth3–OVS3 eth1, FLOWDECK–OVS1 eth4, WEB–OVS2 eth0, OVS2 eth2–OVS3 eth2, DB–OVS3 eth0.

Šta studenti rade (nije unapred podešeno)
Appliance Open vSwitch na startu stavlja svaki ethN u podrazumevani most br0. Studenti prave most main-net, upravljačke adrese OVS1 .251 / OVS2 .252 / OVS3 .253, ptcp:6640 (OVSDB) i ptcp:6653 (OpenFlow), fail_mode=standalone i RSTP. Do tada L2 petlja OVS1–OVS2–OVS3 postoji.

Petlja i Start all
RSTP nije uključen, pa bi Start all sa sva tri switch-switch kabla u br0 napravio broadcast storm. Appliance stavlja sve portove u br0. Lab 15 ima OVS petlju, ali njen verify ne startuje čvorove; ovaj verify startuje svaki čvor, zato je kabl OVS2 eth2–OVS3 eth2 suspendovan (postoji na mapi, uBridge ga ne propušta). Posle RSTP na main-net: Resume link. Ne pokretati sve čvorove dok je treći kabl aktivan, a RSTP isključen.

FLOWDECK konzola je HTTP UI. Prekidače u labu dodaje Over the network (10.0.0.251/252/253, bridge main-net) tek kada studenti otvore ptcp portove.`;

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

const dbStart = hostStart({
  ip: "10.0.0.31/24",
  extra: "(while true; do nc -l -p 5432 >/dev/null 2>&1; done) & iperf3 -s -D -p 5201",
});

export async function build(lab) {
  for (const name of SYMBOLS) await lab.symbol(`dc-${name}.svg`, join(symbolDir, `dc-${name}.svg`));
  await band(lab, "10.0.0.0/24", "FLOWDECK .2 · PC1 .11 · PC2 .12 · WEB .21 · DB .31 · OVS .251/.252/.253 (zadatak)", -520, -320, 1080, 620, "#4f8fe8");

  await lab.device("ovs1", "openvswitch.gns3a", { name: "OVS1", x: 0, y: 0, set: { adapters: 5 } });
  await lab.device("ovs2", "openvswitch.gns3a", { name: "OVS2", x: 250, y: -160, set: { adapters: 3 } });
  await lab.device("ovs3", "openvswitch.gns3a", { name: "OVS3", x: 250, y: 160, set: { adapters: 3 } });
  await symbol(lab, "ovs1", "ethernet_switch");
  await symbol(lab, "ovs2", "ethernet_switch");
  await symbol(lab, "ovs3", "ethernet_switch");

  await flowdeckNode(lab, "flowdeck", { name: "FLOWDECK", x: -380, y: 0, net: { eth0: { ip: "10.0.0.2/24" } } });

  const host = (key, name, ip, x, y, extra) => lab.imageDevice(key, HOSTS, {
    name, x, y,
    set: { adapters: 1, start_command: hostStart({ ip, extra }) },
    net: { eth0: { ip } },
  });
  await host("pc1", "PC1", "10.0.0.11/24", -200, -180);
  await host("pc2", "PC2", "10.0.0.12/24", -200, 180);
  await host("web", "WEB", "10.0.0.21/24", 500, -160, httpServer("WEB 10.0.0.21"));
  await lab.imageDevice("db", HOSTS, {
    name: "DB", x: 500, y: 160,
    set: { adapters: 1, start_command: dbStart },
    net: { eth0: { ip: "10.0.0.31/24" } },
  });
  await symbol(lab, "pc1", "server");
  await symbol(lab, "pc2", "server");
  await symbol(lab, "web", "server");
  await symbol(lab, "db", "server");

  await lab.link(["pc1", 0], ["ovs1", 0]);
  await lab.link(["pc2", 0], ["ovs1", 1]);
  await lab.link(["ovs1", 2], ["ovs2", 1]);
  await lab.link(["ovs1", 3], ["ovs3", 1]);
  await lab.link(["flowdeck", 0], ["ovs1", 4]);
  await lab.link(["web", 0], ["ovs2", 0]);
  const loop = await lab.link(["ovs2", 2], ["ovs3", 2]);
  await lab.api("PUT", `/projects/${lab.projectId}/links/${loop.link_id}`, { suspend: true });
  await lab.link(["db", 0], ["ovs3", 0]);

  const lines = [
    "Vežba 12 – Flowdeck (početni projekat)",
    "10.0.0.0/24  FLOWDECK .2  PC1 .11  PC2 .12  WEB .21  DB .31",
    "OVS: br0 kako appliance isporučuje. Studenti: main-net, .251/.252/.253, ptcp:6640/6653, RSTP.",
    "OVS2–OVS3 je suspendovan (L2 petlja). Posle RSTP: Resume link. Ne Start all sa aktivnom petljom.",
  ];
  const tspans = lines.map((line, i) => `<tspan x="4" dy="${i ? 16 : 0}">${line.replace(/&/g, "&amp;").replace(/</g, "&lt;")}</tspan>`).join("");
  await lab.api("POST", `/projects/${lab.projectId}/drawings`, {
    x: -500, y: -300, z: 1,
    svg: `<svg height="80" width="720"><text fill="#444" font-family="monospace" font-size="12" x="4" y="16">${tspans}</text></svg>`,
  });

  const readmeBody = readme.trim() + "\n";
  const file = await fetch(`${lab.cli.base}/v3/projects/${lab.projectId}/files/README.md`, {
    method: "POST",
    headers: {
      "content-type": "application/octet-stream",
      ...(lab.cli.token ? { authorization: `Bearer ${lab.cli.token}` } : {}),
    },
    body: readmeBody,
  });
  if (!file.ok) throw new Error(`write README.md: ${file.status}`);
}

function cableBetween(links, a, b) {
  const ids = [a.node_id, b.node_id];
  return links.find((l) => ids.every((id) => l.nodes.some((n) => n.node_id === id)));
}

export async function verify(lab, check) {
  const links = (await lab.api("GET", `/projects/${lab.projectId}/links`)).json;
  check("8 cables", links.length === 8);
  const pairs = [
    ["pc1", "ovs1"], ["pc2", "ovs1"], ["ovs1", "ovs2"], ["ovs1", "ovs3"],
    ["flowdeck", "ovs1"], ["web", "ovs2"], ["ovs2", "ovs3"], ["db", "ovs3"],
  ];
  check("expected cables present", pairs.every(([a, b]) => cableBetween(links, lab.node(a), lab.node(b))));
  const loop = cableBetween(links, lab.node("ovs2"), lab.node("ovs3"));
  check("OVS2–OVS3 suspended (no broadcast storm)", !!loop?.suspend);
  await lab.startAll();
  await lab.refresh();
  const keys = [...lab.nodes.keys()];
  check("every node started", keys.length === 8 && keys.every((key) => lab.node(key).status === "started"));
}
