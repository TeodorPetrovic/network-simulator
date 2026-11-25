// Gradi četiri PDF-a Vežbe 14 iz fragmenata. Pokretanje: node build.mjs
//   ../Vezba-14-zadatak.pdf    samo zadatak (bez uvoda i rešenja)
//   ../Vezba-14-resenje.pdf    zadatak + rešenje
//   ../Vezba-14-kompletno.pdf  uvod + zadatak + rešenje
//   ../Vezba-14-komande.pdf    samo komande po uređaju, po koracima
// Izlazi u rešenju (<pre class="out" data-key=K>) se pune iz test/outputs.json
// (stvarni izlazi run-test.py), nikad ručno.
import fs from 'fs';
import path from 'path';
import { fileURLToPath } from 'url';
import { createRequire } from 'module';
const require = createRequire('/home/teodor/projects/learn-core/node_modules/');
const { chromium } = require('playwright-core');

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.join(here, '..');
const rd = (p) => fs.readFileSync(path.join(root, p), 'utf8');
const css = fs.readFileSync(path.join(here, 'style.css'), 'utf8');
const outputs = JSON.parse(rd('test/outputs.json')).outputs;

// Font u pre blokovima se nikad ne smanjuje: preduga linija je greška u fragmentu
// (duge komande se prelamaju znakom \ na kraju reda). Izlazi se prelamaju na razmaku.
const CH = 0.602, AVAIL_PT = 492, FONT_PT = 7.5, MAX_CHARS = Math.floor(AVAIL_PT / (CH * FONT_PT));
const unesc = (t) => t.replace(/&lt;/g, '<').replace(/&gt;/g, '>').replace(/&amp;/g, '&').replace(/&quot;/g, '"');
const esc = (t) => t.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
function checkPre(html, name) {
  for (const [, body] of html.matchAll(/<pre[^>]*>([\s\S]*?)<\/pre>/g)) {
    for (const line of unesc(body.replace(/<[^>]+>/g, '')).split('\n')) {
      if (line.length > MAX_CHARS) throw new Error(`${name}: linija duža od ${MAX_CHARS} znakova (${line.length}): ${line}`);
    }
  }
}
function wrapOut(text) {
  const out = [];
  for (const line of text.split('\n')) {
    let l = line;
    let first = true;
    while (l.length > MAX_CHARS - 2) {
      const lim = first ? MAX_CHARS - 2 : MAX_CHARS - 4;
      let cut = Math.max(l.lastIndexOf(', ', lim), l.lastIndexOf(' ', lim));
      if (cut < 20) cut = lim;
      out.push((first ? '' : '  ') + l.slice(0, cut + 1).trimEnd());
      l = l.slice(cut + 1).trimStart();
      first = false;
    }
    out.push((first ? '' : '  ') + l);
  }
  return out.join('\n');
}
function fill(html) {
  return html.replace(/<pre class="out" data-key="([^"]+)"><\/pre>/g, (_, key) => {
    if (!(key in outputs)) throw new Error('nema izlaza za ključ ' + key);
    return `<pre class="out"><code>${esc(wrapOut(outputs[key]))}</code></pre>`;
  });
}
const strip = (html) => html.replace(/<!--[\s\S]*?-->/g, '');

const cover = `<div class="cover">
<h2>Vežba 14 – Network slicing LAN-a</h2>
<p>Ova vežba prati projekat „Lab 18 – Network slicing of an enterprise LAN (Flowdeck)“: firmska mreža sa dva pristupna Open vSwitch switch-a (OVS-ACC1 i OVS-ACC2), jezgrom (OVS-CORE), serverskom zonom (WEB, DB, NVR, PBX), čvorom EXT koji glumi internet, korisnicima ADMIN, STAFF1/2, GUEST1, IOT-CAM1 i PHONE1 i čvorom FLOWDECK (controller). Switch-evi su na početku nepodešeni i svako vidi svakoga. Prvo se prave bridge-evi <code>main-net</code> i povezuje Flowdeck, zatim se rade tri scenarija: MGMT odvojen od korisnika, GUEST izolovan i ograničen i IOT/VOICE klase usluge sa Safe Sync-om. Svaki scenarij se radi naredbama <code>ovs-ofctl</code> na switch-evima i kroz Flowdeck (uvoz JSON-a sa <code>slices</code> i stranica Slices). Pre zadatka sledi uvod: šta je slice u LAN-u, nove OpenFlow naredbe i Flowdeck.</p>
${fs.readFileSync(path.join(here, 'intro.frag.html'), 'utf8')}
</div>`;

