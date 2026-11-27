import { execFileSync } from "node:child_process";
import { sleep } from "./lib.mjs";
import * as plan from "../docs/vezbe/ispit-priprema/src/plan.mjs";

export const id = "19-ispit-priprema-start";
export const title = "SDN exam preparation (FRR BGP, OpenFlow VLAN, MySQL)";
export const summary = "Unconfigured exam topology: three OVS switches, two FRR routers over eBGP, VLANs 24/118/213 and a MySQL server.";
export const appliances = ["openvswitch.gns3a", "frr-docker.gns3a"];
export const needs = [plan.MYSQL_IMAGE, "alpine:latest"];
export const gns3File = "Ispit-Priprema";
export const readme = `Lab 19 – exam preparation. Nothing is configured: devices and cables only.

Task sheet and solution: docs/vezbe/ispit-priprema/. MySQL runs ${plan.MYSQL_IMAGE} with root password ${plan.MYSQL_ENV.MYSQL_ROOT_PASSWORD};
set its address like any Docker host. Routers are FRR from gns3/frr (bgpd enabled).`;

const key = (name) => name.toLowerCase();
const symbol = (lab, name, icon) => lab.configure(key(name), { symbol: `:/symbols/${icon}.svg` });

/** Positions follow the layout of the task picture. */
const POS = {
  "OVS-1": [-200, -250], "FRR-1": [60, -250], "FRR-2": [330, -250], "ALinux-3": [330, 100],
  "OVS-2": [-390, -40], "OVS-3": [-30, -40],
  "ALinux-1": [-460, 160], "ALinux-2": [-320, 160], PC1: [-100, 160], MySQL: [40, 160],
};
const at = (name) => ({ name, x: POS[name][0], y: POS[name][1] });
const SWITCHES = ["OVS-1", "OVS-2", "OVS-3"];
const ROUTERS = ["FRR-1", "FRR-2"];

/** Coloured background area with its title in the bottom left (or top left) corner. */
async function area(lab, title, x, y, w, h, color, { top = false } = {}) {
  const svg = `<svg width="${w}" height="${h}"><rect x="1" y="1" width="${w - 2}" height="${h - 2}" rx="16" fill="${color}" fill-opacity="0.12" stroke="${color}" stroke-opacity="0.7" stroke-width="1.5"/><text x="14" y="${top ? 26 : h - 12}" fill="${color}" font-family="sans-serif" font-size="15" font-weight="bold">${title}</text></svg>`;
  await lab.api("POST", `/projects/${lab.projectId}/drawings`, { x, y, z: 0, svg });
}

async function areas(lab) {
  for (const [title, x] of [["AS 65001", -35], ["AS 65002", 235]]) await area(lab, title, x, -345, 190, 165, "#1f8a4c", { top: true });
  await area(lab, "VLAN", -535, -110, 290, 375, "#5c8a12");
  await area(lab, "OpenFlow", -175, -110, 290, 375, "#a87400");
  await area(lab, "Spoljna mreža", 235, -110, 190, 375, "#1d6fc4");
}

export async function build(lab) {
  await areas(lab);
  for (const name of SWITCHES) {
    await lab.device(key(name), "openvswitch.gns3a", { ...at(name), set: { adapters: 3 } });
    await symbol(lab, name, "ethernet_switch");
  }
  for (const name of ROUTERS) {
    await lab.device(key(name), "frr-docker.gns3a", { ...at(name), set: { adapters: 2, environment: "FRR_PROFILE=standard\nTERM=xterm" } });
    await symbol(lab, name, "router");
  }
  for (const host of plan.HOSTS) {
    if (host.vpcs) await lab.vpcs(key(host.name), at(host.name));
    else if (host.name === "MySQL") await lab.docker(key(host.name), { ...at(host.name), image: plan.MYSQL_IMAGE, env: plan.MYSQL_ENV, start: plan.MYSQL_COMMAND });
    else await lab.docker(key(host.name), { ...at(host.name), image: "alpine:latest" });
  }
  for (const [a, ap, b, bp] of plan.CABLES) await lab.link([key(a), ap], [key(b), bp]);
}

