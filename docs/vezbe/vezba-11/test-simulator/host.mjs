// Gradi startni projekat (labs/15) u izolovanoj instanci kontrolera, pokrece sve cvorove, pise "port" i ceka fajl "release" (u $V11_SCR).
// Pokretanje: V11_SCR=/neki/dir bun host.mjs; zatim V11_SCR=/neki/dir python3 configure.py && python3 run.py outputs.json
import { mkdtempSync, rmSync, writeFileSync, existsSync } from "node:fs";
import { join } from "node:path"; import { tmpdir } from "node:os"; import { spawn } from "node:child_process"; import net from "node:net";
import { Lab, client } from "/home/teodor/projects/network-simulator/labs/lib.mjs";
import * as def from "/home/teodor/projects/network-simulator/labs/15-vezba-11-start.mjs";
const root = "/home/teodor/projects/network-simulator";
const D = process.env.V11_SCR; // direktorijum za fajlove "port" i "release"
const port = await new Promise((ok) => { const s = net.createServer(); s.listen(0, "127.0.0.1", () => { const p = s.address().port; s.close(() => ok(p)); }); });
const dir = mkdtempSync(join(tmpdir(), "ns-v11-"));
const child = spawn(join(root, "target/debug/network-simulator"), [], { cwd: dir, stdio: "ignore", env: { ...process.env, PATH: `${process.env.HOME}/.local/share/network-simulator/bin:${process.env.PATH}`, NETWORK_SIMULATOR_BIND: `127.0.0.1:${port}`, NETWORK_SIMULATOR_DB: join(dir, "t.sqlite"), NETWORK_SIMULATOR_DATA_HOME: join(dir, "data"), NETWORK_SIMULATOR_IMAGE_HOME: join(process.env.HOME, ".local/share/network-simulator/images") } });
const base = `http://127.0.0.1:${port}`;
for (let i = 0; i < 150; i++) { try { if ((await fetch(`${base}/healthz`)).ok) break; } catch {} await new Promise((r) => setTimeout(r, 100)); }
const lab = new Lab(client(base), "v11-test");
try {
  await lab.create(); await def.build(lab); await lab.startAll();
  writeFileSync(join(D, "port"), `${port} ${lab.projectId}`);
  console.log("READY", port);
  while (!existsSync(join(D, "release"))) await new Promise((r) => setTimeout(r, 1000));
} catch (e) { console.log("ERR", e.message); }
await lab.stopAll().catch(() => {}); await lab.destroyProject(lab.projectId).catch(() => {});
child.kill("SIGTERM"); await new Promise((r) => setTimeout(r, 500)); child.kill("SIGKILL"); rmSync(dir, { recursive: true, force: true });
