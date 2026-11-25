// Shared harness for the Vežba 12 / 14 walkthroughs: a real gns3-server (2.2), telnet consoles
// and the Flowdeck web UI driven by playwright.
//
//   gns3server --config <scratch.conf>          # needs docker and ubridge
//   GNS3=http://127.0.0.1:3180 node ../../vezba-12/test/walkthrough.mjs
import fs from 'fs';
import net from 'net';
import path from 'path';
import { fileURLToPath } from 'url';
import { createRequire } from 'module';
const require = createRequire('/home/teodor/projects/learn-core/node_modules/');
const { chromium } = require('playwright-core');

export const GNS3 = (process.env.GNS3 || 'http://127.0.0.1:3180').replace(/\/$/, '');
export const GNS3_DIR = path.join(path.dirname(fileURLToPath(import.meta.url)), '..');
const CHROME = process.env.CHROME || '/home/teodor/.cache/ms-playwright/chromium-1248/chrome-linux64/chrome';

export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function http(method, url, body, raw) {
  const res = await fetch(url, {
    method,
    headers: { 'Content-Type': raw ? 'application/octet-stream' : 'application/json' },
    body: raw ?? (body === undefined ? undefined : JSON.stringify(body)),
  });
  const text = await res.text();
  if (!res.ok) throw new Error(`${method} ${url}: ${res.status} ${text.slice(0, 600)}`);
  try { return JSON.parse(text); } catch { return text; }
}
export const gns3 = (method, p, body, raw) => http(method, `${GNS3}/v2${p}`, body, raw);

