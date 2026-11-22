import { band, symbol, SYMBOLS } from "./13-spine-leaf.mjs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";

const symbolDir = join(dirname(fileURLToPath(import.meta.url)), "symbols");

export const id = "15-vezba-11-start";
export const title = "Vežba 11 – spine-leaf (početni projekat)";
export const summary = "Topologija Vežbe 11 sa 10 čvorova i 15 kablova, bez ikakvog podešavanja.";
export const appliances = ["frr-docker.gns3a", "openvswitch.gns3a"];
export const needs = [];
export const builds = [
  { tag: "ns-labs/frr-lab:latest", context: "labs/docker/frr-lab" },
  { tag: "ns-labs/services:latest", context: "labs/docker/services" },
];
export const readme = `Isti raspored i kablovi kao Lab 13, ali čvorovi nemaju nikakvu konfiguraciju (osnovne slike bez start komandi).`;

export async function build(lab) {
  for (const name of SYMBOLS) await lab.symbol(`dc-${name}.svg`, join(symbolDir, `dc-${name}.svg`));
  const W = 1000; const X = -500;
  await band(lab, "EDGE", "AS 65200 · NAT 100.64.0.0/24", X, -490, W, 270, "#e8a33d");
  await band(lab, "SPINE", "AS 65001 / 65002", X, -195, W, 142, "#4f8fe8");
  await band(lab, "LEAF L3", "AS 65101 / 65102", X, -43, W, 142, "#3fb27f");
  await band(lab, "LEAF L2", "OVS · VLAN 10", X, 117, W, 142, "#9b6ee8");
  await band(lab, "SERVERS", "bond0 · LACP to both leaves", X, 277, W, 142, "#7a8794");
  const frr = async (key, name, x, y, sym) => { await lab.device(key, "frr-docker.gns3a", { name, x, y, set: { adapters: 3 } }); await symbol(lab, key, sym); };
  await frr("spine1", "SPINE1", -150, -150, "multilayer_switch");
  await frr("spine2", "SPINE2", 150, -150, "multilayer_switch");
  await frr("leaf1r", "LEAF1-R", -330, 0, "router");
  await frr("leaf2r", "LEAF2-R", 330, 0, "router");
  await lab.imageDevice("gw", "ns-labs/frr-lab:latest", { name: "GW", x: 0, y: -300, set: { adapters: 3 } });
  await symbol(lab, "gw", "router_firewall");
  await lab.imageDevice("ext", "ns-labs/services:latest", { name: "EXT", x: 0, y: -450, set: { adapters: 1 } });
  await symbol(lab, "ext", "cloud");
  for (const [key, n, x] of [["ovs1", 1, -330], ["ovs2", 2, 330]]) {
    await lab.device(key, "openvswitch.gns3a", { name: `LEAF${n}-OVS`, x, y: 160, set: { adapters: 6 } });
    await symbol(lab, key, "ethernet_switch");
  }
  for (const [key, name, x] of [["srv1", "SRV1", -150], ["srv2", "SRV2", 150]]) {
    await lab.imageDevice(key, "ns-labs/services:latest", { name, x, y: 320, set: { adapters: 2 } });
    await symbol(lab, key, "server");
  }
  const L = [[["spine1", 0], ["leaf1r", 0]], [["spine1", 1], ["leaf2r", 0]], [["spine1", 2], ["gw", 0]], [["spine2", 0], ["leaf1r", 1]], [["spine2", 1], ["leaf2r", 1]],
    [["spine2", 2], ["gw", 1]], [["leaf1r", 2], ["ovs1", 5]], [["leaf2r", 2], ["ovs2", 5]], [["ovs1", 1], ["ovs2", 1]], [["ovs1", 2], ["ovs2", 2]],
    [["srv1", 0], ["ovs1", 3]], [["srv1", 1], ["ovs2", 3]], [["srv2", 0], ["ovs1", 4]], [["srv2", 1], ["ovs2", 4]], [["gw", 2], ["ext", 0]]];
  for (const [a, b] of L) await lab.link(a, b);
}
export async function verify(lab, check) {
  const links = (await lab.api("GET", `/projects/${lab.projectId}/links`)).json;
  check("15 cables", links.length === 15);
}
