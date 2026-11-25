// Flowdeck UI actions and screenshots shared by the walkthroughs. Every action is a real click.
import fs from 'fs';
import path from 'path';
import { openUi, sleep } from './lab.mjs';

export class Ui {
  static async open(lab, imgDir, opts = {}) {
    const ui = new Ui();
    ui.lab = lab;
    ui.img = imgDir;
    fs.mkdirSync(imgDir, { recursive: true });
    Object.assign(ui, await openUi(lab.flowdeckUrl, opts));
    return ui;
  }
  close() { return this.browser.close(); }

  async goto(p) {
    await this.page.goto(this.base + p, { waitUntil: 'networkidle' });
    await sleep(700);
  }
  /** Open a switch page through the left menu entry, then one of its tabs. */
  async tab(name, tab) {
    await this.goto('/switches/' + await this.lab.switchId(name));
    if (tab) await this.page.getByRole('tab', { name: tab }).click();
    await sleep(1200);
  }
  dialog() { return this.page.getByRole('dialog').last(); }
  button(name, scope = this.page) { return scope.getByRole('button', { name, exact: true }); }
  async choose(trigger, option) {
    await trigger.click();
    await this.page.getByRole('option', { name: option, exact: true }).click();
    await sleep(200);
  }
  async closed() { await this.page.getByRole('dialog').waitFor({ state: 'hidden' }); await sleep(500); }

  // ---------- screenshots ----------
  async quiet() {
    await this.page.addStyleTag({ content: '[data-sonner-toaster]{display:none!important}' });
    await this.page.mouse.move(0, 0);
    await sleep(350);
  }
  /** The page without the sidebar, down to the bottom of `until` (or `height` px). */
  async shot(name, { until, right, height, sidebar = false } = {}) {
    await this.quiet();
    const vp = this.page.viewportSize();
    const main = await this.page.locator('main').first().boundingBox();
    const x = sidebar ? 0 : Math.floor(main.x);
    let h = height ?? vp.height;
    if (until) {
      const box = await until.boundingBox();
      h = Math.min(vp.height, Math.ceil(box.y + box.height + 14));
    }
    let end = vp.width;
    if (right) {
      const box = await right.boundingBox();
      end = Math.min(vp.width, Math.ceil(box.x + box.width + 6));
    }
    await this.page.screenshot({ path: path.join(this.img, name + '.png'), clip: { x, y: 0, width: end - x, height: h } });
    console.log('shot', name);
  }
  async shotEl(name, locator) {
    await this.quiet();
    await locator.screenshot({ path: path.join(this.img, name + '.png') });
    console.log('shot', name);
  }
  /** Part of a long dialog, from `top` to `bottom`, with the window grown so nothing scrolls. */
  async shotRange(name, dialog, top, bottom, height = 2400) {
    const vp = this.page.viewportSize();
    await this.page.setViewportSize({ width: vp.width, height });
    await sleep(500);
    await bottom.scrollIntoViewIfNeeded();
    await this.quiet();
    const d = await dialog.boundingBox();
    const a = await top.boundingBox();
    const b = await bottom.boundingBox();
    const clip = { x: d.x, y: a.y - 10, width: d.width, height: b.y + b.height - a.y + 20 };
    await this.page.screenshot({ path: path.join(this.img, name + '.png'), clip });
    console.log('shot', name);
    await this.page.setViewportSize(vp);
    await sleep(300);
  }
  async toast(re) {
    const el = this.page.locator('[data-sonner-toast]').filter({ hasText: re }).first();
    await el.waitFor({ state: 'attached', timeout: 20000 });
    return (await el.textContent()).trim();
  }

  // ---------- switches ----------
  /** One address uses the typed name; several addresses (comma or newline) are named by IP. */
  async addSwitch({ name, addresses }, { shot, cancel = false } = {}) {
    await this.goto('/switches');
    await this.page.getByRole('button', { name: 'Add switch' }).first().click();
    const d = this.dialog();
    await this.choose(d.getByLabel('Connection'), 'Over the network (IP address)');
    await d.getByLabel(/IP address/).fill(addresses.join('\n'));
    if (name) await d.getByLabel('Name').fill(name);
    if (shot) await this.shotEl(shot, d);
    await this.button(cancel ? 'Cancel' : 'Add switch', d).click();
    await this.closed();
  }
  async scan(cidr, { shot } = {}) {
    await this.goto('/settings');
    const box = this.page.getByLabel('Network ranges');
    if (!(await this.page.getByRole('button', { name: `Remove ${cidr}` }).count())) {
      await box.fill(cidr);
      await box.press('Enter');
      await this.page.getByRole('button', { name: `Remove ${cidr}` }).waitFor();
    }
    await this.button('Scan network now').click();
    await this.button('Scan network now').waitFor({ timeout: 90000 });
    await this.page.getByText(/OVSDB OK/).first().waitFor({ timeout: 30000 });
    const results = this.page.locator('[aria-live=polite]').first();
    if (shot) await this.shot(shot, { until: results });
    return (await results.innerText()).trim();
  }
  async autoScanOff({ shot } = {}) {
    await this.goto('/settings');
    const sw = this.page.getByRole('switch', { name: 'Enable automatic network discovery' });
    if ((await sw.getAttribute('aria-checked')) === 'true') await sw.click();
    await sleep(800);
    if (shot) await this.shot(shot, { until: this.button('Scan network now') });
  }
  async rowAction(name, action) {
    await this.page.getByRole('button', { name: `Actions for ${name}`, exact: true }).click();
    await this.page.getByRole('menuitem', { name: action }).click();
    await sleep(400);
  }
  async connect(name) {
    await this.goto('/switches');
    await this.rowAction(name, 'Connect');
    return this.toast(/connect/i);
  }

