// Gradi tri PDF-a Vežbe 11 iz fragmenata. Pokretanje: node build.mjs
//   ../Vezba-11-zadatak.pdf    samo zadatak (bez uvoda i rešenja)
//   ../Vezba-11-resenje.pdf    zadatak + rešenje
//   ../Vezba-11-kompletno.pdf  uvod + zadatak + rešenje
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
<h2>Vežba 11 – Spine-leaf fabrika: eBGP, emulirani MLAG i LACP</h2>
<p>Ova vežba ima jedan zadatak. Dat je data-centar u obliku spine-leaf fabrike sa deset Docker čvorova u simulatoru: dva spine ruter-a, dva leaf-a (FRR ruter i Open vSwitch svaki), edge FRR ruter GW i dva servera sa LACP bond-om ka oba leaf-a. Čvorovi su na početku nepodešeni: zadatak počinje podešavanjem Open vSwitch-a, FRR rutera (adrese, eBGP), servera i čvora EXT, zatim se proveravaju eBGP, ECMP, LACP, OpenFlow i podrazumevana ruta, a na kraju se mere otkazi. Pre zadatka sledi kratak uvod.</p>
${fs.readFileSync(path.join(here, 'intro.frag.html'), 'utf8')}
</div>`;

const task = rd('task/zadatak.frag.html');
const sol = rd('task/resenje.frag.html');
// Podešavanje (koraci 1-3 rešenja) bez izlaza: komande koje student kuca; u zadatak ulazi samo u PDF "zadatak"
// (rešenje ih ima ionako), pa nema dupliranja.
const cfgStart = sol.indexOf('<h3>Korak 1');
const cfgEnd = sol.indexOf('<h3>Korak 4');
const setup = '<h2 class="ph">Komande za podešavanje (koraci 1-3)</h2>\n' + sol.slice(cfgStart, cfgEnd).replace(/<h3>Korak (\d) –/g, '<h3>Podešavanje $1 –');
// Svi koraci: samo komande, redom. Za vtysh izlaze komanda je prva linija transkripta ("CVOR# show ...").
const unesc = (t) => t.replace(/&lt;/g, '<').replace(/&gt;/g, '>').replace(/&amp;/g, '&');
let commandsHtml = '<h2>Vežba 11 – Komande po koracima</h2>\n<p>Ovde su samo komande iz rešenja, redom. FRR čvorovi su već u vtysh-u (komande se kucaju bez <code>vtysh</code>). Izlazi i objašnjenja su u rešenju.</p>\n';
const esc = (t) => t.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
const items = []; // {h} naslov | {label, cmds[]} | {raw}
let curLabel = null;
const addCmd = (label, text) => {
  const last = items[items.length - 1];
  if (last && last.cmds && last.label === label) last.cmds.push(text);
  else items.push({ label, cmds: [text] });
};
for (const m of sol.slice(cfgStart).matchAll(/<h3>[\s\S]*?<\/h3>|<p>[\s\S]*?<\/p>|<pre class="out"><code>([\s\S]*?)<\/code><\/pre>|<pre([^>]*)><code>([\s\S]*?)<\/code><\/pre>/g)) {
  const t = m[0];
  if (t.startsWith('<h3>')) { items.push({ h: t.replace(/<h3>/, '<h3 class="ph">') }); curLabel = null; }
  else if (t.startsWith('<p>')) {
    const sm = /<strong>([^<]*)<\/strong>/.exec(t);
    if (sm) curLabel = sm[1];
  } else if (t.startsWith('<pre class="out">')) {
    const mm = /^([\w.-]+)# (.+)$/.exec(unesc(m[1]).split('\n')[0]);
    if (mm) { curLabel = mm[1]; addCmd(mm[1], esc(mm[2])); }
  } else {
    const dm = /data-dev="([^"]*)"/.exec(m[2] || '');
    const DEV = { srv1: 'SRV1', srv2: 'SRV2', ovs1: 'LEAF1-OVS', ovs2: 'LEAF2-OVS', ext: 'EXT', leaf1r: 'LEAF1-R', leaf2r: 'LEAF2-R', spine1: 'SPINE1' };
    if (dm) curLabel = dm[1].split(' ').map((d) => DEV[d] || d).join(' i ');
    addCmd(curLabel, /data-vtysh/.test(m[2] || '') ? 'exit\n' + m[3] + '\nvtysh' : m[3]);
  }
}
for (const it of items) {
  if (it.h) commandsHtml += it.h + '\n';
  else commandsHtml += (it.label ? `<p><strong>${it.label}</strong></p>\n` : '') + `<pre><code>${it.cmds.join('\n')}</code></pre>\n`;
}
const docs = {
  'Vezba-11-komande.pdf': [commandsHtml],
  'Vezba-11-zadatak.pdf': [task + '\n' + setup],
  'Vezba-11-resenje.pdf': [task, sol],
  'Vezba-11-kompletno.pdf': [cover, task, sol],
};

const browser = await chromium.launch({ executablePath: '/home/teodor/.cache/ms-playwright/chromium-1248/chrome-linux64/chrome' });
for (const [file, parts] of Object.entries(docs)) {
  let body = parts.map((p) => (p === cover ? p : `<section class="page">${p}</section>`)).join('\n');
  // slike se numerišu redom u svakom dokumentu (zadatak bez uvoda počinje od Slike 1)
  let fig = 0;
  body = body.replace(/(<p class="caption">Slika )\d+\./g, (_, pre) => `${pre}${++fig}.`);
  checkPre(body, file);
  const html = `<!doctype html><html lang="sr"><head><meta charset="utf-8"><title>Vežba 11</title><style>${css}</style></head><body>${body}</body></html>`;
  fs.writeFileSync(path.join(here, 'build.html'), html);
  const page = await browser.newPage();
  await page.setContent(html, { waitUntil: 'load' });
  await page.pdf({
    path: path.join(root, file),
    format: 'Letter', printBackground: true, preferCSSPageSize: true,
    displayHeaderFooter: true,
    headerTemplate: '<div style="font-size:7pt;font-family:DejaVu Sans;color:#777;width:100%;padding:0 0.7in;text-align:right">Vežba 11</div>',
    footerTemplate: '<div style="font-size:8pt;font-family:DejaVu Sans;color:#777;width:100%;text-align:center"><span class="pageNumber"></span> / <span class="totalPages"></span></div>',
  });
  await page.close();
  console.log('OK', file);
}
await browser.close();