const task = strip(rd('task/zadatak.frag.html') + '\n' + rd('task/scenariji-zadatak.frag.html'));
const solRaw = rd('task/resenje.frag.html') + '\n' + rd('task/scenariji-resenje.frag.html');
const sol = fill(strip(solRaw));

// ---- komande po uređaju (samo <pre data-dev>, redom po koracima) ----
const DEV = { 'ovs-acc1': 'OVS-ACC1', 'ovs-acc2': 'OVS-ACC2', 'ovs-core': 'OVS-CORE', admin: 'ADMIN', staff1: 'STAFF1', staff2: 'STAFF2',
  guest1: 'GUEST1', 'iot-cam1': 'IOT-CAM1', phone1: 'PHONE1', web: 'WEB', db: 'DB', nvr: 'NVR', pbx: 'PBX', ext: 'EXT', flowdeck: 'FLOWDECK' };
let commandsHtml = '<h2>Vežba 14 – Komande po koracima</h2>\n<p>Ovde su samo komande iz rešenja, redom, po uređaju. Uzastopne naredbe istog uređaja su u jednom bloku. Izlazi i objašnjenja su u rešenju. Koraci u Flowdeck-u (Add switch, scan, uvoz JSON-a, stranica Slices) rade se u pregledaču i nisu komande; JSON datoteke su u direktorijumu <code>json/</code>.</p>\n';
const items = [];
for (const m of strip(solRaw).matchAll(/<h3[^>]*>[\s\S]*?<\/h3>|<h4[^>]*>[\s\S]*?<\/h4>|<pre data-dev="([^"]+)"(?: data-rc="[^"]*")?><code>([\s\S]*?)<\/code><\/pre>/g)) {
  const t = m[0];
  if (t.startsWith('<h3') || t.startsWith('<h4')) items.push({ h: t.replace(/<h(3|4)/, '<h$1 class="ph"') });
  else {
    const label = m[1].split(' ').map((d) => DEV[d] || d).join(' i ');
    const last = items[items.length - 1];
    if (last && last.cmds && last.label === label) last.cmds.push(m[2]);
    else items.push({ label, cmds: [m[2]] });
  }
}
for (const it of items) {
  if (it.h) commandsHtml += it.h + '\n';
  else commandsHtml += `<p><strong>${it.label}</strong></p>\n<pre><code>${it.cmds.join('\n')}</code></pre>\n`;
}

const docs = {
  'Vezba-14-komande.pdf': [commandsHtml],
  'Vezba-14-zadatak.pdf': [task],
  'Vezba-14-resenje.pdf': [task, sol],
  'Vezba-14-kompletno.pdf': [cover, task, sol],
};

const browser = await chromium.launch({ executablePath: '/home/teodor/.cache/ms-playwright/chromium-1248/chrome-linux64/chrome' });
for (const [file, parts] of Object.entries(docs)) {
  let body = parts.map((p) => (p === cover ? p : `<section class="page">${p}</section>`)).join('\n');
  let fig = 0;
  body = body.replace(/(<p class="caption">Slika)\s*\d*\.?\s*/g, (_, pre) => `${pre} ${++fig}. `);
  body = body.replace(/src="img\/([^"]+)"/g, (_, name) => {
    const b64 = fs.readFileSync(path.join(root, 'img', name)).toString('base64');
    return `src="data:image/png;base64,${b64}"`;
  });
  checkPre(body, file);
  const html = `<!doctype html><html lang="sr"><head><meta charset="utf-8"><title>Vežba 14</title><style>${css}</style></head><body>${body}</body></html>`;
  fs.writeFileSync(path.join(here, 'build.html'), html);
  const page = await browser.newPage();
  await page.setContent(html, { waitUntil: 'load' });
  await page.pdf({
    path: path.join(root, file),
    format: 'Letter', printBackground: true, preferCSSPageSize: true,
    displayHeaderFooter: true,
    headerTemplate: '<div style="font-size:7pt;font-family:DejaVu Sans;color:#777;width:100%;padding:0 0.7in;text-align:right">Vežba 14</div>',
    footerTemplate: '<div style="font-size:8pt;font-family:DejaVu Sans;color:#777;width:100%;text-align:center"><span class="pageNumber"></span> / <span class="totalPages"></span></div>',
  });
  await page.close();
  console.log('OK', file);
}
await browser.close();
