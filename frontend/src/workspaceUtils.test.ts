import { describe, expect, it } from "vitest";
import type { Node } from "./api";
import { fitTopologyView } from "./workspaceUtils";

const scene = { width: 1440, height: 920 };
const node = (node_id: string, x: number, y: number) => ({ node_id, name: node_id, x, y }) as Node;

describe("fitTopologyView", () => {
  it("fits valid nodes on the right side of the scene into the initial view", () => {
    const view = fitTopologyView([node("SW1", 350, 0), node("HUB1", 700, 0), node("REDIS1", 900, 0)], scene, 4);
    expect(view.centerX).toBe(625);
    expect(view.centerY).toBe(0);
    expect(view.zoom).toBeGreaterThan(1.5);
    const halfWidth = scene.width / view.zoom / 2;
    expect(view.centerX + halfWidth).toBeGreaterThan(900 + 48);
    expect(view.centerX - halfWidth).toBeLessThan(350 - 48);
  });

  it("resets the view for an empty topology and respects the maximum zoom", () => {
    expect(fitTopologyView([], scene, 4)).toEqual({ zoom: 1, centerX: 0, centerY: 0 });
    expect(fitTopologyView([node("only", 10, 10)], scene, 2).zoom).toBe(2);
  });
});
