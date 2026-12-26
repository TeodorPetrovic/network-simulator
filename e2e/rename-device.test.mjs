import test from "node:test";
import assert from "node:assert/strict";
import { startServer, newProject, launchPage, templateByType, addNode, waitFor } from "./harness.mjs";

// Kept independent of the shared openProject helper so this regression stays runnable
// while the broader E2E harness migration is tracked separately.
async function openProjectForRename(server, page, projectId) {
  await page.goto(`${server.base}/projects/${projectId}`);
  await page.getByRole("group", { name: "Network topology canvas" }).waitFor();
}

test("Edit device name works from the node context menu without the dock and via keyboard", async (t) => {
  const server = await startServer();
  const ui = await launchPage(server);
  t.after(async () => { const errors = [...ui.errors]; await ui.close(); await server.stop(); assert.deepEqual(errors, []); });
  const pid = await newProject(server, "rename-context-menu");
  await addNode(server, pid, await templateByType(server, "ethernet_switch"), 0, 0, "RenameSW");
  const page = ui.page;
  await openProjectForRename(server, page, pid);

  await page.getByRole("button", { name: "Close Topology Summary" }).click();
  const node = page.locator('[aria-label="Node RenameSW"]');
  await node.waitFor();
  await node.click({ button: "right" });
  const menuItem = page.getByRole("menuitem", { name: "Edit device name", exact: true });
  await menuItem.waitFor();
  await menuItem.focus();
  await page.keyboard.press("Enter");

  const firstInput = page.locator("[data-rename-node]");
  await firstInput.waitFor();
  await waitFor(async () => await firstInput.evaluate((element) => document.activeElement === element), { label: "rename field focused" });
  await firstInput.fill("CancelledName");
  await firstInput.press("Escape");
  await firstInput.waitFor({ state: "detached" });
  assert.equal((await server.api("GET", `/projects/${pid}/nodes`)).json[0]?.name, "RenameSW");
  assert.equal(await page.locator('[aria-label="Node CancelledName"]').count(), 0);

  await node.click({ button: "right" });
  await page.getByRole("menuitem", { name: "Edit device name", exact: true }).click();
  const secondInput = page.locator("[data-rename-node]");
  await secondInput.waitFor();
  await waitFor(async () => await secondInput.evaluate((element) => document.activeElement === element), { label: "reopened rename field focused" });
  await secondInput.fill("SavedSW");
  await secondInput.press("Enter");
  await waitFor(async () => (await server.api("GET", `/projects/${pid}/nodes`)).json[0]?.name === "SavedSW", { label: "saved device name" });
  await page.locator('[aria-label="Node SavedSW"]').waitFor();
  assert.equal(await page.locator("[data-rename-node]").count(), 0);
});