/** Label placement for Network Studio (not part of the portable export: GNS3 measures labels differently). */
export async function decorate(lab, { charWidth = 6.4 } = {}) {
  const width = (text) => text.length * charWidth;
  const names = { "OVS-1": [0, -42], "OVS-2": [-64, 4], "OVS-3": [-64, 4], "FRR-1": [0, -42], "FRR-2": [0, -42] };
  for (const [name, [x, y]] of Object.entries(names)) await lab.configure(key(name), { label: { text: name, x, y, rotation: 0 } });
  // Network Studio draws its switch icon for ":/symbols/switch.svg" only.
  for (const name of SWITCHES) await symbol(lab, name, "switch");
  const portName = (name, port) => (name.startsWith("PC") ? "e0" : `eth${port}`);
  for (const [a, ap, b, bp] of plan.CABLES) {
    const link = await lab.findLink(key(a), key(b));
    const ends = [[a, ap, b], [b, bp, a]].map(([name, port, peer]) => {
      const dx = POS[peer][0] - POS[name][0], dy = POS[peer][1] - POS[name][1];
      const length = Math.hypot(dx, dy), ux = dx / length, uy = dy / length;
      const text = portName(name, port);
      // Far enough out to clear the icon; the text grows away from the device.
      // A link straight down from a switch sits between two slanted ones: label it a bit lower.
      const reach = Math.abs(uy) < 0.2 ? 40 : Math.abs(ux) < 0.2 && uy > 0 && name.startsWith("OVS") ? 76 : 52;
      const x = Math.abs(uy) < 0.2 ? (ux > 0 ? reach : -reach - width(text)) : ux * reach + (ux < -0.2 ? -width(text) - 5 : 6);
      const y = Math.abs(uy) < 0.2 ? -7 : uy * reach + 4;
      const endpoint = lab.endpoint([key(name), port]);
      return { ...endpoint, label: { text, x: Math.round(x), y: Math.round(y), rotation: 0 } };
    });
    const res = await lab.api("PUT", `/projects/${lab.projectId}/links/${link.link_id}`, { nodes: ends });
    if (res.status >= 300) throw new Error(`label ${a}-${b}: ${JSON.stringify(res)}`);
  }
}

/** Addresses of the end devices and the VLAN sub-interfaces of FRR-1 (before the nodes start). */
export async function solveHosts(lab) {
  for (const host of plan.HOSTS) {
    if (host.vpcs) await lab.configure(key(host.name), { startup_script: plan.vpcsScript(host) });
    else await lab.putFile(key(host.name), "etc/network/interfaces", plan.hostInterfaces(host));
  }
  await lab.putFile("frr-1", "etc/network/interfaces", plan.FRR1_INTERFACES);
}

/** VLANs and BGP, on the started lab. */
export async function solveNetwork(lab) {
  for (const [name, lines] of [...Object.entries(plan.OVS_VLAN), ["OVS-3", plan.OVS_OPENFLOW]]) {
    for (const line of lines) lab.exec(key(name), line);
  }
  for (const name of ROUTERS) vtysh(lab, name, plan.FRR[name]);
  lab.exec("ovs-1", plan.OVS_PROTOCOL);
}

const vtysh = (lab, name, lines) => execFileSync("docker", ["exec", lab.node(key(name)).container_id, "vtysh", ...lines.flatMap((l) => ["-c", l])], { encoding: "utf8" });

