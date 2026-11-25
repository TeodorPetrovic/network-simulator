// Vežba 14, every student step in a real GNS3 project: paste blocks into the consoles, click through
// the Flowdeck UI (Slices, Flows, Drift, JSON), send real packets. Writes ../img/*.png and
// outputs.json (used by the PDFs).
//
//   gns3server --config <scratch.conf>                      # GNS3 2.2, docker, ubridge
//   GNS3=http://127.0.0.1:3180 node walkthrough.mjs         # all steps from a fresh import
//   GNS3=... node walkthrough.mjs voice rollback            # some steps on the kept project
//   GNS3=... node walkthrough.mjs destroy                   # remove the project
import fs from 'fs';
import { execFileSync } from 'child_process';
import os from 'os';
import path from 'path';
import { fileURLToPath } from 'url';
import { isDeepStrictEqual } from 'util';
import { Lab, Report, sleep, GNS3_DIR } from '../../gns3/test/lab.mjs';
import { Ui } from '../../gns3/test/ui.mjs';

const here = path.dirname(fileURLToPath(import.meta.url));
const IMG = path.join(here, '..', 'img');
const FILES = path.join(here, '..', '..', 'za-studente', 'vezba-14');
const STATE = path.join(os.tmpdir(), 'vezba14-lab.json');
const R = new Report(path.join(here, 'outputs.json'));
const SWITCHES = [['OVS-ACC1', '10.10.99.251'], ['OVS-ACC2', '10.10.99.252'], ['OVS-CORE', '10.10.99.253']];
const lab = new Lab(STATE);
let ui;
const HOSTS = ['ADMIN', 'STAFF1', 'GUEST1', 'STAFF2', 'IOT-CAM1', 'PHONE1', 'WEB', 'DB', 'NVR', 'PBX', 'EXT'];
const WEB_JSON = path.join(GNS3_DIR, 'komande', 'vezba-14', 'WEB-json.sh');
/** What the browser on WEBTERM downloads from `url`. */
const browse = (url) => execFileSync('docker', ['exec', lab.nodes.WEBTERM.properties.container_id, 'curl', '-sf', '-m', '20', '--retry', '5', '--retry-connrefused', url], { encoding: 'utf8' });
/** A student file as WEB serves it to WEBTERM. */
const served = (name) => browse(`http://10.10.50.21/${name}.txt`);

// The paste block holds one good bundle in short lines (it has to fit a PDF page); the two bad
// files are the same bundle with one service line removed on WEB.
const BAD = {
  'bad-staff-no-web': '"name":"web","ip_dst":"10.10.50.21"',
  'bad-mgmt-no-switches': '"name":"switches"',
};
function shortLines(bundle) {
  const j = JSON.stringify;
  const slices = bundle.slices.map(({ services, ...head }) => {
    const keys = [];
    for (const [k, v] of Object.entries(head)) {
      const part = `${j(k)}:${j(v)},`;
      if (keys.length && keys.at(-1).length + part.length <= 88) keys[keys.length - 1] += part;
      else keys.push(part);
    }
    const rows = services.map((s) => {
      const one = `  ${j(s)}`;
      return one.length <= 90 ? one : one.replace(',"proto"', ',\n   "proto"');
    });
    return `{${keys.join('\n ')}\n "services":[\n${rows.join(',\n')}]}`;
  });
  return `{"format":${j(bundle.format)},\n"flows":${j(bundle.flows)},\n"slices":[\n${slices.join(',\n')}]}`;
}
function writeWebJson() {
  const good = readJson(path.join(FILES, 'zadatak', 'slices-za-acc2.json'));
  const lines = ['# Vezba 14 - JSON files for WEBTERM: paste into the WEB console. Safe to paste again.',
    'mkdir -p /www; cd /www', "cat > slices-za-acc2.txt <<'EOF'", shortLines(good), 'EOF'];
  for (const [name, line] of Object.entries(BAD)) {
    lines.push(`sed '/${line}/d' slices-za-acc2.txt > ${name}.txt`);
  }
  lines.push('cd /');
  fs.writeFileSync(WEB_JSON, lines.join('\n') + '\n');
}

