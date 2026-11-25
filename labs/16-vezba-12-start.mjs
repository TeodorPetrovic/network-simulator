import { sleep } from "./lib.mjs";
import { band } from "./13-spine-leaf.mjs";
import { FLOWDECK_IMAGE, HOST_IMAGE, flowdeckNode, labHost, textLines, verifyPaste } from "./komande.mjs";
export const id = "16-vezba-12-start";
export const title = "Vežba 12 – Flowdeck (početni projekat)";
export const summary = "Topologija Vežbe 12 (trougao OVS + FLOWDECK + PC1/PC2/WEB/DB), hostovi sa adresama i servisima, prekidači bez OpenFlow/RSTP podešavanja.";
export const appliances = ["openvswitch.gns3a"];
export const needs = [FLOWDECK_IMAGE];
export const gns3File = "Vezba-12";
export const builds = [{ tag: HOST_IMAGE, context: "labs/docker/lab-host" }];
export const readme = `Početni projekat Vežbe 12, ista kablovska šema kao Flowdeck demo (10.0.0.0/24).

Šta je već urađeno
- OVS1 (5 adaptera), OVS2 i OVS3 (po 3) iz appliance Open vSwitch (gns3/openvswitch), FLOWDECK (masofino/flowdeck:0.2.0, 1 adapter, HTTP konzola :3095, trajni volumen /data) sa adresom 10.0.0.2/24.
- Hostovi masofino/lab-host:1.0: PC1 10.0.0.11, PC2 10.0.0.12, WEB 10.0.0.21 (HTTP :80, /big.bin), DB 10.0.0.31 (TCP :5432 i iperf3 :5201). Konzola je shell.
- Osam kablova: PC1–OVS1 eth0, PC2–OVS1 eth1, OVS1 eth2–OVS2 eth1, OVS1 eth3–OVS3 eth1, FLOWDECK–OVS1 eth4, WEB–OVS2 eth0, OVS2 eth2–OVS3 eth2, DB–OVS3 eth0.

Priprema switch-eva (nije unapred podešeno)
Appliance Open vSwitch na startu stavlja svaki ethN u most br0. U konzolu OVS1, OVS2 i OVS3 nalepite blok iz docs/vezbe/gns3/komande/vezba-12/OVSx.sh (main-net, RSTP, adrese .251/.252/.253, ptcp:6640/6653, relay 6641). Posle restarta switch-a nalepite blok ponovo.

Petlja
RSTP nije uključen pre bloka, pa bi sa sva tri switch-switch kabla u br0 nastao broadcast storm. Zato je kabl OVS2 eth2–OVS3 eth2 suspendovan. Kada su blokovi nalepljeni na sva tri switch-a: Resume link.

FLOWDECK konzola je HTTP UI. Prekidače dodajte preko mreže (Settings → Scan network now, ili Add switch → Over the network, 10.0.0.251/252/253, bridge main-net).`;

/** GNS3 built-in icons, so the exported project looks the same in real GNS3. */
const symbol = (lab, key, name) => lab.configure(key, { symbol: `:/symbols/${name}.svg` });

export async function build(lab) {
  await band(lab, "10.0.0.0/24", "FLOWDECK .2 · PC1 .11 · PC2 .12 · WEB .21 · DB .31 · OVS .251/.252/.253 (zadatak)", -520, -320, 1080, 620, "#4f8fe8");

  await lab.device("ovs1", "openvswitch.gns3a", { name: "OVS1", x: 0, y: 0, set: { adapters: 5 } });
  await lab.device("ovs2", "openvswitch.gns3a", { name: "OVS2", x: 250, y: -160, set: { adapters: 3 } });
  await lab.device("ovs3", "openvswitch.gns3a", { name: "OVS3", x: 250, y: 160, set: { adapters: 3 } });
  for (const key of ["ovs1", "ovs2", "ovs3"]) await symbol(lab, key, "multilayer_switch");

  await flowdeckNode(lab, "flowdeck", { name: "FLOWDECK", x: -380, y: 0, ip: "10.0.0.2/24" });

  for (const [key, name, ip, x, y] of [
    ["pc1", "PC1", "10.0.0.11/24", -200, -180],
    ["pc2", "PC2", "10.0.0.12/24", -200, 180],
    ["web", "WEB", "10.0.0.21/24", 500, -160],
    ["db", "DB", "10.0.0.31/24", 500, 160],
  ]) {
    await labHost(lab, key, { exercise: "vezba-12", name, ip, x, y });
    await symbol(lab, key, key.startsWith("pc") ? "computer" : "server");
  }
  await symbol(lab, "flowdeck", "server");

  await lab.link(["pc1", 0], ["ovs1", 0]);
  await lab.link(["pc2", 0], ["ovs1", 1]);
  await lab.link(["ovs1", 2], ["ovs2", 1]);
  await lab.link(["ovs1", 3], ["ovs3", 1]);
  await lab.link(["flowdeck", 0], ["ovs1", 4]);
  await lab.link(["web", 0], ["ovs2", 0]);
  const loop = await lab.link(["ovs2", 2], ["ovs3", 2]);
  await lab.api("PUT", `/projects/${lab.projectId}/links/${loop.link_id}`, { suspend: true });
  await lab.link(["db", 0], ["ovs3", 0]);

  await textLines(lab, [
    "Vežba 12 – Flowdeck (početni projekat)",
    "10.0.0.0/24  FLOWDECK .2  PC1 .11  PC2 .12  WEB .21  DB .31",
    "OVS: nalepi blok komande/vezba-12/OVSx.sh (main-net, .251/.252/.253, ptcp:6640/6653, RSTP).",
    "Kabl OVS2–OVS3 je suspendovan (L2 petlja). Posle sva tri bloka: Resume link.",
  ], -500, -300);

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
  await verifyPaste(lab, check, {
    exercise: "vezba-12",
    switches: [
      { key: "ovs1", name: "OVS1", ip: "10.0.0.251" },
      { key: "ovs2", name: "OVS2", ip: "10.0.0.252" },
      { key: "ovs3", name: "OVS3", ip: "10.0.0.253" },
    ],
    afterPaste: async () => {
      await lab.api("PUT", `/projects/${lab.projectId}/links/${loop.link_id}`, { suspend: false });
      await sleep(15000);
    },
    checks: [
      ["RSTP blocks one port of the triangle", "ovs3", "ovs-appctl rstp/show main-net", /Alternate|Discarding/],
      ["PC1 pings PC2, WEB, DB and FLOWDECK", "pc1", "for h in 12 21 31 2; do ping -c 2 -W 2 10.0.0.$h >/dev/null || exit 1; done; echo allok", /allok/],
      ["PC1 HTTP to WEB (TCP)", "pc1", "curl -s -m 5 http://10.0.0.21/", /web-ok/],
      ["PC2 downloads 2 MB from WEB", "pc2", "curl -s -m 20 -o /dev/null -w 'bytes=%{size_download}\n' http://10.0.0.21/big.bin", /bytes=2097152/],
      ["PC1 opens DB tcp/5432", "pc1", "nc -zv -w 3 10.0.0.31 5432 2>&1", /open/],
      ["PC1 iperf3 to DB (TCP)", "pc1", "iperf3 -c 10.0.0.31 -p 5201 -t 3 -f m | tail -4", /[1-9][\d.]* Mbits\/sec.*receiver/],
    ],
  });
}