export async function checks(lab, check) {
  const ping = async (from, to) => {
    const name = plan.HOSTS.find((h) => key(h.name) === from);
    if (name.vpcs) return lab.pcPing(from, to, { tries: 6 });
    try { return await lab.expectExec(from, `ping -c 2 -W 2 ${to}`, / [12] (packets )?received/, { timeout: 40000, interval: 1000 }); }
    catch (error) { return String(error.message); }
  };
  const replied = (out) => /ttl=\d+/i.test(out);
  const open = (from) => lab.exec(from, "nc -z -w 3 172.16.213.99 3306 && echo OPEN || echo CLOSED").includes("OPEN");
  const answer = () => lab.exec("alinux-3", "nc -z -v -w 3 172.16.213.99 3306 2>&1 || true");
  const established = () => lab.expectExec("frr-1", "vtysh -c 'show bgp ipv4 unicast summary json'", /"state":"Established"/, { timeout: 120000, interval: 4000 }).then(() => true, () => false);
  const routes = (name) => lab.exec(key(name), "vtysh -c 'show ip route bgp'");

  check("eBGP session between AS 65001 and AS 65002 is established", await established());
  await lab.expectExec("frr-1", "vtysh -c 'show ip route bgp'", /11\.10\.1\.0\/24/, { timeout: 60000, interval: 3000 }).catch(() => {});
  check("FRR-1 learned 11.10.1.0/24 over BGP", routes("FRR-1").includes("11.10.1.0/24"));
  const learned = routes("FRR-2");
  check("FRR-2 learned the three VLAN networks over BGP", plan.ROUTER_VLANS.every((vlan) => learned.includes(`172.16.${vlan}.0/24`)));

  // The MySQL image has no ping; its address is proven by the pings and TCP checks towards it.
  for (const host of plan.HOSTS.filter((h) => h.name !== "MySQL")) check(`${host.name} reaches its gateway ${host.gw}`, replied(await ping(key(host.name), host.gw)));
  check("VLAN 24 across OVS-2 and OVS-3 without routing (ALinux-1 to PC1, TTL 64)", /ttl=64/.test(await ping("alinux-1", "172.16.24.11")));
  check("inter-VLAN routing on FRR-1 (ALinux-1 to ALinux-2, TTL 63)", /ttl=63/.test(await ping("alinux-1", "172.16.118.20")));
  for (const host of plan.HOSTS.filter((h) => h.vlan)) check(`ALinux-3 (outside) reaches ${host.name}`, replied(await ping("alinux-3", host.ip)));
  check("PC1 reaches the outside host", replied(await ping("pc1", "11.10.1.50")));

  await lab.expectExec("alinux-1", "nc -z -w 3 172.16.213.99 3306 && echo OPEN", /OPEN/, { timeout: 120000 });
  // Right after MySQL starts listening (and while BGP settles) the first greeting can take a moment.
  const banner = await lab.expectExec("alinux-3", "nc -w 3 172.16.213.99 3306 </dev/null | tr '\\000' '\\n' | grep -ao '8[.]4[.][0-9]*'", /8\.4\.\d+/, { timeout: 60000 }).catch((error) => error.message);
  check("before the rule the outside host gets the MySQL greeting", /^8\.4\.\d+/.test(banner));
  check("before the rule nc reports the port open", /open/.test(answer()));

  lab.exec("ovs-1", plan.MYSQL_BLOCK);
  check("drop on OVS-1: outside connection to MySQL times out", /timed out/.test(answer()));
  check("drop on OVS-1: ping from outside to MySQL still works", replied(await ping("alinux-3", "172.16.213.99")));
  check("drop on OVS-1: VLAN 24 and VLAN 118 still reach MySQL", open("alinux-1") && open("alinux-2"));
  execFileSync("docker", ["exec", "-d", lab.node("alinux-1").container_id, "sh", "-c", "nc -l -p 8080 </dev/null"]);
  await sleep(1000);
  check("drop on OVS-1: other TCP from outside still works", lab.exec("alinux-3", "nc -z -w 3 172.16.24.10 8080 && echo OPEN || echo CLOSED").includes("OPEN"));
  check("drop rule counted packets", /n_packets=[1-9]\d*[^\n]*tp_dst=3306 actions=drop/.test(lab.exec("ovs-1", plan.OVS_SHOW_FLOWS)));
  lab.exec("ovs-1", plan.MYSQL_ALLOW);
  const flows = lab.exec("ovs-1", plan.OVS_SHOW_FLOWS);
  check("allow removes only the drop rule (NORMAL flow stays)", !flows.includes("3306") && flows.includes("actions=NORMAL"));
  check("allowed again: outside opens MySQL", /open/.test(answer()));
  lab.exec("ovs-1", plan.MYSQL_BLOCK);
  check("final state: blocked again", /timed out/.test(answer()));
  check("OVS-3 forwards only by the four VLAN rules", (lab.exec("ovs-3", plan.OVS_SHOW_FLOWS).match(/priority=\d+/g) ?? []).join() === Array(4).fill("priority=100").join());
}

export async function verify(lab, check) {
  await solveHosts(lab);
  await lab.startAll(undefined, { timeout: 240000 });
  await solveNetwork(lab);
  await checks(lab, check);
  // Saved configuration: FRR-1 comes back with its sub-interfaces, addresses and BGP.
  await lab.stopAll();
  await lab.startAll(undefined, { timeout: 240000 });
  const back = await lab.expectExec("alinux-1", "ping -c 2 -W 2 172.16.24.1", / [12] (packets )?received/, { timeout: 60000, interval: 2000 }).then(() => true, () => false);
  check("after a restart FRR-1 serves the VLAN gateway again", back);
  const bgp = await lab.expectExec("alinux-3", "ping -c 2 -W 2 172.16.118.1", / [12] (packets )?received/, { timeout: 120000, interval: 3000 }).then(() => true, () => false);
  check("after a restart BGP routes the outside network again", bgp);
}
