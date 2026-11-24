// Flowdeck UI screenshots for Vežba 13. Usage: node screenshots.mjs <step> [switchId] [file]
//   add-switch   Switches → Add switch dialog (Over the network, OVS-CORE)
//   discovery    Settings → Automatic discovery after "Scan network now" on 10.17.0.0/24
//   switches     Switches list
//   import       open Flows → Import / Export → Import JSON, choose file, Replace, apply, screenshot
//   tab <name>   screenshot of the switch tab (Flows, Meters, Groups) as it is now
import fs from 'fs';
import path from 'path';
import { createRequire } from 'module';
const require = createRequire('/home/teodor/projects/learn-core/node_modules/');
const { chromium } = require('playwright-core');

const [step, sid, arg] = process.argv.slice(2);
const url = process.env.V13_URL || 'http://127.0.0.1:3195';
const imgDir = process.env.V13_IMG || path.resolve('../img');
const chrome = '/home/teodor/.cache/ms-playwright/chromium-1248/chrome-linux64/chrome';
fs.mkdirSync(imgDir, { recursive: true });

async function shot(page, name) {
  const dest = path.join(imgDir, name);
  await page.screenshot({ path: dest, type: 'png' });
  console.log('shot', name, fs.statSync(dest).size);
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
  await page.getByLabel('IP address').fill('10.17.0.252');
  await page.getByLabel('Bridge').fill('main-net');
  await page.waitForTimeout(400);
  await shot(page, 'add-switch.png');
  await page.getByRole('button', { name: 'Cancel' }).click();
} else if (step === 'discovery') {
  await page.goto(url + '/settings', { waitUntil: 'networkidle' });
  const cidr = page.getByPlaceholder(/CIDR/i);
  await cidr.fill('10.17.0.0/24');
  await cidr.blur();
  await page.getByText('10.17.0.0/24').first().waitFor();
  await page.waitForTimeout(400);
  await page.getByRole('button', { name: 'Scan network now' }).click();
  await page.getByText(/Scanning/).first().waitFor({ timeout: 8000 }).catch(() => {});
  await page.getByRole('button', { name: 'Scan network now' }).waitFor({ timeout: 90000 });
  await page.getByText(/OVSDB OK/).first().waitFor({ timeout: 10000 }).catch(() => {});
  await page.waitForTimeout(400);
  await shot(page, 'discovery.png');
} else if (step === 'switches') {
  await page.goto(url + '/switches', { waitUntil: 'networkidle' });
  await page.waitForTimeout(800);
  await shot(page, 'switches.png');
} else if (step === 'import') {
  // usage: import <switchId> <json file> [screenshot name]  (does the import through the UI)
  await page.goto(url + '/switches/' + sid, { waitUntil: 'networkidle' });
  await page.getByRole('tab', { name: 'Flows' }).click();
  await page.getByRole('button', { name: /Import \/ Export/ }).click();
  await page.getByRole('menuitem', { name: 'Import JSON' }).click();
  const dlg = page.getByRole('dialog');
  await dlg.getByText('Load an OpenFlow bundle').waitFor();
  await dlg.locator('input[type=file]').setInputFiles(arg);
  await dlg.getByLabel(/Replace/).check();
  await dlg.getByRole('checkbox', { name: /Apply to switch immediately/ }).check();
  await page.waitForTimeout(500);
  if (process.argv[5]) await shot(page, process.argv[5]);
  await dlg.getByRole('button', { name: 'Import', exact: true }).click();
  await dlg.waitFor({ state: 'hidden', timeout: 20000 });
  await page.waitForTimeout(800);
  console.log('imported', arg);
} else if (step === 'tab') {
  await page.goto(url + '/switches/' + sid, { waitUntil: 'networkidle' });
  await page.getByRole('tab', { name: arg }).click();
  await page.waitForTimeout(800);
  await shot(page, 'tab-' + arg.toLowerCase() + '.png');
}
await browser.close();
