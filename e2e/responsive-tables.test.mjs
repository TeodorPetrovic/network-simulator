// Layout assertions for the Projects and Computes tables on phone and tablet viewports.
// They guard against auto table layout collapsing the stretching name column (and overlapping
// header labels) when the other columns need more room than the viewport.
import test from "node:test";
import assert from "node:assert/strict";
import { startServer, launchPage } from "./harness.mjs";

const PROJECT_NAME = "Responsive Lab";
const MIN_NAME_COLUMN_WIDTH = 160;
const viewports = [
  { label: "phone", width: 390, height: 844 },
  { label: "tablet", width: 768, height: 1024 },
];

async function measureTable(page, { rowText, nameText, headerText }) {
  return page.evaluate(({ rowText, nameText, headerText }) => {
    const rect = (r) => ({ left: r.left, right: r.right, top: r.top, bottom: r.bottom, width: r.width, height: r.height });
    const textRects = (root) => {
      const rects = [];
      const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
      for (let node = walker.nextNode(); node; node = walker.nextNode()) {
        if (!node.textContent.trim()) continue;
        const range = document.createRange();
        range.selectNodeContents(node);
        rects.push(rect(range.getBoundingClientRect()));
      }
      return rects;
    };
    const union = (rects) => rects.length ? {
      left: Math.min(...rects.map((r) => r.left)),
      right: Math.max(...rects.map((r) => r.right)),
      top: Math.min(...rects.map((r) => r.top)),
      bottom: Math.max(...rects.map((r) => r.bottom)),
    } : null;

    const table = [...document.querySelectorAll("table")].find((candidate) =>
      candidate.tHead?.innerText.includes(headerText) && candidate.tBodies[0]?.innerText.includes(rowText));
    if (!table) throw new Error(`table with header ${headerText} and row ${rowText} not found`);

    const headers = [...table.querySelectorAll("thead th")].map((th) => {
      const label = union(textRects(th));
      const cell = rect(th.getBoundingClientRect());
      return {
        text: th.innerText.trim(),
        cell,
        label: label && { ...label, width: label.right - label.left, height: label.bottom - label.top },
        scrollWidth: th.scrollWidth,
        clientWidth: th.clientWidth,
      };
    });

    const row = [...table.querySelectorAll("tbody tr")].find((candidate) => candidate.innerText.includes(rowText));
    if (!row) throw new Error(`row containing ${rowText} not found`);
    const firstCell = row.querySelector("td");
    const nameElement = [...firstCell.querySelectorAll("[title]")].find((element) => element.getAttribute("title") === nameText)
      ?? [...firstCell.querySelectorAll("[title]")].find((element) => element.textContent.trim() === nameText);
    const inner = nameElement?.parentElement ?? null;
    const scroller = table.parentElement;
    return {
      table: rect(table.getBoundingClientRect()),
      scroller: rect(scroller.getBoundingClientRect()),
      viewport: { width: innerWidth, height: innerHeight },
      headers,
      body: {
        cell: firstCell ? rect(firstCell.getBoundingClientRect()) : null,
        name: nameElement ? {
          rect: rect(nameElement.getBoundingClientRect()),
          text: nameElement.textContent.trim(),
          scrollWidth: nameElement.scrollWidth,
          clientWidth: nameElement.clientWidth,
        } : null,
        inner: inner ? rect(inner.getBoundingClientRect()) : null,
      },
    };
  }, { rowText, nameText, headerText });
}