const loop = (targets) => `for t in ${targets.join(' ')}; do\n  nc -z -w 2 \${t%:*} \${t#*:} && echo "$t OTVOREN" || echo "$t BLOKIRAN"; done`;
const T = {
  admin: ['10.10.50.21:22', '10.10.50.21:443', '10.10.50.21:80', '10.10.50.31:5432', '10.10.99.251:6640'],
  staff: ['10.10.50.21:80', '10.10.50.31:5432', '203.0.113.10:80', '10.10.50.21:22', '10.10.50.41:80'],
  guest: ['203.0.113.10:80', '203.0.113.10:443', '10.10.50.21:80', '10.10.50.31:5432', '10.10.99.253:6653'],
  iot: ['10.10.50.41:554', '10.10.50.41:80', '10.10.50.21:80', '203.0.113.10:80', '10.10.99.253:6653'],
  phone: ['10.10.50.21:80', '203.0.113.10:80', '10.10.99.253:6653'],
};
const BASE = 'for h in 10.10.50.21 10.10.50.31 10.10.10.11 203.0.113.10; do\n  echo $h; ping -c 2 -W 2 $h | grep loss; done';
const ping = (ip) => `ping -c 2 -W 2 ${ip} | grep loss`;
const iperf = (ip, port) => `iperf3 -c ${ip} -p ${port} -t 5 -f m | tail -4`;
const DUMP = "timeout 20 tcpdump -lni eth0 -v -c 3 udp port 5060 2>/dev/null | grep -o 'tos 0x[0-9a-f]*'";
const CALL = 'for i in 1 2 3; do echo INVITE | nc -u -w 1 10.10.50.51 5060; sleep 1; done';
const loss = (t) => Number(/(\d+)% packet loss/.exec(t)?.[1] ?? -1);
const mbit = (t) => Number(/([\d.]+) Mbits\/sec\s+receiver/.exec(t)?.[1] ?? -1);
const readJson = (f) => JSON.parse(fs.readFileSync(f, 'utf8'));
const writeJson = (f, d) => fs.writeFileSync(f, JSON.stringify(d, null, 2) + '\n');

async function host(key, node, cmd) {
  const out = await lab.sh(node, cmd);
  R.out(key, `${node}:/# ${cmd}\n${out}`);
  return out;
}
/** TCP reachability from a host; `open` lists the targets that must be reachable, all others blocked. */
async function reach(key, node, targets, open, label) {
  const out = await host(key, node, loop(targets));
  const wrong = targets.filter((t) => !out.includes(`${t} ${open.includes(t) ? 'OTVOREN' : 'BLOKIRAN'}`));
  R.check(label, wrong.length === 0, { wrong, out });
}
async function clean(sw, label) {
  const d = await ui.drift(sw);
  R.check(label, d.missing + d.extra + d.differing === 0, d);
}
/** Drift tab → Sync now (auto-rollback) → verify while pending → Confirm. */
async function safeSync(sw, { seconds = 60, shot } = {}) {
  const d = await ui.openSync(sw);
  await ui.setRollback(d, seconds);
  if (shot) await ui.shotEl(shot, d);
  await ui.button('Sync now', d).click();
  await d.getByText(/Auto-rollback in/).waitFor({ timeout: 60000 });
  const verified = await d.getByText('verified', { exact: true }).count();
  await ui.button('Confirm', d).click();
  await ui.toast(/confirmed/i);
  await ui.button('Close', d).first().click();
  await sleep(1000);
  return verified === 1;
}
async function capture(key) {
  const pbx = await lab.con('PBX');
  const dump = await pbx.start(DUMP);
  await sleep(1500);
  await lab.sh('PHONE1', CALL);
  await sleep(2500);
  const out = (await dump.stop()).replace(/\^C/g, '').split('\n').filter((l) => l.startsWith('tos')).join('\n');
  R.out(key, `PBX:/# ${DUMP}\n${out}`);
  return out;
}

