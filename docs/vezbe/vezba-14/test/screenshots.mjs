// Flowdeck UI screenshots for Vežba 14. Usage: node screenshots.mjs <step> [args]
//   add-switch | discovery | switches
//   import <switchId> <json file> [shot.png] [noapply]
//   tab <switchId> <TabName>            → img/tab-<name>.png
//   slices-empty | slices <name-regex> <shot.png> | matrix <name-regex> <shot.png>
//   addslice <name-regex>               → img/slice-editor.png (dialog, then Cancel)
//   safesync <switchId>                 → sync-dialog.png, sync-pending.png (clicks Sync, no Confirm)
//   lockout <switchId>                  → sync-warning.png (Sync without acknowledgement)
import fs from 'fs';
import path from 'path';
import { createRequire } from 'module';
const require = createRequire('/home/teodor/projects/learn-core/node_modules/');
const { chromium } = require('playwright-core');

const [step, a1, a2, a3, a4] = process.argv.slice(2);
const url = process.env.V14_URL || 'http://127.0.0.1:3196';
const imgDir = process.env.V14_IMG || path.resolve('../img');
const chrome = '/home/teodor/.cache/ms-playwright/chromium-1248/chrome-linux64/chrome';
fs.mkdirSync(imgDir, { recursive: true });

async function shot(page, name, opts = {}) {
  const dest = path.join(imgDir, name);
  await page.screenshot({ path: dest, type: 'png', ...opts });
  console.log('shot', name, fs.statSync(dest).size);
}
async function pickSwitch(page, re) {
  await page.locator('#slice-switch').click();
  await page.getByRole('option', { name: new RegExp(re) }).first().click();
  await page.waitForTimeout(1200);
}

const browser = await chromium.launch({ executablePath: chrome });
const page = await browser.newPage({ viewport: { width: 1100, height: 700 } });
page.setDefaultTimeout(25000);