  // ---------- flows ----------
  /** match: [[field, value]]; actions: [[type, value?]] — exactly what a student fills in. */
  async fillFlow(d, { priority, match = [], actions = [] }) {
    const fields = ['in_port', 'dl_src', 'dl_dst', 'dl_type', 'dl_vlan', 'nw_src', 'nw_dst', 'nw_proto', 'tp_src', 'tp_dst'];
    if (priority !== undefined) await d.getByLabel('Priority').fill(String(priority));
    const used = new Set();
    for (const [field, value] of match) {
      const added = fields.find((f) => !used.has(f));
      await d.getByRole('button', { name: 'Add match' }).click();
      // The new match row is the last select (matches are filled before actions).
      if (added !== field) await this.choose(d.getByRole('combobox').last(), field);
      await d.getByLabel(`${field} value`, { exact: true }).fill(value);
      used.add(field);
    }
    for (const [type, value] of actions) {
      await d.getByRole('button', { name: 'Add action' }).click();
      if (type !== 'output') await this.choose(d.getByRole('combobox').last(), type);
      if (value !== undefined) await d.getByLabel(`${type} value`, { exact: true }).last().fill(value);
    }
  }
  async addFlow(sw, flow, { apply = true, shot } = {}) {
    await this.tab(sw, 'Flows');
    await this.button('Add flow').click();
    const d = this.dialog();
    await this.fillFlow(d, flow);
    const box = d.getByRole('checkbox', { name: 'Apply to switch now' });
    if ((await box.isChecked()) !== apply) await box.click();
    if (shot) await this.shotTall(shot, d);
    await this.button('Save flow', d).click();
    await this.closed();
  }
  /** A dialog with an inner scroll area, captured whole by growing the window. */
  async shotTall(name, d, height = 1500) {
    const vp = this.page.viewportSize();
    await this.page.setViewportSize({ width: vp.width, height });
    await sleep(500);
    await this.shotEl(name, d);
    await this.page.setViewportSize(vp);
    await sleep(300);
  }
  flowRow(priority, text) {
    let row = this.page.locator('tbody tr').filter({ has: this.page.locator('td:first-child', { hasText: new RegExp(`^${priority}$`) }) });
    if (text) row = row.filter({ hasText: text });
    return row;
  }
  async flowMenu(row, item) {
    await row.getByRole('button', { name: /Actions for flow/ }).click();
    if (item) await this.page.getByRole('menuitem', { name: item, exact: true }).click();
    await sleep(400);
  }
  /** The table-miss dialog starts with Apply off; every other flow with it on. */
  async deleteFlow(sw, priority, text, { apply, shot } = {}) {
    await this.tab(sw, 'Flows');
    await this.flowMenu(this.flowRow(priority, text), 'Delete');
    const d = this.dialog();
    const box = d.getByRole('checkbox', { name: 'Apply to switch now' });
    const checked = (await box.getAttribute('aria-checked')) === 'true';
    if (apply !== undefined && checked !== apply) await box.click();
    if (shot) await this.shotEl(shot, d);
    await this.button('Delete', d).click();
    await this.closed();
    return checked;
  }
  async flowsShot(sw, name) {
    await this.tab(sw, 'Flows');
    await sleep(2500);
    await this.shot(name, { until: this.page.locator('table').first() });
  }

