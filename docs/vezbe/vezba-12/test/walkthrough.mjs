// Vežba 12, every student step in a real GNS3 project: paste blocks into the consoles, click through
// the Flowdeck UI, send real packets. Writes ../img/*.png and outputs.json (used by the PDFs).
//
//   gns3server --config <scratch.conf>                      # GNS3 2.2, docker, ubridge
//   GNS3=http://127.0.0.1:3180 node walkthrough.mjs         # all steps from a fresh import
//   GNS3=... node walkthrough.mjs meter group               # some steps on the kept project
//   GNS3=... node walkthrough.mjs destroy                   # remove the project
import fs from 'fs';
import { execFileSync } from 'child_process';
import os from 'os';
import path from 'path';
import { fileURLToPath } from 'url';
import { Lab, Report, sleep, gns3, GNS3_DIR } from '../../gns3/test/lab.mjs';
import { Ui } from '../../gns3/test/ui.mjs';

const here = path.dirname(fileURLToPath(import.meta.url));
const IMG = path.join(here, '..', 'img');
const FILES = path.join(here, '..', '..', 'za-studente', 'vezba-12');
const STATE = path.join(os.tmpdir(), 'vezba12-lab.json');
const R = new Report(path.join(here, 'outputs.json'));
const SWITCHES = ['OVS1', 'OVS2', 'OVS3'];
const FLOWDECK = 'http://10.0.0.2:3095';
// Flowdeck names a scanned switch by address and bridge.
const OVS2 = '10.0.0.252 (main-net)';
const lab = new Lab(STATE);
let ui;

const PING4 = 'for h in 12 21 31 2; do echo 10.0.0.$h; ping -c 2 -W 2 10.0.0.$h | grep loss; done';
const WEB = 'curl -s -m 5 http://10.0.0.21/ || echo "BLOKIRAN (curl izlaz $?)"';
const PINGWEB = 'ping -c 2 -W 2 10.0.0.21 | grep loss';
const PINGDB = 'ping -c 2 -W 2 10.0.0.31 | grep loss';
const DB5432 = 'nc -z -w 3 10.0.0.31 5432 && echo OTVOREN || echo BLOKIRAN';
const IPERF = 'iperf3 -c 10.0.0.31 -t 5 -f m | tail -4';
const traceCmd = (inPort, packet) => `ovs-appctl ofproto/trace main-net in_port=${inPort},${packet}`;
const loss = (t) => Number(/(\d+)% packet loss/.exec(t)?.[1] ?? -1);

async function host(key, node, cmd) {
  const out = await lab.sh(node, cmd);
  R.out(key, `${node}:/# ${cmd}\n${out}`);
  return out;
}
// Flowdeck exports one long line; keep the solution files readable.
const pretty = (f) => fs.writeFileSync(f, JSON.stringify(JSON.parse(fs.readFileSync(f, 'utf8')), null, 2) + '\n');
// The PDF shows a trace without the long Flow / Megaflow lines.
async function ofproto(key, inPort, packet) {
  const cmd = traceCmd(inPort, packet);
  const out = (await lab.sh('OVS1', cmd)).split('\n').filter((l) => !/^(Flow|Megaflow):/.test(l)).join('\n');
  R.out(key, `OVS1:/# ${cmd}\n${out}`);
  return out;
}
const mbit = (t) => Number(/([\d.]+) Mbits\/sec\s+(?:\d+\s+)?receiver/.exec(t)?.[1] ?? /([\d.]+) Mbits\/sec.*receiver/.exec(t)?.[1] ?? -1);

