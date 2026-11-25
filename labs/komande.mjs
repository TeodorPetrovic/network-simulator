// Shared by labs 16 (Vežba 12) and 18 (Vežba 14): the images, the paste blocks in
// docs/vezbe/gns3/komande/ and the end-to-end check that pastes them.
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { interfaces, startScript, sleep } from "./lib.mjs";

const here = dirname(fileURLToPath(import.meta.url));
export const HOST_IMAGE = "masofino/lab-host:1.0";
export const FLOWDECK_IMAGE = "masofino/flowdeck:0.2.0";
// GNS3's uBridge can create node NICs with MTU 65521; frames that large do not fit its UDP
// links and TCP stalls, so every lab interface is set back to the Ethernet default.
const MTU = "ip link set dev eth0 mtu 1500";

/** Command lines (comments removed) of docs/vezbe/gns3/komande/<exercise>/<device>.sh. */
export function komande(exercise, device) {
  const file = join(here, "../docs/vezbe/gns3/komande", exercise, `${device}.sh`);
  return readFileSync(file, "utf8").split("\n").filter((line) => line.trim() && !line.startsWith("#"));
}

/** A lab host: the device's paste block runs at start, then the console is an interactive shell. */
export async function labHost(lab, key, { exercise, name, ip, x, y }) {
  const script = [...komande(exercise, name), "exec /bin/sh"].join("; ").replace(/&; /g, "& ");
  await lab.imageDevice(key, HOST_IMAGE, {
    name, x, y,
    set: { adapters: 1, console_type: "telnet", start_command: startScript(1, script) },
    net: { eth0: { ip, up: [MTU] } },
  });
}

/** FLOWDECK: HTTP console on :3095, persistent /data, eth0 address preconfigured. */
export async function flowdeckNode(lab, key, { x, y, name, ip }) {
  await lab.imageDevice(key, FLOWDECK_IMAGE, {
    name, x, y,
    set: { adapters: 1, console_type: "http", console_http_port: 3095, console_http_path: "/", extra_volumes: ["/data"] },
  });
  await lab.putFile(key, "etc/network/interfaces", interfaces({ eth0: { ip, up: [MTU] } }));
}

/** One drawing per line: GNS3 text items do not render <tspan>. */
export async function textLines(lab, lines, x, y) {
  for (const [i, line] of lines.entries()) {
    const text = line.replace(/&/g, "&amp;").replace(/</g, "&lt;");
    await lab.api("POST", `/projects/${lab.projectId}/drawings`, {
      x, y: y + i * 16, z: 1,
      svg: `<svg height="16" width="${Math.ceil(line.length * 7.5) + 8}"><text fill="#444444" font-family="monospace" font-size="12" x="4" y="12">${text}</text></svg>`,
    });
  }
}

/** Paste the switch blocks, add the switches to Flowdeck over the network and run the TCP checks. */
export async function verifyPaste(lab, check, { exercise, switches, afterPaste, checks }) {
  for (const key of switches.map((s) => s.key)) await lab.expectExec(key, "ip link show eth0 && ovs-vsctl br-exists br0 && echo ready", /ready/);
  for (const { key, name } of switches) lab.exec(key, komande(exercise, name).join("\n"));
  // A second paste must be harmless.
  for (const { key, name } of switches) lab.exec(key, komande(exercise, name).join("\n"));
  await afterPaste?.();
  const api = async (method, path, body) => {
    const data = body ? `-H 'content-type: application/json' -d '${JSON.stringify(body)}'` : "";
    const out = lab.exec("flowdeck", `curl -s -m 60 -X ${method} ${data} http://127.0.0.1:3095/api/v1${path}`, { timeout: 90000 });
    try { return JSON.parse(out); } catch { return out; }
  };
  await lab.expectExec("flowdeck", "curl -s -m 3 http://127.0.0.1:3095/api/v1/health && echo up", /up/);
  for (const { name, ip } of switches) {
    await lab.expectExec("flowdeck", `for p in 6640 6653 6641; do nc -z -w 2 ${ip} $p || exit 1; done; ping -c 1 -W 2 ${ip}`, / 0% packet loss/);
    const added = await api("POST", "/switches", { name, address: ip, bridge: "main-net" });
    const state = await api("POST", `/switches/${added.id}/connect`);
    check(`${name}: Flowdeck connects over the network`, state?.status === "connected");
    const flows = await api("GET", `/switches/${added.id}/flows?source=live`);
    check(`${name}: Flowdeck reads flows over OpenFlow`, /"type":"normal"/.test(JSON.stringify(flows)));
    const trace = await api("POST", `/switches/${added.id}/trace`, { in_port: "eth0" });
    check(`${name}: packet trace through the appctl relay`, typeof trace?.raw === "string" && trace.raw.length > 0);
    if (typeof trace?.raw !== "string") console.log("    trace:", JSON.stringify(trace).slice(0, 300));
  }
  await sleep(1000);
  for (const [label, key, command, regex] of checks) {
    try { await lab.expectExec(key, command, regex, { timeout: 45000 }); check(label, true); }
    catch (error) { console.log(`    ${String(error.message).slice(-400)}`); check(label, false); }
  }
}
