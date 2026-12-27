import { describe, expect, it, vi, beforeEach, afterEach } from "vitest";
import { cleanup, render, screen, fireEvent } from "@testing-library/react";
import { ConsoleDock, dockerResizeControlFrame, sendDockerResizeControl } from "./ConsoleDock";

vi.mock("@xterm/xterm", () => ({ Terminal: class { rows=24; cols=80; loadAddon(){} open(){} focus(){} writeln(){} write(){} onResize(){return {dispose(){}}} onData(){return {dispose(){}}} dispose(){} } }));
vi.mock("@xterm/addon-fit", () => ({ FitAddon: class { fit(){} } }));

beforeEach(() => localStorage.clear());
afterEach(() => cleanup());

describe("floating console dock", () => {
  const props = (minimized = false) => ({ targets: [{ id: "n1", projectId: "p", nodeId: "n1", nodeName: "Router1", nodeType: "vpcs" as const }], activeNodeId: "n1", minimized, onSelect: vi.fn(), onMinimize: vi.fn(), onRestore: vi.fn(), onHide: vi.fn(), onClose: vi.fn() });
  it("selects a console tab and restores a collapsed dock", () => {
    const p = props();
    render(<ConsoleDock {...p} />);
    fireEvent.click(screen.getByRole("tab", { name: "Router1" }));
    expect(p.onSelect).toHaveBeenCalledWith("n1");
    cleanup();
    const collapsed = props(true);
    render(<ConsoleDock {...collapsed} />);
    fireEvent.click(screen.getByRole("button", { name: "Restore console dock" }));
    expect(collapsed.onRestore).toHaveBeenCalledOnce();
  });
  it("minimizes and restores the floating panel", () => {
    const p = props();
    render(<ConsoleDock {...p} />);
    fireEvent.click(screen.getByRole("button", { name: "Minimize console dock" }));
    expect(p.onMinimize).toHaveBeenCalledOnce();
    expect(JSON.parse(localStorage.getItem("ns.console.float")!).minimized).toBe(true);
    const minimized = props(true);
    render(<ConsoleDock {...minimized} />);
    fireEvent.click(screen.getAllByRole("button", { name: "Restore console dock" }).at(-1)!);
    expect(minimized.onRestore).toHaveBeenCalledOnce();
  });
  it("hides the reset control while minimized and keeps restore available", () => {
    render(<ConsoleDock {...props(true)} />);
    expect(screen.queryByRole("button", { name: "Reset console position" })).toBeNull();
    expect(screen.getAllByRole("button", { name: "Restore console dock" })).toHaveLength(1);
  });
  it("moves the entire console view to a new window and empties the dock", () => {
    const open = vi.spyOn(window, "open").mockReturnValue(null);
    const p = props();
    render(<ConsoleDock {...p} />);
    fireEvent.click(screen.getByRole("button", { name: "Move all consoles to new window" }));
    expect(open).toHaveBeenCalledOnce();
    expect(String(open.mock.calls[0][0])).toContain("/console?targets=");
    expect(p.onClose).toHaveBeenCalledWith("n1");
    open.mockRestore();
  });
  it("pulls an off-screen saved position back into the window and resets on demand", () => {
    localStorage.setItem("ns.console.float", JSON.stringify({ x: 99999, y: -500, width: 620, height: 300 }));
    render(<ConsoleDock {...props()} />);
    const dock = screen.getByLabelText("Device consoles");
    expect(parseInt(dock.style.left)).toBeLessThanOrEqual(window.innerWidth - 620);
    expect(parseInt(dock.style.top)).toBeGreaterThanOrEqual(0);
    fireEvent.click(screen.getByRole("button", { name: "Reset console position" }));
    expect(JSON.parse(localStorage.getItem("ns.console.float")!).x).toBeGreaterThanOrEqual(0);
    expect(screen.getByLabelText("Move console dock")).toBeTruthy();
  });
});

describe("Docker console resize control frame", () => {
  it("matches the text frame accepted by the Docker console WebSocket", () => {
    expect(dockerResizeControlFrame(24, 80)).toBe('{"type":"resize","rows":24,"columns":80}');
  });

  it("sends a resize only for positive dimensions on an open socket", () => {
    const send = vi.fn();
    const socket = { readyState: WebSocket.OPEN, send };

    expect(sendDockerResizeControl(socket, 40, 120)).toBe(true);
    expect(send).toHaveBeenCalledWith('{"type":"resize","rows":40,"columns":120}');
    expect(sendDockerResizeControl(socket, 0, 120)).toBe(false);
    expect(sendDockerResizeControl({ ...socket, readyState: WebSocket.CONNECTING }, 40, 120)).toBe(false);
    expect(send).toHaveBeenCalledTimes(1);
  });
});
