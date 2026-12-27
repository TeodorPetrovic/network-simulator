import test from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { startServer, launchPage, waitFor } from "./harness.mjs";

function dockerImageAvailable() {
  try {
    execFileSync("docker", ["image", "inspect", "alpine:latest"], { stdio: "ignore" });
    return true;
  } catch {
    return false;
  }
}

test("minimized console pill fits and restores on pointer click at narrow, tablet, and desktop widths", { skip: !dockerImageAvailable() && "Docker daemon or alpine:latest image is unavailable" }, async (t) => {
  const server = await startServer();
  t.after(() => server.stop());
  // auto_close=false keeps the started runtime alive while each fresh browser context closes.
  const project = await server.api("POST", "/projects", { name: "console-minimized", auto_close: false });
  assert.equal(project.status, 201, JSON.stringify(project.json));
  const pid = project.json.project_id;
  const created = await server.api("POST", `/projects/${pid}/nodes`, { name: "ConsoleBox", node_type: "docker", image: "alpine:latest", start_command: "/bin/sh -c 'sleep 3600'", adapters: 1 });
  assert.equal(created.status, 201, JSON.stringify(created.json));
  const nodeId = created.json.node_id;
  const started = await server.api("POST", `/projects/${pid}/nodes/${nodeId}/start`, {});
  assert.equal(started.status, 200, JSON.stringify(started.json));
  await waitFor(async () => (await server.api("GET", `/projects/${pid}/nodes`)).json.find((node) => node.node_id === nodeId)?.status === "started", { timeout: 30000, label: "ConsoleBox started" });

  for (const { width, height } of [{ width: 390, height: 844 }, { width: 768, height: 1024 }, { width: 1280, height: 800 }]) {
    const ui = await launchPage(server, { width, height });
    try {
      const page = ui.page;
      await page.goto(`${server.base}/projects/${pid}`);
      const node = page.locator('[aria-label="Node ConsoleBox"]');
      await node.waitFor();
      let previousBox = "";
      await waitFor(async () => {
        const box = await node.boundingBox();
        if (!box) return false;
        const current = JSON.stringify(box);
        const stable = current === previousBox;
        previousBox = current;
        return stable;
      }, { interval: 100, label: "node position stable" });
      await node.click({ button: "right" });
      await page.getByRole("menuitem", { name: "Open console" }).click();
      const dock = page.getByRole("region", { name: "Device consoles" });
      await dock.waitFor();
      const expanded = await dock.boundingBox();
      assert.ok(expanded && expanded.height > 36, `${width}px: console dock opens expanded`);

      await dock.getByRole("button", { name: "Minimize console dock" }).click();
      const restore = dock.getByRole("button", { name: "Restore console dock" });
      await restore.waitFor();
      assert.equal(await dock.getByRole("button", { name: "Reset console position" }).count(), 0, `${width}px: reset control is hidden while minimized`);

      const pill = await dock.boundingBox();
      assert.ok(pill, `${width}px: minimized pill has a box`);
      assert.equal(Math.round(pill.height), 36, `${width}px: minimized pill keeps its 36px height`);
      assert.ok(pill.x >= 0 && pill.x + pill.width <= width, `${width}px: minimized pill stays in viewport (x=${pill.x}, width=${pill.width})`);

      const overflow = await dock.evaluate((el) => ({ scrollWidth: el.scrollWidth, clientWidth: el.clientWidth }));
      assert.ok(overflow.scrollWidth <= overflow.clientWidth, `${width}px: minimized pill content fits (${overflow.scrollWidth} > ${overflow.clientWidth})`);

      const controls = await dock.getByRole("button").evaluateAll((buttons) => buttons.map((button) => {
        const rect = button.getBoundingClientRect();
        return { label: button.getAttribute("aria-label") ?? "button", left: rect.left, right: rect.right, top: rect.top, bottom: rect.bottom };
      }));
      assert.equal(controls.length, 1, `${width}px: only Restore is shown while minimized`);
      const restoreBox = await restore.boundingBox();
      assert.ok(restoreBox, `${width}px: Restore console dock has a box`);
      for (const control of controls) {
        assert.ok(
          control.left >= pill.x - 0.5 && control.right <= pill.x + pill.width + 0.5 && control.top >= pill.y - 0.5 && control.bottom <= pill.y + pill.height + 0.5,
          `${width}px: ${control.label} fits inside the pill`,
        );
      }

      const center = { x: restoreBox.x + restoreBox.width / 2, y: restoreBox.y + restoreBox.height / 2 };
      const hit = await page.evaluate(({ x, y }) => {
        const element = document.elementFromPoint(x, y);
        return element?.closest("button")?.getAttribute("aria-label") ?? null;
      }, center);
      assert.equal(hit, "Restore console dock", `${width}px: Restore hit-tests at its visible center`);

      await page.mouse.click(center.x, center.y);
      await restore.waitFor({ state: "detached" });
      const restored = await dock.boundingBox();
      assert.ok(restored && restored.height > 36, `${width}px: console dock restores after a real pointer click`);
      assert.ok(Math.abs(restored.height - expanded.height) <= 1, `${width}px: restored height matches the expanded dock (${restored.height} vs ${expanded.height})`);
      assert.deepEqual(ui.errors, [], `${width}px: no page errors`);
    } finally {
      await ui.close();
    }
  }
});
