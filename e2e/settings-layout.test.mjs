// Layout regression for the API authentication card on Settings. The explanatory paragraph
// contains long environment-variable tokens that must wrap inside the card instead of
// widening the card and clipping its text at phone widths.
import test from "node:test";
import assert from "node:assert/strict";
import { startServer, launchPage } from "./harness.mjs";

const ENV_TOKENS = [
  "NETWORK_SIMULATOR_AUTH_ENABLED=false",
  "NETWORK_SIMULATOR_TRUST_PROXY_HEADERS_UNAUTH=true",
];

async function measureAuthCard(page) {
  await page.evaluate(() => document.fonts.ready);
  return page.evaluate(() => {
    const box = (el) => {
      const r = el.getBoundingClientRect();
      return { left: r.left, right: r.right, top: r.top, bottom: r.bottom, width: r.width, height: r.height };
    };
    const textRects = (root) => {
      const rects = [];
      const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
      for (let node = walker.nextNode(); node; node = walker.nextNode()) {
        if (!node.textContent.trim()) continue;
        const range = document.createRange();
        range.selectNodeContents(node);
        for (const r of range.getClientRects()) {
          if (r.width <= 0 || r.height <= 0) continue;
          rects.push({ left: r.left, right: r.right, top: r.top, bottom: r.bottom, width: r.width, height: r.height });
        }
      }
      return rects;
    };
    const heading = [...document.querySelectorAll("h2")].find((el) => el.textContent.trim() === "API authentication");
    if (!heading) throw new Error("API authentication heading not found");
    const card = heading.closest('[data-slot="card"]');
    if (!card) throw new Error("API authentication card not found");
    const main = document.querySelector("main");
    const paragraph = [...card.querySelectorAll("p")].find((el) => el.textContent.includes("Loopback-only binds"));
    if (!paragraph) throw new Error("API authentication explanation paragraph not found");
    const codes = [...paragraph.querySelectorAll("code")];
    const elements = [...card.querySelectorAll("*")].map((el) => ({
      tag: el.tagName.toLowerCase(),
      className: typeof el.className === "string" ? el.className : "",
      rect: box(el),
    }));
    return {
      viewport: { width: innerWidth, height: innerHeight },
      main: {
        rect: box(main),
        scrollWidth: main.scrollWidth,
        clientWidth: main.clientWidth,
      },
      card: {
        rect: box(card),
        scrollWidth: card.scrollWidth,
        clientWidth: card.clientWidth,
      },
      paragraph: {
        rect: box(paragraph),
        scrollWidth: paragraph.scrollWidth,
        clientWidth: paragraph.clientWidth,
        textRects: textRects(paragraph),
      },
      codes: codes.map((code) => ({
        text: code.textContent.trim(),
        rect: box(code),
        textRects: textRects(code),
      })),
      elements,
    };
  });
}

function assertReadableWithin(metrics, label) {
  const { viewport, main, card, paragraph, codes } = metrics;
  assert.ok(main.scrollWidth <= main.clientWidth + 1,
    `${label}: main should not have horizontal overflow (${main.scrollWidth} > ${main.clientWidth})`);
  assert.ok(card.scrollWidth <= card.clientWidth + 1,
    `${label}: authentication card should not overflow its own width (${card.scrollWidth} > ${card.clientWidth})`);
  assert.ok(paragraph.scrollWidth <= paragraph.clientWidth + 1,
    `${label}: explanation paragraph should not overflow (${paragraph.scrollWidth} > ${paragraph.clientWidth})`);
  assert.ok(card.rect.left >= -1 && card.rect.right <= main.rect.left + main.clientWidth + 1,
    `${label}: card should stay inside main (${card.rect.left.toFixed(1)}..${card.rect.right.toFixed(1)} vs ${main.rect.left.toFixed(1)}..${(main.rect.left + main.clientWidth).toFixed(1)})`);
  assert.ok(card.rect.width <= main.clientWidth + 1,
    `${label}: card should not exceed main client width (${card.rect.width} > ${main.clientWidth})`);
  assert.ok(paragraph.rect.left >= card.rect.left - 1 && paragraph.rect.right <= main.rect.left + main.clientWidth + 1,
    `${label}: paragraph should stay inside main (${paragraph.rect.left.toFixed(1)}..${paragraph.rect.right.toFixed(1)} vs ${main.rect.left.toFixed(1)}..${(main.rect.left + main.clientWidth).toFixed(1)})`);
  assert.ok(paragraph.rect.width <= main.clientWidth + 1,
    `${label}: paragraph should not exceed main client width (${paragraph.rect.width} > ${main.clientWidth})`);

  assert.deepEqual(codes.map((code) => code.text), ENV_TOKENS,
    `${label}: environment-variable tokens should remain intact text`);
  for (const code of codes) {
    assert.ok(code.rect.width > 0 && code.rect.height > 0, `${label}: ${code.text} should render`);
    assert.ok(code.textRects.length > 0, `${label}: ${code.text} should have visible text`);
    for (const rect of code.textRects) {
      assert.ok(rect.left >= card.rect.left - 1 && rect.right <= card.rect.right + 1,
        `${label}: ${code.text} text is clipped outside the card (${rect.left.toFixed(1)}..${rect.right.toFixed(1)} vs ${card.rect.left.toFixed(1)}..${card.rect.right.toFixed(1)})`);
      assert.ok(rect.left >= -1 && rect.right <= viewport.width + 1,
        `${label}: ${code.text} text extends past the viewport (${rect.left.toFixed(1)}..${rect.right.toFixed(1)} in ${viewport.width}px)`);
    }
  }
  for (const rect of paragraph.textRects) {
    assert.ok(rect.left >= main.rect.left - 1 && rect.right <= main.rect.right + 1,
      `${label}: paragraph text extends outside main (${rect.left.toFixed(1)}..${rect.right.toFixed(1)} vs ${main.rect.left.toFixed(1)}..${main.rect.right.toFixed(1)})`);
  }
  for (const element of metrics.elements) {
    assert.ok(element.rect.left >= -1 && element.rect.right <= viewport.width + 1,
      `${label}: <${element.tag} class="${element.className}"> extends past the viewport (${element.rect.left.toFixed(1)}..${element.rect.right.toFixed(1)} in ${viewport.width}px)`);
  }
}

const viewports = [
  { label: "phone 390x844", width: 390, height: 844 },
  { label: "tablet 768x1024", width: 768, height: 1024 },
  { label: "desktop 1280x800", width: 1280, height: 800 },
];

for (const { label, width, height } of viewports) {
  test(`Settings API authentication card wraps within ${label}`, async (t) => {
    const server = await startServer();
    const ui = await launchPage(server, { width, height });
    t.after(async () => { assert.deepEqual(ui.errors, []); await ui.close(); await server.stop(); });

    await ui.page.goto(server.base + "/settings");
    await ui.page.getByRole("heading", { name: "API authentication", exact: true }).waitFor();
    const metrics = await measureAuthCard(ui.page);
    assertReadableWithin(metrics, label);

    if (width === 390) {
      // Lock in phone wrapping: both long environment-variable tokens must wrap across multiple lines.
      const codeLines = metrics.codes.map((code) => ({
        text: code.text,
        lines: new Set(code.textRects.map((rect) => Math.round(rect.top))).size,
      }));
      for (const { text, lines } of codeLines) {
        assert.ok(lines >= 2, `phone: ${text} should wrap across at least two lines (got ${lines})`);
      }
    }
  });
}
