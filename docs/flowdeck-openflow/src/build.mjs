import fs from 'fs';
import path from 'path';
import { fileURLToPath } from 'url';
import { createRequire } from 'module';
const require = createRequire('/home/teodor/projects/learn-core/node_modules/');
const { chromium } = require('playwright-core');
const here = path.dirname(fileURLToPath(import.meta.url));
const css = fs.readFileSync(path.join(here, 'style.css'), 'utf8');
const body = fs.readFileSync(path.join(here, 'body.html'), 'utf8');
const html = `<!doctype html><html lang="sr"><head><meta charset="utf-8"><title>Flowdeck i OpenFlow</title><style>${css}</style></head><body><section class="page">${body}</section></body></html>`;
fs.writeFileSync(path.join(here, 'build.html'), html);
const browser = await chromium.launch({ executablePath: '/home/teodor/.cache/ms-playwright/chromium-1248/chrome-linux64/chrome' });
const page = await browser.newPage();
await page.setContent(html, { waitUntil: 'load' });
await page.pdf({ path: path.join(here, '..', 'Flowdeck-OpenFlow-komande.pdf'), format: 'Letter', printBackground: true, preferCSSPageSize: true,
  displayHeaderFooter: true, headerTemplate: '<div></div>',
  footerTemplate: '<div style="font-size:8pt;font-family:DejaVu Sans;color:#777;width:100%;text-align:center"><span class="pageNumber"></span> / <span class="totalPages"></span></div>' });
await browser.close(); console.log('OK');
