// Gradi četiri PDF-a Vežbe 12 iz fragmenata. Pokretanje: node build.mjs
//   ../Vezba-12-zadatak.pdf    samo zadatak (bez uvoda i rešenja)
//   ../Vezba-12-resenje.pdf    zadatak + rešenje
//   ../Vezba-12-kompletno.pdf  uvod + zadatak + rešenje
//   ../Vezba-12-komande.pdf    samo komande po koracima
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

// Font u pre blokovima se nikad ne smanjuje: preduga linija je greška u fragmentu
// (duge komande se prelamaju znakom \ na kraju reda).
const CH = 0.602, AVAIL_PT = 492, FONT_PT = 7.5, MAX_CHARS = Math.floor(AVAIL_PT / (CH * FONT_PT));
function checkPre(html, name) {
  for (const [, body] of html.matchAll(/<pre[^>]*>([\s\S]*?)<\/pre>/g)) {
    const text = body.replace(/<[^>]+>/g, '').replace(/&lt;/g, '<').replace(/&gt;/g, '>').replace(/&amp;/g, '&').replace(/&quot;/g, '"');
    for (const line of text.split('\n')) {
      if (line.length > MAX_CHARS) throw new Error(`${name}: linija duža od ${MAX_CHARS} znakova (${line.length}): ${line}`);
    }
  }
}

const cover = `<div class="cover">
<h2>Vežba 12 – Flowdeck i OpenFlow</h2>
<p>Ova vežba ima pripremu i tri OpenFlow scenarija. Dat je laboratorijski projekat sa tri Open vSwitch čvora u trouglu, hostovima PC1, PC2, WEB i DB, i čvorom FLOWDECK (controller u labu). Hostovi već imaju adrese i servise; switch-evi su na početku nepodešeni. Prvo se pravi bridge <code>main-net</code>, uključuje RSTP, povezuje Flowdeck i uvežbava JSON bundle, zatim se na OVS1 (i gde treba na OVS2/OVS3) pišu tokovi, metri i grupe. Scenariji se rade ili naredbama <code>ovs-ofctl</code> na switchu, ili kroz Flowdeck (editor / uvoz JSON-a). Pre zadatka sledi uvod.</p>
${fs.readFileSync(path.join(here, 'intro.frag.html'), 'utf8')}
</div>`;

const task = rd('task/zadatak.frag.html') + '\n' + rd('task/scenariji-zadatak.frag.html');
const sol = rd('task/resenje.frag.html') + '\n' + rd('task/scenariji-resenje.frag.html');

const unesc = (t) => t.replace(/&lt;/g, '<').replace(/&gt;/g, '>').replace(/&amp;/g, '&');
const esc = (t) => t.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
let commandsHtml = '<h2>Vežba 12 – Komande po koracima</h2>\n<p>Ovde su samo komande iz rešenja, redom, po uređaju. Uzastopne naredbe istog uređaja su u jednom bloku. Izlazi i objašnjenja su u rešenju. Scenariji se mogu uraditi i uvozom JSON bundle-a u Flowdeck; te datoteke su navedene uz rešenje.</p>\n';
const items = [];
let curLabel = null;
const addCmd = (label, text) => {
  const last = items[items.length - 1];
  if (last && last.cmds && last.label === label) last.cmds.push(text);
  else items.push({ label, cmds: [text] });
};
for (const m of sol.matchAll(/<h3[^>]*>[\s\S]*?<\/h3>|<p(?:\s[^>]*)?>[\s\S]*?<\/p>|<pre class="out"[^>]*>[\s\S]*?<\/pre>|<pre([^>]*)><code>([\s\S]*?)<\/code><\/pre>/g)) {
  const t = m[0];
  if (t.startsWith('<h3')) { items.push({ h: t.replace(/<h3/, '<h3 class="ph"') }); curLabel = null; }
  else if (t.startsWith('<p>') || t.startsWith('<p ')) {
    const sm = /<(?:strong|b)>([^<]*)<\/(?:strong|b)>/.exec(t);
    if (sm) curLabel = sm[1];
  } else if (t.startsWith('<pre class="out"')) {
    continue;
  } else {
    const dm = /data-dev="([^"]*)"/.exec(m[1] || '');
    const body = m[2] || '';
    const trimmed = unesc(body).trim();
    if (trimmed.startsWith('{')) continue;
    const DEV = { ovs1: 'OVS1', ovs2: 'OVS2', ovs3: 'OVS3', pc1: 'PC1', pc2: 'PC2', web: 'WEB', db: 'DB', flowdeck: 'FLOWDECK', curl: 'FLOWDECK' };
    if (dm) curLabel = dm[1].split(' ').map((d) => DEV[d] || d).join(' i ');
    else if (trimmed.startsWith('curl')) curLabel = 'FLOWDECK';
    addCmd(curLabel, body);
  }
}
for (const it of items) {
  if (it.h) commandsHtml += it.h + '\n';
  else if (it.cmds && it.cmds.some((c) => String(c).trim())) {
    commandsHtml += (it.label ? `<p><strong>${it.label}</strong></p>\n` : '') + `<pre><code>${it.cmds.join('\n')}</code></pre>\n`;
  }
}
const docs = {
  'Vezba-12-komande.pdf': [commandsHtml],
  'Vezba-12-zadatak.pdf': [task],
  'Vezba-12-resenje.pdf': [task, sol],
  'Vezba-12-kompletno.pdf': [cover, task, sol],
};

const browser = await chromium.launch({ executablePath: '/home/teodor/.cache/ms-playwright/chromium-1248/chrome-linux64/chrome' });
for (const [file, parts] of Object.entries(docs)) {
  let body = parts.map((p) => (p === cover ? p : `<section class="page">${p}</section>`)).join('\n');
  let fig = 0;
  body = body.replace(/(<p class="caption">Slika)\s*\d*\.?\s*/g, (_, pre) => `${pre} ${++fig}. `);
  body = body.replace(/src="img\/([^"]+)"/g, (_, name) => {
    const p = path.join(root, 'img', name);
    const b64 = fs.readFileSync(p).toString('base64');
    return `src="data:image/png;base64,${b64}"`;
  });
  checkPre(body, file);
  const html = `<!doctype html><html lang="sr"><head><meta charset="utf-8"><title>Vežba 12</title><style>${css}</style></head><body>${body}</body></html>`;
  fs.writeFileSync(path.join(here, 'build.html'), html);
  const page = await browser.newPage();
  await page.setContent(html, { waitUntil: 'load' });
  await page.pdf({
    path: path.join(root, file),
    format: 'Letter', printBackground: true, preferCSSPageSize: true,
    displayHeaderFooter: true,
    headerTemplate: '<div style="font-size:7pt;font-family:DejaVu Sans;color:#777;width:100%;padding:0 0.7in;text-align:right">Vežba 12</div>',
    footerTemplate: '<div style="font-size:8pt;font-family:DejaVu Sans;color:#777;width:100%;text-align:center"><span class="pageNumber"></span> / <span class="totalPages"></span></div>',
  });
  await page.close();
  console.log('OK', file);
}
await browser.close();
