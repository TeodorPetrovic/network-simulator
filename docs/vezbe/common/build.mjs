// Builds the four PDFs of a UI exercise (Vežba 12 / 14) from per-step fragments.
//
//   <vezba>/src/intro.frag.html   introduction (kompletno only)
//   <vezba>/task/NN-*.html        one file per step: task, then "<!--resenje-->", then solution
//   <vezba>/test/outputs.json     real outputs recorded by test/walkthrough.mjs
//
// Directives inside fragments, so that the PDFs show exactly what was run:
//   <!--blok:NODE-->      the paste block docs/vezbe/gns3/komande/<exercise>/NODE.sh
//   <!--out:key-->        a recorded console output
//   <!--file:path-->      a file relative to docs/vezbe (student JSON files)
//   <pre data-cmd="PC1">  a copy-paste check line; collected into the "komande" PDF
//
// Pokretanje: node build.mjs  (iz foldera vežbe: node src/build.mjs)
import fs from 'fs';
import path from 'path';
import { fileURLToPath } from 'url';
import { createRequire } from 'module';
const require = createRequire('/home/teodor/projects/learn-core/node_modules/');
const { chromium } = require('playwright-core');

const common = path.dirname(fileURLToPath(import.meta.url));
const vezbe = path.join(common, '..');
const CHROME = process.env.CHROME || '/home/teodor/.cache/ms-playwright/chromium-1248/chrome-linux64/chrome';

const esc = (t) => t.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
const unesc = (t) => t.replace(/&lt;/g, '<').replace(/&gt;/g, '>').replace(/&quot;/g, '"').replace(/&amp;/g, '&');
// A code font is never shrunk: a longer line in a normal <pre> is an error.
const MAX_CHARS = Math.floor(492 / (0.602 * 7.5));

