import test from "node:test";
import assert from "node:assert/strict";
import { startServer, launchPage } from "./harness.mjs";

const description = "Templates are shared across projects and supply defaults when a node is created.";

async function measure(page) {
  await page.evaluate(() => document.fonts.ready);
  const heading = page.getByRole("heading", { name: "Docker templates", exact: true });
  const desc = page.getByText(description, { exact: true });
  const refresh = page.getByRole("button", { name: "Refresh", exact: true });
  const add = page.getByRole("button", { name: "Add template", exact: true });
  await refresh.waitFor();
  const metrics = await page.evaluate(({ description }) => {
    const heading = [...document.querySelectorAll("h2")].find((el) => el.textContent === "Docker templates");
    const desc = [...document.querySelectorAll("p")].find((el) => el.textContent === description);
    const refresh = [...document.querySelectorAll("button")].find((el) => el.textContent.includes("Refresh"));
    const add = [...document.querySelectorAll("button")].find((el) => el.textContent.includes("Add template"));
    const text = heading.parentElement;
    const header = text.parentElement;
    const actions = refresh.parentElement;
    const box = (el) => { const r = el.getBoundingClientRect(); return { x: r.x, y: r.y, width: r.width, height: r.height, right: r.right, bottom: r.bottom }; };
    const lines = (el) => { const style = getComputedStyle(el); const lineHeight = parseFloat(style.lineHeight) || parseFloat(style.fontSize) * 1.2; return el.getBoundingClientRect().height / lineHeight; };
    return {
      text: box(text), header: box(header), actions: box(actions),
      refresh: box(refresh), add: box(add),
      descLines: lines(desc), headingLines: lines(heading),
      viewport: { width: window.innerWidth, height: window.innerHeight },
      headerScrollWidth: header.scrollWidth, headerClientWidth: header.clientWidth,
    };
  }, { description });
  return metrics;
}

test("Preferences template header stacks at 390px and keeps the wide layout at tablet and desktop", async (t) => {
  const server = await startServer();
  const ui = await launchPage(server, { width: 390, height: 844 });
  t.after(async () => { assert.deepEqual(ui.errors, []); await ui.close(); await server.stop(); });
  await ui.page.goto(server.base + "/preferences");

  const mobile = await measure(ui.page);
  assert.ok(mobile.text.width >= 300, `mobile text column stays full width (got ${mobile.text.width})`);
  assert.ok(mobile.descLines <= 3, `description wraps in at most 3 lines (got ${mobile.descLines.toFixed(2)})`);
  assert.ok(mobile.headingLines <= 1.5, `heading stays on one line (got ${mobile.headingLines.toFixed(2)})`);
  assert.ok(mobile.actions.y >= mobile.text.bottom - 1, "actions stack below the heading and description");
  for (const action of [mobile.refresh, mobile.add]) {
    assert.ok(action.x >= 0 && action.right <= mobile.viewport.width + 1, "action button stays within the viewport");
    assert.ok(action.width > 0 && action.height > 0, "action button remains usable");
  }
  assert.ok(mobile.actions.right <= mobile.header.right + 1, "actions stay within the header");
  assert.ok(mobile.header.right <= mobile.viewport.width + 1, "header stays within the viewport");
  assert.ok(mobile.headerScrollWidth <= mobile.headerClientWidth + 1, "header introduces no horizontal overflow");

  await ui.page.setViewportSize({ width: 768, height: 1024 });
  const tablet = await measure(ui.page);
  assert.ok(tablet.text.width >= 400, `tablet text column keeps its width (got ${tablet.text.width})`);
  assert.ok(tablet.actions.y < tablet.text.bottom, "actions sit beside the text on tablet");
  assert.ok(tablet.actions.right <= tablet.header.right + 1, "actions align within the tablet header");
  assert.ok(tablet.descLines <= 3, `tablet description stays compact (got ${tablet.descLines.toFixed(2)})`);

  await ui.page.setViewportSize({ width: 1280, height: 800 });
  const desktop = await measure(ui.page);
  assert.ok(desktop.text.width >= 500, `desktop text column keeps its width (got ${desktop.text.width})`);
  assert.ok(desktop.actions.y < desktop.text.bottom, "actions sit beside the text on desktop");
  assert.ok(desktop.actions.right <= desktop.header.right + 1, "actions align within the desktop header");
  assert.ok(desktop.descLines <= 1.5, `desktop description stays on one line (got ${desktop.descLines.toFixed(2)})`);
});