function assertReadableTable(metrics, { pageLabel, nameHeader, nameText }) {
  const nameColumn = metrics.headers.find((header) => header.text === nameHeader);
  assert.ok(nameColumn, `${pageLabel}: header ${nameHeader} should exist`);
  assert.ok(nameColumn.cell.width >= MIN_NAME_COLUMN_WIDTH,
    `${pageLabel}: ${nameHeader} column should stay readable, got ${nameColumn.cell.width}px`);
  assert.ok(nameColumn.label && nameColumn.label.width > 0, `${pageLabel}: ${nameHeader} header label should render`);

  for (const header of metrics.headers) {
    assert.ok(header.label, `${pageLabel}: header ${header.text} should render a label`);
    assert.ok(header.label.left >= header.cell.left - 1 && header.label.right <= header.cell.right + 1,
      `${pageLabel}: header ${header.text} overflows its cell (${header.label.left.toFixed(1)}..${header.label.right.toFixed(1)} outside ${header.cell.left.toFixed(1)}..${header.cell.right.toFixed(1)})`);
    assert.ok(header.scrollWidth <= header.clientWidth + 1,
      `${pageLabel}: header ${header.text} content is wider than its cell (${header.scrollWidth} > ${header.clientWidth})`);
  }
  for (let i = 0; i < metrics.headers.length; i++) {
    for (let j = i + 1; j < metrics.headers.length; j++) {
      const a = metrics.headers[i].label;
      const b = metrics.headers[j].label;
      const intersects = a.left < b.right - 0.5 && b.left < a.right - 0.5 && a.top < b.bottom - 0.5 && b.top < a.bottom - 0.5;
      assert.equal(intersects, false,
        `${pageLabel}: headers "${metrics.headers[i].text}" and "${metrics.headers[j].text}" overlap`);
    }
  }

  const body = metrics.body;
  assert.ok(body.cell, `${pageLabel}: first body cell should exist`);
  assert.ok(body.cell.width >= MIN_NAME_COLUMN_WIDTH,
    `${pageLabel}: name body cell should keep the column width, got ${body.cell.width}px`);
  assert.ok(Math.abs(body.cell.width - nameColumn.cell.width) <= 2,
    `${pageLabel}: body cell width ${body.cell.width} should match header width ${nameColumn.cell.width}`);
  assert.ok(body.name, `${pageLabel}: name element for ${nameText} should exist`);
  assert.equal(body.name.text, nameText, `${pageLabel}: name should read ${nameText}`);
  assert.ok(body.name.rect.width > 0 && body.name.rect.height > 0,
    `${pageLabel}: name should have a visible box, got ${body.name.rect.width}x${body.name.rect.height}`);
  assert.ok(body.inner && body.inner.width > 0 && body.inner.height > 0,
    `${pageLabel}: name content area should have a visible box, got ${body.inner?.width ?? 0}x${body.inner?.height ?? 0}`);
  assert.ok(body.name.scrollWidth <= body.name.clientWidth + 1,
    `${pageLabel}: name "${nameText}" should not be truncated (${body.name.scrollWidth} > ${body.name.clientWidth})`);
  assert.ok(body.name.rect.left >= -1 && body.name.rect.right <= metrics.viewport.width + 1,
    `${pageLabel}: name should be visible on screen at load (${body.name.rect.left.toFixed(1)}..${body.name.rect.right.toFixed(1)} in ${metrics.viewport.width}px viewport)`);
}

for (const { label, width, height } of viewports) {
  test(`${label} ${width}x${height}: Projects and Computes keep readable name columns and non-overlapping headers`, async (t) => {
    const server = await startServer();
    const ui = await launchPage(server, { width, height });
    t.after(async () => { assert.deepEqual(ui.errors, []); await ui.close(); await server.stop(); });

    const created = await server.api("POST", "/projects", { name: PROJECT_NAME });
    assert.equal(created.status, 201, JSON.stringify(created));
    const computes = (await server.api("GET", "/computes")).json;
    const local = computes.find((compute) => compute.compute_id === "local") ?? computes[0];
    assert.ok(local, "fresh server should expose the local compute");

    await ui.page.goto(server.base + "/");
    await ui.page.getByRole("row").filter({ hasText: PROJECT_NAME }).waitFor();
    const projects = await measureTable(ui.page, { rowText: PROJECT_NAME, nameText: PROJECT_NAME, headerText: "Project" });
    assertReadableTable(projects, { pageLabel: `${label} Projects`, nameHeader: "Project", nameText: PROJECT_NAME });

    await ui.page.goto(server.base + "/computes");
    await ui.page.getByRole("row").filter({ hasText: local.name }).waitFor();
    const computeTables = await measureTable(ui.page, { rowText: local.name, nameText: local.name, headerText: "Compute" });
    assertReadableTable(computeTables, { pageLabel: `${label} Computes`, nameHeader: "Compute", nameText: local.name });
  });
}
