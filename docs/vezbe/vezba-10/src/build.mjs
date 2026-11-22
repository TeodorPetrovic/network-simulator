// Gradi tri PDF-a Vežbe 10 iz fragmenata. Pokretanje: node build.mjs
//   ../Vezba-10-zadatak.pdf    samo zadatak (bez uvoda i rešenja)
//   ../Vezba-10-resenje.pdf    zadatak + rešenje
//   ../Vezba-10-kompletno.pdf  uvod + zadatak + rešenje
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
<h2>Vežba 10 – BGP: FRR ruteri i MikroTik</h2>
<p>Ova vežba ima jedan zadatak. U laboratoriji u GNS3 povezuju se četiri autonomna sistema protokolom BGP: tri su FRR ruteri (GNS3 appliance FRRDocker, Docker slika <code>gns3/frr</code>, FRR 10), a jedan je MikroTik CHR. Klijentska mreža je povezana na dva provajdera, pa se vidi izbor putanje, uticaj atributa, filtriranje i prelazak na rezervnu putanju pri otkazu linka. Pre zadatka sledi uvod u BGP i objašnjenje kako se paketi stvarno prosleđuju.</p>
<h2 style="font-size:13pt;border:none;margin-top:18px">Uvod u BGP</h2>
${fs.readFileSync(path.join(here, 'intro.frag.html'), 'utf8')}
</div>`;

const task = rd('task/zadatak.frag.html');
const sol = rd('task/resenje.frag.html');
const cmds = rd('task/komande.frag.html');
const docs = {
  'Vezba-10-zadatak.pdf': [task],
  'Vezba-10-resenje.pdf': [task, sol],
  'Vezba-10-kompletno.pdf': [cover, task, sol],
  'Vezba-10-komande.pdf': [cmds],
};

const browser = await chromium.launch({ executablePath: '/home/teodor/.cache/ms-playwright/chromium-1248/chrome-linux64/chrome' });
for (const [file, parts] of Object.entries(docs)) {
  let body = parts.map((p) => (p === cover ? p : `<section class="page">${p}</section>`)).join('\n');
  // slike se numerišu redom u svakom dokumentu (zadatak bez uvoda počinje od Slike 1)
  let fig = 0;
  body = body.replace(/(<p class="caption">Slika )\d+\./g, (_, pre) => `${pre}${++fig}.`);
  checkPre(body, file);
  const html = `<!doctype html><html lang="sr"><head><meta charset="utf-8"><title>Vežba 10</title><style>${css}</style></head><body>${body}</body></html>`;
  fs.writeFileSync(path.join(here, 'build.html'), html);
  const page = await browser.newPage();
  await page.setContent(html, { waitUntil: 'load' });
  await page.pdf({
    path: path.join(root, file),
    format: 'Letter', printBackground: true, preferCSSPageSize: true,
    displayHeaderFooter: true,
    headerTemplate: '<div style="font-size:7pt;font-family:DejaVu Sans;color:#777;width:100%;padding:0 0.7in;text-align:right">Vežba 10</div>',
    footerTemplate: '<div style="font-size:8pt;font-family:DejaVu Sans;color:#777;width:100%;text-align:center"><span class="pageNumber"></span> / <span class="totalPages"></span></div>',
  });
  await page.close();
  console.log('OK', file);
}
await browser.close();