const STEPS = {
  async setup() {
    if (fs.existsSync(STATE)) await (await new Lab(STATE).load()).destroy().catch(() => fs.rmSync(STATE, { force: true }));
    R.data = { out: {}, checks: {} };
    await lab.create(path.join(GNS3_DIR, 'Vezba-14.gns3project'));
    const nodes = Object.values(lab.nodes);
    R.check('setup: 16 nodes started', nodes.length === 16 && nodes.every((n) => n.status === 'started'), nodes.map((n) => n.name + ' ' + n.status));
    R.check('setup: WEBTERM reaches Flowdeck', /ok|status/i.test(browse('http://10.10.99.2:3095/api/v1/health')));
    ui = await Ui.open(lab, IMG, { width: 1160, height: 900 });
    await ui.autoScanOff();
    for (const [s] of SWITCHES) await lab.pasteBlock('vezba-14', s);
    for (const h of HOSTS) await lab.pasteBlock('vezba-14', h);
    await sleep(5000);
    const out = await host('ping0', 'ADMIN', 'for h in 99.2 99.251 99.253 10.11 20.11 50.21; do\n  echo 10.10.$h; ping -c 2 -W 2 10.10.$h | grep loss; done');
    R.check('setup: ADMIN reaches Flowdeck, the switches and the hosts', !/ [1-9]\d*% packet loss/.test(out), out);
  },

  async switches() {
    for (const [name, ip] of SWITCHES) await ui.addSwitch({ name, addresses: [ip] });
    for (const [name] of SWITCHES) await ui.connect(name);
    await ui.goto('/switches');
    await ui.shot('switches', { until: ui.page.locator('table').first() });
    R.check('switches: all three connected', (await lab.api('GET', '/switches')).every((s) => s.status === 'connected'));
    for (const sw of ['OVS-ACC1', 'OVS-ACC2']) {
      await ui.addFlow(sw, { priority: 0, actions: [['normal']] });
      await clean(sw, `switches: ${sw} drift clean with table-miss`);
    }
    const base = await host('base-guest', 'GUEST1', BASE);
    R.check('base: guest reaches everything before slicing', !/ [1-9]\d*% packet loss/.test(base), base);
    await reach('base-iot', 'IOT-CAM1', T.iot, T.iot, 'base: camera reaches everything before slicing');
  },

  async mgmt() {
    await ui.slices('OVS-ACC1');
    await ui.shot('slices-empty', { until: ui.page.getByText('Live status').locator('xpath=ancestor::*[@data-slot="card"][1]') });
    await ui.preset('MGMT');
    await ui.shot('mgmt-preset', { until: ui.page.locator('table').first() });
    R.out('save-mgmt', await ui.saveSlices());
    let d = await ui.openSync('OVS-ACC1');
    await ui.button('Sync now', d).click();
    await d.getByText('Safety warnings').waitFor();
    await ui.shotEl('mgmt-warning', d);
    const warning = await d.locator('[role=alert] li').allInnerTexts();
    R.out('mgmt-warning', warning.join('\n'));
    R.check('mgmt: preset triggers management_path_blocked', warning.some((w) => /6653 and tcp\/6640|drops tcp\/6653/.test(w)) && (await ui.button('Sync anyway', d).isDisabled()), warning);
    await ui.button('Cancel', d).click();
    await ui.slices('OVS-ACC1');
    d = await ui.editSlice('mgmt');
    await ui.button('Add service', d).click();
    await d.locator('#svc-name-3').fill('switches');
    await d.locator('#svc-dst-3').fill('10.10.99.0/24');
    await d.locator('#svc-ports-3').fill('22, 6640, 6641, 6653');
    // Ping as a service. The "Allow ICMP / ND" switch of Flowdeck 0.2.0 also creates an IPv6 ND flow
    // that is read back as "match everything" (permanent drift, dangerous rollback).
    await ui.button('Add service', d).click();
    await d.locator('#svc-name-4').fill('ping');
    await d.locator('#svc-dst-4').fill('10.10.0.0/16');
    await ui.choose(d.locator('#svc-proto-4'), 'ICMP');
    const added = d.locator('#svc-name-3').locator('xpath=ancestor::div[contains(@class,"rounded-md")][1]');
    await ui.shotRange('mgmt-edit', d, added, d.locator('#svc-except-4'));
    await ui.button('Save slice', d).click();
    await ui.closed();
    R.out('save-mgmt2', await ui.saveSlices());
    R.check('mgmt: synced and verified', await safeSync('OVS-ACC1', { shot: 'mgmt-sync' }));
    await clean('OVS-ACC1', 'mgmt: drift clean');
    await reach('mgmt-admin', 'ADMIN', T.admin, ['10.10.50.21:22', '10.10.50.21:443', '10.10.99.251:6640'], 'mgmt: admin gets management ports only');
    let out = await host('mgmt-admin-ping', 'ADMIN', ping('10.10.99.251'));
    R.check('mgmt: admin pings the switch', loss(out) === 0, out);
    const state = await lab.api('POST', `/switches/${await lab.switchId('OVS-ACC1')}/connect`);
    R.check('mgmt: Flowdeck still reaches OVS-ACC1', state.status === 'connected', state);
  },

  async staffguest() {
    await ui.slices('OVS-ACC1');
    await ui.preset('STAFF');
    await ui.preset('GUEST');
    await ui.page.getByRole('tab', { name: 'Access matrix' }).click();
    await sleep(500);
    await ui.shot('matrix', { until: ui.page.locator('table').first() });
    await ui.page.getByRole('tab', { name: 'Table' }).click();
    await ui.button('Preview JSON').click();
    await ui.dialog().getByLabel('Bundle JSON').waitFor();
    await ui.shotEl('preview', ui.dialog());
    await ui.button('Close', ui.dialog()).first().click();
    await ui.closed();
    R.out('save-staffguest', await ui.saveSlices());
    await ui.shot('slices-saved', { until: ui.page.getByText('Live status').locator('xpath=ancestor::*[@data-slot="card"][1]') });
    R.check('staffguest: synced and verified', await safeSync('OVS-ACC1'));
    await clean('OVS-ACC1', 'staffguest: drift clean');
    await reach('staff1', 'STAFF1', T.staff, ['10.10.50.21:80', '10.10.50.31:5432', '203.0.113.10:80'], 'staffguest: staff gets web, db and internet');
    await reach('guest1', 'GUEST1', T.guest, ['203.0.113.10:80', '203.0.113.10:443'], 'staffguest: guest gets internet only');
    let out = await host('guest-ping-staff', 'GUEST1', ping('10.10.10.11'));
    R.check('staffguest: guest cannot ping staff', loss(out) === 100, out);
    await reach('mgmt-admin2', 'ADMIN', T.admin, ['10.10.50.21:22', '10.10.50.21:443', '10.10.99.251:6640'], 'staffguest: admin unchanged');
  },

  async limits() {
    let out = await host('iperf-staff', 'STAFF1', iperf('203.0.113.10', 443));
    const staff = mbit(out);
    R.check('limits: staff above 10 Mbit/s (limit 50)', staff > 10 && staff < 60, out);
    out = await host('iperf-guest', 'GUEST1', iperf('203.0.113.10', 443));
    const guest = mbit(out);
    R.check('limits: guest about 4 Mbit/s', guest > 1.5 && guest < 5, out);
    await ui.slices('OVS-ACC1');
    await sleep(4000);
    await ui.shot('live-status', { until: ui.page.getByText('Live status').locator('xpath=ancestor::*[@data-slot="card"][1]') });
    const status = await lab.api('GET', `/switches/${await lab.switchId('OVS-ACC1')}/slices/status`);
    R.out('status', status.map((s) => `${s.name}: packets=${s.packets} bytes=${s.bytes} drops=${s.drops} ${s.state}`).join('\n'));
    R.check('limits: guest meter drops counted, all in_sync', status.find((s) => s.name === 'guest').drops > 0 && status.every((s) => s.state === 'in_sync'), status);
  },

  async owner() {
    await ui.tab('OVS-ACC1', 'Flows');
    await ui.button('slice:guest').click();
    await sleep(800);
    const row = ui.page.locator('tbody tr').first();
    await ui.flowMenu(row);
    await ui.page.getByRole('menuitem', { name: 'Edit in slice' }).waitFor();
    await ui.shot('flows-guest', { height: 820 });
    R.check('owner: slice flow cannot be edited or deleted', (await ui.page.getByRole('menuitem', { name: 'Edit in slice' }).getAttribute('aria-disabled')) === 'true'
      && (await ui.page.getByRole('menuitem', { name: 'Delete' }).getAttribute('aria-disabled')) === 'true');
    await ui.page.keyboard.press('Escape');
    await ui.addFlow('OVS-ACC1', { priority: 500, match: [['dl_type', '0x0800'], ['nw_src', '10.10.10.11']], actions: [['drop']] }, { shot: 'manual-flow' });
    await reach('manual-staff1', 'STAFF1', T.staff, [], 'owner: manual drop wins over the slice');
    await ui.slices('OVS-ACC1');
    await ui.saveSlices();
    await ui.tab('OVS-ACC1', 'Flows');
    await ui.button('manual').click();
    await sleep(800);
    await ui.shot('flows-manual', { until: ui.page.locator('table').first() });
    const flows = await lab.api('GET', `/switches/${await lab.switchId('OVS-ACC1')}/flows`);
    R.check('owner: saving slices keeps the manual flow', flows.some((f) => f.priority === 500 && !f.owner?.startsWith('slice:')), flows.map((f) => [f.priority, f.owner]));
    const applied = await ui.deleteFlow('OVS-ACC1', 500);
    R.check('owner: delete applies to the switch by default', applied === true);
    await clean('OVS-ACC1', 'owner: drift clean');
    await reach('manual-staff1-after', 'STAFF1', T.staff, ['10.10.50.21:80', '10.10.50.31:5432', '203.0.113.10:80'], 'owner: staff restored');
  },

  async voice() {
    await ui.slices('OVS-ACC1');
    await ui.preset('IOT');
    await ui.preset('VOICE');
    const d = await ui.editSlice('voice');
    await d.locator('#svc-dst-0').fill('10.10.50.51');
    await d.locator('#svc-dst-1').fill('10.10.50.51');
    await d.locator('#svc-ports-1').fill('10000');
    await d.locator('#slice-rate').fill('2000');
    await d.locator('#slice-burst').fill('200');
    await ui.shotRange('voice-edit', d, d.getByRole('heading', { name: 'Services' }), d.locator('#slice-dscp-mark'));
    await ui.button('Save slice', d).click();
    await ui.closed();
    await ui.shot('slices-five', { until: ui.page.locator('table').first() });
    await ui.page.getByRole('tab', { name: 'Access matrix' }).click();
    await sleep(500);
    await ui.shot('matrix-all', { until: ui.page.locator('table').first() });
    await ui.page.getByRole('tab', { name: 'Table' }).click();
    R.out('save-all', await ui.saveSlices());
    R.check('voice: ACC1 synced and verified', await safeSync('OVS-ACC1'));
    await clean('OVS-ACC1', 'voice: ACC1 drift clean');
    const exported = path.join(os.tmpdir(), 'OVS-ACC1-openflow.json');
    R.out('export-name', await ui.exportJson('OVS-ACC1', exported));
    const bundle = readJson(exported);
    R.out('export-counts', `slices: ${bundle.slices.map((s) => s.name).join(', ')}\nflows: ${bundle.flows.length}\nmeters: ${bundle.meters.length}`);
    R.check('voice: export holds five slices', bundle.slices.length === 5, bundle.slices);
    // Student and solution files hold only the table-miss flow and the slices (Flowdeck expands them
    // on import), so they stay short enough to read.
    const miss = { table: 0, priority: 0, match: {}, actions: [{ type: 'normal' }] };
    const small = (...names) => ({ format: 'flowdeck/v1', flows: [miss], slices: names.length ? bundle.slices.filter((s) => names.includes(s.name)) : bundle.slices });
    writeJson(path.join(FILES, 'resenja', 'slices-mgmt.json'), small('mgmt'));
    writeJson(path.join(FILES, 'resenja', 'slices-mgmt-staff-guest.json'), small('mgmt', 'staff', 'guest'));
    writeJson(path.join(FILES, 'resenja', 'slices-sve.json'), small());
    writeJson(path.join(FILES, 'zadatak', 'slices-za-acc2.json'), small());
    const noWeb = structuredClone(small());
    const staff = noWeb.slices.find((s) => s.name === 'staff');
    staff.services = staff.services.filter((s) => s.name !== 'web');
    writeJson(path.join(FILES, 'zadatak', 'bad-staff-no-web.json'), noWeb);
    const noSwitches = structuredClone(small());
    const mgmt = noSwitches.slices.find((s) => s.name === 'mgmt');
    mgmt.services = mgmt.services.filter((s) => s.name !== 'switches');
    writeJson(path.join(FILES, 'zadatak', 'bad-mgmt-no-switches.json'), noSwitches);
    writeWebJson();
    await lab.pasteBlock('vezba-14', 'WEB-json');
    for (const name of ['slices-za-acc2', ...Object.keys(BAD)]) {
      const text = served(name);
      const same = isDeepStrictEqual(JSON.parse(text), readJson(path.join(FILES, 'zadatak', `${name}.json`)));
      R.check(`voice: WEB serves ${name} like the file in the zip`, same, text);
    }

    // Second access switch: before, then import the exported file.
    let out = await capture('dscp-before');
    R.check('voice: before the slice the phone packets are tos 0x0', /^tos 0x0$/m.test(out) && !/0xb8/.test(out), out);
    out = await host('iperf-iot-before', 'IOT-CAM1', iperf('10.10.50.41', 554));
    R.check('voice: camera unlimited before', mbit(out) > 10, out);
    R.out('import-acc2', await ui.importJson('OVS-ACC2', { text: served('slices-za-acc2') }, { replace: true, shot: 'import-acc2' }));
    await ui.drift('OVS-ACC2', {});
    await ui.shot('drift-acc2', { until: ui.page.locator('h3', { hasText: 'Missing on switch' }) });
    R.check('voice: ACC2 synced and verified', await safeSync('OVS-ACC2'));
    await clean('OVS-ACC2', 'voice: ACC2 drift clean');
    out = await capture('dscp-after');
    R.check('voice: DSCP 46 (tos 0xb8) after the slice', /tos 0xb8/.test(out) && !/tos 0x0$/m.test(out), out);
    await reach('iot', 'IOT-CAM1', T.iot, ['10.10.50.41:554', '10.10.50.41:80'], 'voice: camera reaches the NVR only');
    out = await host('iperf-iot', 'IOT-CAM1', iperf('10.10.50.41', 554));
    R.check('voice: camera limited to about 0.5 Mbit/s', mbit(out) > 0.15 && mbit(out) < 0.75, out);
    await reach('phone', 'PHONE1', T.phone, [], 'voice: phone reaches nothing else');
    await reach('staff2', 'STAFF2', T.staff, ['10.10.50.21:80', '10.10.50.31:5432', '203.0.113.10:80'], 'voice: staff2 on ACC2 has the staff rights');
    await ui.slices('OVS-ACC2');
    await sleep(4000);
    await ui.shot('live-status-acc2', { until: ui.page.getByText('Live status').locator('xpath=ancestor::*[@data-slot="card"][1]') });
    const status = await lab.api('GET', `/switches/${await lab.switchId('OVS-ACC2')}/slices/status`);
    R.out('status-acc2', status.map((s) => `${s.name}: packets=${s.packets} bytes=${s.bytes} drops=${s.drops} ${s.state}`).join('\n'));
    R.check('voice: iot drops counted on ACC2', status.find((s) => s.name === 'iot').drops > 0, status);
  },

  async rollback() {
    const good = () => ({ text: served('slices-za-acc2') });
    const WEB = ['10.10.50.21:80', '10.10.50.31:5432', '203.0.113.10:80'];
    await ui.importJson('OVS-ACC2', { text: served('bad-staff-no-web') }, { replace: true });
    let d = await ui.openSync('OVS-ACC2');
    await ui.setRollback(d, 45);
    await ui.button('Sync now', d).click();
    await d.getByText(/Auto-rollback in/).waitFor({ timeout: 60000 });
    await ui.shotEl('bad-staff-countdown', d);
    await reach('bad-staff-during', 'STAFF2', T.staff, ['10.10.50.31:5432', '203.0.113.10:80'], 'rollback: web service gone during the countdown');
    await ui.button('Close', d).first().click();
    await sleep(48000);
    await reach('bad-staff-after', 'STAFF2', T.staff, WEB, 'rollback: web back after the timeout');
    const drift = await ui.drift('OVS-ACC2', { shot: 'bad-staff-drift' });
    R.out('bad-staff-drift', `Missing ${drift.missing}, Extra ${drift.extra}, Differing ${drift.differing}`);
    R.check('rollback: desired state is still the bad one', drift.missing + drift.extra + drift.differing > 0, drift);
    R.out('restore-toast', await ui.importJson('OVS-ACC2', good(), { replace: true }));
    await clean('OVS-ACC2', 'rollback: good file makes drift clean again');

    await ui.importJson('OVS-ACC2', { text: served('bad-mgmt-no-switches') }, { replace: true });
    d = await ui.openSync('OVS-ACC2');
    await ui.button('Sync now', d).click();
    await d.getByText('Safety warnings').waitFor();
    await ui.shotEl('bad-mgmt-warning', d);
    const warning = await d.locator('[role=alert] li').allInnerTexts();
    R.out('bad-mgmt-warning', warning.join('\n'));
    R.check('rollback: bad mgmt file is blocked by the warning', warning.some((w) => /Flowdeck/.test(w)) && (await ui.button('Sync anyway', d).isDisabled()), warning);
    await ui.button('Cancel', d).click();
    await ui.importJson('OVS-ACC2', good(), { replace: true });
    await clean('OVS-ACC2', 'rollback: ACC2 clean at the end');
    await reach('final-staff2', 'STAFF2', T.staff, WEB, 'rollback: staff2 still correct');
    // The solution file alone describes what ACC1 runs.
    await ui.importJson('OVS-ACC1', { file: path.join(FILES, 'resenja', 'slices-sve.json') }, { replace: true });
    await clean('OVS-ACC1', 'rollback: solution file equals the running ACC1');
  },
};

const args = process.argv.slice(2);
if (args[0] === 'destroy') {
  await (await lab.load()).destroy();
  process.exit(0);
}
const names = args.length ? args : Object.keys(STEPS);
try {
  for (const name of names) {
    console.log(`\n=== ${name}`);
    if (name !== 'setup' && !lab.nodes) await lab.load();
    if (name !== 'setup' && !ui) ui = await Ui.open(lab, IMG, { width: 1160, height: 900 });
    await STEPS[name]();
  }
} catch (e) {
  console.error(e);
  R.failed++;
  await ui?.page.screenshot({ path: path.join(os.tmpdir(), 'vezba14-fail.png') }).catch(() => {});
} finally {
  await ui?.close();
  lab.closeConsoles();
}
const all = Object.values(R.data.checks);
console.log(`\n${all.filter(Boolean).length}/${all.length} checks passed`);
process.exit(R.failed ? 1 : 0);