export async function build({ number, title, root }) {
  const css = fs.readFileSync(path.join(common, 'style.css'), 'utf8');
  const outputs = JSON.parse(fs.readFileSync(path.join(root, 'test', 'outputs.json'), 'utf8')).out;
  const ex = `vezba-${number}`;
  const block = (node) => {
    const text = fs.readFileSync(path.join(vezbe, 'gns3', 'komande', ex, `${node}.sh`), 'utf8').replace(/\n$/, '');
    // The PDF must copy as a working script: no wrapped lines and no page break inside a block.
    const long = text.split('\n').find((l) => l.length > 92);
    if (long) throw new Error(`${node}.sh: paste-block line over 92 chars: ${long}`);
    const target = node.replace(/-json$/, '');
    return `<p class="blokname">Datoteka <code>komande/${node}.sh</code> → konzola <strong>${target}</strong></p>\n<pre class="blok" data-cmd="${target}"><code>${esc(text)}</code></pre>`;
  };
  const expand = (html) => html
    .replace(/<!--blok:([\w-]+)-->/g, (_, n) => block(n))
    .replace(/<!--out:([\w.-]+)-->/g, (_, k) => {
      if (!(k in outputs)) throw new Error(`no recorded output "${k}"`);
      return `<pre class="out"><code>${esc(outputs[k].replace(/\n{3,}/g, '\n\n').trim())}</code></pre>`;
    })
    .replace(/<!--file:([^ >]+)-->/g, (_, f) => `<pre><code>${esc(fs.readFileSync(path.join(vezbe, f), 'utf8').trim())}</code></pre>`);

  const taskDir = path.join(root, 'task');
  const parts = fs.readdirSync(taskDir).filter((f) => f.endsWith('.html')).sort().map((f) => {
    const [task, solution = ''] = fs.readFileSync(path.join(taskDir, f), 'utf8').split('<!--resenje-->');
    return { f, task: expand(task), solution: expand(solution) };
  });
  const intro = expand(fs.readFileSync(path.join(root, 'src', 'intro.frag.html'), 'utf8'));

  const head = (kind) => `<h1>Vežba ${number} – ${title}</h1>\n<p class="sub">${kind}</p>\n`;
  const withSolutions = parts.map((p) => {
    if (!p.task.trim()) return p.solution; // an appendix: solution only, no frame
    return p.task + (p.solution.trim() ? `\n<div class="res"><p class="reshead">Rešenje</p>\n${p.solution}</div>\n` : '');
  }).join('\n');

  // Commands only: every data-cmd <pre> of the task parts, under the step heading it belongs to.
  let commands = head('Samo komande za kopiranje, po koracima')
    + '<p>Sve ostalo se radi klikom u Flowdeck web interfejsu (vidi zadatak). Blok za switch kopirajte ceo, iz PDF-a ili iz istoimene datoteke <code>komande/*.sh</code>, i nalepite ga u konzolu tog switch-a.</p>\n';
  for (const p of parts) {
    const h = /<h2[^>]*>[\s\S]*?<\/h2>/.exec(p.task)?.[0];
    const pres = [...p.task.matchAll(/<pre([^>]*data-cmd="([^"]+)"[^>]*)>([\s\S]*?)<\/pre>/g)];
    if (!pres.length) continue;
    if (h) commands += h.replace('<h2', '<h3').replace('</h2>', '</h3>') + '\n';
    for (const [whole, , node] of pres) commands += `<p class="blokname"><strong>${node}</strong></p>\n${whole}\n`;
  }

  const docs = {
    [`Vezba-${number}-zadatak.pdf`]: head('Zadatak') + parts.map((p) => p.task).join('\n'),
    [`Vezba-${number}-resenje.pdf`]: head('Zadatak sa rešenjem') + withSolutions,
    [`Vezba-${number}-kompletno.pdf`]: head('Uvod, zadatak i rešenje') + intro + `<div class="newpage"></div>\n` + withSolutions,
    [`Vezba-${number}-komande.pdf`]: commands,
  };

  const browser = await chromium.launch({ executablePath: CHROME });
  for (const [file, content] of Object.entries(docs)) {
    let fig = 0;
    let body = content.replace(/(<p class="caption">Slika)\s*\d*\.?\s*/g, (_, p) => `${p} ${++fig}. `);
    // Screenshots keep one scale (data-scale in pt per pixel), limited by the page width.
    body = body.replace(/<img([^>]*?)src="img\/([^"]+)"([^>]*)>/g, (_, a, name, b) => {
      const png = fs.readFileSync(path.join(root, 'img', name));
      const scale = Number(/data-scale="([\d.]+)"/.exec(a + b)?.[1] ?? 0.55);
      const width = Math.min(500, Math.round(png.readUInt32BE(16) * scale));
      return `<img${a}src="data:image/png;base64,${png.toString('base64')}" style="width:${width}pt"${b}>`;
    });
    for (const [, attrs, inner] of body.matchAll(/<pre([^>]*)>([\s\S]*?)<\/pre>/g)) {
      if (attrs.includes('blok')) continue;
      for (const line of unesc(inner.replace(/<[^>]+>/g, '')).split('\n')) {
        // A check line can sit inside a list, which is narrower than the page.
        const limit = attrs.includes('data-cmd') ? MAX_CHARS - 8 : MAX_CHARS;
        if (line.length > limit && !attrs.includes('out')) throw new Error(`${file}: line over ${limit} chars: ${line}`);
      }
    }
    const html = `<!doctype html><html lang="sr"><head><meta charset="utf-8"><title>Vežba ${number}</title><style>${css}</style></head><body>${body}</body></html>`;
    const page = await browser.newPage();
    await page.setContent(html, { waitUntil: 'load' });
    await page.pdf({
      path: path.join(root, file),
      format: 'Letter', printBackground: true, preferCSSPageSize: true, displayHeaderFooter: true,
      headerTemplate: `<div style="font-size:7pt;font-family:DejaVu Sans;color:#777;width:100%;padding:0 0.7in;text-align:right">Vežba ${number}</div>`,
      footerTemplate: '<div style="font-size:8pt;font-family:DejaVu Sans;color:#777;width:100%;text-align:center"><span class="pageNumber"></span> / <span class="totalPages"></span></div>',
    });
    await page.close();
    console.log('OK', file);
  }
  await browser.close();
}