// ---------- telnet console ----------
function stripTelnet(buf) {
  const out = [];
  for (let i = 0; i < buf.length; ) {
    if (buf[i] !== 255) { out.push(buf[i++]); continue; }
    i += i + 1 < buf.length && buf[i + 1] >= 251 && buf[i + 1] <= 254 ? 3 : 2;
  }
  return Buffer.from(out).toString('utf8').replace(/\x1b\[[0-9;?]*[A-Za-z]/g, '').replace(/\r/g, '');
}

export class Console {
  constructor(port) { this.port = port; this.buf = Buffer.alloc(0); }
  async open() {
    this.sock = net.createConnection({ host: '127.0.0.1', port: this.port });
    this.sock.on('data', (d) => { this.buf = Buffer.concat([this.buf, d]); });
    this.sock.on('error', () => {});
    await new Promise((ok, fail) => { this.sock.once('connect', ok); this.sock.once('error', fail); });
    await sleep(400);
    return this;
  }
  text() { return stripTelnet(this.buf); }
  send(s) { this.sock.write(s); }
  async waitFor(re, timeout = 60000) {
    const end = Date.now() + timeout;
    while (!re.test(this.text())) {
      if (Date.now() > end) throw new Error(`console ${this.port}: timeout ${re}\n${this.text().slice(-800)}`);
      await sleep(150);
    }
  }
  /** Type lines (as a paste) and wait until the shell has run them all. Returns the raw transcript. */
  async paste(block, timeout = 90000) {
    const tag = Math.random().toString(36).slice(2, 8);
    this.buf = Buffer.alloc(0);
    for (const line of block.replace(/\n$/, '').split('\n')) { this.send(line + '\n'); await sleep(150); }
    this.send(`echo DO""NE-${tag}\n`);
    await this.waitFor(new RegExp(`\\nDONE-${tag}`), timeout);
    return this.text();
  }
  /** Run one command line, return only its output. */
  async run(cmd, timeout = 90000) {
    const tag = Math.random().toString(36).slice(2, 8);
    this.buf = Buffer.alloc(0);
    this.send(`echo BE""G-${tag}; ${cmd}; echo; echo FI""N-${tag}\n`);
    await this.waitFor(new RegExp(`\\nFIN-${tag}`), timeout);
    const t = this.text();
    return t.slice(t.indexOf(`\nBEG-${tag}\n`) + tag.length + 6, t.lastIndexOf(`\nFIN-${tag}`)).replace(/\n+$/, '');
  }
  /** Start a foreground command (continuous ping); stop() sends Ctrl-C and returns its output. */
  async start(cmd) {
    const tag = Math.random().toString(36).slice(2, 8);
    this.buf = Buffer.alloc(0);
    this.send(`echo BE""G-${tag}; ${cmd}\n`);
    await this.waitFor(new RegExp(`\\nBEG-${tag}`), 10000);
    return {
      peek: () => this.text().split(`\nBEG-${tag}\n`)[1] ?? '',
      stop: async () => {
        this.send('\x03');
        await sleep(800);
        const out = this.text().split(`\nBEG-${tag}\n`)[1] ?? '';
        await this.run('true');
        return out;
      },
    };
  }
  close() { this.sock?.destroy(); }
}

// ---------- GNS3 project ----------
export class Lab {
  constructor(stateFile) { this.stateFile = stateFile; this.consoles = new Map(); }
  /** Import a portable project and start every node, like the student does. */
  async create(projectFile) {
    const id = crypto.randomUUID();
    const name = `walk-${path.basename(projectFile, '.gns3project')}-${id.slice(0, 6)}`;
    await gns3('POST', `/projects/${id}/import?name=${name}`, undefined, fs.readFileSync(projectFile));
    await gns3('POST', `/projects/${id}/open`, {});
    this.id = id;
    fs.writeFileSync(this.stateFile, JSON.stringify({ id }));
    for (const n of await gns3('GET', `/projects/${id}/nodes`)) {
      await gns3('POST', `/projects/${id}/nodes/${n.node_id}/start`, {});
    }
    await sleep(8000);
    await this.load();
  }
  async load() {
    this.id ??= JSON.parse(fs.readFileSync(this.stateFile, 'utf8')).id;
    this.nodes = Object.fromEntries((await gns3('GET', `/projects/${this.id}/nodes`)).map((n) => [n.name, n]));
    return this;
  }
  async con(name) {
    if (!this.consoles.has(name)) this.consoles.set(name, await new Console(this.nodes[name].console).open());
    return this.consoles.get(name);
  }
  async sh(name, cmd, timeout) { return (await this.con(name)).run(cmd, timeout); }
  async pasteBlock(exercise, node) {
    const block = fs.readFileSync(path.join(GNS3_DIR, 'komande', exercise, `${node}.sh`), 'utf8');
    return (await this.con(node)).paste(block);
  }
  /** Unblock the cable the project ships blocked ("right click > Reset all filters"). */
  async resetFilters() {
    let n = 0;
    for (const link of await gns3('GET', `/projects/${this.id}/links`)) {
      if (!link.suspend && !Object.keys(link.filters || {}).length) continue;
      await gns3('PUT', `/projects/${this.id}/links/${link.link_id}`, { suspend: false, filters: {} });
      n++;
    }
    return n;
  }
  get flowdeckUrl() { return `http://127.0.0.1:${this.nodes.FLOWDECK.console}`; }
  async api(method, p, body) { return http(method, `${this.flowdeckUrl}/api/v1${p}`, body); }
  async switchId(name) {
    const s = (await this.api('GET', '/switches')).find((x) => x.name === name);
    if (!s) throw new Error(`no switch ${name}`);
    return s.id;
  }
  async destroy() {
    this.closeConsoles();
    await gns3('POST', `/projects/${this.id}/close`, {});
    await gns3('DELETE', `/projects/${this.id}`);
    fs.rmSync(this.stateFile, { force: true });
  }
  closeConsoles() { for (const c of this.consoles.values()) c.close(); this.consoles.clear(); }
}

// ---------- browser ----------
export async function openUi(base, { width = 1180, height = 760 } = {}) {
  const browser = await chromium.launch({ executablePath: CHROME });
  const context = await browser.newContext({ viewport: { width, height }, acceptDownloads: true });
  await context.addInitScript(() => { try { localStorage.setItem('theme', 'light'); } catch {} });
  const page = await context.newPage();
  page.setDefaultTimeout(30000);
  return { browser, context, page, base };
}

// ---------- results ----------
export class Report {
  constructor(file) {
    this.file = file;
    this.data = fs.existsSync(file) ? JSON.parse(fs.readFileSync(file, 'utf8')) : { out: {}, checks: {} };
    this.failed = 0;
  }
  out(key, value) { this.data.out[key] = value; this.save(); console.log(`--- ${key}\n${value}`); }
  check(name, ok, detail = '') {
    this.data.checks[name] = Boolean(ok);
    if (!ok) this.failed++;
    console.log(`${ok ? 'PASS' : 'FAIL'}  ${name}${ok ? '' : `  -> ${String(detail).slice(-700)}`}`);
    this.save();
  }
  save() { fs.writeFileSync(this.file, JSON.stringify(this.data, null, 2) + '\n'); }
}
