// Viewport regression coverage for the topology workspace at phone, tablet, and desktop sizes.
// Guards the canvas width, minimum node hit-box size, visible-node fit, and responsive menus.
import test from "node:test";
import assert from "node:assert/strict";
import { startServer, newProject, launchPage, templateByType, addNode } from "./harness.mjs";

const viewports = [
  { label: "phone", width: 390, height: 844, minCanvasWidth: 300 },
  { label: "tablet", width: 768, height: 1024, minCanvasWidth: 650 },
  { label: "desktop", width: 1280, height: 800, minCanvasWidth: 850 },
];
const MIN_HIT_BOX = 24;
const MIN_LABEL_HEIGHT = 8;

async function measureWorkspace(page) {
  return page.evaluate(() => {
    const rect = (element) => {
      const box = element.getBoundingClientRect();
      return { left: box.left, right: box.right, top: box.top, bottom: box.bottom, width: box.width, height: box.height };
    };
    const canvasElement = document.querySelector("[data-workspace-canvas]");
    if (!canvasElement) throw new Error("workspace canvas is missing");
    const svg = canvasElement.querySelector('svg[aria-label="Network topology canvas"]');
    const nodes = [...canvasElement.querySelectorAll("[data-canvas-node]")].map((node) => {
      const hit = node.querySelector(":scope > rect");
      const label = node.querySelector("[data-node-label]");
      return {
        name: node.getAttribute("aria-label"),
        box: rect(node),
        hit: hit ? rect(hit) : null,
        label: label ? { ...rect(label), fontSize: getComputedStyle(label).fontSize } : null,
      };
    });
    const header = document.querySelector('[aria-label="Project workspace menu"]');
    const menubar = header.querySelector('[data-slot="menubar"]');
    const menuItems = [...menubar.querySelectorAll('[role="menuitem"]')].map((item) => ({
      label: item.getAttribute("aria-label") ?? item.textContent.trim(),
      box: rect(item),
    }));
    const toolbar = document.querySelector('[role="toolbar"][aria-label="Workspace tools"]');
    const toolbarButtons = [...toolbar.querySelectorAll("button")].map((button) => ({
      label: button.getAttribute("aria-label") ?? button.textContent.trim(),
      box: rect(button),
    }));
    const docks = document.querySelector('[aria-label="Workspace docks"]');
    return {
      viewport: { width: innerWidth, height: innerHeight },
      canvas: rect(canvasElement),
      svg: svg ? rect(svg) : null,
      nodes,
      menuItems,
      menuOverflow: menubar ? menubar.scrollWidth - menubar.clientWidth : null,
      toolbarButtons,
      toolbarOverflow: toolbar ? toolbar.scrollWidth - toolbar.clientWidth : null,
      docks: docks ? rect(docks) : null,
    };
  });
}

function assertControlsReachable(metrics, pageLabel) {
  assert.ok(metrics.menuItems.length >= 8, `${pageLabel}: all workspace menus should render`);
  assert.ok(metrics.menuOverflow !== null && metrics.menuOverflow <= 1,
    `${pageLabel}: menubar should not hide menu items off-screen (overflow ${metrics.menuOverflow}px)`);
  for (const item of metrics.menuItems) {
    assert.ok(item.box.width > 0 && item.box.height > 0, `${pageLabel}: menu ${item.label} should have a visible box`);
    assert.ok(item.box.left >= -1 && item.box.right <= metrics.viewport.width + 1,
      `${pageLabel}: menu ${item.label} is outside the viewport (${item.box.left.toFixed(1)}..${item.box.right.toFixed(1)})`);
  }
  assert.ok(metrics.toolbarButtons.length >= 16, `${pageLabel}: toolbar controls should render`);
  assert.ok(metrics.toolbarOverflow !== null && metrics.toolbarOverflow <= 1,
    `${pageLabel}: toolbar should not hide controls in horizontal overflow (overflow ${metrics.toolbarOverflow}px)`);
  for (const button of metrics.toolbarButtons) {
    assert.ok(button.box.width > 0 && button.box.height > 0, `${pageLabel}: toolbar ${button.label} should have a visible box`);
    assert.ok(button.box.left >= -1 && button.box.right <= metrics.viewport.width + 1,
      `${pageLabel}: toolbar ${button.label} is outside the viewport (${button.box.left.toFixed(1)}..${button.box.right.toFixed(1)})`);
  }
}