if (step === 'add-switch') {
  await page.goto(url + '/switches', { waitUntil: 'networkidle' });
  await page.getByRole('button', { name: 'Add switch' }).first().click();
  await page.getByLabel('Connection').click();
  await page.getByRole('option', { name: /Over the network/ }).click();
  await page.getByLabel('Name').click();
  await page.getByLabel('Name').fill('OVS-CORE');
  await page.getByLabel('IP address').fill('10.10.99.253');
  await page.getByLabel('Bridge').fill('main-net');
  await page.waitForTimeout(400);
  await shot(page, 'add-switch.png');
  await page.getByRole('button', { name: 'Cancel' }).click();
} else if (step === 'discovery') {
  await page.goto(url + '/settings', { waitUntil: 'networkidle' });
  const cidr = page.getByPlaceholder(/CIDR/i);
  await cidr.fill('10.10.99.0/24');
  await cidr.blur();
  await page.getByText('10.10.99.0/24').first().waitFor();
  await page.waitForTimeout(400);
  await page.getByRole('button', { name: 'Scan network now' }).click();
  await page.getByText(/Scanning/).first().waitFor({ timeout: 8000 }).catch(() => {});
  await page.getByRole('button', { name: 'Scan network now' }).waitFor({ timeout: 120000 });
  await page.getByText(/OVSDB OK/).first().waitFor({ timeout: 10000 }).catch(() => {});
  await page.waitForTimeout(400);
  await shot(page, 'discovery.png');
} else if (step === 'switches') {
  await page.goto(url + '/switches', { waitUntil: 'networkidle' });
  await page.waitForTimeout(800);
  await shot(page, 'switches.png');
} else if (step === 'import') {
  await page.goto(url + '/switches/' + a1, { waitUntil: 'networkidle' });
  await page.getByRole('tab', { name: 'Flows' }).click();
  await page.getByRole('button', { name: /Import \/ Export/ }).click();
  await page.getByRole('menuitem', { name: 'Import JSON' }).click();
  const dlg = page.getByRole('dialog');
  await dlg.getByText('Load an OpenFlow bundle').waitFor();
  await dlg.locator('input[type=file]').setInputFiles(a2);
  await dlg.getByLabel(/Replace/).check();
  const apply = dlg.getByRole('checkbox', { name: /Apply to switch immediately/ });
  if (a4 === 'noapply') { if (await apply.isChecked()) await apply.uncheck(); } else await apply.check();
  await page.waitForTimeout(500);
  if (a3 && a3 !== '-') await shot(page, a3);
  await dlg.getByRole('button', { name: 'Import', exact: true }).click();
  await dlg.waitFor({ state: 'hidden', timeout: 60000 });
  await page.waitForTimeout(800);
  console.log('imported', a2);
} else if (step === 'tab') {
  await page.setViewportSize({ width: 1100, height: 620 });
  await page.goto(url + '/switches/' + a1, { waitUntil: 'networkidle' });
  await page.getByRole('tab', { name: a2 }).click();
  await page.waitForTimeout(1000);
  if (a3) { await page.getByPlaceholder(/Search flows/).fill(a3); await page.waitForTimeout(600); }
  await shot(page, 'tab-' + a2.toLowerCase() + '.png');
} else if (step === 'slices-empty') {
  await page.goto(url + '/slices', { waitUntil: 'networkidle' });
  await page.waitForTimeout(1500);
  await shot(page, 'slices-empty.png');
} else if (step === 'slices' || step === 'matrix') {
  await page.setViewportSize({ width: 1100, height: 900 });
  await page.goto(url + '/slices', { waitUntil: 'networkidle' });
  await page.waitForTimeout(800);
  await pickSwitch(page, a1);
  if (step === 'matrix') {
    await page.setViewportSize({ width: 1500, height: 640 });
    await page.getByRole('tab', { name: 'Access matrix' }).click();
    await page.waitForTimeout(600);
  }
  await page.waitForTimeout(2500);
  await shot(page, a2);
} else if (step === 'addslice') {
  await page.setViewportSize({ width: 1100, height: 1500 });
  await page.goto(url + '/slices', { waitUntil: 'networkidle' });
  await page.waitForTimeout(800);
  await pickSwitch(page, a1);
  await page.getByRole('button', { name: 'Add slice' }).click();
  const dlg = page.getByRole('dialog');
  await dlg.getByLabel('Name', { exact: true }).first().fill('guest');
  await dlg.getByLabel('Priority').fill('100');
  await dlg.getByLabel('Source CIDRs').fill('10.10.20.0/24');
  const EXC = '10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16';
  await dlg.locator('#svc-name-0').fill('web');
  await dlg.locator('#svc-dst-0').fill('0.0.0.0/0');
  await dlg.locator('#svc-ports-0').fill('80, 443');
  await dlg.locator('#svc-except-0').fill(EXC);
  await dlg.getByRole('button', { name: 'Add service' }).click();
  await dlg.locator('#svc-name-1').fill('dns');
  await dlg.locator('#svc-dst-1').fill('0.0.0.0/0');
  await dlg.locator('#svc-proto-1').click();
  await page.getByRole('option', { name: /UDP/i }).click();
  await dlg.locator('#svc-ports-1').fill('53');
  await dlg.locator('#svc-except-1').fill(EXC);
  await dlg.getByLabel('Max rate (kbps)').fill('4096');
  await dlg.getByLabel('Burst').fill('512');
  await page.waitForTimeout(500);
  await dlg.screenshot({ path: path.join(imgDir, 'slice-editor.png') });
  console.log('shot slice-editor.png');
  await dlg.getByRole('button', { name: 'Cancel' }).click();
} else if (step === 'safesync') {
  await page.goto(url + '/switches/' + a1, { waitUntil: 'networkidle' });
  await page.getByRole('tab', { name: 'Drift' }).click();
  await page.getByRole('button', { name: 'Sync now' }).click();
  const dlg = page.getByRole('dialog');
  await dlg.getByLabel('Rollback seconds').fill('30');
  await page.waitForTimeout(500);
  await shot(page, 'sync-dialog.png');
  await dlg.getByRole('button', { name: 'Sync now' }).click();
  await page.getByText(/Auto-rollback in/).first().waitFor({ timeout: 60000 });
  await page.waitForTimeout(500);
  await shot(page, 'sync-pending.png');
} else if (step === 'lockout') {
  await page.setViewportSize({ width: 1100, height: 900 });
  await page.goto(url + '/switches/' + a1, { waitUntil: 'networkidle' });
  await page.getByRole('tab', { name: 'Drift' }).click();
  await page.getByRole('button', { name: 'Sync now' }).click();
  const dlg = page.getByRole('dialog');
  await dlg.getByRole('button', { name: 'Sync now' }).click();
  await dlg.getByText('Safety warnings').waitFor({ timeout: 60000 });
  await page.waitForTimeout(500);
  await shot(page, 'sync-warning.png');
  await dlg.getByRole('button', { name: 'Cancel' }).click();
}
await browser.close();
