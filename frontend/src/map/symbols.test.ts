import { describe, expect, it } from "vitest";
import { defaultCanvasSymbolAsset, resolveCanvasSymbol } from "./symbols";

const defaults = { router: "router.svg", switch: "switch.svg", cloud: "cloud.svg", pc: "computer.svg" };

describe("canvas node symbols", () => {
  it("uses custom symbols from the controller library when selected", () => {
    expect(resolveCanvasSymbol("qemu", "custom-router.svg", defaults, ["custom-router.svg"])).toEqual({
      kind: "custom",
      symbolId: "custom-router.svg",
    });
  });

  it("matches GNS3 default symbol IDs and chooses a default for nodes without one", () => {
    expect(resolveCanvasSymbol("docker", ":/symbols/router.svg", defaults, [])).toEqual({ kind: "default", name: "router" });
    expect(resolveCanvasSymbol("vpcs", undefined, defaults, [])).toEqual({ kind: "default", name: "pc" });
    expect(resolveCanvasSymbol("unknown", undefined, defaults, [])).toEqual({ kind: "type" });
  });

  it("keeps an explicit computer.svg icon instead of a guest icon", () => {
    for (const nodeType of ["cloud", "ethernet_switch"]) {
      expect(resolveCanvasSymbol(nodeType, ":/symbols/computer.svg", defaults, [])).toEqual({ kind: "default", name: "pc" });
      expect(defaultCanvasSymbolAsset(nodeType, "pc", ":/symbols/computer.svg")).toBe("computer.svg");
    }
    expect(defaultCanvasSymbolAsset("vpcs", "pc")).toBe("vpcs_guest.svg");
    expect(resolveCanvasSymbol("cloud", ":/symbols/computer.svg", defaults, ["computer.svg"])).toEqual({
      kind: "custom",
      symbolId: "computer.svg",
    });
  });

  it("uses GNS3 artwork for the built-in node categories", () => {
    expect(defaultCanvasSymbolAsset("qemu", "pc")).toBe("qemu_guest.svg");
    expect(defaultCanvasSymbolAsset("vpcs", "pc")).toBe("vpcs_guest.svg");
    expect(defaultCanvasSymbolAsset("ethernet_switch", "switch")).toBe("ethernet_switch.svg");
    expect(defaultCanvasSymbolAsset("ethernet_hub", "switch")).toBe("hub.svg");
    expect(defaultCanvasSymbolAsset("nat", "cloud")).toBe("nat.svg");
  });
});