for (const { label, width, height, minCanvasWidth } of viewports) {
  test(`${label} ${width}x${height}: canvas stays usable and topology nodes remain visible`, async (t) => {
    const server = await startServer();
    const ui = await launchPage(server, { width, height });
    t.after(async () => { assert.deepEqual(ui.errors, []); await ui.close(); await server.stop(); });
    const pid = await newProject(server, `viewport-${label}`);
    const nodes = [
      { type: "ethernet_switch", name: "SW1", x: 350, y: 0 },
      { type: "ethernet_hub", name: "HUB1", x: 700, y: 0 },
      { type: "cloud", name: "REDIS1", x: 900, y: 0 },
    ];
    for (const node of nodes) await addNode(server, pid, await templateByType(server, node.type), node.x, node.y, node.name);

    await ui.page.goto(`${server.base}/projects/${pid}`);
    await ui.page.locator("[data-workspace-canvas]").waitFor();
    await ui.page.locator("[data-canvas-node]").first().waitFor();
    await ui.page.waitForFunction(() => document.querySelectorAll("[data-canvas-node]").length === 3);

    const metrics = await measureWorkspace(ui.page);
    const pageLabel = `${label} ${width}x${height}`;
    assert.ok(metrics.canvas.width >= minCanvasWidth,
      `${pageLabel}: canvas should stay usable, got ${metrics.canvas.width.toFixed(1)}px (expected >= ${minCanvasWidth}px)`);
    assert.ok(metrics.svg && metrics.svg.width >= minCanvasWidth - 2,
      `${pageLabel}: topology SVG should fill the usable canvas width, got ${metrics.svg?.width ?? 0}px`);
    assert.equal(metrics.nodes.length, 3, `${pageLabel}: all three nodes should render`);

    for (const node of metrics.nodes) {
      assert.ok(node.hit, `${pageLabel}: ${node.name} should have a hit box`);
      assert.ok(node.hit.width >= MIN_HIT_BOX && node.hit.height >= MIN_HIT_BOX,
        `${pageLabel}: ${node.name} hit box should stay tappable, got ${node.hit.width.toFixed(1)}x${node.hit.height.toFixed(1)}px`);
      assert.ok(node.hit.left >= metrics.canvas.left - 1 && node.hit.right <= metrics.canvas.right + 1 && node.hit.top >= metrics.canvas.top - 1 && node.hit.bottom <= metrics.canvas.bottom + 1,
        `${pageLabel}: ${node.name} is clipped outside the canvas (${node.hit.left.toFixed(1)},${node.hit.top.toFixed(1)}..${node.hit.right.toFixed(1)},${node.hit.bottom.toFixed(1)} in ${metrics.canvas.left.toFixed(1)},${metrics.canvas.top.toFixed(1)}..${metrics.canvas.right.toFixed(1)},${metrics.canvas.bottom.toFixed(1)})`);
      assert.ok(node.label && node.label.width > 0 && node.label.height >= MIN_LABEL_HEIGHT,
        `${pageLabel}: ${node.name} label should remain legible, got height ${node.label?.height.toFixed(1) ?? 0}px`);
    }

    assertControlsReachable(metrics, pageLabel);

    if (width < 1024) {
      assert.equal(metrics.docks, null, `${pageLabel}: docks should start collapsed at compact widths`);
      await ui.page.getByRole("menuitem", { name: "View menu" }).click();
      await ui.page.getByRole("menuitem", { name: /Topology summary/ }).click();
      await ui.page.getByRole("region", { name: "Topology Summary" }).waitFor();
      const opened = await measureWorkspace(ui.page);
      assert.ok(opened.docks && opened.docks.width > 0 && opened.docks.right <= width + 1,
        `${pageLabel}: open dock should overlay inside the viewport, got ${JSON.stringify(opened.docks)}`);
      assert.ok(Math.abs(opened.canvas.width - metrics.canvas.width) <= 1,
        `${pageLabel}: opening a dock must not shrink the canvas (${metrics.canvas.width.toFixed(1)} -> ${opened.canvas.width.toFixed(1)})`);
      await ui.page.getByRole("button", { name: "Close Topology Summary" }).click();
    } else {
      assert.ok(metrics.docks && metrics.docks.width > 0, `${pageLabel}: desktop docks should remain open beside the canvas`);
    }
  });
}