  // ---------- drift / sync ----------
  async drift(sw, { shot } = {}) {
    await this.tab(sw, 'Drift');
    await this.page.getByText('Checking switch state').waitFor({ state: 'hidden' });
    await sleep(1500);
    const counts = {};
    for (const [k, title] of [['missing', 'Missing on switch'], ['extra', 'Extra on switch'], ['differing', 'Differing']]) {
      const text = await this.page.locator('h3', { hasText: title }).innerText();
      counts[k] = Number(/\((\d+)\)/.exec(text)[1]);
    }
    if (shot) await this.shot(shot, { until: this.page.locator('main section').last() });
    return counts;
  }
  /** Drift tab → Sync now → dialog. Returns the dialog locator (still open). */
  async openSync(sw) {
    await this.tab(sw, 'Drift');
    await sleep(1500);
    await this.button('Sync now').first().click();
    await sleep(600);
    return this.dialog();
  }
  async setRollback(d, seconds) {
    const box = d.getByRole('checkbox', { name: 'Auto-rollback unless confirmed' });
    if (!(await box.isChecked())) await box.click();
    await d.getByLabel('Rollback seconds').fill(String(seconds));
    // A long list of changes scrolls; show its end, where the rollback choice is.
    await d.locator('.overflow-y-auto').evaluate((el) => { el.scrollTop = el.scrollHeight; }).catch(() => {});
  }

  // ---------- JSON ----------
  async openImport(sw) {
    await this.tab(sw, 'Flows');
    await this.page.getByRole('button', { name: /Import \/ Export/ }).click();
    await this.page.getByRole('menuitem', { name: 'Import JSON' }).click();
    await this.dialog().getByText('Load an OpenFlow bundle').waitFor();
    return this.dialog();
  }
  /** `file` is picked on the computer; `text` is pasted into the Bundle box (WEBTERM). */
  async importJson(sw, { file, text }, { replace = false, apply = false, shot, shotMode } = {}) {
    const d = await this.openImport(sw);
    if (file) await d.getByLabel('JSON file').setInputFiles(file);
    else await d.getByLabel('Bundle', { exact: true }).fill(text);
    await sleep(400);
    if (replace) await d.getByRole('radio', { name: /Replace/ }).click();
    if (apply) await d.getByRole('checkbox', { name: 'Apply to switch immediately' }).click();
    if (shot) await this.shotTall(shot, d, 1100);
    // Only the choices below a long bundle.
    if (shotMode) await this.shotRange(shotMode, d, d.locator('legend', { hasText: 'Mode' }), this.button('Import', d));
    await this.button('Import', d).click();
    const message = await this.toast(/Imported/);
    await this.closed();
    return message;
  }
  async exportJson(sw, dest) {
    await this.tab(sw, 'Flows');
    await this.page.getByRole('button', { name: /Import \/ Export/ }).click();
    const wait = this.page.waitForEvent('download');
    await this.page.getByRole('menuitem', { name: 'Export JSON' }).click();
    const download = await wait;
    await download.saveAs(dest);
    return download.suggestedFilename();
  }

  // ---------- ports ----------
  async port(sw, port, state, { shot } = {}) {
    await this.tab(sw, 'Ports');
    const row = this.page.locator('tbody tr').filter({ has: this.page.locator('td:first-child', { hasText: new RegExp(`^${port}$`) }) });
    await this.button(state, row).click();
    await this.toast(new RegExp(`${port} ${state.toLowerCase()}`));
    await sleep(1500);
    if (shot) await this.shot(shot, { until: this.page.locator('table').first(), right: this.page.locator('th', { hasText: /^RSTP$/ }) });
  }

  // ---------- trace ----------
  async trace(sw, { inPort, preset, fields = {} }, { shot } = {}) {
    await this.tab(sw, 'Trace');
    await this.choose(this.page.getByRole('combobox').first(), inPort);
    if (preset) await this.button(preset).click();
    for (const [key, value] of Object.entries(fields)) await this.page.locator(`#trace-${key}`).fill(value);
    await this.button('Run trace').click();
    const result = this.page.getByText('Trace result').locator('xpath=ancestor::*[@data-slot="card"][1]');
    await result.waitFor();
    if (shot) await this.shotEl(shot, result);
    return (await result.innerText()).trim();
  }

  // ---------- slices ----------
  async slices(sw) {
    await this.goto('/slices');
    const trigger = this.page.locator('#slice-switch');
    if (!(await trigger.innerText()).trim().startsWith(sw)) await this.choose(trigger, sw);
    await this.page.getByText('Loading slices').waitFor({ state: 'hidden' });
    await sleep(1200);
  }
  async preset(label) {
    await this.button('Presets').click();
    await this.page.getByRole('menuitem', { name: label, exact: true }).click();
    await sleep(400);
  }
  async editSlice(name) {
    await this.page.getByRole('button', { name: `Actions for ${name}`, exact: true }).click();
    await this.page.getByRole('menuitem', { name: 'Edit', exact: true }).click();
    await sleep(500);
    return this.dialog();
  }
  async saveSlices() {
    const answer = this.page.waitForResponse((r) => r.url().endsWith('/slices') && r.request().method() === 'PUT');
    await this.button('Save').click();
    const response = await answer;
    if (!response.ok()) throw new Error(`Save slices: ${response.status()} ${await response.text()}`);
    const message = await this.toast(/Imported/);
    await sleep(2500);
    return message;
  }
}
