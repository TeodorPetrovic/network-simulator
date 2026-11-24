import fs from 'fs';
import path from 'path';
import { createRequire } from 'module';
const require = createRequire('/home/teodor/projects/learn-core/node_modules/');
const { chromium } = require('playwright-core');

const url = process.env.V12P1_URL || 'http://127.0.0.1:3095';
const ovs1 = process.env.V12P1_OVS1 || '';
const imgDir = process.env.V12P1_IMG || path.resolve('img');
const chrome = '/home/teodor/.cache/ms-playwright/chromium-1248/chrome-linux64/chrome';
fs.mkdirSync(imgDir, { recursive: true });

async function shot(page, name) {
  const dest = path.join(imgDir, name);
  await page.screenshot({ path: dest, type: 'png' });
  const size = fs.statSync(dest).size;
  console.log('shot', name, size);
  if (size >= 300000) {
    await page.screenshot({ path: dest, type: 'png', scale: 'css' });
    console.log('reshot', name, fs.statSync(dest).size);
  }
}

const browser = await chromium.launch({ executablePath: chrome });
const page = await browser.newPage({ viewport: { width: 1100, height: 700 } });
page.setDefaultTimeout(25000);

await page.goto(url + '/switches', { waitUntil: 'networkidle' });
await page.getByRole('button', { name: 'Add switch' }).click();
await page.getByLabel('Connection').click();
await page.getByRole('option', { name: /Over the network/ }).click();
await page.getByLabel('Name').click();
await page.getByLabel('Name').fill('OVS2');
await page.getByLabel('IP address').fill('10.0.0.252');
await page.getByLabel('Bridge').fill('main-net');
await page.waitForTimeout(400);
await shot(page, 'add-switch.png');
await page.getByRole('button', { name: 'Cancel' }).click();

await page.goto(url + '/switches', { waitUntil: 'networkidle' });
await page.waitForTimeout(500);
await shot(page, 'switches.png');

await page.goto(url + '/settings', { waitUntil: 'networkidle' });
const cidr = page.getByPlaceholder(/CIDR/i);
await cidr.fill('10.0.0.0/24');
await cidr.blur();
await page.getByText('10.0.0.0/24').first().waitFor();
await page.waitForTimeout(400);
await page.getByRole('button', { name: 'Scan network now' }).click();
await page.getByText(/Scanning/).first().waitFor({ timeout: 8000 }).catch(() => {});
await page.getByRole('button', { name: 'Scan network now' }).waitFor({ timeout: 90000 });
await page.getByText(/OVSDB OK/).first().waitFor({ timeout: 10000 }).catch(() => {});
await page.waitForTimeout(400);
await shot(page, 'discovery.png');

if (ovs1) {
  await page.goto(url + '/switches/' + ovs1, { waitUntil: 'networkidle' });
  await page.getByRole('tab', { name: 'Flows' }).click();
  await page.getByRole('button', { name: /Import \/ Export/ }).click();
  await page.getByRole('menuitem', { name: 'Import JSON' }).click();
  await page.getByRole('dialog').getByText('Load an OpenFlow bundle').waitFor();
  await page.getByRole('menuitem', { name: 'Export JSON' }).waitFor({ state: 'hidden' }).catch(() => {});
  await page.waitForTimeout(400);
  await shot(page, 'import-json.png');
} else {
  throw new Error('V12P1_OVS1 missing');
}

await browser.close();
console.log('OK screenshots');