const STEPS = {
  async setup() {
    if (fs.existsSync(STATE)) await (await new Lab(STATE).load()).destroy().catch(() => fs.rmSync(STATE, { force: true }));
    R.data = { out: {}, checks: {} };
    await lab.create(path.join(GNS3_DIR, 'Vezba-12.gns3project'));
    const nodes = Object.values(lab.nodes);
    R.check('setup: 9 nodes started', nodes.length === 9 && nodes.every((n) => n.status === 'started'), nodes.map((n) => n.name + ' ' + n.status));
    R.check('setup: eight cables, the loop is not closed yet', (await gns3('GET', `/projects/${lab.id}/links`)).length === 8);
    const web = execFileSync('docker', ['exec', lab.nodes.WEBTERM.properties.container_id, 'curl', '-s', '-m', '20', '--retry', '5', '--retry-connrefused', `${FLOWDECK}/api/v1/health`], { encoding: 'utf8' });
    R.check('setup: WEBTERM reaches Flowdeck', /ok|status/i.test(web), web);
    ui = await Ui.open(lab, IMG, { width: 1060, height: 800 });
    await ui.autoScanOff({ shot: 'autoscan-off' });
    for (const s of SWITCHES) await lab.pasteBlock('vezba-12', s);
    for (const h of ['PC1', 'PC2', 'WEB', 'DB']) await lab.pasteBlock('vezba-12', h);
    await lab.link(['OVS2', 2], ['OVS3', 2]);
    await sleep(30000);
    await host('ping0', 'PC1', PING4);
    R.check('setup: PC1 reaches PC2, WEB, DB, FLOWDECK', !R.data.out.ping0.match(/ [1-9]\d*% packet loss/));
    R.check('setup: auto scan off, no switches yet', (await lab.api('GET', '/switches')).length === 0);
  },

  async switches() {
    await ui.addSwitch({ name: 'OVS1', addresses: ['10.0.0.251'] }, { shot: 'add-switch' });
    await ui.addSwitch({ name: 'OVS3', addresses: ['10.0.0.253'] });
    R.check('add: two switches added by IP', (await lab.api('GET', '/switches')).length === 2);
    const text = await ui.scan('10.0.0.0/24', { shot: 'scan' });
    R.out('scan', text);
    const list = await lab.api('GET', '/switches');
    R.check('scan: adds only OVS2, the other two already added', list.length === 3 && /10\.0\.0\.252[\s\S]*?Added/.test(text) && /Already added/.test(text), text);
    await ui.addSwitch({ addresses: ['10.0.0.251', '10.0.0.252', '10.0.0.253'] }, { shot: 'add-multi', cancel: true });
    for (const s of ['OVS1', OVS2, 'OVS3']) await ui.connect(s);
    await ui.goto('/switches');
    await ui.shot('switches', { until: ui.page.locator('table').first(), sidebar: true });
    R.check('connect: all three connected', (await lab.api('GET', '/switches')).every((s) => s.status === 'connected'));
  },

  async tour() {
    await host('ping-tour', 'PC1', PING4);
    await ui.tab('OVS3', 'Overview');
    const card = ui.page.getByText('Port roles').locator('xpath=ancestor::*[@data-slot="card"][1]');
    await ui.shotEl('bridge-ovs3', card);
    const roles = await card.innerText();
    R.out('roles-ovs3', roles);
    R.check('tour: OVS3 eth2 is Alternate/Discarding', /eth2 Alternate\/Discarding/.test(roles), roles);
    await ui.tab('OVS1', 'Ports');
    await ui.shot('ports-ovs1', { until: ui.page.locator('table').first(), right: ui.page.locator('th', { hasText: /^RSTP$/ }) });
    const ports = await ui.page.locator('table').first().innerText();
    R.out('ports-ovs1', ports);
    const mac = await host('web-mac', 'WEB', 'ip link show eth0');
    const fdb = await host('fdb', 'OVS1', 'ovs-appctl fdb/show main-net');
    const address = /link\/ether ([0-9a-f:]{17})/.exec(mac)?.[1];
    R.check('tour: OVS1 sees the MAC of WEB on ofport 3', new RegExp(`^\\s*3\\s+\\d+\\s+${address}`, 'm').test(fdb), { address, fdb });
  },

  async flow() {
    await ui.tab('OVS1', 'Flows');
    await ui.shot('flows-empty', { until: ui.page.getByText('No flows yet').locator('xpath=ancestor::*[@data-slot="card"][1]') });
    let d = await ui.drift('OVS1', { shot: 'drift-extra' });
    R.check('flow: desired empty, live NORMAL is extra', d.extra === 1 && d.missing === 0, d);
    await ui.addFlow('OVS1', { priority: 0, actions: [['normal']] }, { shot: 'flow-normal' });
    d = await ui.drift('OVS1');
    R.check('flow: drift clean after adding table-miss', d.extra === 0 && d.missing === 0 && d.differing === 0, d);
    let out = await host('web-before', 'PC2', WEB);
    R.check('flow: PC2 opens WEB before the block', /web-ok/.test(out));
    await ui.addFlow('OVS1', {
      priority: 100,
      match: [['dl_type', '0x0800'], ['nw_src', '10.0.0.12'], ['nw_dst', '10.0.0.21'], ['nw_proto', '6'], ['tp_dst', '80']],
      actions: [['drop']],
    }, { shot: 'flow-block' });
    out = await host('web-pc2-blocked', 'PC2', WEB);
    R.check('flow: PC2 HTTP blocked', /BLOKIRAN/.test(out));
    out = await host('ping-pc2-web', 'PC2', PINGWEB);
    R.check('flow: PC2 still pings WEB', loss(out) === 0);
    out = await host('web-pc1-ok', 'PC1', WEB);
    R.check('flow: PC1 HTTP still works', /web-ok/.test(out));
    await ui.flowsShot('OVS1', 'flows-block');
    const flows = await lab.api('GET', `/switches/${await lab.switchId('OVS1')}/flows`);
    R.check('flow: drop counter grows', flows.find((f) => f.priority === 100).n_packets > 0, flows);
    d = await ui.drift('OVS1');
    R.check('flow: drift still clean', d.extra + d.missing + d.differing === 0, d);
  },

  async trace() {
    const http = (src) => `tcp,nw_src=${src},nw_dst=10.0.0.21,tp_dst=80`;
    const drop = await ofproto('trace-drop', 'eth1', http('10.0.0.12'));
    R.check('trace: PC2 packet is dropped by priority 100', /Datapath actions: drop/.test(drop) && /priority[= ]100/.test(drop), drop);
    const pass = await ofproto('trace-pass', 'eth0', http('10.0.0.11'));
    R.check('trace: PC1 packet is not dropped', !/Datapath actions: drop/.test(pass) && /flooding/.test(pass), pass);
  },

  async sync() {
    const rule = { priority: 100, match: [['dl_type', '0x0800'], ['nw_src', '10.0.0.12'], ['nw_dst', '10.0.0.31']], actions: [['drop']] };
    await ui.addFlow('OVS1', rule, { apply: false });
    let out = await host('sync-before', 'PC2', PINGDB);
    R.check('sync: desired-only rule does not affect the switch', loss(out) === 0);
    let d = await ui.drift('OVS1', { shot: 'drift-missing' });
    R.check('sync: drift shows 1 missing', d.missing === 1 && d.extra === 0, d);
    let dlg = await ui.openSync('OVS1');
    await ui.setRollback(dlg, 30);
    await ui.shotEl('sync-dialog', dlg);
    await ui.button('Sync now', dlg).click();
    await dlg.getByText(/Auto-rollback in/).waitFor();
    await ui.shotEl('sync-countdown', dlg);
    R.out('sync-countdown', await dlg.innerText());
    out = await host('sync-applied', 'PC2', PINGDB);
    R.check('sync: rule active during countdown', loss(out) === 100, out);
    await ui.button('Close', dlg).first().click();
    await sleep(32000);
    out = await host('sync-rolledback', 'PC2', PINGDB);
    R.check('sync: rolled back after 30 s', loss(out) === 0, out);
    d = await ui.drift('OVS1');
    R.check('sync: rule is missing again after rollback', d.missing === 1 && d.extra === 0 && d.differing === 0, d);
    dlg = await ui.openSync('OVS1');
    await ui.setRollback(dlg, 30);
    await ui.button('Sync now', dlg).click();
    await dlg.getByText(/Auto-rollback in/).waitFor();
    await ui.button('Confirm', dlg).click();
    R.out('sync-confirm-toast', await ui.toast(/confirmed/i));
    await ui.button('Close', dlg).first().click();
    await sleep(32000);
    out = await host('sync-confirmed', 'PC2', PINGDB);
    R.check('sync: confirmed rule stays', loss(out) === 100, out);

    // A dangerous desired state: no table-miss.
    const applyDefault = await ui.deleteFlow('OVS1', 0, undefined, { shot: 'delete-miss' });
    R.check('sync: deleting the table-miss starts with Apply off', applyDefault === false);
    out = await host('sync-still-connected', 'PC2', 'ping -c 2 -W 2 10.0.0.2 | grep loss');
    d = await ui.drift('OVS1');
    R.check('sync: only the desired flow is gone (the live one is extra)', d.extra === 1 && loss(out) === 0, d);
    dlg = await ui.openSync('OVS1');
    await ui.button('Sync now', dlg).click();
    await dlg.getByText('Safety warnings').waitFor();
    await ui.shotEl('sync-warning', dlg);
    const warn = await dlg.innerText();
    R.out('sync-warning', warn);
    R.check('sync: missing table-miss warning', /table-miss/.test(warn) && (await ui.button('Sync anyway', dlg).isDisabled()), warn);
    await ui.button('Cancel', dlg).click();
    await ui.addFlow('OVS1', { priority: 0, actions: [['normal']] });
    d = await ui.drift('OVS1');
    R.check('sync: clean again', d.extra + d.missing + d.differing === 0, d);
    // Remove the test rule: delete from desired state, then Sync.
    await ui.deleteFlow('OVS1', 100, '10.0.0.31', { apply: false, shot: 'delete-flow' });
    dlg = await ui.openSync('OVS1');
    await ui.setRollback(dlg, 30);
    await ui.button('Sync now', dlg).click();
    await ui.button('Confirm', dlg).click();
    await ui.toast(/confirmed/i);
    await ui.button('Close', dlg).first().click();
    out = await host('sync-removed', 'PC2', PINGDB);
    R.check('sync: PC2 reaches DB after delete + sync', loss(out) === 0, out);
  },

  async json() {
    await lab.pasteBlock('vezba-12', 'WEB-json');
    const served = async (name) => lab.sh('PC1', `curl -s -m 5 http://10.0.0.21/${name}.txt`);
    const d = await ui.openImport('OVS3');
    await d.getByLabel('Bundle', { exact: true }).fill(await served('db-zastita-greska'));
    await sleep(500);
    await ui.shotTall('import-error', d, 1100);
    const err = await d.innerText();
    R.check('json: broken bundle is refused with a path', /flows\[1\]\.priority: must be 0\.\.65535/.test(err) && (await ui.button('Import', d).isDisabled()), err);
    await ui.button('Cancel', d).click();
    let out = await host('db-before', 'PC1', DB5432);
    R.check('json: port open before import', /OTVOREN/.test(out));
    R.out('import-toast', await ui.importJson('OVS3', { text: await served('db-zastita') }, { replace: true, apply: true, shot: 'import' }));
    out = await host('db-pc1-blocked', 'PC1', DB5432);
    R.check('json: PC1 blocked', /BLOKIRAN/.test(out));
    out = await host('db-web-blocked', 'WEB', DB5432);
    R.check('json: WEB blocked too', /BLOKIRAN/.test(out));
    await ui.addFlow('OVS3', {
      priority: 200,
      match: [['dl_type', '0x0800'], ['nw_src', '10.0.0.21'], ['nw_dst', '10.0.0.31'], ['nw_proto', '6'], ['tp_dst', '5432']],
      actions: [['normal']],
    }, { shot: 'flow-allow' });
    out = await host('db-web-ok', 'WEB', DB5432);
    R.check('json: WEB allowed', /OTVOREN/.test(out));
    out = await host('db-pc1-still', 'PC1', DB5432);
    R.check('json: PC1 still blocked', /BLOKIRAN/.test(out));
    out = await host('db-pc1-ping', 'PC1', PINGDB);
    R.check('json: ping to DB untouched', loss(out) === 0);
    await ui.flowsShot('OVS3', 'flows-ovs3');
    const dest = path.join(FILES, 'resenja', 'db-zastita-resenje.json');
    R.out('export-name', await ui.exportJson('OVS3', dest));
    pretty(dest);
    const bundle = JSON.parse(fs.readFileSync(dest, 'utf8'));
    R.out('export-json', fs.readFileSync(dest, 'utf8').trim());
    R.check('json: export holds the three flows', bundle.flows.length === 3, bundle);
    const dr = await ui.drift('OVS3');
    R.check('json: OVS3 drift clean', dr.extra + dr.missing + dr.differing === 0, dr);
    // The shipped solution file gives the same result when imported with Replace + Apply.
    await ui.importJson('OVS3', { file: dest }, { replace: true, apply: true });
    out = await host('db-web-resenje', 'WEB', DB5432);
    R.check('json: solution file allows WEB', /OTVOREN/.test(out));
    out = await host('db-pc1-resenje', 'PC1', DB5432);
    R.check('json: solution file blocks PC1', /BLOKIRAN/.test(out));
  },

  async meter() {
    let out = await host('iperf-before', 'PC1', IPERF);
    const before = mbit(out);
    R.check('meter: baseline above 10 Mbit/s', before > 10, out);
    await ui.tab('OVS1', 'Meters');
    await ui.button('Add meter').click();
    let d = ui.dialog();
    R.check('meter: id 1 and kilobits are preselected', (await d.getByLabel('Meter id').inputValue()) === '1' && (await d.getByRole('radio', { name: 'Kilobits per second' }).getAttribute('aria-checked')) === 'true');
    await d.getByRole('checkbox', { name: 'Use burst size' }).click();
    await d.getByRole('checkbox', { name: 'Collect statistics' }).click();
    await d.getByLabel('Rate', { exact: true }).fill('2000');
    await d.getByLabel('Burst size', { exact: true }).fill('1000');
    await ui.shotEl('meter', d);
    await ui.button('Save meter', d).click();
    await ui.closed();
    await ui.shot('meters', { until: ui.page.locator('table').first() });
    await ui.addFlow('OVS1', {
      priority: 100,
      match: [['dl_type', '0x0800'], ['nw_src', '10.0.0.11'], ['nw_dst', '10.0.0.31']],
      actions: [['meter', '1'], ['normal']],
    }, { shot: 'flow-meter' });
    out = await host('iperf-after', 'PC1', IPERF);
    const after = mbit(out);
    R.check('meter: limited to about 2 Mbit/s', after > 0.8 && after < 2.5, out);
    await host('meter-ping', 'PC1', PINGDB);
    const dr = await ui.drift('OVS1');
    R.check('meter: drift clean', dr.extra + dr.missing + dr.differing === 0, dr);
    R.out('meter-drift', JSON.stringify(dr));
  },

  async group() {
    await ui.tab('OVS1', 'Groups');
    await ui.button('Add group').click();
    const d = ui.dialog();
    await d.getByLabel('Group id').fill('1');
    await ui.choose(d.getByRole('combobox').first(), 'ff');
    for (const [i, port] of ['eth3', 'eth2'].entries()) {
      await ui.button('Add bucket', d).click();
      await ui.choose(d.getByRole('combobox', { name: 'Watch port' }).nth(i), port);
      await d.getByRole('button', { name: 'Add action' }).nth(i).click();
      await d.getByLabel('output value').nth(i).fill(port);
    }
    await ui.shotTall('group', d, 1300);
    await ui.button('Save group', d).click();
    await ui.closed();
    await ui.shot('groups', { until: ui.page.getByText('Used by').first().locator('xpath=ancestor::*[@data-slot="card"][1]') });
    // The meter flow now sends PC1 -> DB through the group.
    await ui.tab('OVS1', 'Flows');
    await ui.flowMenu(ui.flowRow(100, '10.0.0.11'), 'Edit');
    const f = ui.dialog();
    await f.getByRole('button', { name: 'Remove action' }).last().click();
    await ui.fillFlow(f, { actions: [['group', '1']] });
    await ui.shotTall('flow-group', f);
    await ui.button('Save flow', f).click();
    await ui.closed();
    const icmp = 'icmp,nw_src=10.0.0.11,nw_dst=10.0.0.31';
    let t = await ofproto('trace-group-up', 'eth0', icmp);
    // The trace prints OpenFlow port numbers: 4 = eth3, 3 = eth2 (Ports tab, column Ofport).
    R.check('group: trace uses eth3 (ofport 4) while it is up', /bucket 0/.test(t) && /output:4/.test(t), t);
    await host('group-ping', 'PC1', PINGDB);

    const c = await lab.con('PC1');
    const ping = await c.start('ping 10.0.0.31');
    await sleep(6000);
    const t0 = Date.now();
    await ui.port('OVS1', 'eth3', 'Down', { shot: 'port-down' });
    await sleep(15000);
    t = await ofproto('trace-group-down', 'eth0', icmp);
    R.check('group: trace uses eth2 (ofport 3) after Down', /bucket 1/.test(t) && /output:3/.test(t), t);
    await ui.tab('OVS3', 'Overview').catch(() => {});
    await sleep(3000);
    const roles = await ui.page.getByText('Port roles').locator('xpath=ancestor::*[@data-slot="card"][1]').innerText().catch((e) => e.message);
    R.out('roles-ovs3-down', roles);
    await ui.port('OVS1', 'eth3', 'Up', { shot: 'port-up' });
    await sleep(15000);
    const text = await ping.stop();
    const seq = [...text.matchAll(/seq=(\d+)/g)].map((m) => Number(m[1]));
    const gaps = [];
    for (let i = 1; i < seq.length; i++) if (seq[i] - seq[i - 1] > 1) gaps.push([seq[i - 1], seq[i], seq[i] - seq[i - 1] - 1]);
    const summary = text.split('\n').filter((l) => /statistics|packet loss/.test(l)).join('\n');
    R.out('failover-ping', `PC1:/# ping 10.0.0.31\n...\n${summary}`);
    R.out('failover-gaps', JSON.stringify({ gaps, replies: seq.length, last: seq.at(-1), seconds: Math.round((Date.now() - t0) / 1000) }));
    R.check('group: ping survives Down and Up (gaps of at most 15 packets)', seq.length > 20 && gaps.every((g) => g[2] <= 15) && !/100% packet loss/.test(summary), { gaps, summary });
    t = (await lab.sh('OVS1', traceCmd('eth0', icmp)));
    R.check('group: back on eth3', /bucket 0/.test(t) && /output:4/.test(t), t);
    const dr = await ui.drift('OVS1');
    R.check('group: drift clean', dr.extra + dr.missing + dr.differing === 0, dr);
    R.out('group-drift', JSON.stringify(dr));
    await ui.exportJson('OVS1', path.join(FILES, 'resenja', 'ovs1-krajnje-stanje.json'));
    pretty(path.join(FILES, 'resenja', 'ovs1-krajnje-stanje.json'));
    R.out('export-ovs1', fs.readFileSync(path.join(FILES, 'resenja', 'ovs1-krajnje-stanje.json'), 'utf8').trim());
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
    if (name !== 'setup' && !ui) ui = await Ui.open(lab, IMG, { width: 1060, height: 800 });
    await STEPS[name]();
  }
} catch (e) {
  console.error(e);
  R.failed++;
  await ui?.page.screenshot({ path: path.join(os.tmpdir(), 'vezba12-fail.png') }).catch(() => {});
} finally {
  await ui?.close();
  lab.closeConsoles();
}
const all = Object.values(R.data.checks);
console.log(`\n${all.filter(Boolean).length}/${all.length} checks passed`);
process.exit(R.failed ? 1 : 0);
